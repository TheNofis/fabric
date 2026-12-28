//! StatusNotifierItem tray icons and their menus. The shell is a host of the running watcher, and the watcher
//! itself once there is no other.
//!
//! One loop owns the items and never waits for an application: each item has a task that reads it again when told.

use super::fixed;
use crate::{icon::{self, Icon}, service::{Publisher, Service, channel, supervise}};
use futures_util::{StreamExt, stream::select_all};
use std::{collections::HashMap, sync::{Arc, Mutex, PoisonError}, time::Duration};
use tokio::sync::{mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel}, watch};
use zbus::{Connection, MatchRule, Message, MessageStream, connection::Builder, fdo::RequestNameFlags, message::Type, zvariant::{Array, Dict, DynamicType, Structure, Value}};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Stable while the application runs.
    pub key: String,
    pub title: String,
    pub icon: Icon,
    /// The item has no Activate: a left click opens the menu.
    pub menu_only: bool,
    pub menu: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Separator,
    Action { id: i32, label: String, enabled: bool, /// None: not checkable.
        checked: Option<bool> },
    Submenu { label: String, entries: Vec<Entry> },
}

/// Passive items are left out.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tray(pub Vec<Item>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Activate(String),
    SecondaryActivate(String),
    /// The menu is about to show: applications refresh it now.
    OpenMenu(String),
    Click { key: String, id: i32 },
    Scroll { key: String, up: bool },
}

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
/// Icons are shown at 20 logical pixels: enough for a scale of 2.
const ICON: u32 = 40;

enum Event {
    /// An application came to our watcher, or another watcher told of one.
    Registered { service: String, sender: String },
    Found { name: String, owner: String, path: String },
    Read(String, Read),
    Menu(String, Vec<Entry>),
    NoActivate(String),
    Gone(String),
}

/// What an item says about itself.
struct Read {
    title: String,
    icon: Icon,
    passive: bool,
    menu_only: bool,
    menu: Option<String>,
}

/// Counts of the changes heard of: the item's task reads again what it has not seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Dirty {
    item: u32,
    menu: u32,
}

struct Slot {
    key: String,
    /// The bus name it registered with; the owner is the connection behind it.
    name: String,
    owner: String,
    path: String,
    read: Option<Read>,
    menu: Vec<Entry>,
    no_activate: bool,
    /// Dropped with the slot, which ends its task.
    dirty: watch::Sender<Dirty>,
}

/// The well-known interface; calls to it matter only while the name is ours.
struct Watcher {
    events: UnboundedSender<Event>,
    keys: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: String, #[zbus(header)] header: zbus::message::Header<'_>) {
        let sender = header.sender().map(ToString::to_string).unwrap_or_default();
        let _ = self.events.send(Event::Registered { service, sender });
    }

    fn register_status_notifier_host(&self, _service: &str) {}

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(emitter: &zbus::object_server::SignalEmitter<'_>, service: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_item_unregistered(emitter: &zbus::object_server::SignalEmitter<'_>, service: &str) -> zbus::Result<()>;
}

/// (bus name, object path): applications register with a name, a path, or both glued together.
fn address(service: &str, sender: &str) -> (String, String) {
    match service.find('/') {
        Some(0) => (sender.into(), service.into()),
        Some(at) => (service[..at].into(), service[at..].into()),
        None => (service.into(), "/StatusNotifierItem".into()),
    }
}

/// "__" is an underscore, a single one marks the access key.
fn plain(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars();
    while let Some(c) = chars.next() {
        if c != '_' {
            out.push(c);
        } else if let Some(next) = chars.next() {
            out.push(next);
        }
    }
    out
}

/// Of a dbusmenu: id, properties, children.
type Node<'a> = (i32, HashMap<&'a str, Value<'a>>, Vec<Value<'a>>);

