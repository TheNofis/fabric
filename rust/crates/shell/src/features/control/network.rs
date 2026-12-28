//! Wi-Fi, the hotspot and cables.

use crate::feature::{Cx, Effect, Feature};
use iced::{Alignment::{Center, End}, Element, Length::Fill, Padding, Task, font::Weight, keyboard::{Key, Modifiers, key::Named}, widget::{Column, column, container, operation, row, space}};
use shell_core::{Update, process, services::{network::{self as service, BANDS, Cable, Command, Hotspot, Station, WRONG_PASSWORD, hotspot_mistake}, route::{Kind as Link, Route}}};
use shell_ui::{block, Kind, Tokens, button, digits, glyph, heading, hint, icon_button, label, list_row, note, segmented, switch, text_field, theme::size};
use std::time::Duration;

const PASSWORD: &str = "network-password";
const HOTSPOT_NAME: &str = "hotspot-name";
const HOTSPOT_PASSWORD: &str = "hotspot-password";
/// Networks shown before "Show all".
const FEW: usize = 6;
/// Where the words of a row start after its icon.
const INDENT: f32 = 34.0;
/// How long "Forget?" waits for the second press.
const CONFIRM: Duration = Duration::from_secs(3);

/// The hotspot's settings being edited.
struct Draft {
    ssid: String,
    password: String,
    band: usize,
    shown: bool,
}

#[derive(Default)]
pub struct Network {
    /// The network whose password is asked for.
    asking: Option<String>,
    password: String,
    shown: bool,
    /// The network whose "Forget?" is shown.
    armed: Option<String>,
    /// A counter: the timer of an earlier arming is ignored.
    arming: u64,
    /// What the last command does; "" for what NetworkManager began by itself.
    doing: &'static str,
    draft: Option<Draft>,
    all: bool,
    /// The last one seen: a new wrong password opens the field.
    error: Option<(String, String)>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Wifi(bool),
    /// A row: joins, or asks for the password first.
    Join { ssid: String, ask: bool },
    Password(String),
    /// Shows the letters of the password, or hides them.
    Reveal,
    Submit,
    Disconnect(String),
    Forget(String),
    Expired(u64),
    ShowAll,
    Hotspot(bool),
    /// Unfolds the settings of the hotspot, or folds them.
    Edit,
    HotspotName(String),
    HotspotPassword(String),
    HotspotBand(usize),
    HotspotReveal,
    Copy,
    Save,
    Cancel,
}

impl Network {
    fn ask(&mut self, ssid: String) -> Task<Message> {
        (self.asking, self.password, self.shown, self.draft) = (Some(ssid), String::new(), false, None);
        operation::focus(PASSWORD)
    }

    /// Folds what is unfolded, passwords forgotten. False: nothing was.
    fn fold(&mut self) -> bool {
        self.password.clear();
        let asked = self.asking.take().is_some();
        let edited = self.draft.take().is_some();
        self.armed.take().is_some() || asked || edited
    }

    fn connect(&mut self, ssid: String, password: Option<String>, cx: Cx<'_>) {
        self.fold();
        (self.doing, self.error) = ("Connecting…", None);
        cx.services.network.send(Command::Connect { ssid, password });
    }
}

