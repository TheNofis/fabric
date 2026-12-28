//! The first page: switches, amounts, what plays.

use super::{Section, brightness_icon, volume_icon};
use crate::feature::{Action, Cx, Effect, Feature, Page};
use iced::{Alignment::Center, Color, Element, Length::Fill, Task, font::Weight, widget::{column, container, row}};
use shell_core::{Update, services::{audio, bluetooth, display, mirror::{self, Mirror}, network, notifications, phone::{self, Link}, player::{self, Track}, route}};
use shell_ui::{Cover, Slider, Tokens, block, digits, glyph, hint, icon_button, label, line, line_end, note, picture, pressable, pressable::Look, separator, slider, theme::{BLOCK, CONTROL, size}};
use std::path::PathBuf;

const GAP: f32 = 8.0;
const COVER: f32 = 48.0;

#[derive(Default)]
pub struct Home {
    /// The file `cover` was made from, or will be.
    art: Option<PathBuf>,
    cover: Option<Cover>,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// Taken by the control center itself.
    Open(Section),
    OpenNotifications,
    Network(network::Command),
    Bluetooth(bluetooth::Command),
    Phone(phone::Command),
    Mirror(mirror::Command),
    Notifications(notifications::Command),
    Player(player::Command),
    Audio(audio::Command),
    Display(display::Command),
    Cover(PathBuf, Option<Cover>),
}

impl Feature for Home {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        let services = cx.services;
        match message {
            Message::Open(_) => {}
            Message::OpenNotifications => return Action::Open(Page::Notifications).into(),
            Message::Network(command) => services.network.send(command),
            Message::Bluetooth(command) => services.bluetooth.send(command),
            Message::Phone(command) => services.phone.send(command),
            Message::Mirror(command) => services.mirror.send(command),
            Message::Notifications(command) => services.notifications.send(command),
            Message::Player(command) => services.player.send(command),
            Message::Audio(command) => services.audio.send(command),
            Message::Display(command) => services.display.send(command),
            Message::Cover(path, cover) => if self.art.as_ref() == Some(&path) { self.cover = cover },
        }
        Effect::none()
    }

    fn opened(&mut self, cx: Cx<'_>) -> Effect<Message> {
        self.follow_art(cx)
    }

    fn changed(&mut self, update: &Update, cx: Cx<'_>) -> Effect<Message> {
        if matches!(update, Update::Player(_)) && cx.open.page == Some(Page::Control) { self.follow_art(cx) } else { Effect::none() }
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let track = cx.world.player.as_ref().and_then(|player| player.track.as_ref());
        let pair = |left, right| row![left, right].spacing(GAP);
        column![]
            .push(pair(wifi(cx), bluetooth(cx)))
            .push(pair(phone(cx), mirror(cx)))
            .extend(failures(cx).into_iter().map(|words| note(words, cx.tokens.critical, cx.tokens)))
            .push(track.map(|track| self.playing(track, cx.tokens)))
            .push(amounts(cx))
            .push(focus(cx))
            .spacing(GAP).into()
    }
}

impl Home {
    /// The old cover stays until the new one is ready: no flash of an empty card between two tracks.
    fn follow_art(&mut self, cx: Cx<'_>) -> Effect<Message> {
        let art = cx.world.player.as_ref().and_then(|player| player.track.as_ref()?.art.clone());
        if art == self.art {
            return Effect::none();
        }
        self.art.clone_from(&art);
        let Some(path) = art else {
            self.cover = None;
            return Effect::none();
        };
        let file = path.clone();
        let load = async move { tokio::task::spawn_blocking(move || Cover::load(&file, COVER)).await.ok().flatten() };
        Effect::task(Task::perform(load, move |cover| Message::Cover(path.clone(), cover)))
    }

