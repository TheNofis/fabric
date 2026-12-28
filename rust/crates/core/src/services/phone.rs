//! The iPhone's link: tetherd's socket for the link and its switch, BlueZ for what it plays and its charge. tetherd
//! lets go when switched off, but the phone's audio is BlueZ's own connection and stays until the device disconnects.
//!
//! tetherd takes one JSON line per connection and answers with one; "subscribe" keeps the connection for events.

use super::{bluetooth::{Bluez, Objects, disconnect, property}, fixed};
use crate::{paths, process, service::{Publisher, Service, channel, supervise}};
use serde_json::{Value, json};
use std::{io, path::{Path, PathBuf}, sync::Arc, time::Duration};
use tokio::{io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines}, net::UnixStream, sync::mpsc::{UnboundedReceiver, unbounded_channel}, task::JoinSet, time::{Instant, sleep_until, timeout}};
use zbus::connection::Builder;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Link {
    /// tetherd is not running.
    #[default]
    Away,
    Off,
    Connecting,
    Connected,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Phone {
    pub link: Link,
    pub name: String,
    pub battery: Option<u32>,
    /// Its audio plays here.
    pub streaming: bool,
    pub internet: Internet,
    pub error: Option<String>,
}

/// Joining its Personal Hotspot. Whether it carries the traffic, and how: `route`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Internet {
    #[default]
    Idle,
    /// Bluetooth may already carry it while its Wi-Fi is being tried.
    Joining,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    SetEnabled(bool),
    /// Joins its hotspot, which needs the link, or leaves it, which does not.
    SetInternet(bool),
}

/// Between the attempts to reach tetherd while it is away: a connect to a missing socket costs nothing.
const RETRY: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 5000 });

/// What tetherd said. `None`: not yet, or it is away.
#[derive(Debug, Default)]
struct Tether {
    linked: Option<bool>,
    enabled: Option<bool>,
    /// The phone's, kept while tetherd is away: BlueZ still knows it.
    address: String,
}

/// BlueZ's object of the phone and what it says.
fn radio(objects: &Objects, address: &str) -> (Option<String>, Phone) {
    let mut phone = Phone { name: "iPhone".into(), ..Phone::default() };
    let found = objects.iter().find_map(|(path, interfaces)| {
        let device = interfaces.get("org.bluez.Device1")?;
        (!address.is_empty() && property::<&str>(device, "Address") == Some(address)).then_some((path.as_str(), interfaces, device))
    });
    let Some((path, interfaces, device)) = found else { return (None, phone) };
    if let Some(name) = ["Alias", "Name"].iter().find_map(|key| property::<&str>(device, key).filter(|name| !name.is_empty())) {
        phone.name = name.to_owned();
    }
    if property(device, "Connected") == Some(true) {
        phone.link = Link::Connected;
        phone.battery = interfaces.get("org.bluez.Battery1").and_then(|battery| property::<u8>(battery, "Percentage")).map(u32::from);
    }
    let under = format!("{path}/");
    phone.streaming = objects.iter().filter(|(path, _)| path.starts_with(&under))
        .filter_map(|(_, interfaces)| interfaces.get("org.bluez.MediaTransport1")).any(|transport| property(transport, "State") == Some("active"));
    (Some(path.to_owned()), phone)
}

/// Audio keeps the phone attached with tetherd off, so BlueZ's word is enough.
fn link(tether: &Tether, attached: bool) -> Link {
    match (tether.linked, tether.enabled) {
        _ if attached => Link::Connected,
        (Some(true), _) => Link::Connected,
        (_, None) => Link::Away,
        (_, Some(true)) => Link::Connecting,
        (_, Some(false)) => Link::Off,
    }
}

pub(super) async fn connect(socket: &Path, command: &Value) -> io::Result<Lines<BufReader<UnixStream>>> {
    let mut stream = UnixStream::connect(socket).await?;
    stream.write_all(format!("{command}\n").as_bytes()).await?;
    Ok(BufReader::new(stream).lines())
}

pub(super) async fn request(socket: &Path, command: Value) -> Result<Value, String> {
    let answer = timeout(Duration::from_secs(8), async { connect(socket, &command).await?.next_line().await }).await;
    let line = answer.map_err(|_| "tetherd didn't answer")?.map_err(|error| error.to_string())?.ok_or("tetherd hung up")?;
    let answer = serde_json::from_str(&line).unwrap_or(Value::Null); // some answers are a bare "OK"
    if answer["command"] == "error" {
        return Err(answer["message"].as_str().unwrap_or("tetherd refused").to_owned());
    }
    Ok(answer)
}