impl Feature for Network {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        let send = |command| cx.services.network.send(command);
        match message {
            Message::Wifi(on) => send(Command::SetWifi(on)),
            Message::Join { ssid, ask: true } if self.asking.as_ref() == Some(&ssid) => { self.fold(); }
            Message::Join { ssid, ask: true } => return Effect::task(self.ask(ssid)),
            Message::Join { ssid, ask: false } => self.connect(ssid, None, cx),
            Message::Password(password) => self.password = password,
            Message::Reveal => self.shown = !self.shown,
            Message::Submit => if !self.password.is_empty() && let Some(ssid) = self.asking.take() {
                let password = std::mem::take(&mut self.password);
                self.connect(ssid, Some(password), cx);
            },
            Message::Disconnect(name) => {
                self.doing = "Disconnecting…";
                send(Command::Disconnect(name));
            }
            Message::Forget(ssid) if self.armed.as_ref() == Some(&ssid) => {
                (self.armed, self.doing) = (None, "Forgetting…");
                send(Command::Forget(ssid));
            }
            Message::Forget(ssid) => {
                self.armed = Some(ssid);
                self.arming += 1;
                let arming = self.arming;
                return Effect::task(Task::perform(async { tokio::time::sleep(CONFIRM).await }, move |()| Message::Expired(arming)));
            }
            Message::Expired(arming) => if arming == self.arming { self.armed = None },
            Message::ShowAll => self.all = true,
            Message::Hotspot(on) => {
                self.doing = if on { "Starting…" } else { "Stopping…" };
                send(Command::SetHotspot(on));
            }
            Message::Edit if self.draft.is_some() => { self.fold(); }
            Message::Edit => if let Some(hotspot) = cx.world.network.as_ref().and_then(|network| network.hotspot.as_ref()) {
                self.fold();
                let band = BANDS.iter().position(|band| *band == hotspot.band).unwrap_or(0);
                self.draft = Some(Draft { ssid: hotspot.ssid.clone(), password: hotspot.password.clone(), band, shown: false });
                return Effect::task(operation::focus(HOTSPOT_NAME));
            },
            Message::Save => if let Some(draft) = self.draft.take_if(|draft| hotspot_mistake(&draft.ssid, &draft.password).is_none()) {
                self.doing = "Applying…";
                send(Command::EditHotspot { ssid: draft.ssid, password: draft.password, band: BANDS[draft.band].into() });
            },
            Message::Cancel => { self.fold(); }
            edit => if let Some(draft) = &mut self.draft {
                match edit {
                    Message::HotspotName(name) => draft.ssid = name,
                    Message::HotspotPassword(password) => draft.password = password,
                    Message::HotspotBand(band) => draft.band = band.min(BANDS.len() - 1),
                    Message::HotspotReveal => draft.shown = !draft.shown,
                    Message::Copy => process::copy(draft.password.clone(), true),
                    _ => {}
                }
            },
        }
        Effect::none()
    }

    fn opened(&mut self, cx: Cx<'_>) -> Effect<Message> {
        self.error = cx.world.network.as_ref().and_then(|network| network.error.clone());
        cx.services.network.send(Command::Watch(true));
        Effect::none()
    }

    fn closed(&mut self, cx: Cx<'_>) {
        *self = Self { arming: self.arming, ..Self::default() };
        cx.services.network.send(Command::Watch(false));
    }

    fn changed(&mut self, update: &Update, _cx: Cx<'_>) -> Effect<Message> {
        let Update::Network(Some(network)) = update else { return Effect::none() };
        if network.busy.is_none() {
            self.doing = "";
        }
        if network.error == self.error {
            return Effect::none();
        }
        self.error.clone_from(&network.error);
        match &network.error {
            Some((ssid, why)) if why == WRONG_PASSWORD => Effect::task(self.ask(ssid.clone())),
            _ => Effect::none(),
        }
    }

    fn key(&mut self, key: &Key, _modifiers: Modifiers, _cx: Cx<'_>) -> Option<Effect<Message>> {
        (*key == Key::Named(Named::Escape) && self.fold()).then(Effect::none)
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let Some(network) = &cx.world.network else {
            return heading("Wi-Fi", Some(small("…", t)), t);
        };
        let hotspot_on = network.hotspot.as_ref().is_some_and(|hotspot| hotspot.active);
        let route = cx.world.route.as_ref().filter(|route| route.kind != Link::Offline);
        let mut groups = column![].spacing(8);
        if let Some(route) = route {
            groups = groups.push(self.in_use(route, network, t));
        }

        let busy = network.busy.as_deref();
        let on = network.wifi.as_ref().is_some_and(|wifi| wifi.enabled);
        let power = switch(on, (network.wifi.is_some() && busy != Some("wifi")).then_some(Message::Wifi(!on)), t);
        let mut wifi = column![heading("Wi-Fi", Some(power), t)].push(failed(network, "wifi", 0.0, t)).spacing(2);
        wifi = match &network.wifi {
            None => wifi.push(note("No Wi-Fi adapter. If it is a USB one, plug it in", t.muted, t)),
            Some(wifi_off) if !wifi_off.enabled => wifi.push(note("Turn it on to see the networks nearby", t.muted, t)),
            Some(_) if hotspot_on => wifi.push(note("The adapter is busy with the hotspot. Turn that off to join a network", t.muted, t)),
            Some(state) => {
                let above = |station: &Station| station.active && route.is_some_and(|route| route.kind == Link::Wifi);
                let listed: Vec<_> = state.stations.iter().filter(|station| !above(station)).collect();
                let asked = |station: &Station| self.asking.as_ref() == Some(&station.ssid);
                for (index, station) in listed.iter().enumerate() {
                    if self.all || index < FEW || asked(station) || busy == Some(&station.ssid) {
                        wifi = wifi.push(self.station(station, network, None, t));
                    }
                }
                // what is being asked or told about stays, even if the last scan did not find it
                let lost = [self.asking.as_ref(), network.error.as_ref().map(|(about, _)| about)].into_iter().flatten()
                    .find(|name| !["wifi", "hotspot"].contains(&name.as_str()) && !state.stations.iter().any(|station| station.ssid == **name) && !network.cables.iter().any(|cable| cable.interface == **name));
                if let Some(ssid) = lost {
                    wifi = wifi.push(self.station(&Station { ssid: ssid.clone(), signal: 0, secure: true, saved: false, active: false }, network, None, t));
                }
                if listed.len() > FEW && !self.all {
                    let more = button(format!("Show all {}", listed.len()), Kind::Quiet, t).on_press(Message::ShowAll);
                    wifi.push(container(more).padding(Padding::ZERO.left(INDENT + 10.0 - 14.0))) // its own padding is 14
                } else if listed.is_empty() && lost.is_none() {
                    let words = match (state.scanning, state.stations.is_empty()) {
                        (true, _) => "Looking for networks…",
                        (false, true) => "No networks found. Move closer to one",
                        (false, false) => "No other networks nearby",
                    };
                    wifi.push(note(words, t.muted, t))
                } else {
                    wifi
                }
            }
        };
        groups = groups.push(block(wifi, t));

        if let Some(hotspot) = &network.hotspot {
            groups = groups.push(block(self.hotspot(hotspot, network, t), t));
        }
        let cables: Vec<_> = network.cables.iter().filter(|cable| route.is_none_or(|route| route.interface != cable.interface)).collect();
        if !cables.is_empty() {
            groups = groups.push(block(column(cables.into_iter().map(|cable| self.cable(cable, network, None, t))).spacing(2), t));
        }
        groups.into()
    }
}