    fn playing<'a>(&'a self, track: &'a Track, t: &Tokens) -> Element<'a, Message> {
        let art = match &self.cover {
            Some(cover) => picture(cover.picture.clone(), COVER, CONTROL),
            None => container(glyph("󰝚", 22.0, 22.0, t.muted, t)).center(COVER).style({
                let fill = t.hover;
                move |_| container::Style { background: Some(fill.into()), border: iced::Border { radius: CONTROL.into(), ..Default::default() }, ..Default::default() }
            }).into(),
        };
        let by = [&*track.artist, &*track.source].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" · ");
        let words = column![line(&track.title, size::BODY, Weight::Semibold, t.fg, t), line(by, size::SMALL, Weight::Normal, t.muted, t)].spacing(2).width(Fill);
        let button = |icon, words, command| hint(icon_button(icon, false, t).on_press(Message::Player(command)), words, t);
        let (icon, does) = if track.playing { ("󰏤", "Pause") } else { ("󰐊", "Play") };
        let buttons = row![button("󰒮", "Previous", player::Command::Previous), button(icon, does, player::Command::PlayPause), button("󰒭", "Next", player::Command::Next)];
        block(row![art, words, buttons].spacing(12).align_y(Center), t)
    }
}

/// The disc switches, the rest opens the section. Without `section` the whole tile switches.
struct Tile<'a> {
    icon: &'a str,
    title: &'a str,
    detail: String,
    tone: Color,
    on: bool,
    /// `None`: nothing to switch, or a change is on its way.
    switch: Option<Message>,
    section: Option<Message>,
    hint: &'a str,
    /// Across the panel: room to show that it opens.
    wide: bool,
}

impl<'a> Tile<'a> {
    fn view(self, t: &Tokens) -> Element<'a, Message> {
        let disc_look = if self.on { Look { rest: t.accent, hover: t.accent_fill_hover, pressed: t.accent_fill_active, radius: 999.0 } } else { Look { rest: t.track, hover: t.track.scale_alpha(1.6), pressed: t.pressed, radius: 999.0 } };
        let color = if self.on { t.ink } else if self.switch.is_some() { t.icon } else { t.faint };
        let disc = pressable(container(glyph(self.icon, 17.0, 20.0, color, t)).center(32), disc_look, t);
        let words = column![line(self.title, size::BODY, Weight::Semibold, t.fg, t), line(self.detail, size::SMALL, Weight::Normal, self.tone, t)].spacing(2).width(Fill);
        let (disc, press, chevron) = match self.section {
            Some(section) => (match self.switch { Some(switch) => disc.on_press(switch), None => disc }, Some(section), self.wide.then(|| glyph("󰅂", 16.0, 16.0, t.muted, t))),
            None => (disc, self.switch, None),
        };
        let content = row![hint(disc, self.hint, t), words].push(chevron).spacing(10).align_y(Center);
        let tile = pressable(container(content).width(Fill), Look::card(t, BLOCK), t).padding([11, 12]);
        match press { Some(message) => tile.on_press(message), None => tile }.into()
    }
}

fn wifi<'a>(cx: Cx<'a>) -> Element<'a, Message> {
    let (t, section) = (cx.tokens, Some(Message::Open(Section::Network)));
    let tile = |icon, title, detail: &str, on, switch, hint| Tile { icon, title, detail: detail.into(), tone: t.muted, on, switch, section: section.clone(), hint, wide: false }.view(t);
    let Some(network) = &cx.world.network else { return tile("󰖩", "Wi-Fi", "…", false, None, "Wi-Fi") };
    let Some(wifi) = &network.wifi else {
        // no adapter: the tile tells about the cable or the phone instead
        let route = cx.world.route.as_ref();
        let (icon, title) = match route.map(|route| (route.kind, route.hotspot)) {
            Some((_, true)) => ("\u{F0002}", "iPhone"),
            Some((route::Kind::Bluetooth, _)) => ("󰂯", "Bluetooth"),
            _ => ("󰈀", "Ethernet"),
        };
        let online = route.is_some_and(|route| route.kind != route::Kind::Offline);
        return tile(icon, title, if online { "Connected" } else { "Not connected" }, online, None, title);
    };
    let switch = network.busy.is_none().then_some(Message::Network(network::Command::SetWifi(!wifi.enabled)));
    let does = if wifi.enabled { "Turn Wi-Fi off" } else { "Turn Wi-Fi on" };
    if let Some(hotspot) = network.hotspot.as_ref().filter(|hotspot| hotspot.active) {
        return tile("󰀃", "Hotspot", &hotspot.ssid, true, switch, "Turn Wi-Fi off, stops the hotspot");
    }
    let icon = if wifi.enabled { "󰖩" } else { "󰖪" };
    let detail = match (&network.busy, wifi.stations.iter().find(|station| station.active)) {
        (Some(what), _) if what == "wifi" => if wifi.enabled { "Turning off…" } else { "Turning on…" },
        _ if !wifi.enabled => "Off",
        (_, Some(station)) => &station.ssid,
        (Some(what), None) if what != "hotspot" => "Connecting…",
        _ => "Not connected",
    };
    tile(icon, "Wi-Fi", detail, wifi.enabled, switch, does)
}

