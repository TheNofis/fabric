//! org.freedesktop.Notifications on the bus. While another daemon has the name we wait in the queue: the bus gives it to
//! us when that one goes.

use super::{ACTION, APP, ACTIONS, Command, Notifications, Record, hub::{Hub, Incoming, Outcome}, picture::{Looks, Pixels, Source}, text};
use crate::{process, service::Publisher, store::JsonFile};
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::{collections::HashMap, fmt, fs, path::{Path, PathBuf}, sync::Arc, time::Duration};
use tokio::{sync::{Mutex, mpsc::{self, UnboundedReceiver}, oneshot}, time::Instant};
use zbus::{connection::Builder, fdo::{self, RequestNameFlags}, message::Header, object_server::SignalEmitter, zvariant::{Signature, Type, Value}};

pub const NAME: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";
/// A picture on a dead network drive must not hold up everyone's notifications.
const PICTURES: Duration = Duration::from_secs(2);

pub enum Call {
    Notify(Box<Incoming>, oneshot::Sender<u32>),
    Close(u32),
}

/// The queue is short: a flood waits on the bus, not in our memory.
struct Server(mpsc::Sender<Call>);

// one at a time: in order, and with one picture in memory
#[zbus::interface(name = "org.freedesktop.Notifications", spawn = false)]
impl Server {
    // body-markup: we understand it, though only the words are shown. Not body-hyperlinks: a link's address would be lost
    fn get_capabilities(&self) -> Vec<&str> {
        vec!["actions", "body", "body-images", "body-markup", "icon-static", "persistence"]
    }

    #[zbus(out_args("name", "vendor", "version", "spec_version"))]
    fn get_server_information(&self) -> (&str, &str, &str, &str) {
        ("fabric-shell", "fabric-shell", env!("CARGO_PKG_VERSION"), "1.2")
    }

    #[allow(clippy::too_many_arguments, reason = "the specification's")]
    async fn notify(
        &self, app_name: &str, replaces_id: u32, app_icon: &str, summary: &str, body: &str, actions: Vec<&str>, hints: Hints<'_>, expire_timeout: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<u32> {
        let connection = header.sender().map(ToString::to_string).unwrap_or_default();
        let incoming = read(app_name, replaces_id, app_icon, summary, body, &actions, hints, expire_timeout, connection).await;
        let (reply, id) = oneshot::channel();
        let gone = |_| fdo::Error::Failed("the shell is closing".into());
        self.0.send(Call::Notify(Box::new(incoming), reply)).await.map_err(|error| gone(error.to_string()))?;
        id.await.map_err(|error| gone(error.to_string()))
    }

    async fn close_notification(&self, id: u32) {
        let _ = self.0.send(Call::Close(id)).await;
    }

    #[zbus(signal)]
    async fn notification_closed(emitter: &SignalEmitter<'_>, id: u32, reason: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(emitter: &SignalEmitter<'_>, id: u32, action_key: &str) -> zbus::Result<()>;
}

type RawImage<'a> = (i32, i32, i32, bool, i32, i32, &'a [u8]);

/// The hints we know, borrowed from the message: a `Value` would take dozens of bytes for each one of a picture.
#[derive(Debug, Default)]
struct Hints<'a> {
    urgency: i64,
    transient: bool,
    resident: bool,
    desktop: &'a str,
    image_path: &'a str,
    image: Option<RawImage<'a>>,
    /// Of the first version of the specification; the last resort.
    icon: Option<RawImage<'a>>,
}

impl Type for Hints<'_> {
    const SIGNATURE: &'static Signature = <HashMap<&str, Value<'_>> as Type>::SIGNATURE;
}

enum Hint<'a> {
    Number(i64),
    Text(&'a str),
    Image(RawImage<'a>),
    Other,
}

impl<'de: 'a, 'a> Deserialize<'de> for Hint<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Variant;
        impl<'de> Visitor<'de> for Variant {
            type Value = Hint<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a variant")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut variant: A) -> Result<Hint<'de>, A::Error> {
                Ok(match variant.next_element::<&str>()?.unwrap_or_default() {
                    "y" => variant.next_element::<u8>()?.map(|number| Hint::Number(number.into())),
                    "i" => variant.next_element::<i32>()?.map(|number| Hint::Number(number.into())),
                    "u" => variant.next_element::<u32>()?.map(|number| Hint::Number(number.into())),
                    "b" => variant.next_element::<bool>()?.map(|flag| Hint::Number(flag.into())),
                    "s" => variant.next_element()?.map(Hint::Text),
                    "(iiibiiay)" => variant.next_element()?.map(Hint::Image),
                    _ => variant.next_element::<IgnoredAny>()?.map(|_| Hint::Other),
                }.unwrap_or(Hint::Other))
            }
        }
        deserializer.deserialize_seq(Variant)
    }
}

