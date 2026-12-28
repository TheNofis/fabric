//! NetworkManager's objects as its signals leave them, and what they mean. No calls here.

use super::{Cable, Hotspot, Network, Station, Wifi};
use std::collections::{BTreeMap, HashMap};
use zbus::{Message, fdo::ManagedObjects, zvariant::{OwnedObjectPath, OwnedValue, Value}};

pub const ROOT: &str = "/org/freedesktop/NetworkManager";
const ETHERNET: u32 = 1;
const WIFI: u32 = 2;
/// NMDeviceState
const UNMANAGED: u32 = 10;
pub const DISCONNECTED: u32 = 30;
const PREPARE: u32 = 40;
pub const ACTIVATED: u32 = 100;
pub const FAILED: u32 = 120;

type Properties = HashMap<String, OwnedValue>;
/// A profile on the wire: setting, key, value.
pub type Settings<'a> = HashMap<String, HashMap<String, Value<'a>>>;

fn get<T: TryFrom<OwnedValue>>(object: &Properties, key: &str) -> Option<T> {
    object.get(key)?.try_clone().ok()?.try_into().ok()
}

/// "/" stands for none.
fn path(object: &Properties, key: &str) -> Option<String> {
    get::<OwnedObjectPath>(object, key).map(|path| path.to_string()).filter(|path| path != "/")
}

fn number(object: &Properties, key: &str) -> u32 {
    get(object, key).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security { Open, Wep, Personal, Enterprise }

/// Of an access point; OWE encrypts without asking for anything, so it is open to the user.
fn security(point: &Properties) -> Security {
    let keys = number(point, "WpaFlags") | number(point, "RsnFlags");
    match keys {
        _ if keys & (0x100 | 0x400) != 0 => Security::Personal, // PSK, SAE
        _ if keys & (0x200 | 0x2000) != 0 => Security::Enterprise,
        0 if number(point, "Flags") & 1 != 0 => Security::Wep,
        _ => Security::Open,
    }
}

/// A saved Wi-Fi network or a hotspot of this machine.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profile {
    pub uuid: String,
    pub id: String,
    pub ssid: String,
    pub hotspot: bool,
    /// "bg", "a" or "".
    pub band: String,
    /// Only this user's, so changing it needs no administrator.
    pub own: bool,
    /// When it was last up.
    pub used: u64,
}

impl Profile {
    /// `None` when it is not a Wi-Fi profile.
    pub fn read(settings: &Settings<'_>, user: Option<&str>) -> Option<Self> {
        let value = |setting: &str, key: &str| settings.get(setting)?.get(key)?.try_clone().ok();
        let text = |setting: &str, key: &str| value(setting, key).and_then(|value| String::try_from(value).ok()).unwrap_or_default();
        if text("connection", "type") != "802-11-wireless" {
            return None;
        }
        let ssid: Vec<u8> = value("802-11-wireless", "ssid")?.try_into().ok()?;
        let permissions: Vec<String> = value("connection", "permissions").and_then(|value| value.try_into().ok()).unwrap_or_default();
        Some(Self {
            uuid: text("connection", "uuid"), id: text("connection", "id"), ssid: String::from_utf8_lossy(&ssid).into_owned(),
            hotspot: text("802-11-wireless", "mode") == "ap", band: text("802-11-wireless", "band"),
            own: permissions.iter().any(|entry| entry.strip_prefix("user:").and_then(|entry| entry.split(':').next()) == user && user.is_some()),
            used: value("connection", "timestamp").and_then(|value| value.try_into().ok()).unwrap_or(0),
        })
    }
}

#[derive(Default)]
pub struct Nm {
    /// By path; the properties of all interfaces of an object together, their names do not clash.
    objects: HashMap<String, Properties>,
    pub profiles: HashMap<String, Profile>,
}

impl Nm {
    pub fn new(objects: ManagedObjects) -> Self {
        let objects = objects.into_iter().map(|(path, interfaces)| (path.to_string(), interfaces.into_values().flatten().collect())).collect();
        Self { objects, profiles: HashMap::new() }
    }