fn bluetooth<'a>(cx: Cx<'a>) -> Element<'a, Message> {
    let radio = cx.world.bluetooth.as_ref();
    let on = radio.is_some_and(|radio| radio.powered);
    let connected: Vec<_> = radio.iter().filter(|_| on).flat_map(|radio| &radio.devices).filter(|device| device.connected).collect();
    let detail = match (radio, &connected[..]) {
        (None, _) => "…".into(),
        (Some(radio), _) if !radio.present => "No adapter".into(),
        (_, [device]) => device.name.clone(),
        (_, []) => if on { "On" } else { "Off" }.into(),
        (_, devices) => format!("{} devices", devices.len()),
    };
    Tile {
        icon: if !connected.is_empty() { "󰂱" } else if on || radio.is_none() { "󰂯" } else { "󰂲" }, title: "Bluetooth", detail, tone: cx.tokens.muted, on,
        switch: radio.filter(|radio| radio.present).map(|_| Message::Bluetooth(bluetooth::Command::SetPower(!on))),
        section: Some(Message::Open(Section::Bluetooth)), hint: if on { "Turn Bluetooth off" } else { "Turn Bluetooth on" }, wide: false,
    }.view(cx.tokens)
}

fn phone<'a>(cx: Cx<'a>) -> Element<'a, Message> {
    let t = cx.tokens;
    let phone = cx.world.phone.as_ref();
    let link = phone.map_or(Link::Away, |phone| phone.link);
    let status = match link {
        _ if phone.is_none() => "…",
        Link::Away => "Unavailable",
        Link::Off => "Off",
        Link::Connecting => "Connecting…",
        Link::Connected if phone.is_some_and(|phone| phone.streaming) => "Playing",
        Link::Connected => "Connected",
    };
    let battery = phone.and_then(|phone| phone.battery).filter(|_| link == Link::Connected);
    let on = matches!(link, Link::Connecting | Link::Connected);
    Tile {
        icon: if on || phone.is_none() { "󰄜" } else { "󰥐" }, title: "iPhone", on,
        detail: battery.map_or(status.into(), |battery| format!("{battery}% · {status}")),
        tone: match battery { Some(0..=10) => t.critical, Some(11..=20) => t.warning, _ => t.muted },
        switch: (link != Link::Away).then_some(Message::Phone(phone::Command::SetEnabled(!on))),
        section: Some(Message::Open(Section::Phone)),
        hint: match link { Link::Away => "The phone service is not running", Link::Off => "Connect the iPhone", _ => "Disconnect the iPhone" }, wide: false,
    }.view(t)
}

fn mirror<'a>(cx: Cx<'a>) -> Element<'a, Message> {
    let t = cx.tokens;
    let state = cx.world.mirror.as_ref();
    let (icon, detail, on) = match state {
        None => ("󰄘", "…", false),
        Some(Mirror::Off) => ("󰄘", "Off", false),
        Some(Mirror::Waiting(name)) => ("󰄘", &**name, true),
        Some(Mirror::Connected(device)) => ("󰄙", &**device, true),
        Some(Mirror::Failed(_)) => ("󰞊", "Failed", false),
    };
    Tile {
        icon, title: "Mirroring", detail: if matches!(state, Some(Mirror::Waiting(_))) { format!("Visible as {detail}") } else { detail.into() },
        tone: if matches!(state, Some(Mirror::Failed(_))) { t.critical } else { t.muted }, on,
        switch: state.map(|_| Message::Mirror(mirror::Command::Toggle)), section: None,
        hint: match state { Some(Mirror::Failed(_)) => "Dismiss", _ if on => "Stop mirroring", _ => "Show the screen of an iPhone, iPad or Mac here" }, wide: false,
    }.view(t)
}

