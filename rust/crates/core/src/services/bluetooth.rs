//! BlueZ: the radio and its devices.
//!
//! `Bluez` mirrors its object tree from the signals. One loop reads the tree and starts the calls; it never waits
//! for one, because a connect takes seconds and the tree changes meanwhile.

use super::fixed;
use crate::service::{Publisher, Service, channel, supervise};
use futures_util::StreamExt;
use std::{cmp::Reverse, collections::{BTreeMap, HashMap}, sync::Arc, time::Duration};
use tokio::{sync::mpsc::{UnboundedReceiver, unbounded_channel}, time::{Instant, timeout_at}};
use zbus::{Connection, Message, MessageStream, connection::Builder, zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Value}};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub address: String,
    pub name: String,
    /// BlueZ's icon name: "audio-headset".
    pub kind: String,
    pub paired: bool,
    pub connected: bool,
    pub battery: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Bluetooth {
    /// A controller is there.
    pub present: bool,
    pub powered: bool,
    pub scanning: bool,
    /// Paired: connected first, then by name. After them the strongest of the others nearby.
    pub devices: Vec<Device>,
    /// The address being connected, paired or removed.
    pub busy: Option<String>,
    /// (address, or "" for the radio; why)
    pub error: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    SetPower(bool),
    Scan(bool),
    /// Pairs first when needed.
    Connect(String),
    Disconnect(String),
    Forget(String),
}

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const OBJECTS: &str = "org.freedesktop.DBus.ObjectManager";
const DBUS: &str = "org.freedesktop.DBus";
/// shortcut: the strongest few, a longer list if a crowded room needs it.
const NEARBY: usize = 8;

pub(super) type Properties = HashMap<String, OwnedValue>;
/// Path to interface to properties.
pub(super) type Objects = BTreeMap<String, HashMap<String, Properties>>;

pub(super) fn property<'a, T: TryFrom<&'a Value<'a>>>(properties: &'a Properties, name: &str) -> Option<T>
where <T as TryFrom<&'a Value<'a>>>::Error: Into<zbus::zvariant::Error> {
    properties.get(name)?.downcast_ref().ok()
}

pub(super) async fn call<B: serde::Serialize + DynamicType>(bus: &Connection, path: &str, interface: &str, method: &str, body: &B) -> zbus::Result<Message> {
    bus.call_method(Some(BLUEZ), path, Some(interface), method, body).await
}

/// BlueZ's object tree, kept by its signals.
pub(super) struct Bluez {
    pub bus: Connection,
    pub objects: Objects,
    /// Everything the connection receives, so the signals keep their order.
    messages: MessageStream,
    /// The connection of bluetoothd, or "".
    owner: String,
    loaded: bool,
}

impl Bluez {
    pub async fn open(builder: zbus::Result<Builder<'static>>) -> zbus::Result<Self> {
        // pairing is the slowest call; the queue holds what a scan sends while the tree is read
        let bus = builder?.method_timeout(Duration::from_secs(60)).max_queued(1024).build().await?;
        let messages = MessageStream::from(&bus);
        for rule in [format!("type='signal',sender='{BLUEZ}'"), format!("type='signal',sender='{DBUS}',member='NameOwnerChanged',arg0='{BLUEZ}'")] {
            bus.call_method(Some(DBUS), "/org/freedesktop/DBus", Some(DBUS), "AddMatch", &(rule,)).await?;
        }
        // asked first: a call to a missing bluetoothd would make the bus start it
        let owner = bus.call_method(Some(DBUS), "/org/freedesktop/DBus", Some(DBUS), "GetNameOwner", &(BLUEZ,)).await;
        let owner = owner.and_then(|reply| reply.body().deserialize()).unwrap_or_default();
        let mut bluez = Self { bus, objects: Objects::new(), messages, owner, loaded: false };
        bluez.load().await?;
        Ok(bluez)
    }

