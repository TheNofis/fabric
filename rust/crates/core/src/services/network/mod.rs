//! NetworkManager over D-Bus: Wi-Fi networks, cables and the hotspot. The route in use: `route`.
//!
//! One loop keeps NetworkManager's objects (`nm`) from its signals and publishes what they mean. Commands run one at
//! a time as tasks beside it. Passwords travel only inside D-Bus messages to NetworkManager.

mod hotspot;
mod nm;

use self::{hotspot::{Settings, Store}, nm::{ACTIVATED, DISCONNECTED, FAILED, Nm, Profile, ROOT, Security, Settings as Wire}};
use super::{fixed, route};
use crate::{paths, service::{Publisher, Service, channel, supervise}};
use futures_util::{StreamExt, future::{BoxFuture, join_all}};
use std::{collections::{HashMap, VecDeque}, fs, mem::discriminant, path::Path, sync::Arc, time::Duration};
use tokio::{select, sync::{Mutex, Notify, mpsc::UnboundedReceiver}, task::JoinSet, time::{Instant, MissedTickBehavior, timeout_at}};
use zbus::{Connection, MatchRule, Message, MessageStream, connection::Builder, message::Type, zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Value}};

pub use hotspot::mistake as hotspot_mistake;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    pub ssid: String,
    /// Percent.
    pub signal: u32,
    pub secure: bool,
    /// A saved profile: connects without asking.
    pub saved: bool,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wifi {
    pub enabled: bool,
    pub scanning: bool,
    /// The active one first, then the saved ones, then by signal. Empty while the hotspot is on.
    pub stations: Vec<Station>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Hotspot {
    pub active: bool,
    pub ssid: String,
    pub password: String,
    /// One of `BANDS`.
    pub band: String,
}

pub const BANDS: [&str; 3] = [hotspot::BANDS[0].0, hotspot::BANDS[1].0, hotspot::BANDS[2].0];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cable {
    pub interface: String,
    pub connected: bool,
    pub plugged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Network {
    /// `None` without a Wi-Fi adapter.
    pub wifi: Option<Wifi>,
    /// `None` when the adapter cannot be an access point.
    pub hotspot: Option<Hotspot>,
    pub cables: Vec<Cable>,
    /// IPv4 of the route in use. Only while watched, as is `traffic`.
    pub address: Option<String>,
    /// Bytes a second through the route in use: down, up.
    pub traffic: Option<(u64, u64)>,
    /// What is being done: the ssid being joined, the interface of a cable, "wifi", "hotspot".
    pub busy: Option<String>,
    /// What the last command was about (as in `busy`), and why it failed.
    pub error: Option<(String, String)>,
}

/// The reason in `Network::error` that a new password helps against.
pub const WRONG_PASSWORD: &str = "Wrong password";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// The page is open: look for networks again and again, measure the traffic.
    Watch(bool),
    SetWifi(bool),
    /// Also a cable, by its interface.
    Connect { ssid: String, password: Option<String> },
    /// An ssid or the interface of a cable. Stops a connection on its way up too.
    Disconnect(String),
    Forget(String),
    SetHotspot(bool),
    EditHotspot { ssid: String, password: String, band: String },
}

const NM: &str = "org.freedesktop.NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// Association may take 25 s, an address as long again.
const JOIN: Duration = Duration::from_secs(45);
const SCAN: Duration = Duration::from_secs(30);
const ENTERPRISE: &str = "It asks for a user name too: set it up with nmtui";

type Outcome = Result<(), String>;

/// NetworkManager's own words, without the parts for developers.
fn words(error: impl Into<zbus::Error>) -> String {
    match error.into() {
        zbus::Error::MethodError(_, Some(text), _) => text.lines().next().unwrap_or_default().to_owned(),
        error => error.to_string(),
    }
}

/// NMDeviceStateReason
fn failure(reason: u32) -> String {
    match reason {
        7 => WRONG_PASSWORD,
        8..=11 => "It refused the connection. Try again closer to it",
        5 | 6 | 15..=17 => "It gave no address. Try again, or restart the router",
        18 | 19 => "Couldn't share the connection. Is dnsmasq installed?",
        53 => "It is out of range. Move closer and try again",
        _ => return format!("Couldn't connect (reason {reason}). Try again"),
    }.to_owned()
}

/// Who asks; NetworkManager compares the name with the one of our uid.
fn user() -> Option<String> {
    ["LOGNAME", "USER"].iter().find_map(|name| std::env::var(name).ok()).filter(|name| !name.is_empty())
}

/// The bus and the connection that is NetworkManager on it. No timeouts: an answer may wait for the user, whom polkit asks.
#[derive(Clone)]
struct Bus {
    bus: Connection,
    nm: String,
}

impl Bus {
    async fn call<B: serde::Serialize + DynamicType>(&self, path: &str, interface: &str, method: &str, body: &B) -> zbus::Result<Message> {
        self.bus.call_method(Some(self.nm.as_str()), path, Some(interface), method, body).await
    }

    async fn signals(&self, member: Option<&str>) -> zbus::Result<MessageStream> {
        let mut rule = MatchRule::builder().msg_type(Type::Signal).sender(self.nm.as_str())?.path_namespace("/org/freedesktop")?;
        if let Some(member) = member {
            rule = rule.member(member)?;
        }
        MessageStream::for_match_rule(rule.build(), &self.bus, Some(1024)).await
    }

    async fn profile(&self, path: &str) -> zbus::Result<Option<Profile>> {
        let reply = self.call(path, PROFILE, "GetSettings", &()).await?;
        Ok(Profile::read(&reply.body().deserialize()?, user().as_deref()))
    }

    /// Replaces a profile with an edited copy of itself.
    async fn edit(&self, path: &str, edit: impl FnOnce(&mut Wire<'_>)) -> zbus::Result<()> {
        let reply = self.call(path, PROFILE, "GetSettings", &()).await?;
        let body = reply.body();
        let mut settings: Wire<'_> = body.deserialize()?;
        edit(&mut settings);
        self.call(path, PROFILE, "Update", &(settings,)).await.map(drop)
    }

    async fn activate(&self, profile: &str, device: &str) -> zbus::Result<OwnedObjectPath> {
        self.call(ROOT, NM, "ActivateConnection", &(object(profile)?, object(device)?, object("/")?)).await?.body().deserialize()
    }

    async fn down(&self, hotspots: Vec<String>) -> zbus::Result<()> {
        for active in hotspots {
            self.call(ROOT, NM, "DeactivateConnection", &(object(&active)?,)).await?;
        }
        Ok(())
    }

    async fn enable_wifi(&self, on: bool) -> zbus::Result<()> {
        self.call(ROOT, PROPERTIES, "Set", &(NM, "WirelessEnabled", Value::from(on))).await.map(drop)
    }
}

fn object(path: &str) -> zbus::Result<zbus::zvariant::ObjectPath<'_>> {
    Ok(path.try_into()?)
}

/// Follows a connection on its way up. `signals` must be older than the request, so that none is missed.
async fn activated(signals: &mut MessageStream, device: &str, active: &str, cancel: &Notify) -> Outcome {
    let (mut end, mut why) = (Instant::now() + JOIN, "It took too long. Try again".to_owned());
    loop {
        let signal = select! {
            () = cancel.notified() => return Err(String::new()),
            signal = timeout_at(end, signals.next()) => signal,
        };
        let Ok(signal) = signal else { return Err(why) };
        let signal = signal.ok_or("NetworkManager is gone")?.map_err(words)?;
        let (header, body) = (signal.header(), signal.body());
        match header.path().map(|path| path.as_str()) {
            Some(path) if path == active => match body.deserialize::<(u32, u32)>() {
                Ok((2, _)) => return Ok(()),
                // the device tells the reason, a moment before or after
                Ok((4, _)) => (end, why) = (Instant::now() + Duration::from_millis(500), "The connection was dropped. Try again".to_owned()),
                _ => {}
            },
            Some(path) if path == device => if let Ok((FAILED, _, reason)) = body.deserialize::<(u32, u32, u32)>() {
                return Err(failure(reason));
            },
            _ => {}
        }
    }
}

enum Join {
    /// A saved profile ("/": what NetworkManager finds best), with a new password if one was typed.
    Saved(String, Option<String>),
    /// An access point, and the key of its password.
    New { point: String, secret: Option<(&'static str, String)> },
}

async fn join(bus: Bus, device: String, how: Join, cancel: Arc<Notify>) -> Outcome {
    let mut signals = bus.signals(Some("StateChanged")).await.map_err(words)?;
    // "802-11-wireless-security.psk: property is invalid"
    let explain = |error: zbus::Error| {
        let text = words(error);
        if text.contains("security.psk") || text.contains("security.wep-key") { WRONG_PASSWORD.to_owned() } else { text }
    };
    let (new, active) = match how {
        Join::Saved(profile, password) => {
            if let Some(password) = password {
                bus.edit(&profile, |settings| {
                    let security = settings.entry("802-11-wireless-security".into()).or_default();
                    let wep = security.get("key-mgmt") == Some(&Value::from("none"));
                    security.remove("psk-flags"); // an agent we are not was to keep it
                    security.insert(if wep { "wep-key0" } else { "psk" }.into(), password.into());
                }).await.map_err(explain)?;
            }
            (None, bus.activate(&profile, &device).await.map_err(explain)?)
        }
        Join::New { point, secret } => {
            let mut settings = Wire::new(); // NetworkManager completes it from the access point
            if let Some((key, password)) = secret {
                settings.insert("802-11-wireless-security".into(), HashMap::from([(key.into(), password.into())]));
            }
            let allowed: HashMap<String, String> = bus.call(ROOT, NM, "GetPermissions", &()).await.and_then(|reply| reply.body().deserialize()).map_err(words)?;
            // a profile of this user alone is saved without an administrator's password
            if allowed.get("org.freedesktop.NetworkManager.settings.modify.system").is_none_or(|answer| answer != "yes") && let Some(user) = user() {
                settings.insert("connection".into(), HashMap::from([("permissions".into(), vec![format!("user:{user}:")].into())]));
            }
            let reply = async { bus.call(ROOT, NM, "AddAndActivateConnection", &(settings, object(&device)?, object(&point)?)).await };
            let (profile, active): (OwnedObjectPath, OwnedObjectPath) = reply.await.map_err(explain)?.body().deserialize().map_err(words)?;
            (Some(profile), active)
        }
    };
    let outcome = activated(&mut signals, &device, &active, &cancel).await;
    if outcome.is_err() && let Some(profile) = new {
        // or NetworkManager tries the wrong password again and again
        let _ = bus.call(&profile, PROFILE, "Delete", &()).await;
    }
    outcome
}

enum Event {
    Done(Outcome),
    Profile(String, Option<Profile>),
    /// Whether NetworkManager agreed to scan.
    Scan(bool),
}

struct Job {
    about: String,
    cancel: Arc<Notify>,
}

struct Session<'a> {
    bus: Bus,
    nm: Nm,
    publisher: &'a Publisher<Network>,
    store: &'a mut Store,
    tasks: JoinSet<Event>,
    queue: VecDeque<Command>,
    job: Option<Job>,
    error: Option<(String, String)>,
    watched: bool,
    next_scan: Instant,
    /// The time of the last scan before ours, and when we stop waiting for the new one.
    scanning: Option<(i64, Instant)>,
    /// Of the route in use: interface, bytes down and up.
    counters: Option<(String, u64, u64)>,
    traffic: Option<(u64, u64)>,
}

/// What matters to someone who does not look at the page: the signal strength changes every few seconds.
fn glance(network: &Network) -> Network {
    let mut network = network.clone();
    if let Some(wifi) = &mut network.wifi {
        wifi.stations.retain(|station| station.active);
        wifi.stations.iter_mut().for_each(|station| station.signal = 0);
    }
    network
}

impl Session<'_> {
    fn publish(&mut self) {
        let mut network = self.nm.network();
        if let Some(hotspot) = &mut network.hotspot {
            let Settings { ssid, password, .. } = self.store.settings.clone();
            *hotspot = Hotspot { active: hotspot.active, ssid, password, band: self.store.settings.band_label().into() };
        }
        if let Some(wifi) = &mut network.wifi {
            wifi.scanning = self.scanning.is_some_and(|(before, end)| self.nm.last_scan() == before && Instant::now() < end);
            // it worked after all: NetworkManager tried again by itself
            if self.error.as_ref().is_some_and(|(about, _)| wifi.stations.iter().any(|station| station.active && station.ssid == *about)) && self.job.is_none() {
                self.error = None;
            }
        }
        if let Some(job) = &self.job {
            network.busy = Some(job.about.clone());
        }
        network.error.clone_from(&self.error);
        if self.watched {
            network.address = self.counters.as_ref().and_then(|(interface, ..)| self.nm.address(interface));
            network.traffic = self.traffic;
        }
        if self.watched || self.publisher.get().is_none_or(|old| glance(&old) != glance(&network)) {
            self.publisher.set(network);
        }
    }

    fn apply(&mut self, signal: &Message) {
        if let Some(path) = self.nm.apply(signal) {
            self.read_profile(path);
        }
    }

    fn read_profile(&mut self, path: String) {
        let bus = self.bus.clone();
        self.tasks.spawn(async move {
            let profile = bus.profile(&path).await.ok().flatten();
            Event::Profile(path, profile)
        });
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Done(outcome) => {
                let about = self.job.take().map(|job| job.about).unwrap_or_default();
                self.error = outcome.err().filter(|why| !why.is_empty()).map(|why| (about, why));
            }
            Event::Profile(path, Some(profile)) => { self.nm.profiles.insert(path, profile); }
            Event::Profile(path, None) => { self.nm.profiles.remove(&path); }
            Event::Scan(true) => {}
            // it has just looked by itself, or is busy
            Event::Scan(false) => (self.scanning, self.next_scan) = (None, Instant::now() + Duration::from_secs(5)),
        }
    }

    fn command(&mut self, command: Command) {
        if let Command::Watch(on) = command {
            self.watched = on;
            (self.counters, self.traffic) = (None, None);
            if on {
                self.tick();
            }
            return;
        }
        // the user changed their mind while something was coming up
        if let Some(job) = &self.job && !matches!(command, Command::Forget(_) | Command::EditHotspot { .. }) {
            job.cancel.notify_one();
        }
        if !matches!(command, Command::Forget(_)) {
            self.queue.retain(|waiting| discriminant(waiting) != discriminant(&command));
        }
        self.queue.push_back(command);
    }

    /// Once a second while watched.
    fn tick(&mut self) {
        let interface = route::default_route(&fs::read_to_string("/proc/net/route").unwrap_or_default()).interface;
        let bytes = |file: &str| fs::read_to_string(Path::new("/sys/class/net").join(&interface).join("statistics").join(file)).ok()?.trim().parse::<u64>().ok();
        let now = if interface.is_empty() { None } else { bytes("rx_bytes").zip(bytes("tx_bytes")) };
        self.traffic = self.counters.as_ref().zip(now).filter(|((before, ..), _)| *before == interface)
            .map(|((_, down, up), now)| (now.0.saturating_sub(*down), now.1.saturating_sub(*up)));
        self.counters = now.map(|(down, up)| (interface, down, up));

        let ready = self.nm.wifi().filter(|(.., state)| *state >= DISCONNECTED && self.job.is_none() && self.nm.hotspots().is_empty());
        if let Some((device, ..)) = ready && Instant::now() >= self.next_scan {
            self.next_scan = Instant::now() + SCAN;
            self.scanning = Some((self.nm.last_scan(), Instant::now() + Duration::from_secs(10)));
            let bus = self.bus.clone();
            self.tasks.spawn(async move {
                Event::Scan(bus.call(&device, WIRELESS, "RequestScan", &(HashMap::<&str, Value<'_>>::new(),)).await.is_ok())
            });
        }
    }

    /// Runs the next command, if none is running.
    fn start_next(&mut self) {
        while self.job.is_none() && let Some(command) = self.queue.pop_front() {
            let about = match &command {
                Command::Watch(_) => continue,
                Command::SetWifi(_) => "wifi".to_owned(),
                Command::SetHotspot(_) | Command::EditHotspot { .. } => "hotspot".to_owned(),
                Command::Connect { ssid: about, .. } | Command::Disconnect(about) | Command::Forget(about) => about.clone(),
            };
            let cancel = Arc::new(Notify::new());
            match self.plan(command, cancel.clone()) {
                Ok(work) => {
                    self.tasks.spawn(async move { Event::Done(work.await) });
                    (self.job, self.error) = (Some(Job { about, cancel }), None);
                }
                Err(why) => self.error = Some((about, why)),
            }
        }
    }

    /// What a command comes to with the network as it is now.
    fn plan(&mut self, command: Command, cancel: Arc<Notify>) -> Result<BoxFuture<'static, Outcome>, String> {
        let bus = self.bus.clone();
        Ok(match command {
            Command::Watch(_) => return Err(String::new()),
            Command::SetWifi(on) => {
                if on && self.nm.wifi_blocked() {
                    return Err("Wi-Fi is off by a switch on this computer".into());
                }
                self.next_scan = Instant::now() + Duration::from_secs(1);
                Box::pin(async move { bus.enable_wifi(on).await.map_err(words) })
            }
            Command::Connect { ssid, password } => {
                if let Some(device) = self.nm.cable(&ssid) {
                    return Ok(Box::pin(join(bus, device, Join::Saved("/".into(), None), cancel)));
                }
                let (device, ..) = self.nm.wifi().ok_or("No Wi-Fi adapter")?;
                let point = self.nm.point(&ssid);
                let enterprise = point.as_ref().is_some_and(|point| point.1 == Security::Enterprise);
                let how = match (self.nm.saved(&ssid).into_iter().next(), point) {
                    (None, None) => return Err(failure(53)),
                    (saved, _) if enterprise && (saved.is_none() || password.is_some()) => return Err(ENTERPRISE.into()),
                    (Some(profile), _) => Join::Saved(profile, password),
                    (None, Some((point, Security::Open | Security::Enterprise))) => Join::New { point, secret: None },
                    (None, Some((point, security))) => {
                        let password = password.ok_or("It needs a password")?;
                        Join::New { point, secret: Some((if security == Security::Wep { "wep-key0" } else { "psk" }, password)) }
                    }
                };
                Box::pin(async move {
                    let outcome = join(bus, device, how, cancel).await;
                    if enterprise && outcome == Err(WRONG_PASSWORD.into()) { Err(ENTERPRISE.into()) } else { outcome }
                })
            }
            Command::Disconnect(name) => {
                let device = self.nm.cable(&name).or_else(|| self.nm.wifi().map(|wifi| wifi.0)).ok_or("No Wi-Fi adapter")?;
                // not just the connection: the device must not take up the next one by itself
                Box::pin(async move { bus.call(&device, DEVICE, "Disconnect", &()).await.map(drop).map_err(words) })
            }
            Command::Forget(ssid) => {
                let profiles = self.nm.saved(&ssid);
                if profiles.is_empty() {
                    return Err("It is not saved".into());
                }
                Box::pin(async move {
                    for profile in profiles {
                        bus.call(&profile, PROFILE, "Delete", &()).await.map_err(words)?;
                    }
                    Ok(())
                })
            }
            Command::SetHotspot(false) => {
                let hotspots = self.nm.hotspots().into_iter().map(|hotspot| hotspot.0).collect();
                Box::pin(async move { bus.down(hotspots).await.map_err(words) })
            }
            Command::SetHotspot(true) => {
                if let Some(mistake) = hotspot_mistake(&self.store.settings.ssid, &self.store.settings.password) {
                    return Err(mistake.into());
                }
                self.raise_hotspot(cancel)?
            }
            Command::EditHotspot { ssid, password, band } => {
                if let Some(mistake) = hotspot_mistake(&ssid, &password) {
                    return Err(mistake.into());
                }
                let band = hotspot::BANDS.iter().find(|known| known.0 == band).ok_or("Unsupported band")?.1;
                let uuid = self.store.settings.uuid.clone();
                self.store.save(Settings { ssid: ssid.trim().into(), password, band: if band.is_empty() { "auto" } else { band }.into(), uuid })?;
                let up = self.nm.hotspots().iter().any(|hotspot| hotspot.1);
                match (self.nm.own_hotspot(&self.store.settings.uuid), self.nm.wifi()) {
                    (Some(_), Some(_)) if up => self.raise_hotspot(cancel)?,
                    (Some((profile, _)), Some((_, interface, _))) => {
                        let settings = self.store.settings.clone();
                        Box::pin(async move { bus.edit(&profile, |wire| settings.write(wire, &interface)).await.map_err(words) })
                    }
                    _ => Box::pin(async { Ok(()) }), // the profile is made when the hotspot is first turned on
                }
            }
        })
    }

    /// Brings our profile in line with the settings, or makes it, and activates it.
    fn raise_hotspot(&mut self, cancel: Arc<Notify>) -> Result<BoxFuture<'static, Outcome>, String> {
        let (device, interface, state) = self.nm.wifi().ok_or("No Wi-Fi adapter")?;
        if self.nm.wifi_blocked() {
            return Err("Wi-Fi is off by a switch on this computer".into());
        }
        let own = self.nm.own_hotspot(&self.store.settings.uuid).map(|(path, profile)| (path, profile.uuid.clone()));
        let uuid = match &own {
            Some((_, uuid)) => uuid.clone(),
            None => fs::read_to_string("/proc/sys/kernel/random/uuid").map_err(|error| error.to_string())?.trim().to_owned(),
        };
        self.store.save(Settings { uuid, ..self.store.settings.clone() })?;
        let foreign: Vec<_> = self.nm.hotspots().into_iter().filter(|hotspot| hotspot.2.uuid != self.store.settings.uuid).map(|hotspot| hotspot.0).collect();
        let (bus, settings, enabled) = (self.bus.clone(), self.store.settings.clone(), self.nm.wifi_enabled());
        Ok(Box::pin(async move {
            let mut signals = bus.signals(Some("StateChanged")).await.map_err(words)?;
            if !enabled {
                bus.enable_wifi(true).await.map_err(words)?;
            }
            if state < DISCONNECTED {
                ready(&mut signals, &device).await?;
            }
            let _ = bus.down(foreign).await; // ours replaces it anyway
            let profile = match own {
                Some((path, _)) => {
                    bus.edit(&path, |wire| settings.write(wire, &interface)).await.map_err(words)?;
                    path
                }
                None => {
                    let profile = settings.profile(&interface, &user().ok_or("Who are you? USER is not set")?);
                    let path: OwnedObjectPath = bus.call(&format!("{ROOT}/Settings"), SETTINGS, "AddConnection", &(profile,)).await
                        .and_then(|reply| reply.body().deserialize()).map_err(words)?;
                    path.to_string()
                }
            };
            let active = bus.activate(&profile, &device).await.map_err(words)?;
            activated(&mut signals, &device, &active, &cancel).await
        }))
    }
}

/// The adapter needs a moment after Wi-Fi was turned on.
async fn ready(signals: &mut MessageStream, device: &str) -> Outcome {
    let end = Instant::now() + Duration::from_secs(10);
    while let Ok(Some(Ok(signal))) = timeout_at(end, signals.next()).await {
        let here = signal.header().path().is_some_and(|path| path.as_str() == device);
        if here && signal.body().deserialize::<(u32, u32, u32)>().is_ok_and(|(state, ..)| (DISCONNECTED..=ACTIVATED).contains(&state)) {
            return Ok(());
        }
    }
    Err("Wi-Fi did not start. Try again".into())
}

/// Settings for the first run: from a hotspot NetworkManager already has.
async fn import(bus: &Bus, nm: &Nm, store: &mut Store) {
    let own = nm.own_hotspot("");
    let source = own.clone().map(|(path, profile)| (path, profile.clone())).or_else(|| {
        let active = nm.hotspots().into_iter().next().map(|hotspot| hotspot.2);
        let any = || nm.profiles.values().filter(|profile| profile.hotspot).max_by_key(|profile| profile.id == "Hotspot");
        active.or_else(any).map(|profile| (String::new(), profile.clone()))
    });
    let Some((path, profile)) = source else { return };
    let mut password = String::new();
    // the password of a system profile would make polkit ask for an administrator's; a new one is made instead
    if own.is_some() && let Ok(reply) = bus.call(&path, PROFILE, "GetSecrets", &("802-11-wireless-security",)).await
        && let Ok(secrets) = reply.body().deserialize::<HashMap<String, HashMap<String, OwnedValue>>>() {
        password = secrets.get("802-11-wireless-security").and_then(|secrets| secrets.get("psk")?.try_clone().ok()?.try_into().ok()).unwrap_or_default();
    }
    if let Err(error) = store.save(Settings::of(&profile, &password)) {
        eprintln!("network: {error}");
    }
}

/// Until NetworkManager comes or goes.
async fn session(bus: &Connection, publisher: &Publisher<Network>, commands: &mut UnboundedReceiver<Command>, store: &mut Store, watched: &mut bool) -> zbus::Result<()> {
    let rule = MatchRule::builder().msg_type(Type::Signal).interface("org.freedesktop.DBus")?.member("NameOwnerChanged")?.arg(0, NM)?.build();
    let mut owners = MessageStream::for_match_rule(rule, bus, None).await?;
    let owner = bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetNameOwner", &(NM,)).await;
    let Ok(owner) = owner else {
        publisher.set(Network::default());
        loop {
            select! {
                _ = owners.next() => return Ok(()),
                Some(command) = commands.recv() => if let Command::Watch(on) = command { *watched = on },
            }
        }
    };
    let bus = Bus { bus: bus.clone(), nm: owner.body().deserialize()? };
    let mut signals = bus.signals(None).await?;
    let mut nm = Nm::new(bus.call("/org/freedesktop", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", &()).await?.body().deserialize()?);
    let paths = nm.profile_paths();
    let profiles = join_all(paths.iter().map(|path| bus.profile(path))).await;
    nm.profiles = paths.into_iter().zip(profiles).filter_map(|(path, profile)| Some((path, profile.ok()??))).collect();
    if !store.stored {
        import(&bus, &nm, store).await;
    }

    let mut session = Session {
        bus, nm, publisher, store, tasks: JoinSet::new(), queue: VecDeque::new(), job: None, error: None, watched: *watched,
        next_scan: Instant::now(), scanning: None, counters: None, traffic: None,
    };
    let mut second = tokio::time::interval(Duration::from_secs(1));
    second.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        session.start_next();
        session.publish();
        select! {
            signal = signals.next() => session.apply(&signal.ok_or_else(|| zbus::Error::Failure("the bus closed the connection".into()))??),
            _ = owners.next() => return Ok(()),
            Some(event) = session.tasks.join_next() => session.event(event.unwrap_or_else(|_| Event::Done(Err("Something broke here".into())))),
            Some(command) = commands.recv() => {
                session.command(command);
                if session.watched != *watched {
                    *watched = session.watched;
                    second.reset(); // traffic is counted over a whole second
                }
                continue; // show at once that it is on its way
            }
            _ = second.tick(), if session.watched => {
                session.tick();
                continue;
            }
        }
        // one change is many signals, and the end of a task comes before the last of them
        let end = Instant::now() + Duration::from_millis(50);
        while let Ok(Some(signal)) = timeout_at(end, signals.next()).await {
            session.apply(&signal?);
        }
    }
}

async fn run(builder: zbus::Result<Builder<'static>>, publisher: Publisher<Network>, inner: Arc<Mutex<(UnboundedReceiver<Command>, Store, bool)>>) -> zbus::Result<()> {
    let (commands, store, watched) = &mut *inner.lock().await;
    let bus = builder?.build().await?;
    loop {
        session(&bus, &publisher, commands, store, watched).await?;
    }
}

pub fn live() -> Service<Network, Command> {
    let (service, publisher, commands) = channel();
    let inner = Arc::new(Mutex::new((commands, Store::open(paths::data().join("hotspot.json")), false)));
    tokio::spawn(supervise("network", move || run(Builder::system(), publisher.clone(), inner.clone())));
    service
}

pub fn mock() -> (Service<Network, Command>, UnboundedReceiver<Command>) {
    let station = |ssid: &str, signal, secure, saved, active| Station { ssid: ssid.into(), signal, secure, saved, active };
    fixed(Some(Network {
        wifi: Some(Wifi { enabled: true, scanning: false, stations: vec![
            station("Studio", 88, true, true, true), station("Home", 64, true, true, false), station("Guest", 41, true, false, false), station("Cafe", 22, false, false, false),
        ] }),
        hotspot: Some(Hotspot { active: false, ssid: "Studio-AP".into(), password: "correct horse".into(), band: "Auto".into() }),
        cables: vec![Cable { interface: "enp5s0".into(), connected: false, plugged: false }],
        address: Some("192.168.1.42".into()), traffic: Some((1_258_291, 245_760)), busy: None, error: None,
    }))
}

#[cfg(test)]
mod tests;