fn focus<'a>(cx: Cx<'a>) -> Element<'a, Message> {
    let state = cx.world.notifications.as_ref();
    let on = state.is_some_and(|state| state.focus);
    let detail = state.map_or("…".into(), |state| {
        let inbox = match &state.history[..] {
            [] => "No notifications".into(),
            [one] => format!("1 notification from {}", one.app),
            [last, ..] => format!("{} notifications, the last from {}", state.history.len(), last.app),
        };
        format!("{} · {inbox}", if on { "On" } else { "Off" })
    });
    Tile {
        icon: "󰤄", title: "Focus", detail, tone: cx.tokens.muted, on,
        switch: state.map(|_| Message::Notifications(notifications::Command::SetFocus(!on))), section: Some(Message::OpenNotifications),
        hint: if on { "Show notifications again" } else { "Silence notifications" }, wide: true,
    }.view(cx.tokens)
}

/// What a switch on this page could not do. Other failures are told in the sections, beside what failed.
fn failures(cx: Cx<'_>) -> Vec<String> {
    let world = cx.world;
    let mut failures = Vec::new();
    let mut add = |name: &str, why: Option<&String>| failures.extend(why.map(|why| format!("{name}: {why}")));
    add("Wi-Fi", world.network.as_ref().and_then(|network| network.error.as_ref()).filter(|(what, _)| what == "wifi").map(|(_, why)| why));
    add("Bluetooth", world.bluetooth.as_ref().and_then(|radio| radio.error.as_ref()).filter(|(address, _)| address.is_empty()).map(|(_, why)| why));
    add("iPhone", world.phone.as_ref().and_then(|phone| phone.error.as_ref()));
    add("Mirroring", match &world.mirror { Some(Mirror::Failed(why)) => Some(why), _ => None });
    failures
}

/// What is set by hand, on one card.
fn amounts<'a>(cx: Cx<'a>) -> Element<'a, Message> {
    let brightness = brightness(cx).map(|amount| column![container(separator(cx.tokens)).padding([10, 0]), amount]);
    block(column![volume(cx)].push(brightness), cx.tokens)
}

fn volume<'a>(cx: Cx<'a>) -> Element<'a, Message> {
    let t = cx.tokens;
    let (level, muted) = cx.world.audio.map_or((None, false), |audio| (Some(audio.volume), audio.muted));
    let device = cx.world.sound.as_ref().map_or("…", |sound| sound.outputs.iter().find(|device| device.active).map_or("No output", |device| &device.name));
    let fill = if muted { t.faint } else if level > Some(100) { t.warning } else { t.accent };
    let slider = slider(level.unwrap_or(0) as f32 / super::sound::MAX, |share| Message::Audio(audio::Command::SetVolume(super::sound::percent(share))), t)
        .step(super::sound::STEP).mark(100.0 / super::sound::MAX).fill(fill);
    let value = level.map_or("…".into(), |level| if muted { "Muted".into() } else { format!("{level}%") });
    let mute = level.map(|_| (Message::Audio(audio::Command::ToggleMute), if muted { "Unmute" } else { "Mute" }));
    amount("Sound", device.into(), Section::Sound, slider, value, volume_icon(level.unwrap_or(100), muted), mute, t)
}

/// Nothing without a backlight.
fn brightness<'a>(cx: Cx<'a>) -> Option<Element<'a, Message>> {
    let (t, display) = (cx.tokens, cx.world.display.as_ref()?);
    let percent = display.brightness?;
    let detail = match &display.active {
        Some((name, true)) => format!("{name}, edited"),
        Some((name, false)) => name.clone(),
        None => "Custom".into(),
    };
    let slider = slider(percent as f32 / 100.0, |share| Message::Display(display::Command::SetBrightness((share * 100.0).round() as u32)), t);
    Some(amount("Display", detail, Section::Display, slider, format!("{percent}%"), brightness_icon(percent), None, t))
}