/// The children of a node, each a `Node` in a variant.
fn entries(children: &[Value<'_>]) -> Vec<Entry> {
    children.iter().filter_map(|child| {
        let child: &Structure<'_> = child.downcast_ref().ok()?;
        let [id, properties, children] = child.fields() else { return None };
        let (id, properties): (i32, &Dict<'_, '_>) = (id.downcast_ref().ok()?, properties.downcast_ref().ok()?);
        let children: &Array<'_> = children.downcast_ref().ok()?;
        let text = |key: &str| properties.get::<_, String>(&key).ok().flatten();
        let flag = |key: &str| properties.get::<_, bool>(&key).ok().flatten().unwrap_or(true);
        if !flag("visible") {
            return None;
        }
        if text("type").as_deref() == Some("separator") {
            return Some(Entry::Separator);
        }
        let label = plain(&text("label").unwrap_or_default());
        if !children.is_empty() || text("children-display").as_deref() == Some("submenu") {
            return Some(Entry::Submenu { label, entries: entries(children) });
        }
        let checkable = text("toggle-type").is_some_and(|kind| !kind.is_empty());
        let checked = checkable.then(|| properties.get::<_, i32>(&"toggle-state").ok().flatten() == Some(1));
        Some(Entry::Action { id, label, enabled: flag("enabled"), checked })
    }).collect()
}

/// The smallest picture that needs no stretching, else the largest. ARGB, big endian.
fn pixmap(pictures: Vec<(i32, i32, Vec<u8>)>) -> Option<Icon> {
    let valid = pictures.into_iter().filter_map(|(width, height, pixels)| {
        let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
        let bytes = width.checked_mul(height)?.checked_mul(4)?;
        (bytes > 0 && pixels.len() == bytes as usize).then_some((width, height, pixels))
    });
    let (width, height, mut pixels) = valid.min_by_key(|(width, ..)| if *width >= ICON { (0, *width) } else { (1, ICON - width) })?;
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.rotate_left(1));
    Some(Icon::Rgba { width, height, pixels: pixels.into() })
}

/// Reads the disk when the icon is a name.
fn parse(mut properties: HashMap<&str, Value<'_>>) -> Read {
    let text = |properties: &HashMap<&str, Value<'_>>, key: &str| match properties.get(key) {
        Some(Value::Str(value)) => Some(value.to_string()),
        Some(Value::ObjectPath(value)) => Some(value.to_string()),
        _ => None,
    }.filter(|value| !value.is_empty());
    let mut picture = |name: &str, pictures: &str| {
        let pixels = properties.remove(pictures).and_then(|value| pixmap(value.downcast().ok()?));
        pixels.or_else(|| {
            let name = text(&properties, name)?;
            // shortcut: only files right in the application's own directory, look for a theme inside if one needs it
            let own = text(&properties, "IconThemePath").and_then(|path| icon::in_directory(path.as_ref(), &name));
            own.or_else(|| icon::find(&name, ICON))
        })
    };
    let icon = picture("IconName", "IconPixmap");
    let attention = picture("AttentionIconName", "AttentionIconPixmap");
    let status = text(&properties, "Status");
    let icon = if status.as_deref() == Some("NeedsAttention") { attention.or(icon) } else { icon };
    let tooltip = properties.get("ToolTip").and_then(|tip| {
        let tip: &Structure<'_> = tip.downcast_ref().ok()?;
        tip.fields().get(2)?.downcast_ref::<String>().ok()
    });
    Read {
        title: tooltip.filter(|title| !title.is_empty()).or_else(|| text(&properties, "Title")).or_else(|| text(&properties, "Id")).unwrap_or_default(),
        icon: icon.or_else(|| icon::find("application-x-executable", ICON)).unwrap_or_else(|| Icon::glyph("󰣆")),
        passive: status.as_deref() == Some("Passive"),
        menu_only: matches!(properties.get("ItemIsMenu"), Some(Value::Bool(true))),
        menu: text(&properties, "Menu").filter(|path| path != "/" && path != "/NO_DBUSMENU"),
    }
}

async fn call<B: serde::Serialize + DynamicType>(bus: &Connection, owner: &str, path: &str, interface: &str, method: &str, body: &B) -> zbus::Result<Message> {
    bus.call_method(Some(owner), path, Some(interface), method, body).await
}

