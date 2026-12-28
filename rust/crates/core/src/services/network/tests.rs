//! Against a pretended NetworkManager on a bus of the test's own.

use super::*;
use std::{path::PathBuf, process::{Child, Stdio}};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use zbus::zvariant::{ObjectPath, Structure};

const WIFI: &str = "/org/freedesktop/NetworkManager/Devices/3";
const CABLE: &str = "/org/freedesktop/NetworkManager/Devices/2";
const NEW: &str = "/org/freedesktop/NetworkManager/Settings/50";
const ACTIVE: &str = "/org/freedesktop/NetworkManager/ActiveConnection/9";

type Interfaces = HashMap<String, HashMap<String, Value<'static>>>;

fn path(name: &str) -> ObjectPath<'static> {
    let name = if name.starts_with('/') { name.to_owned() } else { format!("{ROOT}/{name}") };
    name.try_into().unwrap()
}

fn paths(names: &[&str]) -> Value<'static> {
    names.iter().map(|name| path(name)).collect::<Vec<_>>().into()
}

fn properties<const N: usize>(list: [(&str, Value<'static>); N]) -> HashMap<String, Value<'static>> {
    list.map(|(key, value)| (key.to_owned(), value)).into()
}

fn objects() -> HashMap<ObjectPath<'static>, Interfaces> {
    let object = |name: &str, interface: &str, list| (path(name), Interfaces::from([(format!("{NM}{interface}"), list)]));
    let point = |name: &str, ssid: &str, strength: u8, flags: u32, rsn: u32| object(name, ".AccessPoint", properties([
        ("Ssid", ssid.as_bytes().to_vec().into()), ("Strength", strength.into()), ("Flags", flags.into()), ("WpaFlags", 0u32.into()), ("RsnFlags", rsn.into()),
    ]));
    let mut wifi = object(WIFI, ".Device", properties([
        ("DeviceType", 2u32.into()), ("State", 100u32.into()), ("Interface", "wlan0".into()), ("IpInterface", "wlan0".into()),
        ("Ip4Config", path("IP4Config/1").into()), ("ActiveConnection", path("ActiveConnection/1").into()),
    ]));
    wifi.1.insert(WIRELESS.into(), properties([
        ("AccessPoints", paths(&["AccessPoint/1", "AccessPoint/2", "AccessPoint/3", "AccessPoint/4", "AccessPoint/5", "AccessPoint/6", "AccessPoint/7"])),
        ("ActiveAccessPoint", path("AccessPoint/1").into()), ("WirelessCapabilities", 0x40u32.into()), ("LastScan", 5i64.into()),
    ]));
    let address = HashMap::from([("address".to_owned(), Value::from("192.168.1.42")), ("prefix".to_owned(), 24u32.into())]);
    HashMap::from([
        object(ROOT, "", properties([("WirelessEnabled", true.into()), ("WirelessHardwareEnabled", true.into())])),
        wifi,
        object(CABLE, ".Device", properties([("DeviceType", 1u32.into()), ("State", 20u32.into()), ("Interface", "eth0".into())])),
        object("Devices/9", ".Device", properties([("DeviceType", 1u32.into()), ("State", 10u32.into()), ("Interface", "unmanaged".into())])),
        object("IP4Config/1", ".IP4Config", properties([("AddressData", vec![address].into())])),
        object("ActiveConnection/1", ".Connection.Active", properties([("Connection", path("Settings/1").into()), ("State", 2u32.into())])),
        object("Settings/1", ".Settings.Connection", properties([])), object("Settings/2", ".Settings.Connection", properties([])),
        object("Settings/3", ".Settings.Connection", properties([])),
        point("AccessPoint/1", "Home", 34, 1, 0x188), point("AccessPoint/2", "Home", 79, 1, 0x188), point("AccessPoint/3", "Cafe: Free", 95, 0, 0),
        point("AccessPoint/4", "", 50, 1, 0x188), point("AccessPoint/5", "Work", 22, 1, 0x100), point("AccessPoint/6", "Office", 60, 1, 0x200),
        point("AccessPoint/7", "Guest", 65, 1, 0x400),
    ])
}

fn wifi_profile(uuid: &'static str, ssid: &str, mode: &'static str) -> Wire<'static> {
    Wire::from([
        ("connection".into(), properties([("type", "802-11-wireless".into()), ("uuid", uuid.into()), ("id", uuid.into()), ("autoconnect", true.into())])),
        ("802-11-wireless".into(), properties([("ssid", ssid.as_bytes().to_vec().into()), ("mode", mode.into()), ("channel", 6u32.into())])),
    ])
}

/// What was asked: method, object, arguments as text.
type Asked = (String, String, String);

/// Answers like NetworkManager. A password with "wrong" in it fails, one with "slow" never comes to an end.
async fn pretend(bus: Connection, asked: UnboundedSender<Asked>) {
    let mut calls = MessageStream::from(&bus);
    let mut profiles = HashMap::from([
        (path("Settings/1"), wifi_profile("u1", "Home", "infrastructure")), (path("Settings/2"), wifi_profile("u2", "Work", "infrastructure")),
        (path("Settings/3"), wifi_profile("system", "Foreign-AP", "ap")),
    ]);
    while let Some(Ok(message)) = calls.next().await {
        let (header, body) = (message.header(), message.body());
        if message.message_type() != Type::MethodCall {
            continue;
        }
        let (member, object) = (header.member().unwrap().to_string(), header.path().unwrap().to_owned());
        let arguments = body.deserialize::<Structure<'_>>().map(|body| format!("{body:?}")).unwrap_or_default();
        if !["GetManagedObjects", "GetSettings", "GetPermissions"].contains(&member.as_str()) {
            asked.send((member.clone(), object.to_string(), arguments.clone())).unwrap();
        }
        let changed = async |object: &str, interface: &str, list: HashMap<String, Value<'static>>| {
            bus.emit_signal(None::<&str>, path(object), PROPERTIES, "PropertiesChanged", &(format!("{NM}{interface}"), list, Vec::<String>::new())).await.unwrap();
        };
        let up = async |profile: ObjectPath<'static>, point: &str| {
            let list = properties([("Connection", profile.into()), ("State", 2u32.into())]);
            bus.emit_signal(None::<&str>, "/org/freedesktop", "org.freedesktop.DBus.ObjectManager", "InterfacesAdded",
                &(path(ACTIVE), HashMap::from([(format!("{NM}.Connection.Active"), list)]))).await.unwrap();
            changed(WIFI, ".Device.Wireless", properties([("ActiveAccessPoint", path(point).into())])).await;
            bus.emit_signal(None::<&str>, path(ACTIVE), "org.freedesktop.NetworkManager.Connection.Active", "StateChanged", &(2u32, 1u32)).await.unwrap();
        };
        match member.as_str() {
            "GetManagedObjects" => bus.reply(&header, &(objects(),)).await.unwrap(),
            "GetSettings" => match profiles.get(&object) {
                Some(profile) => bus.reply(&header, &(profile,)).await.unwrap(),
                None => bus.reply_error(&header, "org.freedesktop.DBus.Error.UnknownObject", &("gone",)).await.unwrap(),
            },
            "GetPermissions" => bus.reply(&header, &(HashMap::from([("org.freedesktop.NetworkManager.settings.modify.system", "auth")]),)).await.unwrap(),
            "AddAndActivateConnection" => {
                bus.reply(&header, &(path(NEW), path(ACTIVE))).await.unwrap();
                if arguments.contains("wrong") {
                    // the connection falls first, the device tells why after it
                    bus.emit_signal(None::<&str>, path(ACTIVE), "org.freedesktop.NetworkManager.Connection.Active", "StateChanged", &(4u32, 3u32)).await.unwrap();
                    bus.emit_signal(None::<&str>, path(WIFI), DEVICE, "StateChanged", &(FAILED, 60u32, 7u32)).await.unwrap();
                } else if !arguments.contains("slow") {
                    up(path(NEW), "AccessPoint/7").await;
                }
            }
            "ActivateConnection" => {
                bus.reply(&header, &(path(ACTIVE),)).await.unwrap();
                let (profile, ..): (ObjectPath<'_>, ObjectPath<'_>, ObjectPath<'_>) = body.deserialize().unwrap();
                up(profile.to_owned(), "/").await;
            }
            "AddConnection" => {
                let (profile,): (Wire<'_>,) = body.deserialize().unwrap();
                let profile = profile.into_iter().map(|(name, list)| (name, list.into_iter().map(|(key, value)| (key, value.try_to_owned().unwrap().into())).collect())).collect();
                profiles.insert(path(NEW), profile);
                bus.emit_signal(None::<&str>, path("Settings"), SETTINGS, "NewConnection", &(path(NEW),)).await.unwrap();
                bus.reply(&header, &(path(NEW),)).await.unwrap();
            }
            "DeactivateConnection" => {
                bus.emit_signal(None::<&str>, "/org/freedesktop", "org.freedesktop.DBus.ObjectManager", "InterfacesRemoved",
                    &(path(ACTIVE), vec!["org.freedesktop.NetworkManager.Connection.Active"])).await.unwrap();
                bus.reply(&header, &()).await.unwrap();
            }
            "Set" => {
                let (_, name, value): (String, String, Value<'_>) = body.deserialize().unwrap();
                changed(ROOT, "", HashMap::from([(name, value.try_to_owned().unwrap().into())])).await;
                bus.reply(&header, &()).await.unwrap();
            }
            _ => bus.reply(&header, &()).await.unwrap(),
        }
    }
}

struct Bench {
    daemon: Child,
    address: String,
    directory: PathBuf,
    service: Service<Network, Command>,
    asked: UnboundedReceiver<Asked>,
    asking: UnboundedSender<Asked>,
    manager: Option<Connection>,
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        let _ = fs::remove_dir_all(&self.directory);
    }
}

impl Bench {
    async fn new(name: &str) -> Self {
        let mut daemon = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().unwrap();
        let mut address = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(daemon.stdout.take().unwrap()), &mut address).unwrap();
        let address = address.trim().to_owned();
        let directory = std::env::temp_dir().join(format!("shell-network-{name}-{}", std::process::id()));
        let (service, publisher, commands) = channel();
        let (asking, asked) = unbounded_channel();
        let mut bench = Self { daemon, address: address.clone(), directory: directory.clone(), service, asked, asking, manager: None };
        bench.start().await;
        let inner = Arc::new(Mutex::new((commands, Store::open(directory.join("hotspot.json")), false)));
        tokio::spawn(async move { run(Builder::address(address.as_str()), publisher, inner).await });
        bench
    }

    async fn start(&mut self) {
        let bus = Builder::address(self.address.as_str()).unwrap().build().await.unwrap();
        tokio::spawn(pretend(bus.clone(), self.asking.clone()));
        tokio::task::yield_now().await;
        bus.request_name(NM).await.unwrap();
        self.manager = Some(bus);
    }

    async fn until(&self, what: &str, ready: impl Fn(&Network) -> bool) -> Network {
        let mut state = self.service.watch();
        let found = tokio::time::timeout(Duration::from_secs(5), state.wait_for(|network| network.as_ref().is_some_and(&ready))).await.map(|network| network.unwrap().clone().unwrap());
        found.unwrap_or_else(|_| panic!("{what}: {:?}", self.service.watch().borrow()))
    }

    async fn asked(&mut self, member: &str) -> Asked {
        let next = tokio::time::timeout(Duration::from_secs(5), self.asked.recv()).await.unwrap_or_else(|_| panic!("no {member}")).unwrap();
        assert_eq!(next.0, member, "{next:?}");
        next
    }

    fn connect(&self, ssid: &str, password: Option<&str>) {
        self.service.send(Command::Connect { ssid: ssid.into(), password: password.map(Into::into) });
    }
}

