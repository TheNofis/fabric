//! The status bar, one per output: system, Claude, clock, workspaces, tray, layout, battery, the control center's and
//! the notifications' slots. A slot opens its panel; the open one stays lit.

use crate::{feature::{Action, Cx, Effect, Feature, Page}, icon};
use iced::{Alignment, Element, Length, Padding, alignment::Horizontal, font::Weight, widget::{container, row, stack}};
use shell_core::services::{audio, battery, claude::Severity, compositor, mirror::Mirror, phone::Link, route::Kind, tray};
use shell_ui::{Pressable, Tokens, digits, glide, glyph, island, label, pill, pressable, pressable::Look};

/// Every control of the bar is this high, with the same air around it in its island.
const SLOT: f32 = 28.0;
/// Slots are capsules in a capsule.
const ROUND: f32 = SLOT / 2.0;
/// Past this the temperature is an alert.
const HOT: u32 = 80;

#[derive(Default)]
pub struct Bar;

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Workspace(i32),
    Cycle(bool),
    Volume(bool),
    Mute,
    Tray(tray::Command),
    /// `at`: the slot's left edge.
    Toggle { page: Page, at: f32 },
}

impl Feature for Bar {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        let services = cx.services;
        match message {
            Message::Workspace(id) => services.compositor.send(compositor::Command::Focus(id)),
            Message::Cycle(up) => services.compositor.send(compositor::Command::Cycle(!up)),
            Message::Volume(up) => services.audio.send(audio::Command::Step(if up { 5 } else { -5 })),
            Message::Mute => services.audio.send(audio::Command::ToggleMute),
            Message::Tray(command) => services.tray.send(command),
            Message::Toggle { page, at } => return Action::Toggle { page, at: Some(at) }.into(),
        }
        Effect::none()
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let compact = cx.output.width < 1280;
        let side = if compact { 8.0 } else { 30.0 };
        let layers = stack![
            row![left(cx, compact), iced::widget::space::horizontal(), right(cx, compact)].width(Length::Fill),
            container(workspaces(cx, compact)).width(Length::Fill).align_x(Horizontal::Center),
        ];
        container(layers).padding(Padding { top: 8.0, right: side, bottom: 0.0, left: side }).into()
    }
}

fn spacing(compact: bool) -> f32 {
    if compact { 10.0 } else { 18.0 }
}

/// Room at a slot's sides, inside its hover shape.
fn inset(compact: bool) -> f32 {
    if compact { 5.0 } else { 9.0 }
}

/// A part of the bar that opens a panel.
fn slot<'a>(content: impl Into<Element<'a, Message>>, page: Page, cx: Cx<'a>, compact: bool) -> Pressable<'a, Message> {
    let t = cx.tokens;
    let open = cx.open.is(&page) && cx.open.output == cx.output.name;
    let look = Look { rest: if open { t.selected } else { iced::Color::TRANSPARENT }, ..Look::quiet(t, ROUND) };
    pressable(container(content).center_y(SLOT).padding([0.0, inset(compact)]), look, t).on_press_at(move |bounds| Message::Toggle { page: page.clone(), at: bounds.x })
}

/// An icon and a value beside it.
fn stat<'a>(icon: &'a str, value: Element<'a, Message>, color: iced::Color, t: &Tokens) -> Element<'a, Message> {
    row![glyph(icon, 18.0, 20.0, color, t), value].spacing(7).align_y(Alignment::Center).into()
}