    async fn load(&mut self) -> zbus::Result<()> {
        if !self.owner.is_empty() {
            let reply = call(&self.bus, "/", OBJECTS, "GetManagedObjects", &()).await?;
            let objects: HashMap<OwnedObjectPath, HashMap<String, Properties>> = reply.body().deserialize()?;
            self.objects = objects.into_iter().map(|(path, interfaces)| (path.to_string(), interfaces)).collect();
        }
        self.loaded = true;
        Ok(())
    }

    /// Waits until the tree changed. A burst (signal strengths, a connect) is one change; the end of bluetoothd is one
    /// of its own. May be dropped at any point.
    pub async fn changed(&mut self) -> zbus::Result<()> {
        if !self.loaded {
            return self.load().await;
        }
        let mut end = None;
        loop {
            let message = match end {
                None => self.messages.next().await,
                Some(end) => match timeout_at(end, self.messages.next()).await {
                    Ok(message) => message,
                    Err(_) => return Ok(()),
                },
            };
            let message = message.ok_or_else(|| zbus::Error::Failure("the bus closed the connection".into()))??;
            if self.apply(&message).is_some() {
                end = end.or_else(|| Some(Instant::now() + Duration::from_millis(100)));
            }
            if !self.loaded {
                return Ok(());
            }
        }
    }

    /// `None`: not a change of the tree.
    fn apply(&mut self, message: &Message) -> Option<()> {
        let (header, body) = (message.header(), message.body());
        let (sender, member) = (header.sender()?.as_str(), header.member()?.as_str());
        if sender == DBUS && member == "NameOwnerChanged" {
            let (_, _, owner): (&str, &str, String) = body.deserialize().ok()?;
            (self.owner, self.loaded) = (owner, false);
            self.objects.clear();
            return Some(());
        }
        // anyone on the bus may send us a signal
        if sender != self.owner {
            return None;
        }
        match member {
            "InterfacesAdded" => {
                let (path, interfaces): (OwnedObjectPath, HashMap<String, Properties>) = body.deserialize().ok()?;
                self.objects.entry(path.to_string()).or_default().extend(interfaces);
            }
            "InterfacesRemoved" => {
                let (path, interfaces): (OwnedObjectPath, Vec<String>) = body.deserialize().ok()?;
                let object = self.objects.get_mut(path.as_str())?;
                object.retain(|name, _| !interfaces.contains(name));
                if object.is_empty() {
                    self.objects.remove(path.as_str());
                }
            }
            "PropertiesChanged" => {
                let (interface, changed, invalidated): (&str, Properties, Vec<&str>) = body.deserialize().ok()?;
                let properties = self.objects.get_mut(header.path()?.as_str())?.get_mut(interface)?;
                properties.extend(changed);
                properties.retain(|name, _| !invalidated.contains(&name.as_str()));
            }
            _ => return None,
        }
        Some(())
    }
}

/// The first controller.
fn adapter(objects: &Objects) -> Option<(&str, &Properties)> {
    objects.iter().find_map(|(path, interfaces)| Some((path.as_str(), interfaces.get(ADAPTER)?)))
}

/// Its devices with their paths, in no order.
fn devices<'a>(objects: &'a Objects, adapter: &str) -> impl Iterator<Item = (&'a str, &'a Properties, Option<&'a Properties>)> {
    let under = format!("{adapter}/");
    objects.iter().filter(move |(path, _)| path.starts_with(&under))
        .filter_map(|(path, interfaces)| Some((path.as_str(), interfaces.get(DEVICE)?, interfaces.get(BATTERY))))
}