/// hotspot.sh fails only when Bluetooth cannot join: the phone does not share, or not with us.
async fn set_internet(script: String, on: bool, address: String, name: String) -> Internet {
    match process::output(&script, &[if on { "on" } else { "off" }, &address, &name]).await {
        Ok(_) => Internet::Idle,
        Err(error) if error.ends_with("exit status: 1") => Internet::Failed("Turn on Allow Others to Join on the iPhone".into()),
        Err(error) => Internet::Failed(error),
    }
}

enum Done {
    Answer(Value),
    Switched(bool, Result<Value, String>),
}

async fn session(socket: PathBuf, hotspot: PathBuf, builder: zbus::Result<Builder<'static>>, publisher: &Publisher<Phone>, commands: &mut UnboundedReceiver<Command>) -> zbus::Result<()> {
    let mut bluez = Bluez::open(builder).await?;
    let (done, mut finished) = unbounded_channel();
    // "subscribe" streams changes only: what is true now has to be asked for
    let ask = |command: &'static str| {
        let (socket, done) = (socket.clone(), done.clone());
        tokio::spawn(async move {
            if let Ok(answer) = request(&socket, json!({ "command": command })).await {
                let _ = done.send(Done::Answer(answer));
            }
        });
    };
    let (mut events, mut retry): (Option<Lines<BufReader<UnixStream>>>, _) = (None, Instant::now());
    let (mut tether, mut error) = (Tether::default(), None);
    let (mut wanted, mut switching) = (None, false);
    let (mut internet, mut joining) = (Internet::Idle, JoinSet::new());
    loop {
        if !switching && let Some(on) = wanted.take() {
            switching = true;
            let (socket, done) = (socket.clone(), done.clone());
            tokio::spawn(async move {
                let result = request(&socket, json!({ "command": "bt_set_enabled", "enabled": on })).await;
                let _ = done.send(Done::Switched(on, result));
            });
        }
        let (device, phone) = radio(&bluez.objects, &tether.address);
        let (link, name) = (link(&tether, phone.link == Link::Connected), phone.name.clone());
        // right after the start the first answers are still on their way
        if events.is_none() && retry > Instant::now() || tether.enabled.is_some() || phone.link == Link::Connected {
            publisher.set(Phone { link, internet: internet.clone(), error: error.clone(), ..phone });
        }

        tokio::select! {
            changed = bluez.changed() => changed?,
            () = sleep_until(retry), if events.is_none() => {
                retry = Instant::now() + RETRY;
                events = connect(&socket, &json!({ "command": "subscribe" })).await.ok();
                if events.is_some() {
                    ask("bt_connection");
                    ask("bt_status");
                }
            }
            event = async { match &mut events { Some(events) => events.next_line().await, None => std::future::pending().await } } => match event {
                Ok(Some(line)) => {
                    let event = serde_json::from_str::<Value>(&line).unwrap_or_default();
                    if event["command"] == "bt_connection_changed" {
                        let _ = done.send(Done::Answer(event));
                        ask("bt_status"); // it may have been switched elsewhere
                    }
                }
                _ => {
                    // unknown while tetherd is away, not dropped
                    (events, retry) = (None, Instant::now() + RETRY);
                    (tether.linked, tether.enabled) = (None, None);
                }
            },
            Some(done) = finished.recv() => match done {
                Done::Answer(_) if events.is_none() => {} // from before tetherd went away
                Done::Answer(answer) => {
                    if answer["command"] == "bt_connection_changed" { // switched off, bt_connection answers without the link
                        tether.linked = Some(answer["classic_connected"] == true);
                    } else if let Some(enabled) = answer["enabled"].as_bool() {
                        if !switching && wanted.is_none() {
                            tether.enabled = Some(enabled);
                        }
                        answer["device_address"].as_str().unwrap_or_default().clone_into(&mut tether.address);
                    }
                }
                Done::Switched(on, result) => {
                    switching = false;
                    if let Err(why) = result {
                        eprintln!("phone: {why}");
                        error = Some(format!("Couldn't turn the link {}. Try again, or restart tetherd", if on { "on" } else { "off" }));
                    }
                    // off means off: without this its audio goes on without tetherd
                    if !on && wanted.is_none() && let Some(device) = device {
                        let bus = bluez.bus.clone();
                        tokio::spawn(async move {
                            if let Err(error) = disconnect(&bus, &device).await { eprintln!("phone: {error}"); }
                        });
                    }
                    ask("bt_status");
                    ask("bt_connection");
                }
            },
            Some(Ok(result)) = joining.join_next() => internet = result,
            command = commands.recv() => match command {
                None => return Ok(()),
                Some(Command::SetEnabled(on)) => {
                    error = None;
                    wanted = Some(on);
                    if tether.enabled.is_some() {
                        tether.enabled = Some(on); // shown at once, the status corrects it
                    }
                }
                Some(Command::SetInternet(true)) if link != Link::Connected => {}
                Some(Command::SetInternet(on)) => {
                    internet = if on { Internet::Joining } else { Internet::Idle };
                    joining = JoinSet::new(); // ends the script that still runs: a join takes up to a minute
                    joining.spawn(set_internet(hotspot.to_string_lossy().into_owned(), on, tether.address.clone(), name));
                }
            }
        }
    }
}