    /// Takes a signal in. The path of a profile that has to be read again, if it tells of one.
    pub fn apply(&mut self, signal: &Message) -> Option<String> {
        let header = signal.header();
        let (object, body) = (header.path()?.to_string(), signal.body());
        match header.member()?.as_str() {
            "PropertiesChanged" => {
                let (_, changed, _): (String, Properties, Vec<String>) = body.deserialize().ok()?;
                self.objects.entry(object).or_default().extend(changed);
            }
            "InterfacesAdded" => {
                let (added, interfaces): (OwnedObjectPath, HashMap<String, Properties>) = body.deserialize().ok()?;
                self.objects.entry(added.to_string()).or_default().extend(interfaces.into_values().flatten());
            }
            "InterfacesRemoved" => {
                let (removed, _): (OwnedObjectPath, Vec<String>) = body.deserialize().ok()?;
                self.objects.remove(removed.as_str());
                self.profiles.remove(removed.as_str());
            }
            "NewConnection" => return Some(body.deserialize::<OwnedObjectPath>().ok()?.to_string()),
            "Updated" => return Some(object),
            _ => {}
        }
        None
    }

    pub fn profile_paths(&self) -> Vec<String> {
        let settings = format!("{ROOT}/Settings/");
        self.objects.keys().filter(|path| path.starts_with(&settings)).cloned().collect()
    }

    fn devices(&self, kind: u32) -> impl Iterator<Item = (&str, &Properties)> {
        self.objects.iter().map(|(path, object)| (path.as_str(), object))
            .filter(move |(_, object)| number(object, "DeviceType") == kind && number(object, "State") > UNMANAGED)
    }

    /// The adapter in use, else the first one.
    fn adapter(&self) -> Option<(&str, &Properties)> {
        self.devices(WIFI).max_by_key(|(path, device)| (number(device, "State"), std::cmp::Reverse(*path)))
    }

    /// Its path, interface and state.
    pub fn wifi(&self) -> Option<(String, String, u32)> {
        self.adapter().map(|(path, device)| (path.to_owned(), get(device, "Interface").unwrap_or_default(), number(device, "State")))
    }

    pub fn cable(&self, interface: &str) -> Option<String> {
        self.devices(ETHERNET).find(|(_, device)| get::<String>(device, "Interface").as_deref() == Some(interface)).map(|(path, _)| path.to_owned())
    }

    fn flag(&self, key: &str) -> bool {
        self.objects.get(ROOT).and_then(|root| get(root, key)).unwrap_or(false)
    }

    pub fn wifi_enabled(&self) -> bool {
        self.flag("WirelessEnabled")
    }

    /// Off by a switch on the machine: no program can turn it on.
    pub fn wifi_blocked(&self) -> bool {
        !self.flag("WirelessHardwareEnabled")
    }

    pub fn last_scan(&self) -> i64 {
        self.adapter().and_then(|(_, device)| get(device, "LastScan")).unwrap_or(-1)
    }

    /// Hotspots that are up or on the way up, ours or not: (active connection, whether it is up, profile).
    pub fn hotspots(&self) -> Vec<(String, bool, &Profile)> {
        self.objects.iter().filter_map(|(active, object)| {
            let profile = self.profiles.get(&path(object, "Connection")?).filter(|profile| profile.hotspot)?;
            let state = number(object, "State");
            (state <= 2).then(|| (active.clone(), state == 2, profile))
        }).collect()
    }

    /// The hotspot profile that is this user's own: the one stored, else ours by name, else any.
    pub fn own_hotspot(&self, uuid: &str) -> Option<(String, &Profile)> {
        let own = self.profiles.iter().filter(|(_, profile)| profile.hotspot && profile.own);
        own.max_by_key(|(path, profile)| (profile.uuid == uuid, profile.id == super::hotspot::PROFILE, std::cmp::Reverse(*path))).map(|(path, profile)| (path.clone(), profile))
    }

    /// Profiles of a network, the one used last first.
    pub fn saved(&self, ssid: &str) -> Vec<String> {
        let mut saved: Vec<_> = self.profiles.iter().filter(|(_, profile)| !profile.hotspot && profile.ssid == ssid).collect();
        saved.sort_by_key(|(path, profile)| (std::cmp::Reverse(profile.used), *path));
        saved.into_iter().map(|(path, _)| path.clone()).collect()
    }