/// The tree as the shell shows it. Switched off there are no devices to use.
fn read(objects: &Objects) -> Bluetooth {
    let Some((path, radio)) = adapter(objects) else { return Bluetooth::default() };
    let on = |properties: &Properties, name: &str| property(properties, name).unwrap_or(false);
    let mut state = Bluetooth { present: true, powered: on(radio, "Powered"), scanning: on(radio, "Discovering"), ..Bluetooth::default() };
    if !state.powered {
        return state;
    }
    let mut nearby = Vec::new();
    for (_, properties, battery) in devices(objects, path) {
        let text = |name: &str| property::<&str>(properties, name).unwrap_or_default().to_owned();
        let (address, alias) = (text("Address"), text("Alias"));
        let device = Device {
            name: if alias.is_empty() { address.clone() } else { alias }, address, kind: text("Icon"),
            paired: on(properties, "Paired"), connected: on(properties, "Connected"),
            battery: battery.and_then(|battery| property::<u8>(battery, "Percentage")).map(u32::from),
        };
        if device.paired {
            state.devices.push(device);
        } else if !text("Name").is_empty() { // a bare address is nothing anyone can pick
            nearby.push((Reverse(property::<i16>(properties, "RSSI").unwrap_or(i16::MIN)), device));
        }
    }
    state.devices.sort_by_cached_key(|device| (!device.connected, device.name.to_lowercase()));
    nearby.sort_by_key(|(strength, _)| *strength);
    state.devices.extend(nearby.into_iter().take(NEARBY).map(|(_, device)| device));
    state
}

/// "InProgress" of "org.bluez.Error.InProgress".
fn is(error: &zbus::Error, names: &[&str]) -> bool {
    matches!(error, zbus::Error::MethodError(name, ..) if name.rsplit('.').next().is_some_and(|name| names.contains(&name)))
}

/// Already so, or on its way.
fn allow(result: zbus::Result<Message>, names: &[&str]) -> zbus::Result<()> {
    result.map(drop).or_else(|error| if is(&error, names) { Ok(()) } else { Err(error) })
}

/// What went wrong and what to do, for people: BlueZ says "br-connection-page-timeout".
fn explain(failed: &str, error: &zbus::Error) -> String {
    let text = match error {
        zbus::Error::MethodError(name, text, _) => format!("{} {}", name.rsplit('.').next().unwrap_or_default(), text.as_deref().unwrap_or_default()),
        other => other.to_string(),
    };
    let said = |words: &[&str]| words.iter().any(|word| text.contains(word));
    let why = if said(&["rfkill"]) {
        "Airplane mode or a switch on the computer blocks it"
    } else if said(&["NotReady", "not-powered"]) {
        "Bluetooth is off"
    } else if said(&["key-missing"]) {
        "It no longer knows this computer. Forget it and pair again"
    } else if said(&["Authentication"]) {
        "Put it in pairing mode again. If it asks for a PIN, pair it with bluetoothctl"
    } else if said(&["profile-unavailable", "not-supported", "NotSupported", "NotAvailable"]) {
        "It offers nothing this computer can use"
    } else if said(&["InProgress", "busy", "Busy"]) {
        "It is busy. Try again in a moment"
    } else if said(&["timeout", "Timeout", "timed out", "NoReply", "Host is down", "ConnectionAttemptFailed", "abort", "refused", "DoesNotExist", "UnknownObject"]) {
        "Turn it on, bring it closer and try again"
    } else {
        text.split_once(' ').map_or(text.as_str(), |(_, said)| said).trim()
    };
    format!("{failed}. {why}")
}

/// One command about a device, to its end.
async fn run(bus: Connection, adapter: String, path: String, paired: bool, command: Command) -> Result<(), String> {
    match command {
        Command::Connect(_) => {
            if !paired {
                // shortcut: no agent, so only devices without a PIN pair; register one when a keyboard needs it
                allow(call(&bus, &path, DEVICE, "Pair", &()).await, &["AlreadyExists"]).map_err(|error| explain("Couldn't pair", &error))?;
                // trusted, it reconnects on its own
                if let Err(error) = call(&bus, &path, PROPERTIES, "Set", &(DEVICE, "Trusted", Value::from(true))).await {
                    eprintln!("bluetooth: trust: {error}");
                }
            }
            allow(call(&bus, &path, DEVICE, "Connect", &()).await, &["AlreadyConnected", "InProgress"]).map_err(|error| explain("Couldn't connect", &error))
        }
        Command::Disconnect(_) => disconnect(&bus, &path).await.map_err(|error| explain("Couldn't disconnect", &error)),
        Command::Forget(_) => {
            let path = OwnedObjectPath::try_from(path).map_err(|error| error.to_string())?;
            allow(call(&bus, &adapter, ADAPTER, "RemoveDevice", &(path,)).await, &["DoesNotExist"]).map_err(|error| explain("Couldn't forget it", &error))
        }
        Command::SetPower(_) | Command::Scan(_) => Ok(()),
    }
}