impl<'de: 'a, 'a> Deserialize<'de> for Hints<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Dictionary;
        impl<'de> Visitor<'de> for Dictionary {
            type Value = Hints<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("hints")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Hints<'de>, A::Error> {
                let mut hints = Hints::default();
                while let Some(entry) = map.next_entry::<&str, Hint<'de>>()? {
                    match entry {
                        ("urgency", Hint::Number(value)) => hints.urgency = value,
                        ("transient", Hint::Number(value)) => hints.transient = value != 0,
                        ("resident", Hint::Number(value)) => hints.resident = value != 0,
                        ("desktop-entry", Hint::Text(value)) => hints.desktop = value,
                        ("image-path" | "image_path", Hint::Text(value)) => hints.image_path = value,
                        ("image-data" | "image_data", Hint::Image(value)) => hints.image = Some(value),
                        ("icon_data", Hint::Image(value)) => hints.icon = Some(value),
                        _ => {}
                    }
                }
                Ok(hints)
            }
        }
        deserializer.deserialize_map(Dictionary)
    }
}

/// Paths and names longer than any real one are dropped, not cut.
fn name(text: &str) -> String {
    if text.len() <= 4096 { text.to_owned() } else { String::new() }
}

#[allow(clippy::too_many_arguments, reason = "the specification's")]
async fn read(
    app: &str, replaces: u32, app_icon: &str, summary: &str, body: &str, actions: &[&str], hints: Hints<'_>, timeout: i32, connection: String,
) -> Incoming {
    let (title, (body, picture)) = (text::title(summary), text::plain(body));
    let mut default_action = false;
    let mut buttons = Vec::new();
    for [id, label] in actions.as_chunks().0 {
        if *id == "default" {
            default_action = true;
        } else if buttons.len() < ACTIONS && id.len() <= 256 {
            let label = text::line(label, ACTION);
            buttons.push(((*id).to_owned(), if label.is_empty() { text::line(id, ACTION) } else { label }));
        }
    }
    // a message with a one-time code from the phone: the code is the only thing to act on
    let ours = |id: &str| matches!(id, "reply" | "copy-code");
    if buttons.iter().any(|(id, _)| ours(id)) && let Some(code) = text::code_in(&format!("{title} {body}")) {
        buttons.retain(|(id, _)| !ours(id));
        buttons.insert(0, ("copy-code".into(), format!("Copy {code}")));
    }

    let app = text::line(app, APP);
    let image = hints.image.or_else(|| hints.icon.filter(|_| hints.image_path.is_empty() && app_icon.is_empty()));
    let source = Source {
        app: app.clone(), desktop: name(hints.desktop), app_icon: name(app_icon), image_path: name(hints.image_path), pixels: image.and_then(Pixels::new), body: picture.map(|source| name(&source)),
    };
    let looks = tokio::time::timeout(PICTURES, tokio::task::spawn_blocking(|| source.read())).await;
    let Looks { app: known, icon, avatar, image } = looks.ok().and_then(Result::ok).unwrap_or_else(|| Looks { app: super::picture::app_name(&app), ..Looks::default() });
    let pictures = [&icon, &avatar, &image].map(|picture| picture.as_ref().map(|picture| picture.png.clone()));
    let [icon, avatar, image] = [icon, avatar, image].map(|picture| picture.map(|picture| picture.icon));
    let record = Record { id: 0, app: known, title, body, critical: hints.urgency == 2, time: jiff::Timestamp::now(), icon, avatar, image, default_action, actions: buttons };
    Incoming { record, pictures, sender: [app, connection], replaces, timeout, transient: hints.transient, resident: hints.resident }
}