fn active(network: &Network) -> Option<&str> {
    network.wifi.as_ref()?.stations.iter().find(|station| station.active).map(|station| station.ssid.as_str())
}

#[tokio::test]
async fn networks_and_a_wrong_password() {
    let mut bench = Bench::new("join").await;
    let network = bench.until("start", |network| network.wifi.is_some()).await;
    let stations: Vec<_> = network.wifi.unwrap().stations.into_iter().map(|station| (station.ssid, station.signal, station.secure, station.saved, station.active)).collect();
    let row = |ssid: &str, signal, secure, saved, active| (ssid.to_owned(), signal, secure, saved, active);
    assert_eq!(stations, [
        row("Home", 79, true, true, true), row("Work", 22, true, true, false), row("Cafe: Free", 95, false, false, false),
        row("Guest", 65, true, false, false), row("Office", 60, true, false, false),
    ]);
    assert_eq!(network.cables, [Cable { interface: "eth0".into(), connected: false, plugged: false }]);
    assert!(network.address.is_none() && network.traffic.is_none(), "nobody looks");

    bench.connect("Guest", Some("wrong password"));
    let failed = bench.until("the wrong password is named", |network| network.error.is_some()).await;
    assert_eq!((failed.error, failed.busy), (Some(("Guest".into(), WRONG_PASSWORD.into())), None));
    let (_, _, arguments) = bench.asked("AddAndActivateConnection").await;
    assert!(arguments.contains("wrong password") && arguments.contains("AccessPoint/7") && arguments.contains("user:"), "{arguments}");
    assert_eq!(bench.asked("Delete").await.1, NEW, "the broken profile is gone");

    bench.connect("Office", Some("x"));
    assert_eq!(bench.until("enterprise", |network| network.error.as_ref().is_some_and(|error| error.0 == "Office")).await.error.unwrap().1, ENTERPRISE);
    bench.connect("Nowhere", None);
    bench.until("out of range", |network| network.error == Some(("Nowhere".into(), failure(53)))).await;

    // a new choice stops the one on its way
    bench.connect("Guest", Some("slow password"));
    bench.until("joining", |network| network.busy.as_deref() == Some("Guest") && network.error.is_none()).await;
    bench.asked("AddAndActivateConnection").await;
    bench.connect("Guest", Some("good password"));
    assert_eq!(bench.asked("Delete").await.1, NEW);
    bench.asked("AddAndActivateConnection").await;
    let joined = bench.until("joined", |network| active(network) == Some("Guest") && network.busy.is_none()).await;
    assert_eq!(joined.error, None);

    bench.connect("Work", Some("new password")); // saved: its password is replaced
    let (_, profile, arguments) = bench.asked("Update").await;
    assert!(profile.ends_with("Settings/2") && arguments.contains("new password") && arguments.contains("infrastructure"), "{arguments}");
    bench.asked("ActivateConnection").await;
    bench.service.send(Command::Forget("Work".into()));
    assert!(bench.asked("Delete").await.1.ends_with("Settings/2"));
    bench.service.send(Command::Disconnect("Guest".into()));
    assert_eq!(bench.asked("Disconnect").await.1, WIFI);
    bench.service.send(Command::Disconnect("eth0".into()));
    assert_eq!(bench.asked("Disconnect").await.1, CABLE);
}