/// The address and the traffic of the link in use.
struct Usage<'a> {
    address: &'a str,
    traffic: Option<(u64, u64)>,
}

impl Usage<'_> {
    fn view<'a>(&self, t: &Tokens) -> Element<'a, Message> {
        let line = |arrow: &str, bytes: Option<u64>| {
            let rate = bytes.map_or("…".into(), rate);
            row![digits(rate, size::SMALL, Weight::Normal, t.muted, t), label(arrow, size::SMALL, Weight::Normal, t.faint, t)].spacing(4)
        };
        column![line("↓", self.traffic.map(|traffic| traffic.0)), line("↑", self.traffic.map(|traffic| traffic.1))].spacing(1).align_x(End).into()
    }
}

impl Network {
    /// The first row: what carries the traffic now.
    fn in_use<'a>(&'a self, route: &Route, network: &'a service::Network, t: &Tokens) -> Element<'a, Message> {
        let usage = Usage { address: network.address.as_deref().unwrap_or("…"), traffic: network.traffic };
        let station = network.wifi.as_ref().and_then(|wifi| wifi.stations.iter().find(|station| station.active));
        match (route.kind, station, network.cables.iter().find(|cable| cable.interface == route.interface)) {
            (Link::Wifi, Some(station), _) => self.station(station, network, Some(usage), t),
            (Link::Ethernet, _, Some(cable)) if !route.hotspot => self.cable(cable, network, Some(usage), t),
            (kind, ..) => {
                let (icon, title) = match kind {
                    _ if route.hotspot => ("󰏲", "iPhone"),
                    Link::Bluetooth => ("󰂯", "Bluetooth"),
                    Link::Wifi => ("󰤨", "Wi-Fi"),
                    _ => ("󰈀", "Ethernet"),
                };
                list_row(glyph(icon, 18.0, 24.0, t.focus, t), title, Some(usage.address.to_owned()), Some(usage.view(t)), true, t).into()
            }
        }
    }