pub fn live() -> Service<Phone, Command> {
    let (service, publisher, commands) = channel();
    let commands = Arc::new(tokio::sync::Mutex::new(commands));
    tokio::spawn(supervise("phone", move || {
        let (publisher, commands) = (publisher.clone(), commands.clone());
        async move {
            let result = session(paths::runtime().join("tether/tetherd.sock"), paths::script("hotspot.sh"), Builder::system(), &publisher, &mut *commands.lock().await).await;
            publisher.set(Phone { name: "iPhone".into(), ..Phone::default() });
            result
        }
    }));
    service
}

pub fn mock() -> (Service<Phone, Command>, UnboundedReceiver<Command>) {
    fixed(Some(Phone { link: Link::Connected, name: "iPhone".into(), battery: Some(82), streaming: true, internet: Internet::Idle, error: None }))
}

#[cfg(test)]
mod tests {
    use super::{*, super::bluetooth::tests::{Bus, FakeDevice, Log, properties}};
    use std::collections::HashMap;
    use tokio::{net::UnixListener, sync::broadcast};

    #[test]
    fn links() {
        let link = |linked, enabled, attached| link(&Tether { linked, enabled, address: String::new() }, attached);
        assert_eq!(link(None, None, false), Link::Away);
        assert_eq!(link(None, Some(false), false), Link::Off);
        assert_eq!(link(None, Some(true), false), Link::Connecting);
        assert_eq!(link(Some(true), Some(true), false), Link::Connected);
        assert_eq!(link(None, Some(false), true), Link::Connected);
        assert_eq!(link(None, None, true), Link::Connected);
    }