#[tokio::test]
async fn scans_only_while_watched_and_survives_a_restart() {
    let mut bench = Bench::new("scan").await;
    bench.until("start", |network| network.wifi.is_some()).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(bench.asked.try_recv().is_err(), "nothing is asked while nobody looks");
    bench.service.send(Command::Watch(true));
    assert_eq!(bench.asked("RequestScan").await.1, WIFI);
    bench.until("scanning", |network| network.wifi.as_ref().is_some_and(|wifi| wifi.scanning)).await;
    let manager = bench.manager.clone().unwrap();
    let list = properties([("LastScan", 9i64.into())]);
    manager.emit_signal(None::<&str>, WIFI, PROPERTIES, "PropertiesChanged", &(WIRELESS, list, Vec::<String>::new())).await.unwrap();
    bench.until("scanned", |network| network.wifi.as_ref().is_some_and(|wifi| !wifi.scanning)).await;
    bench.service.send(Command::SetWifi(false));
    bench.asked("Set").await;
    let off = bench.until("off", |network| network.wifi.as_ref().is_some_and(|wifi| !wifi.enabled) && network.busy.is_none()).await;
    assert!(off.wifi.unwrap().stations.is_empty());

    manager.release_name(NM).await.unwrap();
    bench.until("NetworkManager is gone", |network| network.wifi.is_none()).await;
    bench.start().await;
    bench.until("and is back", |network| network.wifi.is_some()).await;
    bench.asked("RequestScan").await;
}