    fn station<'a>(&'a self, station: &Station, network: &'a service::Network, usage: Option<Usage<'_>>, t: &Tokens) -> Element<'a, Message> {
        let ssid = &station.ssid;
        let asking = self.asking.as_ref() == Some(ssid);
        let busy = network.busy.as_ref() == Some(ssid);
        let action = |icon: &str, words: &str, message| hint(icon_button(icon, false, t).on_press(message), words, t);
        let end: Element<'a, Message> = if busy {
            let doing = if self.doing.is_empty() { "Connecting…" } else { self.doing };
            let cancel = (doing == "Connecting…").then(|| action("󰅖", "Cancel", Message::Disconnect(ssid.clone())));
            row![small(doing, t)].push(cancel).spacing(4).align_y(Center).into()
        } else if self.armed.as_ref() == Some(ssid) {
            button("Forget?", Kind::Danger, t).on_press(Message::Forget(ssid.clone())).into()
        } else {
            let traffic = usage.as_ref().map(|usage| container(usage.view(t)).padding(Padding::ZERO.right(8)));
            let disconnect = station.active.then(|| action("\u{F0338}", "Disconnect", Message::Disconnect(ssid.clone())));
            let last = if station.saved {
                action("\u{F09E7}", "Forget this network", Message::Forget(ssid.clone()))
            } else {
                // in the column of the buttons
                glyph(if station.secure { "󰌾" } else { "" }, 14.0, 32.0, t.faint, t)
            };
            row![].push(traffic).push(disconnect).push(last).align_y(Center).into()
        };
        let detail = match &usage {
            Some(usage) => Some(usage.address.to_owned()),
            None => station.active.then(|| "Connected".to_owned()),
        };
        let icon = glyph(signal_icon(station.signal), 18.0, 24.0, if station.active { t.focus } else { t.icon }, t);
        // as high as the buttons, so a row keeps its height when they give way to words
        let mut line = list_row(icon, ssid, detail, Some(container(end).center_y(32).into()), station.active || asking, t).padding([5, 10]);
        if !station.active && !busy {
            line = line.on_press(Message::Join { ssid: ssid.clone(), ask: station.secure && !station.saved || asking });
        }
        let below = if asking { Some(self.password(network, t)) } else { failed(network, ssid, INDENT, t) };
        column![line].push(below).spacing(4).into()
    }

    fn password<'a>(&'a self, network: &'a service::Network, t: &Tokens) -> Element<'a, Message> {
        let wrong = network.error.as_ref().is_some_and(|(about, why)| self.asking.as_ref() == Some(about) && why == WRONG_PASSWORD);
        let mut join = button("Join", Kind::Primary, t);
        if !self.password.is_empty() {
            join = join.on_press(Message::Submit);
        }
        let mut field = text_field("Password", &self.password, PASSWORD, Message::Password, t).invalid(wrong && self.password.is_empty()).on_submit(Message::Submit);
        if !self.shown {
            field = field.secure();
        }
        column![row![Element::from(field), reveal(self.shown, Message::Reveal, t)].spacing(4).align_y(Center).padding([0, 10])]
            .push(wrong.then(|| note("Wrong password. Type it again", t.critical, t)))
            .push(buttons(join, t)).spacing(8).padding(Padding::ZERO.top(4).bottom(8)).into()
    }

    fn hotspot<'a>(&'a self, hotspot: &'a Hotspot, network: &'a service::Network, t: &Tokens) -> Element<'a, Message> {
        let busy = network.busy.as_deref() == Some("hotspot");
        let detail = if busy && !self.doing.is_empty() { self.doing.to_owned() } else if hotspot.active { format!("{} · {}", hotspot.ssid, hotspot.band) } else { hotspot.ssid.clone() };
        // on its way it already stands where it is going
        let on = if busy && self.doing == "Starting…" { true } else if busy && self.doing == "Stopping…" { false } else { hotspot.active };
        let toggle = switch(on, (!busy).then_some(Message::Hotspot(!hotspot.active)), t);
        let chevron = glyph(if self.draft.is_some() { "󰅃" } else { "󰅀" }, 16.0, 20.0, t.faint, t);
        let icon = glyph("󰀃", 18.0, 24.0, if hotspot.active { t.focus } else { t.icon }, t);
        let line = list_row(icon, "Hotspot", Some(detail), Some(row![chevron, toggle].spacing(8).align_y(Center).into()), hotspot.active, t).padding([5, 10]).on_press(Message::Edit);
        let form = self.draft.as_ref().map(|draft| form(draft, hotspot, busy, t));
        column![line].push(failed(network, "hotspot", INDENT, t)).push(form).spacing(4).into()
    }

    fn cable<'a>(&'a self, cable: &'a Cable, network: &'a service::Network, usage: Option<Usage<'_>>, t: &Tokens) -> Element<'a, Message> {
        let name = &cable.interface;
        let busy = network.busy.as_ref() == Some(name);
        let detail = match &usage {
            _ if busy && !self.doing.is_empty() => self.doing,
            Some(usage) => usage.address,
            None if cable.connected => "Connected",
            None if cable.plugged => "Not connected",
            None => "Cable unplugged",
        };
        let title = if network.cables.len() > 1 { format!("Ethernet ({name})") } else { "Ethernet".to_owned() };
        let traffic = usage.as_ref().map(|usage| container(usage.view(t)).padding(Padding::ZERO.right(8)));
        let disconnect = (cable.connected && !busy).then(|| hint(icon_button("\u{F0338}", false, t).on_press(Message::Disconnect(name.clone())), "Disconnect", t));
        let end = container(row![].push(traffic).push(disconnect).align_y(Center)).center_y(32);
        let icon = glyph("󰈀", 18.0, 24.0, if cable.connected { t.focus } else { t.icon }, t);
        let mut line = list_row(icon, title, Some(detail.to_owned()), Some(end.into()), cable.connected, t).padding([5, 10]);
        if cable.plugged && !cable.connected && !busy {
            line = line.on_press(Message::Join { ssid: name.clone(), ask: false });
        }
        column![line].push(failed(network, name, INDENT, t)).spacing(4).into()
    }
}