    /// (path, ssid, percent, security); hidden networks are left out.
    fn points(&self, adapter: &Properties) -> impl Iterator<Item = (String, String, u32, Security)> {
        let paths: Vec<OwnedObjectPath> = get(adapter, "AccessPoints").unwrap_or_default();
        paths.into_iter().filter_map(|path| {
            let point = self.objects.get(path.as_str())?;
            let ssid: Vec<u8> = get(point, "Ssid")?;
            let signal = get::<u8>(point, "Strength").unwrap_or(0);
            ssid.iter().any(|&byte| byte != 0).then(|| (path.to_string(), String::from_utf8_lossy(&ssid).into_owned(), signal.into(), security(point)))
        })
    }

    /// The strongest access point of a network.
    pub fn point(&self, ssid: &str) -> Option<(String, Security)> {
        let (_, adapter) = self.adapter()?;
        self.points(adapter).filter(|point| point.1 == ssid).max_by_key(|point| point.2).map(|(path, _, _, security)| (path, security))
    }

    fn stations(&self, adapter: &Properties) -> Vec<Station> {
        let active = path(adapter, "ActiveAccessPoint").filter(|_| number(adapter, "State") == ACTIVATED);
        let mut stations = BTreeMap::<String, Station>::new();
        for (path, ssid, signal, security) in self.points(adapter) {
            let station = stations.entry(ssid).or_insert_with_key(|ssid| Station {
                ssid: ssid.clone(), signal: 0, secure: false, saved: self.profiles.values().any(|profile| !profile.hotspot && profile.ssid == *ssid), active: false,
            });
            station.signal = station.signal.max(signal);
            station.secure |= security != Security::Open;
            station.active |= active.as_ref() == Some(&path);
        }
        let mut stations: Vec<_> = stations.into_values().collect();
        // coarse: rows must not trade places under the pointer over a percent
        stations.sort_by_key(|station| (!station.active, !station.saved, std::cmp::Reverse(station.signal / 20)));
        stations
    }

    /// IPv4 of an interface.
    pub fn address(&self, interface: &str) -> Option<String> {
        // a phone's Bluetooth device has another name than the interface it brings
        let device = self.objects.values().find(|object| get::<String>(object, "IpInterface").as_deref() == Some(interface))?;
        let addresses: Vec<HashMap<String, OwnedValue>> = get(self.objects.get(&path(device, "Ip4Config")?)?, "AddressData")?;
        get(addresses.first()?, "address")
    }

    /// Everything these objects tell. The hotspot's settings are the caller's.
    pub fn network(&self) -> Network {
        let adapter = self.adapter().map(|(_, device)| device);
        let hotspots = self.hotspots();
        let enabled = self.wifi_enabled();
        let mut cables: Vec<_> = self.devices(ETHERNET).map(|(_, device)| {
            let state = number(device, "State");
            Cable { interface: get(device, "Interface").unwrap_or_default(), connected: state == ACTIVATED, plugged: state >= DISCONNECTED }
        }).collect();
        cables.sort_by(|a, b| a.interface.cmp(&b.interface));
        let joining = adapter.filter(|device| (PREPARE..ACTIVATED).contains(&number(device, "State"))).and_then(|device| {
            let active = self.objects.get(&path(device, "ActiveConnection")?)?;
            self.profiles.get(&path(active, "Connection")?).filter(|profile| !profile.hotspot).map(|profile| profile.ssid.clone())
        });
        Network {
            wifi: adapter.map(|device| Wifi {
                enabled, scanning: false, stations: if enabled && hotspots.is_empty() { self.stations(device) } else { Vec::new() },
            }),
            // the adapter can be an access point
            hotspot: adapter.filter(|device| number(device, "WirelessCapabilities") & 0x40 != 0)
                .map(|_| Hotspot { active: hotspots.iter().any(|hotspot| hotspot.1), ..Hotspot::default() }),
            cables, busy: joining, ..Network::default()
        }
    }
}