async fn read_item(bus: &Connection, owner: &str, path: &str) -> zbus::Result<Read> {
    let reply = call(bus, owner, path, "org.freedesktop.DBus.Properties", "GetAll", &(ITEM,)).await?;
    // off the runtime: large pictures and icon files
    let read = tokio::task::spawn_blocking(move || Ok(parse(reply.body().deserialize()?))).await;
    read.unwrap_or_else(|error| Err(zbus::Error::Failure(error.to_string())))
}

async fn read_menu(bus: &Connection, owner: &str, path: &str) -> zbus::Result<Vec<Entry>> {
    let wanted = ["type", "label", "enabled", "visible", "toggle-type", "toggle-state", "children-display"];
    let reply = call(bus, owner, path, MENU, "GetLayout", &(0_i32, -1_i32, &wanted[..])).await?;
    let body = reply.body();
    let (_, (_, _, children)): (u32, Node<'_>) = body.deserialize()?;
    Ok(entries(&children))
}

/// The task of one item. Changes that arrive while it reads cost one more read.
async fn follow(bus: Connection, key: String, owner: String, path: String, mut dirty: watch::Receiver<Dirty>, events: UnboundedSender<Event>) {
    let (mut done, mut menu) = (Dirty::default(), None);
    loop {
        let wanted = *dirty.borrow_and_update();
        let mut read_menu_too = wanted.menu != done.menu;
        if wanted.item != done.item {
            let mut read = read_item(&bus, &owner, &path).await;
            if done.item == 0 {
                // some register before they can answer
                for pause in [50, 200, 750] {
                    if read.is_ok() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(pause)).await;
                    read = read_item(&bus, &owner, &path).await;
                }
            }
            match read {
                Ok(read) => {
                    read_menu_too |= menu != read.menu;
                    menu.clone_from(&read.menu);
                    let _ = events.send(Event::Read(key.clone(), read));
                }
                Err(_) if done.item == 0 => {
                    let _ = events.send(Event::Gone(key)); // dead, or never was an item
                    return;
                }
                Err(error) => eprintln!("tray: {key}: {error}"),
            }
        }
        if read_menu_too && let Some(menu) = &menu {
            match read_menu(&bus, &owner, menu).await {
                Ok(menu) => { let _ = events.send(Event::Menu(key.clone(), menu)); }
                Err(error) => eprintln!("tray: menu of {key}: {error}"),
            }
        }
        done = wanted;
        if dirty.changed().await.is_err() {
            return;
        }
    }
}

struct Host {
    bus: Connection,
    events: UnboundedSender<Event>,
    /// In the order they came.
    slots: Vec<Slot>,
    /// The connection that owns the watcher's name, or "".
    watcher: String,
    keys: Arc<Mutex<Vec<String>>>,
}

impl Host {
    fn is_watcher(&self) -> bool {
        self.bus.unique_name().is_some_and(|name| name.as_str() == self.watcher)
    }