fn form<'a>(draft: &'a Draft, hotspot: &Hotspot, busy: bool, t: &Tokens) -> Element<'a, Message> {
    let mistake = hotspot_mistake(&draft.ssid, &draft.password);
    let about_name = mistake.is_some_and(|mistake| mistake.contains("name"));
    let changed = (draft.ssid.trim(), &draft.password, BANDS[draft.band]) != (&hotspot.ssid, &hotspot.password, &hotspot.band);
    let mut save = button("Save", Kind::Primary, t);
    if mistake.is_none() && changed && !busy {
        save = save.on_press(Message::Save);
    }
    let words = match mistake {
        Some(mistake) => Some(note(mistake, t.critical, t)),
        None if changed && hotspot.active => Some(note("Devices on it will have to join again", t.muted, t)),
        None => None,
    };
    let named = |name: &str, field| column![small(name, t), field].spacing(4);
    let name = text_field("Network name", &draft.ssid, HOTSPOT_NAME, Message::HotspotName, t).invalid(about_name).on_submit(Message::Save);
    let mut password = text_field("At least 8 characters", &draft.password, HOTSPOT_PASSWORD, Message::HotspotPassword, t).invalid(mistake.is_some() && !about_name).on_submit(Message::Save);
    if !draft.shown {
        password = password.secure();
    }
    let copy = hint(icon_button("󰆏", false, t).on_press(Message::Copy), "Copy the password", t);
    let password = row![Element::from(password), reveal(draft.shown, Message::HotspotReveal, t), copy].spacing(4).align_y(Center);
    let fields: Column<'a, Message> = column![named("Name", name.into()), named("Password", password.into()), named("Band", segmented(&BANDS, draft.band, Message::HotspotBand, t))];
    column![fields.spacing(12).padding([0, 10])].push(words).push(buttons(save, t)).spacing(8).padding(Padding::ZERO.top(4).bottom(8)).into()
}

/// "Cancel" and the one that goes on, at the right.
fn buttons<'a>(main: shell_ui::Pressable<'a, Message>, t: &Tokens) -> Element<'a, Message> {
    row![space().width(Fill), button("Cancel", Kind::Plain, t).on_press(Message::Cancel), main].spacing(8).padding([0, 10]).into()
}

fn reveal<'a>(shown: bool, message: Message, t: &Tokens) -> Element<'a, Message> {
    let (icon, words) = if shown { ("󰈉", "Hide the password") } else { ("󰈈", "Show the password") };
    hint(icon_button(icon, false, t).on_press(message), words, t)
}

fn small<'a>(words: &str, t: &Tokens) -> Element<'a, Message> {
    label(words, size::SMALL, Weight::Normal, t.muted, t)
}