fn left<'a>(cx: Cx<'a>, compact: bool) -> Element<'a, Message> {
    let t = cx.tokens;
    let value = |text: String, width: f32, color| container(digits(text, 13.0, Weight::Medium, color, t)).width(width).into();
    let system = cx.world.system;
    let hot = system.and_then(|s| s.temperature).is_some_and(|degrees| degrees >= HOT);
    let (icon, fg) = if hot { (t.critical, t.critical) } else { (t.muted, t.fg) };
    let shown = |number: Option<u32>, unit: &str| number.map_or("…".to_owned(), |n| format!("{n}{unit}"));
    let memory = system.map_or("…".to_owned(), |s| format!("{}.{}G", s.memory_used / 10, s.memory_used % 10));
    let mut parts = row![].spacing(spacing(compact)).align_y(Alignment::Center);
    // no sensor, no slot; before the first reading the slot keeps its place
    if system.is_none_or(|s| s.temperature.is_some()) {
        parts = parts.push(stat("󰔏", value(shown(system.and_then(|s| s.temperature), "°"), 32.0, fg), icon, t));
    }
    parts = parts
        .push(stat("󰓅", value(shown(system.map(|s| s.cpu), "%"), 40.0, t.fg), t.muted, t))
        .push(stat("󰍛", value(memory, 48.0, t.fg), t.muted, t));
    let mut slots = row![slot(parts, Page::Sysmon, cx, compact)].align_y(Alignment::Center);

    if let Some(session) = cx.world.claude.as_ref().and_then(|claude| claude.session) {
        // a window that is over is empty until the next poll
        let percent = if jiff::Timestamp::now() >= session.resets { 0 } else { session.percent };
        let (icon, fg) = match session.severity {
            _ if percent == 0 => (t.muted, t.fg),
            Severity::Critical => (t.critical, t.critical),
            Severity::Warning => (t.warning, t.warning),
            Severity::Normal if percent >= 100 => (t.critical, t.critical),
            Severity::Normal => (t.muted, t.fg),
        };
        slots = slots.push(slot(stat("\u{F0AE2}", value(format!("{percent}%"), 40.0, fg), icon, t), Page::Claude, cx, compact));
    }

    if let Some(clock) = cx.world.clock {
        let time = digits(clock.0.strftime("%H:%M").to_string(), 13.0, Weight::Semibold, t.fg, t);
        let clock = if cx.output.width < 1100 {
            time
        } else {
            row![digits(clock.0.strftime("%a %d %b").to_string(), 13.0, Weight::Medium, t.muted, t), time].spacing(8).into()
        };
        slots = slots.push(slot(clock, Page::Calendar, cx, compact));
    }
    island(slots, 4.0, t)
}

fn workspaces<'a>(cx: Cx<'a>, compact: bool) -> Element<'a, Message> {
    let t = cx.tokens;
    let Some(compositor) = &cx.world.compositor else { return iced::widget::space().into() };
    let mine: Vec<_> = compositor.workspaces.iter().filter(|w| w.output == cx.output.name).collect();
    if mine.is_empty() {
        return iced::widget::space().into();
    }
    let focused = mine.iter().position(|w| w.focused);
    let buttons = mine.into_iter().map(|w| {
        let (weight, color) = if w.focused { (Weight::Bold, t.ink) } else { (Weight::Medium, if w.visible { t.fg } else { t.muted }) };
        let look = if w.urgent { Look { rest: t.critical_fill, ..Look::quiet(t, ROUND) } } else { Look::quiet(t, ROUND) };
        let named = w.name.parse::<i32>().is_err();
        let name = if w.name.chars().count() > 10 { format!("{}…", w.name.chars().take(9).collect::<String>()) } else { w.name.clone() };
        let name = container(label(name, 13.0, weight, color, t)).center_y(SLOT).align_x(Horizontal::Center).padding([0, if named { 10 } else { 0 }]);
        let name = if named { name } else { name.width(if compact { 26 } else { 32 }) };
        pressable(name, look, t).on_press(Message::Workspace(w.id)).into()
    });
    let row = glide(buttons.collect(), focused, t.accent_fill, ROUND).spacing(if compact { 0.0 } else { 2.0 });
    let scrollable = pressable(row, Look { hover: iced::Color::TRANSPARENT, pressed: iced::Color::TRANSPARENT, ..Look::quiet(t, ROUND) }, t)
        .on_scroll(Message::Cycle).skip_focus();
    island(scrollable, 4.0, t)
}