    fn slot(&mut self, key: &str) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|slot| slot.key == key)
    }

    /// Items stay when the watcher changes: they are alive until their connection ends.
    fn watcher_changed(&mut self, owner: String) {
        if owner == self.watcher {
            return;
        }
        self.watcher = owner;
        if self.watcher.is_empty() || self.is_watcher() {
            return;
        }
        let (bus, owner, events) = (self.bus.clone(), self.watcher.clone(), self.events.clone());
        tokio::spawn(async move {
            let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
            let _ = bus.request_name(host.as_str()).await;
            // the old shell's watcher never answers the registration: nothing may wait for it
            let (registration, items) = ((host.as_str(),), (WATCHER, "RegisteredStatusNotifierItems"));
            let (_, reply) = tokio::join!(
                call(&bus, &owner, WATCHER_PATH, WATCHER, "RegisterStatusNotifierHost", &registration),
                async {
                    let reply = call(&bus, &owner, WATCHER_PATH, "org.freedesktop.DBus.Properties", "Get", &items).await?;
                    let items: Vec<String> = reply.body().deserialize::<Value<'_>>()?.downcast()?;
                    for service in items {
                        let _ = events.send(Event::Registered { service, sender: String::new() });
                    }
                    Ok::<_, zbus::Error>(())
                },
            );
            if let Err(error) = reply {
                eprintln!("tray: the watcher's items: {error}");
            }
        });
    }

    async fn on_event(&mut self, event: Event) {
        match event {
            Event::Registered { service, sender } => {
                let (bus, events, (name, path)) = (self.bus.clone(), self.events.clone(), address(&service, &sender));
                tokio::spawn(async move {
                    let owner = if name.starts_with(':') { name.clone() } else {
                        let Ok(owner) = name_owner(&bus, &name).await else { return };
                        owner
                    };
                    let _ = events.send(Event::Found { name, owner, path });
                });
            }
            Event::Found { name, owner, path } => {
                let key = format!("{owner}{path}");
                if let Some(slot) = self.slot(&key) {
                    slot.dirty.send_modify(|dirty| dirty.item += 1);
                    return;
                }
                let (dirty, changes) = watch::channel(Dirty { item: 1, menu: 1 });
                tokio::spawn(follow(self.bus.clone(), key.clone(), owner.clone(), path.clone(), changes, self.events.clone()));
                self.find_activate(key.clone(), owner.clone(), path.clone());
                self.slots.push(Slot { key: key.clone(), name, owner, path, read: None, menu: Vec::new(), no_activate: false, dirty });
                self.announce(&key, true).await;
            }
            Event::Read(key, read) => if let Some(slot) = self.slot(&key) { slot.read = Some(read) },
            Event::Menu(key, menu) => if let Some(slot) = self.slot(&key) { slot.menu = menu },
            Event::NoActivate(key) => if let Some(slot) = self.slot(&key) { slot.no_activate = true },
            Event::Gone(key) => self.remove(|slot| slot.key == key).await,
        }
    }

    /// nm-applet, Steam and others on libappindicator have no Activate and do not say so in ItemIsMenu.
    fn find_activate(&self, key: String, owner: String, path: String) {
        let (bus, events) = (self.bus.clone(), self.events.clone());
        tokio::spawn(async move {
            let Ok(reply) = call(&bus, &owner, &path, "org.freedesktop.DBus.Introspectable", "Introspect", &()).await else { return };
            let body = reply.body();
            let xml: &str = body.deserialize().unwrap_or_default();
            if xml.contains(ITEM) && !xml.contains("\"Activate\"") && !xml.contains("'Activate'") {
                let _ = events.send(Event::NoActivate(key));
            }
        });
    }

    async fn on_signal(&mut self, message: &Message) {
        let header = message.header();
        let (Some(interface), Some(member), Some(sender)) = (header.interface(), header.member(), header.sender()) else { return };
        let body = message.body();
        match interface.as_str() {
            "org.freedesktop.DBus" => {
                let Ok((name, _, owner)) = body.deserialize::<(&str, &str, &str)>() else { return };
                if name == WATCHER {
                    self.watcher_changed(owner.into());
                } else if owner.is_empty() {
                    self.remove(|slot| slot.owner == name || slot.name == name).await;
                }
            }
            WATCHER if sender.as_str() == self.watcher && !self.is_watcher() => {
                let Ok(service) = body.deserialize::<&str>() else { return };
                match member.as_str() {
                    "StatusNotifierItemRegistered" => self.on_event(Event::Registered { service: service.into(), sender: String::new() }).await,
                    "StatusNotifierItemUnregistered" => {
                        let (name, path) = address(service, "");
                        self.remove(|slot| slot.path == path && (slot.owner == name || slot.name == name)).await;
                    }
                    _ => {}
                }
            }
            ITEM => for slot in &self.slots {
                if slot.owner == sender.as_str() && header.path().is_some_and(|path| path.as_str() == slot.path) {
                    slot.dirty.send_modify(|dirty| dirty.item += 1);
                }
            },
            MENU => for slot in self.slots.iter().filter(|slot| slot.owner == sender.as_str()) {
                slot.dirty.send_modify(|dirty| dirty.menu += 1);
            },
            _ => {}
        }
    }

    async fn remove(&mut self, gone: impl Fn(&Slot) -> bool) {
        for slot in self.slots.extract_if(.., |slot| gone(slot)).collect::<Vec<_>>() {
            self.announce(&slot.key, false).await;
        }
    }

    /// Other hosts hear of the items from us while we are the watcher.
    async fn announce(&self, key: &str, registered: bool) {
        *self.keys.lock().unwrap_or_else(PoisonError::into_inner) = self.slots.iter().map(|slot| slot.key.clone()).collect();
        if !self.is_watcher() {
            return;
        }
        let Ok(emitter) = zbus::object_server::SignalEmitter::new(&self.bus, WATCHER_PATH) else { return };
        let _ = if registered { Watcher::status_notifier_item_registered(&emitter, key).await } else { Watcher::status_notifier_item_unregistered(&emitter, key).await };
    }

    fn on_command(&mut self, command: Command) {
        let (Command::Activate(key) | Command::SecondaryActivate(key) | Command::OpenMenu(key) | Command::Click { key, .. } | Command::Scroll { key, .. }) = &command;
        let (bus, events) = (self.bus.clone(), self.events.clone());
        let Some(slot) = self.slot(key) else { return };
        let (key, owner, path, dirty) = (slot.key.clone(), slot.owner.clone(), slot.path.clone(), slot.dirty.clone());
        let menu = slot.read.as_ref().and_then(|read| read.menu.clone());
        let activate = matches!(command, Command::Activate(_));
        tokio::spawn(async move {
            let result = match (command, menu) {
                (Command::Activate(_), _) => call(&bus, &owner, &path, ITEM, "Activate", &(0, 0)).await,
                (Command::SecondaryActivate(_), _) => call(&bus, &owner, &path, ITEM, "SecondaryActivate", &(0, 0)).await,
                // as GTK counts: down is positive
                (Command::Scroll { up, .. }, _) => call(&bus, &owner, &path, ITEM, "Scroll", &(if up { -1 } else { 1 }, "vertical")).await,
                (Command::OpenMenu(_), Some(menu)) => {
                    // shortcut: submenus are not told, send it for each if an application fills them only then
                    let _ = call(&bus, &owner, &menu, MENU, "AboutToShow", &(0,)).await;
                    dirty.send_modify(|dirty| dirty.menu += 1);
                    return;
                }
                (Command::OpenMenu(_), None) => call(&bus, &owner, &path, ITEM, "ContextMenu", &(0, 0)).await,
                (Command::Click { id, .. }, Some(menu)) => call(&bus, &owner, &menu, MENU, "Event", &(id, "clicked", Value::I32(0), 0_u32)).await,
                (Command::Click { .. }, None) => return,
            };
            match result {
                Ok(_) => {}
                Err(zbus::Error::MethodError(name, ..)) if activate && name.ends_with(".UnknownMethod") => { let _ = events.send(Event::NoActivate(key)); }
                Err(error) => eprintln!("tray: {key}: {error}"),
            }
        });
    }

    fn tray(&self) -> Tray {
        Tray(self.slots.iter().filter_map(|slot| {
            let read = slot.read.as_ref().filter(|read| !read.passive)?;
            Some(Item {
                key: slot.key.clone(), title: read.title.clone(), icon: read.icon.clone(),
                menu_only: read.menu_only || slot.no_activate, menu: slot.menu.clone(),
            })
        }).collect())
    }
}

