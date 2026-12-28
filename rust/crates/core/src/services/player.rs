//! What plays, here or on the iPhone: MPRIS.

use super::fixed;
use crate::{paths, process, service::{Publisher, Service, channel, supervise}};
use futures_util::{StreamExt, future::{BoxFuture, join_all}, stream::select_all};
use std::{collections::HashMap, ffi::OsString, fs, hash::{DefaultHasher, Hash, Hasher}, os::unix::ffi::OsStringExt, path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};
use tokio::{sync::mpsc::UnboundedReceiver, time::{sleep_until, timeout}};
use zbus::{Connection, MatchRule, Message, MessageStream, connection::Builder, message::{Flags, Type}, zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Value}};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    /// A local file, already downloaded.
    pub art: Option<PathBuf>,
    pub length: Option<Duration>,
    pub playing: bool,
    /// Where it was, and when: `position` counts on from here.
    pub at: (Duration, Instant),
    /// "Spotify", "iPhone Spotify".
    pub source: String,
    pub phone: bool,
}

impl Track {
    pub fn position(&self, now: Instant) -> Duration {
        let passed = if self.playing { now.saturating_duration_since(self.at.1) } else { Duration::ZERO };
        (self.at.0 + passed).min(self.length.unwrap_or(Duration::MAX))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Player {
    pub track: Option<Track>,
    /// More than one: `Command::Source` goes to the next.
    pub players: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
    Seek(Duration),
    Source,
}

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const BUS: &str = "org.freedesktop.DBus";
const BLUEZ_PLAYER: &str = "org.bluez.MediaPlayer1";
/// A report this far off the counted position is a seek; less is latency, and following it would jerk the timeline.
const DRIFT: Duration = Duration::from_millis(1500);
/// A dragged timeline becomes one seek per this.
const SEEK_EVERY: Duration = Duration::from_millis(100);

type Properties = HashMap<String, OwnedValue>;

pub fn live() -> Service<Player, Command> {
    let (service, publisher, commands) = channel();
    let commands = Arc::new(tokio::sync::Mutex::new(commands));
    tokio::spawn(supervise("player", move || session(Builder::session(), Builder::system(), publisher.clone(), commands.clone())));
    service
}

struct Host {
    bus: Connection,
    /// Where bluez is. `None`: no system bus, the iPhone's position is what mpris-proxy remembers.
    system: Option<Connection>,
    publisher: Publisher<Player>,
    /// Bus names of the players, sorted, and the shown one.
    names: Vec<String>,
    current: String,
    /// `Command::Source`'s choice.
    pinned: Option<String>,
    /// Is it the iPhone, and its name: they stay while the owner lives.
    known: HashMap<String, (bool, String)>,
    /// The shown track's art URL and its file; what still looks for that file.
    cover: (String, Option<PathBuf>),
    loading: Option<BoxFuture<'static, Option<PathBuf>>>,
    /// Where the player still is while the user drags, and when to send it on.
    seek: Option<((Duration, Instant), Instant)>,
    /// When to read the players again: after a burst of signals; after something they may keep quiet about.
    soon: Option<Instant>,
    late: Option<Instant>,
}

async fn session(
    session: zbus::Result<Builder<'static>>, system: zbus::Result<Builder<'static>>, publisher: Publisher<Player>,
    commands: Arc<tokio::sync::Mutex<UnboundedReceiver<Command>>>,
) -> zbus::Result<()> {
    let mut commands = commands.lock().await;
    let wait = Duration::from_millis(500); // a hung player holds the others up this long
    let bus = session?.method_timeout(wait).build().await?;
    let system = match system { Ok(system) => system.method_timeout(wait).build().await.ok(), Err(_) => None };

    let signal = || MatchRule::builder().msg_type(Type::Signal);
    let mut rules = vec![
        (&bus, signal().interface(PROPERTIES)?.member("PropertiesChanged")?.path(PATH)?),
        (&bus, signal().interface(PLAYER)?.member("Seeked")?.path(PATH)?),
        (&bus, signal().sender(BUS)?.interface(BUS)?.member("NameOwnerChanged")?.arg0ns(PREFIX.trim_end_matches('.'))?),
    ];
    if let Some(system) = &system {
        rules.push((system, signal().sender("org.bluez")?.interface(PROPERTIES)?.member("PropertiesChanged")?.arg(0, BLUEZ_PLAYER)?));
    }
    let mut signals = Vec::new();
    for (bus, rule) in rules {
        signals.push(MessageStream::for_match_rule(rule.build(), bus, None).await?);
    }
    let mut signals = select_all(signals);

    let mut host = Host {
        bus: bus.clone(), system: system.clone(), publisher, names: Vec::new(), current: String::new(), pinned: None, known: HashMap::new(),
        cover: Default::default(), loading: None, seek: None, soon: None, late: None,
    };
    host.refresh().await?;
    loop {
        let due = [host.soon, host.late, host.seek.map(|(_, due)| due)].into_iter().flatten().min();
        tokio::select! {
            signal = signals.next() => {
                let signal = signal.ok_or_else(|| zbus::Error::Failure("the bus closed the connection".into()))??;
                let now = Instant::now();
                if signal.header().member().is_some_and(|member| member == "NameOwnerChanged") {
                    host.known.clear(); // the name may be back with another owner
                    host.late = Some(now + Duration::from_secs(1)); // some take a name before they can answer
                }
                // a new track is a burst of signals
                host.soon.get_or_insert(now + Duration::from_millis(20));
            }
            Some(command) = commands.recv() => host.on_command(command).await?,
            path = async { match &mut host.loading { Some(cover) => cover.await, None => std::future::pending().await } } => {
                host.loading = None;
                host.cover.1.clone_from(&path);
                if let Some(mut player) = host.publisher.get() && let Some(track) = &mut player.track {
                    track.art = path;
                    host.publisher.set(player);
                }
            }
            () = async { match due { Some(due) => sleep_until(due.into()).await, None => std::future::pending().await } } => {
                let now = Instant::now();
                if host.seek.is_some_and(|(_, due)| due <= now) {
                    host.send_seek().await?;
                }
                if [host.soon, host.late].into_iter().flatten().any(|due| due <= now) {
                    host.refresh().await?;
                }
            }
        }
    }
}

impl Host {
    async fn refresh(&mut self) -> zbus::Result<()> {
        let now = Instant::now();
        self.soon = None;
        self.late = self.late.filter(|late| *late > now);
        self.names = call(&self.bus, BUS, "/org/freedesktop/DBus", BUS, "ListNames", &()).await?.body().deserialize()?;
        // playerctld repeats the other players
        self.names.retain(|name| name.starts_with(PREFIX) && name != "org.mpris.MediaPlayer2.playerctld");
        self.names.sort();
        let mut players: Vec<Properties> = join_all(self.names.iter().map(|name| read(&self.bus, name))).await;
        let statuses: Vec<_> = players.iter().map(|player| text(player, "PlaybackStatus")).collect();
        let Some(index) = pick(&self.names, &statuses, self.pinned.as_deref()) else {
            (self.current, self.seek, self.loading, self.cover) = Default::default();
            self.publisher.set(Player::default());
            return Ok(());
        };
        let (name, properties) = (self.names[index].clone(), players.swap_remove(index));
        let metadata = properties.get("Metadata").and_then(|value| Properties::try_from(value.try_clone().ok()?).ok()).unwrap_or_default();
        let (title, playing) = (text(&metadata, "xesam:title"), statuses[index] == "Playing");
        if title.is_empty() && !playing && statuses[index] != "Paused" {
            // open, but with nothing to show: an iPhone that is only connected
            (self.current, self.seek, self.loading, self.cover) = (name, None, None, Default::default());
            self.publisher.set(Player { track: None, players: self.names.len() });
            return Ok(());
        }
        let (phone, source) = self.describe(&name).await;
        let live = if phone { self.phone_position().await } else { None };
        let position = live.unwrap_or_else(|| Duration::from_micros(number(&properties, "Position")));

        let url = text(&metadata, "mpris:artUrl");
        if url != self.cover.0 {
            self.cover = (url.clone(), None);
            let mut loading: BoxFuture<'static, _> = Box::pin(async move { cover(&url, &paths::runtime().join("fabric-shell-covers")).await });
            // a file is found at once: without the wait every track would flash without its cover
            match timeout(Duration::from_millis(100), &mut loading).await {
                Ok(path) => (self.cover.1, self.loading) = (path, None),
                Err(_) => self.loading = Some(loading),
            }
        }
        let mut track = Track {
            title: if title.is_empty() { "Unknown track".into() } else { title }, artist: artist(&metadata), art: self.cover.1.clone(),
            length: Some(Duration::from_micros(number(&metadata, "mpris:length"))).filter(|length| *length > Duration::from_micros(1)),
            playing, at: (position, Instant::now()), source, phone,
        };
        let before = self.publisher.get().and_then(|player| player.track).filter(|old| self.current == name && old.title == track.title);
        match before {
            Some(old) if self.seek.is_some() || settled(&old, &track) => track.at = old.at,
            _ => self.seek = None, // another track: where the old one was dragged to means nothing
        }
        self.current = name;
        self.publisher.set(Player { track: Some(track), players: self.names.len() });
        Ok(())
    }

    async fn on_command(&mut self, command: Command) -> zbus::Result<()> {
        match command {
            Command::PlayPause => self.tell("PlayPause", &()).await,
            Command::Next => self.tell("Next", &()).await,
            Command::Previous => self.tell("Previous", &()).await,
            Command::Seek(to) => {
                let Some(mut player) = self.publisher.get() else { return Ok(()) };
                let Some(track) = &mut player.track else { return Ok(()) };
                let now = Instant::now();
                self.seek.get_or_insert((track.at, now + SEEK_EVERY));
                track.at = (to.min(track.length.unwrap_or(Duration::MAX)), now); // at once; the player's Seeked confirms
                self.publisher.set(player);
                Ok(())
            }
            Command::Source => {
                let Some(index) = self.names.iter().position(|name| *name == self.current).filter(|_| self.names.len() > 1) else { return Ok(()) };
                self.pinned = Some(self.names[(index + 1) % self.names.len()].clone());
                // a hand-over: what plays stops, the next one shows up ready to play
                if self.publisher.get().and_then(|player| player.track).is_some_and(|track| track.playing) {
                    self.tell("Pause", &()).await?;
                }
                self.soon = Some(Instant::now());
                Ok(())
            }
        }
    }

    /// Nobody waits for the answer: some players give it seconds later.
    async fn tell<B: serde::Serialize + DynamicType>(&mut self, method: &str, body: &B) -> zbus::Result<()> {
        if self.current.is_empty() {
            return Ok(());
        }
        let message = Message::method_call(PATH, method)?.destination(self.current.as_str())?.interface(PLAYER)?
            .with_flags(Flags::NoReplyExpected)?.with_flags(Flags::NoAutoStart)?.build(body)?;
        self.bus.send(&message).await
    }

    /// MPRIS Seek takes a distance: unlike SetPosition it needs no track id, which not every player has.
    async fn send_seek(&mut self) -> zbus::Result<()> {
        let Some((from, _)) = self.seek.take() else { return Ok(()) };
        let Some(track) = self.publisher.get().and_then(|player| player.track) else { return Ok(()) };
        let now = Instant::now();
        let micros = |track: &Track| i64::try_from(track.position(now).as_micros()).unwrap_or(i64::MAX);
        let offset = micros(&track) - micros(&Track { at: from, ..track.clone() });
        self.late = Some(now + Duration::from_secs(1)); // a player that cannot seek says nothing
        self.tell("Seek", &(offset,)).await
    }

    async fn describe(&mut self, name: &str) -> (bool, String) {
        if let Some(known) = self.known.get(name) {
            return known.clone();
        }
        let phone = async {
            // mpris-proxy brings the players of Bluetooth devices (the iPhone's) to MPRIS
            let pid: u32 = call(&self.bus, BUS, "/org/freedesktop/DBus", BUS, "GetConnectionUnixProcessID", &(name,)).await.ok()?.body().deserialize().ok()?;
            Some(fs::read_to_string(format!("/proc/{pid}/comm")).ok()?.trim() == "mpris-proxy")
        }.await.unwrap_or(false);
        let identity = async {
            let reply = call(&self.bus, name, PATH, PROPERTIES, "Get", &("org.mpris.MediaPlayer2", "Identity")).await.ok()?;
            String::try_from(reply.body().deserialize::<OwnedValue>().ok()?).ok()
        }.await.filter(|identity| !identity.is_empty());
        let known = (phone, identity.unwrap_or_else(|| name.trim_start_matches(PREFIX).to_owned()));
        self.known.insert(name.to_owned(), known.clone());
        known
    }

    /// mpris-proxy keeps the position of the last play, pause or seek; bluez counts it on.
    /// shortcut: the first player bluez has, pick by device if two phones ever stream at once
    async fn phone_position(&mut self) -> Option<Duration> {
        let reply = call(self.system.as_ref()?, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", &()).await.ok()?;
        let objects: HashMap<OwnedObjectPath, HashMap<String, Properties>> = reply.body().deserialize().ok()?;
        let player = objects.values().find_map(|interfaces| interfaces.get(BLUEZ_PLAYER))?;
        player.contains_key("Position").then(|| Duration::from_millis(number(player, "Position")))
    }
}

async fn call<B: serde::Serialize + DynamicType>(bus: &Connection, name: &str, path: &str, interface: &str, method: &str, body: &B) -> zbus::Result<Message> {
    bus.call_method(Some(name), path, Some(interface), method, body).await
}

/// Nothing from a player that hangs or left meanwhile.
async fn read(bus: &Connection, name: &str) -> Properties {
    let Ok(reply) = call(bus, name, PATH, PROPERTIES, "GetAll", &(PLAYER,)).await else { return Properties::new() };
    reply.body().deserialize().unwrap_or_default()
}

/// playing > pinned > paused > first: the iPhone idles as Stopped.
fn pick(names: &[String], statuses: &[String], pinned: Option<&str>) -> Option<usize> {
    let with = |wanted: &str| statuses.iter().position(|status| status == wanted);
    with("Playing").or_else(|| names.iter().position(|name| Some(name.as_str()) == pinned)).or_else(|| with("Paused")).or((!names.is_empty()).then_some(0))
}

/// The new report says nothing the old one, counted on, does not.
fn settled(old: &Track, new: &Track) -> bool {
    let expected = old.position(new.at.1);
    old.playing == new.playing && if new.playing { expected.abs_diff(new.at.0) < DRIFT } else { expected == new.at.0 }
}

fn text(properties: &Properties, key: &str) -> String {
    properties.get(key).and_then(|value| value.downcast_ref::<&str>().ok()).unwrap_or_default().to_owned()
}

/// Players disagree on the types of numbers. Negative and missing are 0.
fn number(properties: &Properties, key: &str) -> u64 {
    match properties.get(key).map(|value| &**value) {
        Some(Value::I64(n)) => u64::try_from(*n).unwrap_or(0),
        Some(Value::U64(n)) => *n,
        Some(Value::I32(n)) => u64::try_from(*n).unwrap_or(0),
        Some(Value::U32(n)) => u64::from(*n),
        Some(Value::F64(n)) => *n as u64,
        _ => 0,
    }
}

/// A list by the standard, a plain string from some.
fn artist(metadata: &Properties) -> String {
    match metadata.get("xesam:artist").map(|value| &**value) {
        Some(Value::Str(name)) => name.to_string(),
        Some(Value::Array(names)) => names.iter().filter_map(|name| name.downcast_ref::<&str>().ok()).filter(|name| !name.is_empty()).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

/// The file behind an art URL; a remote one is downloaded into `cache`.
async fn cover(url: &str, cache: &Path) -> Option<PathBuf> {
    if url.starts_with("http://") || url.starts_with("https://") {
        return download(url, cache).await;
    }
    let path = if let Some(rest) = url.strip_prefix("file://") { unquote(&rest[rest.find('/')?..]) } else { url.into() };
    let find = move || (path.is_absolute() && path.is_file()).then(|| first_pull(path));
    tokio::task::spawn_blocking(find).await.ok().flatten()
}

fn unquote(path: &str) -> PathBuf {
    let (mut bytes, mut rest) = (Vec::with_capacity(path.len()), path.as_bytes());
    while let Some((&byte, tail)) = rest.split_first() {
        let code = tail.get(..2).filter(|_| byte == b'%').and_then(|code| std::str::from_utf8(code).ok()).and_then(|code| u8::from_str_radix(code, 16).ok());
        bytes.push(code.unwrap_or(byte));
        rest = if code.is_some() { &tail[2..] } else { tail };
    }
    OsString::from_vec(bytes).into()
}

/// bluez pulls the iPhone's cover twice per track, and the second pull is iOS's grey placeholder. The real one is the
/// /tmp/sessionN-M before it, written within the same second.
fn first_pull(path: PathBuf) -> PathBuf {
    let first = || {
        let (session, pull) = path.to_str()?.strip_prefix("/tmp/session")?.split_once('-')?;
        let first = PathBuf::from(format!("/tmp/session{}-{}", session.parse::<u32>().ok()?, pull.parse::<u32>().ok()?.checked_sub(1)?));
        let written = |path: &Path| fs::metadata(path).ok()?.modified().ok();
        let apart = written(&path)?.duration_since(written(&first)?).unwrap_or_default();
        (apart < Duration::from_secs(1)).then_some(first)
    };
    first().unwrap_or(path)
}

/// In the runtime directory: it is gone with the session, and what was listened to with it.
async fn download(url: &str, cache: &Path) -> Option<PathBuf> {
    const KEPT: usize = 16;
    let mut hash = DefaultHasher::new();
    url.hash(&mut hash);
    let path = cache.join(format!("{:016x}", hash.finish()));
    if path.exists() {
        return Some(path);
    }
    fs::create_dir_all(cache).ok()?;
    let part = path.with_extension("part");
    let limits = ["-q", "--proto", "=http,https", "--max-time", "15", "--max-filesize", "4M"]; // -q: not the user's curlrc
    let mut args = limits.to_vec();
    args.extend(["-gfsSL", "-o", part.to_str()?, "--url", url]);
    if let Err(error) = process::output("curl", &args).await {
        eprintln!("player: a cover: {error}");
        let _ = fs::remove_file(&part);
        return None;
    }
    fs::rename(&part, &path).ok()?;
    let mut files: Vec<_> = fs::read_dir(cache).ok()?.flatten().filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path()))).collect();
    files.sort();
    for (_, old) in files.iter().rev().skip(KEPT) {
        let _ = fs::remove_file(old);
    }
    Some(path)
}

pub fn mock() -> (Service<Player, Command>, UnboundedReceiver<Command>) {
    let art = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../assets/mock-cover.jpg");
    fixed(Some(Player { players: 2, track: Some(Track {
        title: "Midnight City".into(), artist: "M83".into(), art: Some(art.into()).filter(|path: &PathBuf| path.exists()),
        length: Some(Duration::from_secs(268)), playing: false, at: (Duration::from_secs(112), Instant::now()), source: "iPhone Spotify".into(), phone: true,
    }) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::{Child, Stdio}, sync::Mutex};
    use tokio::{io::{AsyncReadExt, AsyncWriteExt}, sync::mpsc::{UnboundedSender, unbounded_channel}};

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|&value| value.to_owned()).collect()
    }

    #[test]
    fn which_player_is_shown() {
        let names = strings(&["a", "b", "c"]);
        let shown = |statuses: [&str; 3], pinned| pick(&names, &strings(&statuses), pinned);
        assert_eq!(shown(["Paused", "Stopped", "Playing"], Some("a")), Some(2));
        assert_eq!(shown(["Paused", "Stopped", "Paused"], Some("b")), Some(1));
        assert_eq!(shown(["Stopped", "Paused", "Paused"], Some("gone")), Some(1));
        assert_eq!(shown(["Stopped", "", "Stopped"], None), Some(0));
        assert_eq!(pick(&[], &[], Some("a")), None);
    }

    #[test]
    fn small_differences_are_latency() {
        let start = Instant::now();
        let track = |playing, position, after| Track {
            title: "t".into(), artist: String::new(), art: None, length: Some(Duration::from_secs(100)), playing,
            at: (Duration::from_millis(position), start + Duration::from_millis(after)), source: String::new(), phone: false,
        };
        assert!(settled(&track(true, 10_000, 0), &track(true, 14_000, 5_000)));
        assert!(!settled(&track(true, 10_000, 0), &track(true, 18_000, 5_000)));
        assert!(!settled(&track(true, 10_000, 0), &track(false, 15_000, 5_000)));
        assert!(settled(&track(false, 10_000, 0), &track(false, 10_000, 5_000)));
        assert!(!settled(&track(false, 10_000, 0), &track(false, 10_500, 5_000)), "a paused player is taken at its word");
        assert_eq!(track(true, 99_000, 0).position(start + Duration::from_secs(9)), Duration::from_secs(100));
    }

    #[test]
    fn odd_metadata() {
        let properties = |value: Value<'static>| Properties::from([("xesam:artist".to_owned(), value.try_into().unwrap())]);
        assert_eq!(artist(&properties(vec!["A", "", "B"].into())), "A, B");
        assert_eq!(artist(&properties("A".into())), "A");
        assert_eq!(artist(&properties(5.into())), "");
        assert_eq!(number(&properties(Value::I64(-1)), "xesam:artist"), 0);
        assert_eq!(number(&properties(Value::U64(7)), "xesam:artist"), 7);
        assert_eq!(unquote("/a%20b%D1%8F%zz%"), Path::new("/a bя%zz%"));
    }

    #[tokio::test]
    async fn covers() {
        let root = std::env::temp_dir().join(format!("shell-core-covers-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("a cover.jpg");
        fs::write(&file, "x").unwrap();
        let url = format!("file://{}", file.display()).replace(' ', "%20");
        assert_eq!(cover(&url, &root).await.as_ref(), Some(&file));
        assert_eq!(cover(file.to_str().unwrap(), &root).await.as_ref(), Some(&file));
        for nothing in ["", "file://", "file:///no/such/file", "relative.jpg", "data:image/png;base64,AAAA"] {
            assert_eq!(cover(nothing, &root).await, None, "{nothing}");
        }

        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap();
        tokio::spawn(async move {
            // three answers, then nobody: a cover is asked for once
            for answer in ["200 OK\r\nContent-Length: 4", "404 Not Found\r\nContent-Length: 4", "200 OK\r\nContent-Length: 90000000"] {
                let (mut socket, _) = server.accept().await.unwrap();
                let _ = socket.read(&mut [0; 4096]).await;
                let _ = socket.write_all(format!("HTTP/1.1 {answer}\r\nConnection: close\r\n\r\nxxxx").as_bytes()).await;
            }
        });
        let cache = root.join("cache");
        let [good, missing, huge] = ["good[1]", "missing", "huge"].map(|name| format!("http://{address}/{name}"));
        let path = cover(&good, &cache).await.unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"xxxx");
        assert_eq!((cover(&missing, &cache).await, cover(&huge, &cache).await), (None, None));
        assert_eq!(cover(&good, &cache).await, Some(path));
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 1, "nothing half-done is left");
        fs::remove_dir_all(&root).unwrap();
    }

    struct Root(&'static str);

    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl Root {
        #[zbus(property)]
        fn identity(&self) -> &str {
            self.0
        }
    }

    struct Fake {
        title: &'static str,
        status: &'static str,
        position: Arc<Mutex<i64>>,
        calls: UnboundedSender<(&'static str, i64)>,
    }

    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Fake {
        async fn seek(&self, offset: i64, #[zbus(signal_emitter)] emitter: zbus::object_server::SignalEmitter<'_>) {
            let position = { let mut position = self.position.lock().unwrap(); *position += offset; *position };
            let _ = self.calls.send(("Seek", offset));
            let _ = Self::seeked(&emitter, position).await;
        }

        async fn pause(&mut self, #[zbus(signal_emitter)] emitter: zbus::object_server::SignalEmitter<'_>) {
            self.status = "Paused";
            let _ = self.calls.send(("Pause", 0));
            let _ = self.playback_status_changed(&emitter).await;
        }

        #[zbus(signal)]
        async fn seeked(emitter: &zbus::object_server::SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

        #[zbus(property)]
        fn playback_status(&self) -> &str {
            self.status
        }

        #[zbus(property)]
        fn position(&self) -> i64 {
            *self.position.lock().unwrap()
        }

        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, Value<'_>> {
            HashMap::from([("xesam:title".into(), self.title.into()), ("xesam:artist".into(), vec!["Someone"].into()), ("mpris:length".into(), Value::U64(200_000_000))])
        }
    }

    struct Bluez;

    #[zbus::interface(name = "org.freedesktop.DBus.ObjectManager")]
    impl Bluez {
        fn get_managed_objects(&self) -> HashMap<OwnedObjectPath, HashMap<String, HashMap<String, Value<'_>>>> {
            let player = HashMap::from([(BLUEZ_PLAYER.to_owned(), HashMap::from([("Position".to_owned(), Value::U32(42_000))]))]);
            HashMap::from([(OwnedObjectPath::try_from("/org/bluez/hci0/dev_1/player0").unwrap(), player)])
        }
    }

    struct Bus(Child, String);

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A bus of the test's own: nothing here reaches the desktop's players.
    fn private_bus() -> Bus {
        let mut daemon = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().unwrap();
        let mut address = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(daemon.stdout.take().unwrap()), &mut address).unwrap();
        Bus(daemon, address.trim().to_owned())
    }

    #[tokio::test]
    async fn follows_the_players_of_a_bus() {
        let bus = private_bus();
        let connect = || Builder::address(bus.1.as_str());
        let (calls, mut called) = unbounded_channel();
        let fake = async |name: &'static str, title, status, position: &Arc<Mutex<i64>>| {
            let player = Fake { title, status, position: position.clone(), calls: calls.clone() };
            connect().unwrap().serve_at(PATH, Root(name)).unwrap().serve_at(PATH, player).unwrap().name(format!("{PREFIX}{name}")).unwrap().build().await.unwrap()
        };
        let mut called = async || timeout(Duration::from_secs(5), called.recv()).await.unwrap().unwrap();
        let _bluez = connect().unwrap().serve_at("/", Bluez).unwrap().name("org.bluez").unwrap().build().await.unwrap();

        let (service, publisher, commands) = channel();
        let mut state = service.watch();
        let address = bus.1.clone();
        let commands = Arc::new(tokio::sync::Mutex::new(commands));
        tokio::spawn(async move { session(Builder::address(address.as_str()), Builder::address(address.as_str()), publisher, commands).await });
        let mut shown = async |what: &str, ready: &dyn Fn(&Player) -> bool| {
            let found = timeout(Duration::from_secs(5), state.wait_for(|player| player.as_ref().is_some_and(ready))).await;
            found.unwrap_or_else(|_| panic!("{what}")).unwrap().clone().unwrap()
        };
        let title = |player: &Player| player.track.as_ref().map_or(String::new(), |track| track.title.clone());

        assert_eq!(shown("empty", &|_| true).await, Player::default());
        let position = Arc::new(Mutex::new(10_000_000));
        let _first = fake("first", "One", "Paused", &position).await;
        let track = shown("the first", &|player| player.track.is_some()).await.track.unwrap();
        assert_eq!((track.title.as_str(), track.artist.as_str(), track.source.as_str(), track.phone, track.playing), ("One", "Someone", "first", false, false));
        assert_eq!((track.at.0, track.length), (Duration::from_secs(10), Some(Duration::from_secs(200))));

        // a drag is one seek, shown before the player answers
        for to in [30, 45, 60] {
            service.send(Command::Seek(Duration::from_secs(to)));
        }
        shown("dragged", &|player| player.track.as_ref().is_some_and(|track| track.at.0 == Duration::from_secs(60))).await;
        assert_eq!(called().await, ("Seek", 50_000_000));

        // a hand-over pauses what plays and shows the next one
        let second = fake("second", "Two", "Playing", &Arc::default()).await;
        assert_eq!(shown("the playing one", &|player| title(player) == "Two").await.players, 2);
        service.send(Command::Source);
        assert_eq!(called().await, ("Pause", 0));
        let player = shown("handed over", &|player| title(player) == "One").await;
        assert_eq!(player.track.unwrap().at.0, Duration::from_secs(60));
        drop(second);
        shown("one left", &|player| player.players == 1).await;

        fs::write("/proc/self/comm", "mpris-proxy").unwrap();
        let phone = fake("phone", "Three", "Playing", &Arc::default()).await;
        let track = shown("the iPhone", &|player| title(player) == "Three").await.track.unwrap();
        assert!(track.phone);
        assert_eq!(track.at.0, Duration::from_secs(42), "bluez knows better than mpris-proxy");
        drop(phone);

        let _idle = fake("idle", "", "Stopped", &Arc::default()).await;
        shown("the first again", &|player| player.players == 2 && title(player) == "One").await;
    }

    #[tokio::test]
    #[ignore = "reads the players of the session"]
    async fn live() {
        let mut state = super::live().watch();
        let player = timeout(Duration::from_secs(5), state.wait_for(Option::is_some)).await.unwrap().unwrap().clone().unwrap();
        // not the title: what is listened to is private
        let track = player.track.map(|track| (track.phone, track.playing, track.art.is_some(), track.length.is_some()));
        println!("players={} (phone, playing, art, length)={track:?}", player.players);
    }
}