/// Until the bus is gone. The hub and the commands outlive it.
pub async fn session(
    builder: zbus::Result<Builder<'static>>, directory: PathBuf, kept: Arc<Mutex<(Hub, UnboundedReceiver<Command>)>>, publisher: Publisher<Notifications>,
) -> zbus::Result<()> {
    let mut kept = kept.lock().await;
    let (hub, commands) = &mut *kept;
    hub.disconnected();
    publisher.set(hub.state());
    let (sender, mut calls) = mpsc::channel(4);
    let bus = builder?.serve_at(PATH, Server(sender))?.build().await?;
    let emitter = SignalEmitter::new(&bus, PATH)?;
    // no flags (zbus's default ones take the name away)
    match bus.request_name_with_flags(NAME, std::iter::empty::<RequestNameFlags>().collect()).await {
        Ok(_) | Err(zbus::Error::NameTaken) => {}
        Err(error) => return Err(error),
    }
    loop {
        publisher.set(hub.state());
        let due = hub.next();
        let outcomes = tokio::select! {
            () = bus.closed() => return Err(zbus::Error::Failure("the bus closed the connection".into())),
            Some(call) = calls.recv() => match call {
                Call::Notify(incoming, reply) => {
                    let (id, outcomes) = hub.add(*incoming, Instant::now());
                    let _ = reply.send(id);
                    outcomes
                }
                Call::Close(id) => hub.closed_by_client(id),
            },
            Some(command) = commands.recv() => hub.command(command, Instant::now()),
            () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                if let Some(records) = hub.save(Instant::now()) {
                    let file = file(&directory);
                    if let Ok(Err(error)) = tokio::task::spawn_blocking(move || file.save(&records)).await {
                        eprintln!("notifications: the history is not saved: {error}");
                    }
                }
                hub.expire(Instant::now())
            }
        };
        for outcome in outcomes {
            match outcome {
                Outcome::Closed(id, reason) => Server::notification_closed(&emitter, id, reason as u32).await?,
                Outcome::Invoked(id, action) => Server::action_invoked(&emitter, id, &action).await?,
                Outcome::Copy(code) => process::copy(code, true),
                Outcome::Focus(on) => remember_focus(&directory, on),
            }
        }
    }
}

pub fn file(directory: &Path) -> JsonFile {
    JsonFile::new(directory.join("notifications.json"))
}

/// The Python shell's file: Focus is on while it exists.
pub fn focus(directory: &Path) -> bool {
    directory.join("dnd").exists()
}