#[tokio::test]
async fn the_hotspot() {
    let mut bench = Bench::new("hotspot").await;
    let network = bench.until("start", |network| network.hotspot.is_some()).await;
    let hotspot = network.hotspot.unwrap();
    assert_eq!((hotspot.active, hotspot.ssid.as_str(), hotspot.band.as_str()), (false, "Foreign-AP", "Auto"), "the first run takes over what is there");
    assert!(bench.asked.try_recv().is_err(), "but does not ask for the password of a system profile");

    bench.service.send(Command::EditHotspot { ssid: "Desk".into(), password: "short".into(), band: "Auto".into() });
    bench.until("a short password", |network| network.error.as_ref().is_some_and(|error| error.0 == "hotspot")).await;
    bench.service.send(Command::EditHotspot { ssid: " Desk ".into(), password: "pass 1234".into(), band: "5 GHz".into() });
    bench.until("saved", |network| network.error.is_none() && network.hotspot.as_ref().is_some_and(|hotspot| hotspot.ssid == "Desk")).await;

    bench.service.send(Command::SetHotspot(true));
    let (_, _, arguments) = bench.asked("AddConnection").await;
    for part in ["pass 1234", "\"ap\"", "shared", "wpa-psk", "user:", "wlan0", "\"a\"", "ignore", hotspot::PROFILE] {
        assert!(arguments.contains(part), "{part}: {arguments}");
    }
    assert!(bench.asked("ActivateConnection").await.2.contains(NEW));
    let on = bench.until("on", |network| network.hotspot.as_ref().is_some_and(|hotspot| hotspot.active) && network.busy.is_none()).await;
    assert!(on.error.is_none() && on.wifi.unwrap().stations.is_empty());
    let file: serde_json::Value = serde_json::from_slice(&fs::read(bench.directory.join("hotspot.json")).unwrap()).unwrap();
    assert_eq!((&file["ssid"], &file["password"], &file["band"], file["uuid"].as_str().map(str::len)), (&"Desk".into(), &"pass 1234".into(), &"a".into(), Some(36)));

    // up: the change is applied and the hotspot starts again
    bench.service.send(Command::EditHotspot { ssid: "Desk".into(), password: "pass 5678".into(), band: "Auto".into() });
    let (_, profile, arguments) = bench.asked("Update").await;
    assert!(profile == NEW && arguments.contains("pass 5678") && !arguments.contains("\"band\"") && arguments.contains("autoconnect"), "{arguments}");
    bench.asked("ActivateConnection").await;
    bench.until("applied", |network| network.busy.is_none()).await;
    bench.service.send(Command::SetHotspot(false));
    assert!(bench.asked("DeactivateConnection").await.2.contains(ACTIVE));
    bench.until("off", |network| network.hotspot.as_ref().is_some_and(|hotspot| !hotspot.active) && network.busy.is_none()).await;
}

/// Reads this machine and changes nothing: `cargo test -p shell-core network -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs NetworkManager"]
async fn live_state() {
    let (service, publisher, commands) = channel();
    // a file of its own, so that the user's is neither read nor written
    let path = std::env::temp_dir().join(format!("shell-network-live-{}/hotspot.json", std::process::id()));
    let mut store = Store::open(path);
    store.stored = true;
    tokio::spawn(run(Builder::system(), publisher, Arc::new(Mutex::new((commands, store, false)))));
    let mut state = service.watch();
    let network = tokio::time::timeout(Duration::from_secs(3), state.wait_for(Option::is_some)).await.unwrap().unwrap().clone().unwrap();
    let wifi = network.wifi.unwrap();
    println!("wifi on: {}, networks: {}, saved: {}, active: {}", wifi.enabled, wifi.stations.len(), wifi.stations.iter().filter(|station| station.saved).count(), wifi.stations.iter().filter(|station| station.active).count());
    println!("hotspot: {:?}, cables: {:?}, busy: {}, error: {}", network.hotspot.map(|hotspot| hotspot.active), network.cables, network.busy.is_some(), network.error.is_some());
}