async fn name_owner(bus: &Connection, name: &str) -> zbus::Result<String> {
    call(bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetNameOwner", &(name,)).await?.body().deserialize()
}

async fn session(builder: zbus::Result<Builder<'static>>, publisher: Publisher<Tray>, commands: Arc<tokio::sync::Mutex<UnboundedReceiver<Command>>>) -> zbus::Result<()> {
    let mut commands = commands.lock().await;
    let (events, mut received) = unbounded_channel();
    let keys = Arc::default();
    let watcher = Watcher { events: events.clone(), keys: Arc::clone(&keys) };
    let bus = builder?.method_timeout(Duration::from_secs(5)).serve_at(WATCHER_PATH, watcher)?.build().await?;

    let mut signals = Vec::new();
    for interface in ["org.freedesktop.DBus", WATCHER, ITEM, MENU] {
        let mut rule = MatchRule::builder().msg_type(Type::Signal).interface(interface)?;
        if interface == "org.freedesktop.DBus" {
            rule = rule.member("NameOwnerChanged")?;
        }
        signals.push(MessageStream::for_match_rule(rule.build(), &bus, Some(1024)).await?);
    }
    let mut signals = select_all(signals);

    // no flags (zbus's default ones take the name away): while another watcher runs we wait in the queue,
    // and the bus gives us the name when it goes
    match bus.request_name_with_flags(WATCHER, std::iter::empty::<RequestNameFlags>().collect()).await {
        Ok(_) | Err(zbus::Error::NameTaken) => {}
        Err(error) => return Err(error),
    }
    let mut host = Host { events, slots: Vec::new(), watcher: String::new(), keys, bus: bus.clone() };
    host.watcher_changed(name_owner(&bus, WATCHER).await.unwrap_or_default());
    loop {
        publisher.set(host.tray());
        tokio::select! {
            signal = signals.next() => match signal {
                Some(message) => host.on_signal(&message?).await,
                None => return Err(zbus::Error::Failure("the bus closed the connection".into())),
            },
            Some(event) = received.recv() => host.on_event(event).await,
            Some(command) = commands.recv() => host.on_command(command),
        }
    }
}

pub fn live() -> Service<Tray, Command> {
    let (service, publisher, commands) = channel();
    let commands = Arc::new(tokio::sync::Mutex::new(commands));
    tokio::spawn(supervise("tray", move || session(Builder::session(), publisher.clone(), commands.clone())));
    service
}

pub fn mock() -> (Service<Tray, Command>, UnboundedReceiver<Command>) {
    let item = |glyph: &str, title: &str| Item {
        key: title.into(), title: title.into(), icon: Icon::glyph(glyph), menu_only: false,
        menu: vec![
            Entry::Action { id: 1, label: "Open".into(), enabled: true, checked: None },
            Entry::Action { id: 2, label: "Start at login".into(), enabled: true, checked: Some(true) },
            Entry::Separator,
            Entry::Action { id: 3, label: "Quit".into(), enabled: true, checked: None },
        ],
    };
    fixed(Some(Tray(vec![item("󰊤", "GitHub"), item("󰋋", "Studio Headset"), item("󰄗", "Clipboard")])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Stdio};
    use tokio::time::timeout;
    use zbus::zvariant::{ObjectPath, OwnedValue};

    #[test]
    fn labels_and_addresses() {
        assert_eq!(["_Quit", "Save _As", "a__b", "end_", "___x"].map(plain), ["Quit", "Save As", "a_b", "end", "_x"]);
        let pair = |name: &str, path: &str| (name.to_owned(), path.to_owned());
        assert_eq!(address(":1.5/StatusNotifierItem", ""), pair(":1.5", "/StatusNotifierItem"));
        assert_eq!(address("/org/ayatana/NotificationItem/steam", ":1.7"), pair(":1.7", "/org/ayatana/NotificationItem/steam"));
        assert_eq!(address("org.kde.StatusNotifierItem-9-1", ":1.7"), pair("org.kde.StatusNotifierItem-9-1", "/StatusNotifierItem"));
    }

    #[test]
    fn pictures() {
        let picture = |size: i32| (size, size, [255, 1, 2, 3].repeat((size * size) as usize));
        let width = |sizes: &[i32]| match pixmap(sizes.iter().copied().map(picture).collect()) {
            Some(Icon::Rgba { width, pixels, .. }) => {
                assert_eq!(pixels[..4], [1, 2, 3, 255]);
                width
            }
            _ => 0,
        };
        assert_eq!((width(&[64, 22, 48, 32]), width(&[16, 32, 22]), width(&[])), (48, 32, 0));
        assert_eq!(pixmap(vec![(2, 2, vec![0; 15]), (-1, 4, vec![]), (0, 0, vec![]), (i32::MAX, i32::MAX, vec![])]), None);
    }

    fn node(id: i32, properties: &[(&'static str, Value<'static>)], children: Vec<Value<'static>>) -> Value<'static> {
        let properties: HashMap<&'static str, Value<'static>> = properties.iter().map(|(key, value)| (*key, value.try_clone().unwrap())).collect();
        Value::new((id, properties, children))
    }

    fn sample_menu() -> Vec<Value<'static>> {
        vec![
            node(1, &[("label", "_Open".into())], vec![]),
            node(2, &[("type", "separator".into())], vec![]),
            node(3, &[("label", "Hidden".into()), ("visible", false.into())], vec![]),
            node(4, &[("label", "On".into()), ("toggle-type", "checkmark".into()), ("toggle-state", 1.into()), ("enabled", false.into())], vec![]),
            node(5, &[("label", "More".into()), ("children-display", "submenu".into())], vec![node(6, &[("label", "In".into())], vec![])]),
        ]
    }

    fn action(id: i32, label: &str, enabled: bool, checked: Option<bool>) -> Entry {
        Entry::Action { id, label: label.into(), enabled, checked }
    }

    #[test]
    fn menus() {
        assert_eq!(entries(&sample_menu()), [
            action(1, "Open", true, None), Entry::Separator, action(4, "On", false, Some(true)),
            Entry::Submenu { label: "More".into(), entries: vec![action(6, "In", true, None)] },
        ]);
        assert_eq!(entries(&[Value::from(5), Value::from("junk")]), []);
    }

    #[test]
    fn properties() {
        let tip = |title: &'static str| Value::new(("", Vec::<(i32, i32, Vec<u8>)>::new(), title, ""));
        let read = parse(HashMap::from([("Title", "app".into()), ("ToolTip", tip("Tip")), ("Status", "Passive".into()), ("Menu", ObjectPath::from_static_str_unchecked("/M").into())]));
        assert_eq!((read.title.as_str(), read.passive, read.menu_only, read.menu.as_deref()), ("Tip", true, false, Some("/M")));
        let read = parse(HashMap::from([("Title", "app".into()), ("ToolTip", tip("")), ("ItemIsMenu", true.into()), ("Menu", "/NO_DBUSMENU".into()), ("IconPixmap", 5.into())]));
        assert_eq!((read.title.as_str(), read.passive, read.menu_only, read.menu), ("app", false, true, None));
    }

    /// The old shell's watcher: it never answers a host.
    struct OldWatcher(Vec<String>);

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl OldWatcher {
        async fn register_status_notifier_host(&self, _service: &str) {
            std::future::pending::<()>().await;
        }

        #[zbus(property)]
        fn registered_status_notifier_items(&self) -> Vec<String> {
            self.0.clone()
        }
    }

    struct App(&'static str);

    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl App {
        #[zbus(property)]
        fn title(&self) -> &str {
            self.0
        }

        #[zbus(property)]
        fn status(&self) -> &str {
            "Active"
        }

        #[zbus(property)]
        fn menu(&self) -> ObjectPath<'_> {
            ObjectPath::from_static_str_unchecked("/Menu")
        }

        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
            vec![(1, 1, vec![255, 1, 2, 3])]
        }
    }

    struct AppMenu(UnboundedSender<i32>);

    #[zbus::interface(name = "com.canonical.dbusmenu")]
    impl AppMenu {
        fn get_layout(&self, _parent: i32, _depth: i32, _names: Vec<String>) -> (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>)) {
            (1, (0, HashMap::new(), sample_menu().into_iter().map(|item| item.try_into().unwrap()).collect()))
        }

        fn event(&self, id: i32, _event: &str, _data: Value<'_>, _time: u32) {
            let _ = self.0.send(id);
        }
    }

    struct Bus(Child, String);

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A bus of the test's own: nothing here reaches the desktop's.
    fn private_bus() -> Bus {
        let mut daemon = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"])
            .stdout(Stdio::piped()).spawn().unwrap();
        let mut address = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(daemon.stdout.take().unwrap()), &mut address).unwrap();
        Bus(daemon, address.trim().to_owned())
    }

    #[tokio::test]
    async fn joins_a_watcher_and_takes_over() {
        let bus = private_bus();
        let connect = || Builder::address(bus.1.as_str()).unwrap();
        let (clicks, mut clicked) = unbounded_channel();
        let app = |title| connect().serve_at("/StatusNotifierItem", App(title)).unwrap().serve_at("/Menu", AppMenu(clicks.clone())).unwrap().build();
        let first = app("first").await.unwrap();
        let first_key = format!("{}/StatusNotifierItem", first.unique_name().unwrap());
        let old = OldWatcher(vec![first_key.clone(), ":1.999/StatusNotifierItem".into()]);
        let old = connect().serve_at(WATCHER_PATH, old).unwrap().name(WATCHER).unwrap().build().await.unwrap();

        let (service, publisher, commands) = channel();
        let mut state = service.watch();
        let address = bus.1.clone();
        let commands = Arc::new(tokio::sync::Mutex::new(commands));
        tokio::spawn(async move { session(Builder::address(address.as_str()), publisher, commands).await });
        let mut tray = async |what: &str, ready: &dyn Fn(&[Item]) -> bool| {
            let found = timeout(Duration::from_secs(5), state.wait_for(|tray| tray.as_ref().is_some_and(|tray| ready(&tray.0)))).await;
            found.unwrap_or_else(|_| panic!("{what}")).unwrap().clone().unwrap().0
        };

        let items = tray("joined", &|items| items.len() == 1 && items[0].menu_only && !items[0].menu.is_empty()).await;
        assert_eq!((items[0].key.as_str(), items[0].title.as_str()), (first_key.as_str(), "first"));
        assert_eq!(items[0].menu, entries(&sample_menu()));

        service.send(Command::Click { key: first_key.clone(), id: 4 });
        assert_eq!(timeout(Duration::from_secs(5), clicked.recv()).await.unwrap(), Some(4));

        old.close().await.unwrap();
        let second = app("second").await.unwrap();
        while second.call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), "RegisterStatusNotifierItem", &("/StatusNotifierItem",)).await.is_err() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let items = tray("taken over", &|items| items.len() == 2).await;
        assert_eq!((items[0].title.as_str(), items[1].title.as_str()), ("first", "second"));
        // the dead item of the old watcher leaves the list after its retries
        let expected = [items[0].key.clone(), items[1].key.clone()];
        let listed = async {
            loop {
                let reply = second.call_method(Some(WATCHER), WATCHER_PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(WATCHER, "RegisteredStatusNotifierItems")).await.unwrap();
                let listed: Vec<String> = reply.body().deserialize::<Value<'_>>().unwrap().downcast().unwrap();
                if listed == expected {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(Duration::from_secs(5), listed).await.unwrap();

        first.close().await.unwrap();
        assert_eq!(tray("dropped", &|items| items.len() == 1).await[0].title, "second");
    }

    #[tokio::test]
    #[ignore = "joins the running watcher as one more host"]
    async fn live() {
        let mut state = super::live().watch();
        tokio::time::sleep(Duration::from_secs(3)).await;
        for item in &state.borrow_and_update().as_ref().unwrap().0 {
            let icon = match &item.icon {
                Icon::Rgba { width, height, .. } => format!("{width}x{height} pixels"),
                other => format!("{other:?}"),
            };
            // not the labels: a clipboard manager's menu holds what was copied
            println!("{} {:?} menu_only={} {icon}, {} menu entries", item.key, item.title, item.menu_only, item.menu.len());
        }
    }
}