fn remember_focus(directory: &Path, on: bool) {
    let path = directory.join("dnd");
    let result = if on { fs::create_dir_all(directory).and_then(|()| fs::write(path, "")) } else { fs::remove_file(path) };
    if let Err(error) = result && error.kind() != std::io::ErrorKind::NotFound {
        eprintln!("notifications: Focus is not remembered: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{icon::Icon, service::channel};
    use futures_util::StreamExt;
    use std::process::{Child, Stdio};
    use zbus::{Connection, MessageStream};

    struct Bus(Child, String);

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A bus of the test's own: nothing here reaches the desktop's.
    fn private_bus() -> Bus {
        let mut daemon = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().unwrap();
        let mut address = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(daemon.stdout.take().unwrap()), &mut address).unwrap();
        Bus(daemon, address.trim().to_owned())
    }

    async fn soon<T>(what: &str, future: impl Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(5), future).await.unwrap_or_else(|_| panic!("{what}"))
    }

    async fn notify(client: &Connection, title: &str, actions: &[&str], hints: HashMap<&str, Value<'_>>) -> u32 {
        let body = ("test", 0_u32, "", title, "Tom &amp; <i>Jerry</i>", actions, hints, -1_i32);
        client.call_method(Some(NAME), PATH, Some(NAME), "Notify", &body).await.unwrap().body().deserialize().unwrap()
    }

    #[tokio::test]
    async fn on_the_bus() {
        let mut bus = private_bus();
        let connect = || Builder::address(bus.1.as_str()).unwrap().build();
        let old = Builder::address(bus.1.as_str()).unwrap().name(NAME).unwrap().build().await.unwrap();
        let directory = std::env::temp_dir().join(format!("shell-notifications-{}", std::process::id()));

        let (service, publisher, commands) = channel();
        let mut state = service.watch();
        let kept = Arc::new(Mutex::new((Hub::default(), commands)));
        let (address, place) = (bus.1.clone(), directory.clone());
        let running = tokio::spawn(async move { session(Builder::address(address.as_str()), place, kept, publisher).await });
        soon("the history shows while another daemon has the name", state.wait_for(Option::is_some)).await.unwrap();
        let client = connect().await.unwrap();
        old.close().await.unwrap();
        let owned = async {
            loop {
                match client.call_method(Some(NAME), PATH, Some(NAME), "GetServerInformation", &()).await {
                    Ok(reply) => break reply.body().deserialize::<(String, String, String, String)>().unwrap().3,
                    Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
                }
            }
        };
        assert_eq!(soon("taken over", owned).await, "1.2");
        let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(NAME).unwrap().build();
        let mut signals = MessageStream::for_match_rule(rule, &client, None).await.unwrap();

        let hints = HashMap::from([
            ("urgency", Value::U8(2)), ("resident", false.into()), ("image-data", Value::new((1, 1, 4, true, 8, 4, vec![1_u8, 2, 3, 255]))),
            ("x-strange", Value::new(vec![(1_i32, "a", HashMap::from([("k", Value::new(vec![0_u8; 3]))]))])), ("x-double", 1.5.into()), ("sender-pid", 7_i64.into()),
        ]);
        let first = notify(&client, "first", &["default", "Open", "reply", "Reply", "odd"], hints).await;
        let second = notify(&client, "second", &[], HashMap::from([("urgency", Value::from("junk"))])).await;
        assert_eq!((first, second), (1, 2));
        let seen = soon("both", state.wait_for(|state| state.as_ref().is_some_and(|state| state.popups.len() == 2))).await.unwrap().clone().unwrap();
        let record = &seen.history[1];
        assert_eq!((record.title.as_str(), record.body.as_str(), record.app.as_str(), record.critical, record.default_action), ("first", "Tom & Jerry", "Test", true, true));
        assert_eq!((&record.actions, &record.avatar), (&vec![("reply".into(), "Reply".into())], &Some(Icon::Rgba { width: 1, height: 1, pixels: [1, 2, 3, 255].into() })));

        service.send(Command::Invoke { id: 1, action: "default".into() });
        let mut signal = async || {
            let message = soon("a signal", signals.next()).await.unwrap().unwrap();
            let name = message.header().member().unwrap().to_string();
            (name, message)
        };
        let (name, message) = signal().await;
        assert_eq!((name.as_str(), message.body().deserialize::<(u32, &str)>().unwrap()), ("ActionInvoked", (1, "default")));
        let (name, message) = signal().await;
        assert_eq!((name.as_str(), message.body().deserialize::<(u32, u32)>().unwrap()), ("NotificationClosed", (1, 2)));
        client.call_method(Some(NAME), PATH, Some(NAME), "CloseNotification", &(2_u32,)).await.unwrap();
        assert_eq!(signal().await.1.body().deserialize::<(u32, u32)>().unwrap(), (2, 3));

        service.send(Command::SetFocus(true));
        let saved = async {
            while !(focus(&directory) && directory.join("notifications.json").exists()) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        soon("saved", saved).await;
        assert_eq!(Hub::load(&file(&directory), false).state().history[0].title, "second");
        remember_focus(&directory, false);
        assert!(!focus(&directory));

        let _ = bus.0.kill();
        assert!(soon("the bus is gone", running).await.unwrap().is_err(), "supervise connects again");
        fs::remove_dir_all(directory).unwrap();
    }

    /// A large picture passes without a copy of every byte as a value.
    #[test]
    fn hints_are_borrowed() {
        use zbus::zvariant::{LE, serialized::Context, to_bytes};
        let pixels = vec![9_u8; 1000 * 1000 * 4];
        let hints: HashMap<&str, Value<'_>> = HashMap::from([("image_data", Value::new((1000, 1000, 4000, true, 8, 4, pixels))), ("transient", true.into()), ("image-path", "x".into())]);
        let data = to_bytes(Context::new_dbus(LE, 0), &hints).unwrap();
        let hints: Hints<'_> = data.deserialize().unwrap().0;
        assert_eq!((hints.transient, hints.image_path, hints.image.unwrap().6.len()), (true, "x", 4_000_000));
        assert!(data.bytes().as_ptr_range().contains(&hints.image.unwrap().6.as_ptr()));
    }
}