/// Why the last command about `about` failed: nearer to its row than to the next one.
fn failed<'a>(network: &service::Network, about: &str, indent: f32, t: &Tokens) -> Option<Element<'a, Message>> {
    let (_, why) = network.error.as_ref().filter(|(name, _)| name == about)?;
    Some(container(note(why, t.critical, t)).padding(Padding { left: indent, bottom: 8.0, ..Padding::ZERO }).into())
}

fn signal_icon(percent: u32) -> &'static str {
    match percent {
        0..30 => "󰤟",
        30..55 => "󰤢",
        55..80 => "󰤥",
        _ => "󰤨",
    }
}

/// Bytes a second, in the units the bar and the monitor count in.
fn rate(bytes: u64) -> String {
    let kib = bytes as f64 / 1024.0;
    match kib {
        ..1000.0 => format!("{kib:.0} KB/s"),
        ..10_240.0 => format!("{:.1} MB/s", kib / 1024.0),
        _ => format!("{:.0} MB/s", kib / 1024.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Bench, bench, shot};
    use iced_test::{Simulator, selector::id, simulator};
    use tokio::sync::mpsc::UnboundedReceiver;

    fn harness() -> (Bench, UnboundedReceiver<Command>) {
        let mut bench = bench();
        let (service, commands) = service::mock();
        bench.services.network = service;
        (bench, commands)
    }

    fn act(section: &mut Network, bench: &Bench, act: impl FnOnce(&mut Simulator<'_, Message>)) {
        let mut ui = simulator(section.view(bench.cx()));
        act(&mut ui);
        for message in ui.into_messages().collect::<Vec<_>>() {
            let _ = section.update(message, bench.cx());
        }
    }

    fn click(section: &mut Network, bench: &Bench, what: &str) {
        act(section, bench, |ui| { ui.click(what).unwrap_or_else(|_| panic!("{what}")); });
    }

    fn state(bench: &mut Bench) -> &mut service::Network {
        bench.world.network.as_mut().unwrap()
    }

    fn told(section: &mut Network, bench: &Bench) {
        let _ = section.changed(&Update::Network(bench.world.network.clone()), bench.cx());
    }

    fn connect(ssid: &str, password: Option<&str>) -> Option<Command> {
        Some(Command::Connect { ssid: ssid.into(), password: password.map(Into::into) })
    }

    #[test]
    fn joining() {
        let (mut bench, mut commands) = harness();
        let mut section = Network::default();
        let _ = section.opened(bench.cx());
        assert_eq!(commands.try_recv().ok(), Some(Command::Watch(true)));
        for name in ["Home", "Cafe"] {
            click(&mut section, &bench, name);
            assert_eq!(commands.try_recv().ok(), connect(name, None));
        }
        click(&mut section, &bench, "Guest");
        assert!(section.asking.as_deref() == Some("Guest") && commands.try_recv().is_err());
        click(&mut section, &bench, "Join"); // nothing typed yet
        assert!(commands.try_recv().is_err());
        act(&mut section, &bench, |ui| {
            ui.click(id(PASSWORD)).unwrap();
            ui.typewrite("s");
        });
        act(&mut section, &bench, |ui| {
            ui.click(id(PASSWORD)).unwrap();
            ui.tap_key(Named::Enter);
        });
        assert_eq!(commands.try_recv().ok(), connect("Guest", Some("s")));
        assert!(section.password.is_empty() && section.asking.is_none());

        state(&mut bench).busy = Some("Guest".into());
        told(&mut section, &bench);
        simulator(section.view(bench.cx())).find("Connecting…").unwrap();
        (state(&mut bench).busy, state(&mut bench).error) = (None, Some(("Guest".into(), WRONG_PASSWORD.into())));
        told(&mut section, &bench);
        assert_eq!(section.asking.as_deref(), Some("Guest"), "asked again");
        simulator(section.view(bench.cx())).find("Wrong password. Type it again").unwrap();
        let escape = |section: &mut Network| section.key(&Key::Named(Named::Escape), Modifiers::empty(), bench.cx()).is_some();
        assert!(escape(&mut section) && !escape(&mut section), "the second one goes back");
        told(&mut section, &bench);
        assert!(section.asking.is_none(), "an old error does not open it again");
        section.closed(bench.cx());
        assert_eq!(commands.try_recv().ok(), Some(Command::Watch(false)));
    }

    #[test]
    fn forgetting_asks_first() {
        let (bench, mut commands) = harness();
        let mut section = Network::default();
        let _ = section.update(Message::Forget("Home".into()), bench.cx());
        let _ = section.update(Message::Expired(0), bench.cx()); // the timer of an earlier one
        assert!(section.armed.is_some() && commands.try_recv().is_err());
        click(&mut section, &bench, "Forget?");
        assert_eq!(commands.try_recv().ok(), Some(Command::Forget("Home".into())));
    }

    #[test]
    fn hotspot_settings() {
        let (bench, mut commands) = harness();
        let mut section = Network::default();
        click(&mut section, &bench, "Hotspot");
        click(&mut section, &bench, "Save"); // nothing changed
        click(&mut section, &bench, "5 GHz");
        let _ = section.update(Message::HotspotPassword("short".into()), bench.cx());
        click(&mut section, &bench, "Save");
        assert!(section.draft.is_some() && commands.try_recv().is_err());
        let _ = section.update(Message::HotspotPassword("long enough".into()), bench.cx());
        click(&mut section, &bench, "Save");
        assert_eq!(commands.try_recv().ok(), Some(Command::EditHotspot { ssid: "Studio-AP".into(), password: "long enough".into(), band: "5 GHz".into() }));
        assert!(section.draft.is_none());
    }

    #[test]
    fn rates() {
        assert_eq!([0, 245_760, 1_047_552, 1_258_291, 50 << 20].map(rate), ["0 KB/s", "240 KB/s", "1.0 MB/s", "1.2 MB/s", "50 MB/s"]);
    }

    #[test]
    fn shots() {
        let draw = |name: &str, height: f32, section: &Network, bench: &Bench| {
            let view = container(section.view(bench.cx())).width(super::super::WIDTH - 24.0);
            shot(name, (432.0, height), shell_ui::panel(view, shell_ui::theme::PANEL, 12.0, &bench.tokens));
        };
        let mut bench = bench();
        let mut section = Network::default();
        draw("network", 500.0, &section, &bench);
        section.asking = Some("Guest".into());
        section.armed = Some("Home".into());
        draw("network-asks", 600.0, &section, &bench);
        state(&mut bench).error = Some(("Guest".into(), WRONG_PASSWORD.into()));
        section.armed = None;
        draw("network-wrong", 620.0, &section, &bench);

        let mut section = Network::default();
        let _ = section.update(Message::Edit, bench.cx());
        section.draft.as_mut().unwrap().password = "short".into();
        state(&mut bench).error = Some(("Home".into(), "It gave no address. Try again, or restart the router".into()));
        draw("network-hotspot", 780.0, &section, &bench);

        let mut section = Network { doing: "Connecting…", ..Network::default() };
        let network = state(&mut bench);
        (network.busy, network.error, network.traffic) = (Some("Guest".into()), None, None);
        let stations = &mut network.wifi.as_mut().unwrap().stations;
        stations[0].ssid = "A network with a very long name indeed".into();
        stations[1].ssid = "Another name of 32 bytes, it is ".into();
        for index in 0..5 {
            stations.push(Station { ssid: format!("Neighbour {index}"), signal: 15 * index, secure: index % 2 == 0, saved: false, active: false });
        }
        network.cables.push(Cable { interface: "enp6s0".into(), connected: false, plugged: true });
        draw("network-busy", 660.0, &section, &bench);

        section.doing = "Starting…";
        let network = state(&mut bench);
        network.busy = Some("hotspot".into());
        network.cables = vec![Cable { interface: "eth0".into(), connected: true, plugged: true }];
        network.wifi.as_mut().unwrap().stations.clear();
        network.wifi.as_mut().unwrap().scanning = true;
        bench.world.route = Some(Route { interface: "eth0".into(), kind: Link::Ethernet, hotspot: false });
        draw("network-cable", 380.0, &section, &bench);
        let network = state(&mut bench);
        (network.busy, network.error) = (None, Some(("hotspot".into(), "Couldn't share the connection. Is dnsmasq installed?".into())));
        network.hotspot.as_mut().unwrap().active = true;
        draw("network-shares", 400.0, &section, &bench);
        let network = state(&mut bench);
        network.hotspot = None;
        network.wifi.as_mut().unwrap().enabled = false;
        bench.world.route.as_mut().unwrap().kind = Link::Offline;
        draw("network-off", 220.0, &section, &bench);
        state(&mut bench).wifi = None;
        draw("network-absent", 220.0, &section, &bench);
        bench.world.network = None;
        draw("network-unknown", 140.0, &section, &bench);
    }
}