pub(super) async fn disconnect(bus: &Connection, path: &str) -> zbus::Result<()> {
    allow(call(bus, path, DEVICE, "Disconnect", &()).await, &["NotConnected"])
}

enum Done {
    Power(bool, zbus::Result<Message>),
    Scan(bool, zbus::Result<Message>),
    Device(String, Result<(), String>),
}

async fn session(builder: zbus::Result<Builder<'static>>, publisher: &Publisher<Bluetooth>, commands: &mut UnboundedReceiver<Command>) -> zbus::Result<()> {
    let mut bluez = Bluez::open(builder).await?;
    let (done, mut finished) = unbounded_channel();
    // wishes: a burst of switching ends with the last one
    let (mut power, mut scan) = (None, false);
    let (mut switching, mut scan_changing) = (false, false);
    // discovery belongs to our connection: BlueZ ends it with the radio, with bluetoothd or with the shell
    let mut searching = false;
    let (mut busy, mut error): (Option<String>, Option<(String, String)>) = (None, None);
    loop {
        let state = read(&bluez.objects);
        let radio = adapter(&bluez.objects).map(|(path, _)| path.to_owned());
        searching &= state.powered;
        if let Some(radio) = &radio {
            if !switching && let Some(on) = power.take() {
                switching = true;
                let (bus, radio, done) = (bluez.bus.clone(), radio.clone(), done.clone());
                tokio::spawn(async move {
                    let _ = done.send(Done::Power(on, call(&bus, &radio, PROPERTIES, "Set", &(ADAPTER, "Powered", Value::from(on))).await));
                });
            }
            if state.powered && !scan_changing && scan != searching {
                scan_changing = true;
                let (bus, radio, done, on) = (bluez.bus.clone(), radio.clone(), done.clone(), scan);
                tokio::spawn(async move {
                    let _ = done.send(Done::Scan(on, call(&bus, &radio, ADAPTER, if on { "StartDiscovery" } else { "StopDiscovery" }, &()).await));
                });
            }
        } else {
            power = None; // nothing to switch, and not when one is plugged in later
        }
        // it came after all
        error = error.filter(|(address, _)| !state.devices.iter().any(|device| device.address == *address && device.connected));
        publisher.set(Bluetooth { busy: busy.clone(), error: error.clone(), ..state });

        tokio::select! {
            changed = bluez.changed() => changed?,
            Some(done) = finished.recv() => match done {
                Done::Power(on, result) => {
                    switching = false;
                    if let Err(failure) = result {
                        error = Some((String::new(), explain(if on { "Couldn't turn it on" } else { "Couldn't turn it off" }, &failure)));
                    }
                }
                Done::Scan(on, result) => {
                    scan_changing = false;
                    searching = on;
                    if let Err(failure) = allow(result, &["InProgress"]) {
                        searching = false;
                        if on {
                            scan = false; // or it would be tried again at once
                            error = Some((String::new(), explain("Couldn't look for devices", &failure)));
                        }
                    }
                }
                Done::Device(address, result) => {
                    busy = None;
                    error = result.err().map(|why| (address, why)).or(error);
                }
            },
            command = commands.recv() => {
                let Some(command) = command else { return Ok(()) };
                error = None;
                match &command {
                    Command::SetPower(on) => power = Some(*on),
                    Command::Scan(on) => scan = *on,
                    Command::Connect(address) | Command::Disconnect(address) | Command::Forget(address) if busy.is_none() => {
                        let Some(radio) = radio else { continue };
                        let device = devices(&bluez.objects, &radio).find(|(_, device, _)| property::<&str>(device, "Address") == Some(address));
                        let Some((path, device, _)) = device else { continue }; // gone from the list too
                        let (path, paired, address) = (path.to_owned(), property(device, "Paired").unwrap_or(false), address.clone());
                        busy = Some(address.clone());
                        let (work, done) = (run(bluez.bus.clone(), radio, path, paired, command), done.clone());
                        tokio::spawn(async move { let _ = done.send(Done::Device(address, work.await)); });
                    }
                    _ => {}
                }
            }
        }
    }
}