fn right<'a>(cx: Cx<'a>, compact: bool) -> Element<'a, Message> {
    let (t, world) = (cx.tokens, cx.world);
    let mut parts = row![].spacing(spacing(compact)).align_y(Alignment::Center);

    let items = world.tray.as_ref().map_or(&[][..], |tray| &tray.0);
    if !items.is_empty() {
        let icons = items.iter().map(|item| {
            let menu = |bounds: iced::Rectangle| Message::Toggle { page: Page::TrayMenu(item.key.clone()), at: bounds.x };
            let button = pressable(container(icon::view(&item.icon, 20.0, 20.0, t.icon, t)).center_y(SLOT).padding([0, if compact { 4 } else { 6 }]), Look::quiet(t, ROUND), t)
                .on_right_at(menu)
                .on_middle(Message::Tray(tray::Command::SecondaryActivate(item.key.clone())))
                .on_scroll(|up| Message::Tray(tray::Command::Scroll { key: item.key.clone(), up }));
            if item.menu_only { button.on_press_at(menu) } else { button.on_press(Message::Tray(tray::Command::Activate(item.key.clone()))) }.into()
        });
        parts = parts.push(row(icons));
    }

    let layout = world.compositor.as_ref().and_then(|c| c.layout.as_ref());
    let caps = world.keyboard.is_some_and(|k| k.caps);
    if layout.is_some() || caps {
        let name = layout.map(|name| label(name.to_uppercase(), 13.0, Weight::Medium, t.fg, t));
        let badge = caps.then(|| pill(label(if compact { "⇪" } else { "CAPS" }, 11.0, Weight::Bold, t.ink, t), t.accent_fill));
        parts = parts.push(row![glyph("󰌌", 18.0, 20.0, t.icon, t)].push(name).push(badge).spacing(7).align_y(Alignment::Center));
    }

    if let Some(battery) = world.battery {
        let color = match (battery.status, battery.percent) {
            (battery::Status::Discharging, 0..=10) => t.critical,
            (battery::Status::Discharging, 11..=20) => t.warning,
            _ => t.fg,
        };
        let icon = battery_icon(battery.percent, battery.status == battery::Status::Charging);
        parts = parts.push(stat(icon, digits(format!("{}%", battery.percent), 13.0, Weight::Medium, color, t), color, t));
    }

    let (network, online) = world.route.as_ref().map_or(("󰈂", true), |route| match route.kind {
        Kind::Offline => ("󰖪", false),
        _ if route.hotspot => ("\u{F0002}", true),
        Kind::Wifi => ("󰖩", true),
        Kind::Bluetooth => ("󰂯", true),
        Kind::Ethernet => ("󰈀", true),
    });
    let (volume, volume_color) = world.audio.map_or(("󰕾", t.faint), |a| {
        (volume_icon(a.volume, a.muted), if a.muted { t.critical } else if a.volume > 100 { t.warning } else { t.icon })
    });
    let width = if compact { 14.0 } else { 20.0 };
    // the desktop can be seen on the network only while the receiver is on, the phone only while it is linked
    let mirror = match &world.mirror {
        None | Some(Mirror::Off) => None,
        Some(Mirror::Waiting(_)) => Some(("󰄘", t.icon)),
        Some(Mirror::Connected(_)) => Some(("󰄙", t.accent_text)),
        Some(Mirror::Failed(_)) => Some(("󰞊", t.warning)),
    };
    let phone = world.phone.as_ref().filter(|phone| phone.link == Link::Connected).map(|phone| ("󰄜", if phone.streaming { t.accent_text } else { t.icon }));
    let status = [mirror, phone, Some((network, if online { t.icon } else { t.critical })), Some((volume, volume_color))];
    let status = row(status.into_iter().flatten().map(|(icon, color)| glyph(icon, 18.0, width, color, t))).spacing(if compact { 7 } else { 10 });
    let control = slot(status, Page::Control, cx, compact).on_scroll(Message::Volume).on_middle(Message::Mute);

    let focus = world.notifications.as_ref().is_some_and(|n| n.focus);
    let bell = slot(glyph(if focus { "󰂛" } else { "󰂚" }, 18.0, width, t.icon, t), Page::Notifications, cx, compact);

    // the slots bring their own room, so the last two stand closer
    parts = parts.push(row![control, bell]);
    island(parts, 4.0, t)
}

fn volume_icon(volume: u32, muted: bool) -> &'static str {
    match volume {
        _ if muted => "󰖁",
        0..34 => "󰕿",
        34..67 => "󰖀",
        _ => "󰕾",
    }
}

fn battery_icon(percent: u32, charging: bool) -> &'static str {
    const LEVELS: [&str; 11] = ["󰂎", "󰁺", "󰁻", "󰁼", "󰁽", "󰁾", "󰁿", "󰂀", "󰂁", "󰂂", "󰁹"];
    if charging { "󰂄" } else { LEVELS[(percent as usize / 10).min(10)] }
}