/// Its name opens the section, the slider sets it.
#[allow(clippy::too_many_arguments, reason = "two callers, side by side")]
fn amount<'a>(
    title: &'a str, detail: String, section: Section, slider: Slider<'a, Message>, value: String, icon: &'a str, press: Option<(Message, &'a str)>, t: &Tokens,
) -> Element<'a, Message> {
    let icon = container(glyph(icon, 18.0, 20.0, t.icon, t)).center(28);
    let icon = match press {
        Some((message, words)) => hint(pressable(icon, Look::quiet(t, 999.0), t).on_press(message), words, t),
        None => icon.into(),
    };
    let head = row![label(title, size::BODY, Weight::Semibold, t.fg, t), line_end(detail, size::SMALL, Weight::Normal, t.muted, t), glyph("󰅂", 16.0, 16.0, t.muted, t)].spacing(8).align_y(Center);
    // the row reaches past its words, so they start where the icon below does
    let head = pressable(head, Look::quiet(t, CONTROL), t).padding([5, 4]).on_press(Message::Open(section));
    let value = container(digits(value, size::BODY, Weight::Semibold, t.fg, t)).width(44).align_right(44);
    column![head, row![icon, Element::from(slider), value].spacing(8).align_y(Center)].spacing(2).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Bench, bench};
    use iced_test::simulator;

    impl Home {
        pub fn with_cover(bench: &Bench) -> Self {
            let art = bench.world.player.as_ref().and_then(|player| player.track.as_ref()?.art.clone());
            Self { cover: art.as_deref().and_then(|art| Cover::load(art, COVER)), art }
        }
    }

    /// Clicks a text of the page and hands its messages over.
    fn click(bench: &Bench, text: &str) {
        let mut home = Home::default();
        let mut ui = simulator(home.view(bench.cx()));
        ui.click(text).unwrap();
        let messages: Vec<_> = ui.into_messages().collect();
        assert_eq!(messages.len(), 1, "{text}: {messages:?}");
        for message in messages {
            let _ = home.update(message, bench.cx());
        }
    }

    #[test]
    fn discs_switch() {
        let mut bench = bench();
        let (network, mut network_commands) = network::mock();
        let (radio, mut radio_commands) = bluetooth::mock();
        let (phone, mut phone_commands) = phone::mock();
        let (mirror, mut mirror_commands) = mirror::mock();
        let (inbox, mut inbox_commands) = notifications::mock();
        let (audio, mut audio_commands) = audio::mock();
        (bench.services.network, bench.services.bluetooth, bench.services.phone) = (network, radio, phone);
        (bench.services.mirror, bench.services.notifications, bench.services.audio) = (mirror, inbox, audio);
        for icon in ["󰖩", "󰂱", "󰄜", "󰤄", "󰕾"] {
            click(&bench, icon);
        }
        click(&bench, "Mirroring"); // it has no section: the whole tile switches
        assert_eq!(network_commands.try_recv(), Ok(network::Command::SetWifi(false)));
        assert_eq!(radio_commands.try_recv(), Ok(bluetooth::Command::SetPower(false)));
        assert_eq!(phone_commands.try_recv(), Ok(phone::Command::SetEnabled(false)));
        assert_eq!(mirror_commands.try_recv(), Ok(mirror::Command::Toggle));
        assert_eq!(inbox_commands.try_recv(), Ok(notifications::Command::SetFocus(true)));
        assert_eq!(audio_commands.try_recv(), Ok(audio::Command::ToggleMute));

        // busy: its disc waits, a click on it falls through to the section
        bench.world.network.as_mut().unwrap().busy = Some("wifi".into());
        click(&bench, "󰖩");
        assert!(network_commands.try_recv().is_err());
    }

    #[test]
    fn a_late_cover_of_another_track_is_dropped() {
        let bench = bench();
        let mut home = Home { art: Some("/new".into()), cover: None };
        let late = Cover { picture: iced::widget::image::Handle::from_rgba(1, 1, vec![0; 4]) };
        let _ = home.update(Message::Cover("/old".into(), Some(late.clone())), bench.cx());
        assert!(home.cover.is_none());
        let _ = home.update(Message::Cover("/new".into(), Some(late)), bench.cx());
        assert!(home.cover.is_some());
        assert!(Cover::load("/no/such/file".as_ref(), COVER).is_none());
    }
}