    #[test]
    fn what_bluez_says() {
        let (phone, transport) = ("/org/bluez/hci0/dev_9C", "/org/bluez/hci0/dev_9C/sep3/fd0");
        let object = |interface: &str, values: &[(&str, zbus::zvariant::Value<'static>)]| HashMap::from([(format!("org.bluez.{interface}"), properties(values))]);
        let mut objects = Objects::from([
            (phone.to_owned(), object("Device1", &[("Address", "9C".into()), ("Connected", true.into())])),
            (transport.to_owned(), object("MediaTransport1", &[("State", "idle".into())])),
            ("/other".to_owned(), object("Device1", &[("Address", "AA".into()), ("Connected", true.into())])),
            ("/other/fd0".to_owned(), object("MediaTransport1", &[("State", "active".into())])),
        ]);
        let connected = Phone { link: Link::Connected, name: "iPhone".into(), ..Phone::default() };
        assert_eq!(radio(&objects, "9C"), (Some(phone.into()), connected.clone()));
        objects.insert(transport.to_owned(), object("MediaTransport1", &[("State", "active".into())]));
        objects.get_mut(phone).unwrap().extend(object("Battery1", &[("Percentage", 60_u8.into())]));
        assert_eq!(radio(&objects, "9C").1, Phone { battery: Some(60), streaming: true, ..connected });
        let nothing = Phone { name: "iPhone".into(), ..Phone::default() };
        assert_eq!(radio(&objects, ""), (None, nothing.clone()));
        objects.remove(transport);
        objects.get_mut(phone).unwrap().extend(object("Device1", &[("Address", "9C".into()), ("Connected", false.into())]));
        assert_eq!(radio(&objects, "9C").1, nothing); // the charge is an old one
    }

    /// One connection of a fake tetherd whose phone is linked while it is switched on.
    async fn serve(stream: UnixStream, enabled: Arc<std::sync::Mutex<bool>>, events: broadcast::Sender<String>) {
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        let command: Value = serde_json::from_str(&line).unwrap();
        let answer = match command["command"].as_str().unwrap() {
            "subscribe" => {
                let mut events = events.subscribe();
                while let Ok(event) = events.recv().await {
                    if stream.write_all(event.as_bytes()).await.is_err() { return }
                }
                return;
            }
            "bt_status" => json!({ "command": "bt_status", "enabled": *enabled.lock().unwrap(), "device_address": "9C" }).to_string(),
            "bt_connection" if *enabled.lock().unwrap() => json!({ "command": "bt_connection_changed", "classic_connected": true }).to_string(),
            "bt_connection" => json!({ "command": "bt_connection" }).to_string(),
            "bt_set_enabled" => {
                let on = command["enabled"].as_bool().unwrap();
                *enabled.lock().unwrap() = on;
                let _ = events.send(format!("{}\n", json!({ "command": "bt_connection_changed", "classic_connected": on })));
                "OK".into()
            }
            other => panic!("{other}"),
        };
        stream.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
    }

    fn tetherd(socket: &Path) -> tokio::task::JoinHandle<()> {
        let _ = std::fs::remove_file(socket);
        let listener = UnixListener::bind(socket).unwrap();
        tokio::spawn(async move {
            let (enabled, events) = (Arc::new(std::sync::Mutex::new(true)), broadcast::channel(8).0);
            let mut connections = tokio::task::JoinSet::new(); // they end with the daemon
            while let Ok((stream, _)) = listener.accept().await {
                connections.spawn(serve(stream, enabled.clone(), events.clone()));
            }
        })
    }

    #[tokio::test]
    async fn on_off_and_a_restart() {
        let bus = Bus::start();
        let log = Log::default();
        let phone = FakeDevice { address: "9C", paired: true, connected: true, log: log.clone() };
        let _bluetoothd = bus.builder().unwrap().serve_at("/", zbus::fdo::ObjectManager).unwrap()
            .serve_at("/org/bluez/hci0/dev_9C", phone).unwrap().name("org.bluez").unwrap().build().await.unwrap();
        let socket = std::env::temp_dir().join(format!("fabric-tether-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);

        let (service, publisher, mut commands) = channel();
        // it "joins" until a file says how that ends
        let hotspot = socket.with_extension("sh");
        std::fs::write(&hotspot, r#"#!/bin/sh
echo "$*" >> "$0.log"
[ "$1" = off ] && exit 0
while [ ! -s "$0.exit" ]; do sleep 0.01; done
exit "$(cat "$0.exit")"
"#).unwrap();
        std::fs::set_permissions(&hotspot, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let file = |suffix: &str| PathBuf::from(format!("{}.{suffix}", hotspot.display()));
        let (builder, at, script) = (bus.builder(), socket.clone(), hotspot.clone());
        tokio::spawn(async move { session(at, script, builder, &publisher, &mut commands).await });
        let mut state = service.watch();
        let mut until = async |what: &str, ready: &dyn Fn(&Phone) -> bool| {
            let found = timeout(Duration::from_secs(12), state.wait_for(|phone| phone.as_ref().is_some_and(ready))).await;
            found.unwrap_or_else(|_| panic!("{what}")).unwrap().clone().unwrap()
        };

        until("Away", &|phone| phone.link == Link::Away).await;
        let daemon = tetherd(&socket);
        assert_eq!(until("Connected", &|phone| phone.link == Link::Connected).await.name, "9C"); // BlueZ's name of the address tetherd told

        let (exit, calls) = (file("exit"), file("log"));
        let called = async |last: &str| {
            let wait = async { while !std::fs::read_to_string(&calls).unwrap_or_default().ends_with(last) { tokio::time::sleep(Duration::from_millis(10)).await; } };
            timeout(Duration::from_secs(5), wait).await.unwrap_or_else(|_| panic!("{last}"));
        };
        service.send(Command::SetInternet(true));
        until("joining", &|phone| phone.internet == Internet::Joining).await;
        std::fs::write(&exit, "1").unwrap();
        let refused = until("refused", &|phone| matches!(phone.internet, Internet::Failed(_))).await.internet;
        assert_eq!(refused, Internet::Failed("Turn on Allow Others to Join on the iPhone".into()));
        std::fs::write(&exit, "").unwrap();
        service.send(Command::SetInternet(true));
        until("trying again", &|phone| phone.internet == Internet::Joining).await;
        called("on 9C 9C\non 9C 9C\n").await;
        service.send(Command::SetInternet(false)); // does not wait for the join
        until("left", &|phone| phone.internet == Internet::Idle).await;
        called("on 9C 9C\noff 9C 9C\n").await;

        for on in [false, true, false] { service.send(Command::SetEnabled(on)); }
        until("Off", &|phone| phone.link == Link::Off).await;
        assert_eq!(*log.lock().unwrap(), ["disconnect"]); // its audio too
        service.send(Command::SetInternet(true)); // no link, nothing to join
        service.send(Command::SetInternet(false)); // leaving needs none
        called("off 9C 9C\noff 9C 9C\n").await;
        daemon.abort();
        until("Away", &|phone| phone.link == Link::Away).await;
        let _daemon = tetherd(&socket);
        assert_eq!(until("Connected", &|phone| phone.link == Link::Connected).await.error, None);
        for path in [socket, hotspot, exit, calls] { let _ = std::fs::remove_file(path); }
    }
}