pub fn live() -> Service<Bluetooth, Command> {
    let (service, publisher, commands) = channel();
    let commands = Arc::new(tokio::sync::Mutex::new(commands));
    tokio::spawn(supervise("bluetooth", move || {
        let (publisher, commands) = (publisher.clone(), commands.clone());
        async move {
            let result = session(Builder::system(), &publisher, &mut *commands.lock().await).await;
            publisher.set(Bluetooth::default()); // no bus, no Bluetooth
            result
        }
    }));
    service
}

pub fn mock() -> (Service<Bluetooth, Command>, UnboundedReceiver<Command>) {
    let device = |address: &str, name: &str, kind: &str, paired, connected, battery| Device { address: address.into(), name: name.into(), kind: kind.into(), paired, connected, battery };
    fixed(Some(Bluetooth { present: true, powered: true, scanning: false, busy: None, error: None, devices: vec![
        device("1", "AirPods Pro", "audio-headset", true, true, Some(82)), device("2", "MX Master 3S", "input-mouse", true, false, None), device("3", "Living Room TV", "video-display", false, false, None),
    ] }))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::{process::{Child, Stdio}, sync::Mutex};
    use tokio::time::timeout;
    use zbus::fdo;

    pub fn properties(values: &[(&str, Value<'static>)]) -> Properties {
        values.iter().map(|(name, value)| ((*name).to_owned(), value.try_to_owned().unwrap())).collect()
    }

    const HCI: &str = "/org/bluez/hci0";

    #[test]
    fn the_list() {
        let device = |values: &[(&str, Value<'static>)]| HashMap::from([(DEVICE.to_owned(), properties(values))]);
        let mut mouse = device(&[("Alias", "MX Master".into()), ("Icon", "input-mouse".into()), ("Paired", true.into()), ("Connected", true.into())]);
        mouse.insert(BATTERY.into(), properties(&[("Percentage", 80_u8.into())]));
        let mut objects = Objects::from([
            (HCI.to_owned(), HashMap::from([(ADAPTER.to_owned(), properties(&[("Powered", true.into())]))])),
            ("/org/bluez/hci0/dev_1".to_owned(), device(&[("Alias", "WH-1000XM5".into()), ("Icon", "audio-headset".into()), ("Paired", true.into())])),
            ("/org/bluez/hci0/dev_2".to_owned(), mouse),
            ("/org/bluez/hci0/dev_3".to_owned(), device(&[("Address", "AA:BB".into()), ("RSSI", (-40_i16).into())])),
            ("/org/bluez/hci0/dev_4".to_owned(), device(&[("Alias", "JBL Flip".into()), ("Name", "JBL Flip".into()), ("RSSI", (-70_i16).into())])),
            ("/org/bluez/hci0/dev_5".to_owned(), device(&[("Alias", "Pixel".into()), ("Name", "Pixel".into()), ("RSSI", (-50_i16).into())])),
            ("/org/bluez/hci1/dev_6".to_owned(), device(&[("Alias", "Other adapter".into()), ("Paired", true.into())])),
        ]);
        let state = read(&objects);
        let list: Vec<_> = state.devices.iter().map(|d| (d.name.as_str(), d.paired, d.connected, d.battery)).collect();
        assert_eq!(list, [("MX Master", true, true, Some(80)), ("WH-1000XM5", true, false, None), ("Pixel", false, false, None), ("JBL Flip", false, false, None)]);
        objects.get_mut(HCI).unwrap().insert(ADAPTER.into(), properties(&[("Powered", false.into())]));
        assert_eq!(read(&objects), Bluetooth { present: true, ..Bluetooth::default() });
        assert_eq!(read(&Objects::new()), Bluetooth::default());
    }

    pub struct Bus(Child, String);

    impl Bus {
        /// A bus of the test's own: nothing here reaches the system's.
        pub fn start() -> Self {
            let mut daemon = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"])
                .stdout(Stdio::piped()).spawn().unwrap();
            let mut address = String::new();
            std::io::BufRead::read_line(&mut std::io::BufReader::new(daemon.stdout.take().unwrap()), &mut address).unwrap();
            Self(daemon, address.trim().to_owned())
        }

        pub fn builder(&self) -> zbus::Result<Builder<'static>> {
            Builder::address(self.1.as_str())
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    pub type Log = Arc<Mutex<Vec<String>>>;

    struct FakeAdapter { powered: bool, log: Log }

    #[zbus::interface(name = "org.bluez.Adapter1")]
    impl FakeAdapter {
        #[zbus(property)]
        fn powered(&self) -> bool { self.powered }
        #[zbus(property)]
        fn set_powered(&mut self, on: bool) { self.powered = on; }
        fn start_discovery(&self) { self.log.lock().unwrap().push("start".into()); }
        fn stop_discovery(&self) { self.log.lock().unwrap().push("stop".into()); }
        async fn remove_device(&self, device: OwnedObjectPath, #[zbus(object_server)] server: &zbus::ObjectServer) {
            server.remove::<FakeDevice, _>(&device).await.unwrap();
        }
    }

    pub struct FakeDevice { pub address: &'static str, pub paired: bool, pub connected: bool, pub log: Log }

    #[derive(Debug, zbus::DBusError)]
    #[zbus(prefix = "org.bluez.Error")]
    enum Refusal { Failed(String) }

    #[zbus::interface(name = "org.bluez.Device1")]
    impl FakeDevice {
        #[zbus(property)]
        fn address(&self) -> &str { self.address }
        #[zbus(property)]
        fn name(&self) -> &str { self.address }
        #[zbus(property)]
        fn alias(&self) -> &str { self.address }
        #[zbus(property)]
        fn paired(&self) -> bool { self.paired }
        #[zbus(property)]
        fn connected(&self) -> bool { self.connected }
        #[zbus(property)]
        fn trusted(&self) -> bool { false }
        #[zbus(property)]
        fn set_trusted(&mut self, _on: bool) { self.log.lock().unwrap().push("trust".into()); }
        async fn pair(&mut self, #[zbus(signal_emitter)] emitter: zbus::object_server::SignalEmitter<'_>) {
            self.log.lock().unwrap().push("pair".into());
            self.paired = true;
            self.paired_changed(&emitter).await.unwrap();
        }
        async fn connect(&mut self, #[zbus(signal_emitter)] emitter: zbus::object_server::SignalEmitter<'_>) -> Result<(), Refusal> {
            self.log.lock().unwrap().push("connect".into());
            if self.address == "off" {
                return Err(Refusal::Failed("br-connection-page-timeout".into()));
            }
            self.connected = true;
            self.connected_changed(&emitter).await.unwrap();
            Ok(())
        }
        async fn disconnect(&mut self, #[zbus(signal_emitter)] emitter: zbus::object_server::SignalEmitter<'_>) {
            self.log.lock().unwrap().push("disconnect".into());
            self.connected = false;
            self.connected_changed(&emitter).await.unwrap();
        }
    }

    async fn bluetoothd(bus: &Bus, log: &Log) -> Connection {
        let device = |address, paired| FakeDevice { address, paired, connected: false, log: log.clone() };
        bus.builder().unwrap().serve_at("/", fdo::ObjectManager).unwrap()
            .serve_at(HCI, FakeAdapter { powered: false, log: log.clone() }).unwrap()
            .serve_at("/org/bluez/hci0/dev_1", device("new", false)).unwrap()
            .serve_at("/org/bluez/hci0/dev_2", device("off", true)).unwrap()
            .name(BLUEZ).unwrap().build().await.unwrap()
    }

    #[tokio::test]
    async fn a_radio_and_its_devices() {
        let bus = Bus::start();
        let (service, publisher, mut commands) = channel();
        let mut state = service.watch();
        let builder = bus.builder();
        let task = tokio::spawn(async move { session(builder, &publisher, &mut commands).await });
        let mut seen = async |what: &str, ready: &dyn Fn(&Bluetooth) -> bool| {
            let found = timeout(Duration::from_secs(5), state.wait_for(|state| state.as_ref().is_some_and(ready))).await;
            found.unwrap_or_else(|_| panic!("{what}")).unwrap().clone().unwrap()
        };
        let device = |state: &Bluetooth, address: &str| state.devices.iter().find(|device| device.address == address).cloned();
        let log = Log::default();
        let logged = async |last: &[&str]| {
            let wait = async { while !log.lock().unwrap().ends_with(&last.iter().map(ToString::to_string).collect::<Vec<_>>()) { tokio::time::sleep(Duration::from_millis(10)).await; } };
            timeout(Duration::from_secs(5), wait).await.unwrap_or_else(|_| panic!("{last:?}, not {log:?}"));
        };

        seen("no bluetoothd", &|state| !state.present).await;
        let daemon = bluetoothd(&bus, &log).await;
        seen("it came", &|state| state.present && !state.powered).await;

        // the section is open, but the radio is off: the search waits for it
        service.send(Command::Scan(true));
        for on in [true, false, true] { service.send(Command::SetPower(on)); }
        seen("on", &|state| state.powered && state.devices.len() == 2).await;
        logged(&["start"]).await;

        service.send(Command::Connect("new".into()));
        service.send(Command::Forget("new".into())); // one at a time
        let state = seen("paired and connected", &|state| state.busy.is_none() && state.devices[0].connected).await;
        assert!(device(&state, "new").unwrap().paired);
        logged(&["pair", "trust", "connect"]).await;

        service.send(Command::Connect("off".into()));
        let state = seen("failed", &|state| state.error.is_some()).await;
        assert_eq!(state.error, Some(("off".into(), "Couldn't connect. Turn it on, bring it closer and try again".into())));
        assert_eq!(state.busy, None);
        service.send(Command::Disconnect("new".into()));
        seen("disconnected", &|state| state.busy.is_none() && state.error.is_none() && !state.devices.iter().any(|device| device.connected)).await;
        service.send(Command::Forget("new".into()));
        seen("forgotten", &|state| state.busy.is_none() && state.devices.len() == 1).await;

        // a restarted bluetoothd has forgotten our search
        daemon.close().await.unwrap();
        seen("gone", &|state| !state.present).await;
        let _daemon = bluetoothd(&bus, &log).await;
        seen("back", &|state| state.present).await;
        service.send(Command::SetPower(true));
        logged(&["start"]).await;
        service.send(Command::Scan(false));
        logged(&["start", "stop"]).await;

        drop(service); // nobody is interested any more
        assert!(timeout(Duration::from_secs(5), task).await.unwrap().unwrap().is_ok());
    }

    #[tokio::test]
    #[ignore = "reads the running bluetoothd"]
    async fn live() {
        let service = super::live();
        let mut state = service.watch();
        let state = timeout(Duration::from_secs(5), state.wait_for(Option::is_some)).await.unwrap().unwrap().clone().unwrap();
        println!("present={} powered={} scanning={} devices={:?}", state.present, state.powered, state.scanning, state.devices.iter().map(|d| (&d.kind, d.paired, d.connected, d.battery)).collect::<Vec<_>>());
    }
}
