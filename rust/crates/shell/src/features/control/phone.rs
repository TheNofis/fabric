//! The iPhone's link and screen mirroring.

use crate::feature::{Cx, Effect, Feature};
use iced::{Alignment::Center, Element, font::Weight, widget::{column, container, row}};
use shell_core::services::{mirror::{self, Mirror}, phone::{self, Internet, Link}, route::Kind};
use shell_ui::{block, Tokens, digits, glyph, label, list_row, line, meter, note, switch, theme::size};

#[derive(Default)]
pub struct Phone;

#[derive(Debug, Clone)]
pub enum Message {
    Link(bool),
    Internet(bool),
    Mirror,
}

impl Feature for Phone {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        match message {
            Message::Link(on) => cx.services.phone.send(phone::Command::SetEnabled(on)),
            Message::Internet(on) => cx.services.phone.send(phone::Command::SetInternet(on)),
            Message::Mirror => {
                if let Some(Mirror::Failed(_)) = cx.world.mirror {
                    cx.services.mirror.send(mirror::Command::Toggle); // dismisses it, the next one tries again
                }
                cx.services.mirror.send(mirror::Command::Toggle);
            }
        }
        Effect::none()
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        column![block(column![link(cx)].push(internet(cx)).spacing(4), cx.tokens), block(mirroring(cx), cx.tokens)].spacing(8).into()
    }
}

/// A row that is a switch as a whole. Tab stops at the switch only.
fn switched<'a>(icon: &str, title: &str, detail: &str, on: bool, message: Option<Message>, t: &Tokens) -> Element<'a, Message> {
    let icon = glyph(icon, 18.0, 24.0, if on { t.focus } else { t.icon }, t);
    let row = list_row(icon, title, Some(detail.into()), Some(switch(on, message.clone(), t)), false, t).skip_focus();
    match message { Some(message) => row.on_press(message), None => row }.into()
}

/// Still unknown: no switch that would claim "off".
fn unknown<'a>(icon: &str, title: &str, t: &Tokens) -> Element<'a, Message> {
    list_row(glyph(icon, 18.0, 24.0, t.icon, t), title, Some("…".into()), None, false, t).into()
}

fn link<'a>(cx: Cx<'a>) -> Element<'a, Message> {
    let t = cx.tokens;
    let Some(phone) = &cx.world.phone else { return unknown("󰄜", "iPhone", t) };
    let on = matches!(phone.link, Link::Connected | Link::Connecting);
    let (icon, state, help) = match phone.link {
        Link::Connected => ("󰄜", "Connected", None),
        Link::Connecting => ("󰄜", "Connecting…", Some("Unlock the iPhone and keep it near, with Bluetooth on")),
        Link::Off => ("󰥐", "Off", Some("Turn it on to link your iPhone")),
        Link::Away => ("󰥐", "Unavailable", Some("tetherd, the service that talks to the iPhone, isn't running. Start it and the link comes back")),
    };
    let message = (phone.link != Link::Away).then_some(Message::Link(!on));
    let mut content = column![switched(icon, &phone.name, state, on, message, t)].spacing(4);
    if let Some(error) = &phone.error {
        content = content.push(note(error, t.critical, t));
    } else if let Some(help) = help {
        content = content.push(note(help, t.muted, t));
    }
    if phone.link == Link::Connected {
        if let Some(percent) = phone.battery {
            let (icon, color) = match percent { 0..=10 => ("󰂃", t.critical), 11..=20 => ("󰂃", t.warning), _ => ("󰁹", t.icon) };
            let fill = if percent <= 20 { color } else { t.accent };
            let words = digits(format!("{percent}%"), size::BODY, Weight::Normal, if percent <= 20 { color } else { t.fg }, t);
            let value = row![meter(percent as f32 / 100.0, fill, None, t), container(words).align_right(36)]; // wide enough for 100%
            content = content.push(fact(icon, color, "Battery", value.spacing(10).align_y(Center).into(), t));
        }
        let track = cx.world.player.as_ref().and_then(|player| player.track.as_ref()).filter(|track| track.phone && !track.title.is_empty());
        let sound = if phone.streaming { track.map_or("Playing here", |track| &track.title) } else { "Not playing" };
        let color = if phone.streaming { t.accent_text } else { t.muted };
        content = content.push(fact("󰎈", if phone.streaming { t.focus } else { t.icon }, "Sound", line(sound, size::BODY, Weight::Normal, color, t), t));
    }
    content.into()
}

/// Its mobile data, through its Personal Hotspot. Joining needs the link, leaving does not.
fn internet<'a>(cx: Cx<'a>) -> Option<Element<'a, Message>> {
    let t = cx.tokens;
    let phone = cx.world.phone.as_ref()?;
    let through = cx.world.route.as_ref().filter(|route| route.hotspot).map(|route| route.kind);
    let joining = phone.internet == Internet::Joining;
    if through.is_none() && !joining && phone.link != Link::Connected {
        return None;
    }
    let detail = match through {
        Some(Kind::Bluetooth) if joining => "Through Bluetooth, looking for its Wi-Fi",
        Some(Kind::Bluetooth) => "Through Bluetooth, slow",
        Some(Kind::Ethernet) => "Through USB",
        Some(_) => "Through its Wi-Fi",
        None if joining => "Connecting…",
        None => "Use the iPhone's mobile data",
    };
    let on = through.is_some() || joining;
    let help = match &phone.internet {
        Internet::Failed(why) if !on => Some(note(why, t.critical, t)),
        Internet::Idle if through == Some(Kind::Bluetooth) => Some(note("Its Wi-Fi is out of reach: no saved password, or a 5 GHz channel this computer may not use here", t.muted, t)),
        _ => None,
    };
    Some(column![switched("󰖟", "Internet", detail, on, Some(Message::Internet(!on)), t)].push(help).spacing(4).into())
}

/// A row to read, built as the ones to press.
fn fact<'a>(icon: &str, color: iced::Color, name: &str, value: Element<'a, Message>, t: &Tokens) -> Element<'a, Message> {
    let name = container(label(name, size::BODY, Weight::Normal, t.fg, t)).width(iced::Length::Fill);
    row![glyph(icon, 18.0, 24.0, color, t), name, container(value).width(iced::Length::Fill).align_right(iced::Length::Fill)]
        .spacing(10).padding([4, 10]).height(32).align_y(Center).into()
}

fn mirroring<'a>(cx: Cx<'a>) -> Element<'a, Message> {
    let t = cx.tokens;
    let title = "Screen mirroring";
    let Some(state) = &cx.world.mirror else { return unknown("󰄘", title, t) };
    let row = |icon, detail: &str, on| column![switched(icon, title, detail, on, Some(Message::Mirror), t)].spacing(4);
    match state {
        Mirror::Off => row("󰄘", "Show an iPhone, iPad or Mac here", false),
        Mirror::Waiting(name) => row("󰄘", &format!("Waiting as {name}"), true)
            .push(note(format!("On the iPhone open Control Center, tap Screen Mirroring and pick {name}. Both have to be on the same network"), t.muted, t)),
        Mirror::Connected(device) => row("󰄙", &format!("Showing {device}"), true),
        Mirror::Failed(why) => row("󰞊", "Off", false).push(note(why, t.critical, t)),
    }.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Bench, bench, shot};
    use iced_test::simulator;

    fn click(bench: &Bench, what: &str) {
        let mut ui = simulator(Phone.view(bench.cx()));
        ui.click(what).unwrap_or_else(|_| panic!("{what}"));
        for message in ui.into_messages().collect::<Vec<_>>() {
            let _ = Phone.update(message, bench.cx());
        }
    }

    #[test]
    fn switches() {
        let mut bench = bench();
        let (service, mut commands) = phone::mock();
        bench.services.phone = service;
        let (service, mut mirrored) = mirror::mock();
        bench.services.mirror = service;

        click(&bench, "iPhone");
        assert_eq!(commands.try_recv().ok(), Some(phone::Command::SetEnabled(false)));
        bench.world.phone.as_mut().unwrap().link = Link::Off;
        click(&bench, "iPhone");
        assert_eq!(commands.try_recv().ok(), Some(phone::Command::SetEnabled(true)));
        bench.world.phone.as_mut().unwrap().link = Link::Away;
        click(&bench, "iPhone");
        assert!(commands.try_recv().is_err());

        // leaving its hotspot needs no link, joining does
        bench.world.route.as_mut().unwrap().hotspot = true;
        click(&bench, "Internet");
        assert_eq!(commands.try_recv().ok(), Some(phone::Command::SetInternet(false)));
        bench.world.route.as_mut().unwrap().hotspot = false;
        assert!(simulator(Phone.view(bench.cx())).find("Internet").is_err());
        bench.world.phone.as_mut().unwrap().link = Link::Connected;
        click(&bench, "Internet");
        assert_eq!(commands.try_recv().ok(), Some(phone::Command::SetInternet(true)));

        // after a failure one press tries again
        for (state, toggles) in [(Mirror::Off, 1), (Mirror::Failed("no".into()), 2)] {
            bench.world.mirror = Some(state);
            click(&bench, "Screen mirroring");
            assert_eq!(std::iter::from_fn(|| mirrored.try_recv().ok()).count(), toggles);
        }
    }

    #[test]
    fn shots() {
        let mut bench = bench();
        let mut draw = |name: &str, link: Link, battery, error: Option<&str>, mirror: Option<Mirror>| {
            bench.world.phone = Some(phone::Phone { link, name: "Ivan's iPhone".into(), battery, streaming: battery == Some(82), error: error.map(Into::into), ..phone::Phone::default() });
            bench.world.mirror = mirror;
            shot(name, (400.0, 340.0), shell_ui::panel(Phone.view(bench.cx()), shell_ui::theme::PANEL, 12.0, &bench.tokens));
        };
        draw("phone", Link::Connected, Some(82), None, Some(Mirror::Off));
        draw("phone-low", Link::Connected, Some(9), None, Some(Mirror::Waiting("artix".into())));
        draw("phone-connecting", Link::Connecting, None, None, Some(Mirror::Connected("Ivan's iPhone with quite a long name of its own".into())));
        draw("phone-off", Link::Off, None, Some("Couldn't turn the link on. Try again, or restart tetherd"), Some(Mirror::Failed("uxplay is not installed. Install it to mirror a screen".into())));
        draw("phone-away", Link::Away, None, None, None);
        let mut draw = |name: &str, internet: Internet, through: Option<Kind>, title: &str| {
            let phone = bench.world.phone.as_mut().unwrap();
            (phone.link, phone.battery, phone.streaming, phone.internet) = (Link::Connected, Some(100), true, internet);
            let route = bench.world.route.as_mut().unwrap();
            (route.hotspot, route.kind) = (through.is_some(), through.unwrap_or(Kind::Wifi));
            bench.world.player.as_mut().unwrap().track.as_mut().unwrap().title = title.into();
            shot(name, (400.0, 340.0), shell_ui::panel(Phone.view(bench.cx()), shell_ui::theme::PANEL, 12.0, &bench.tokens));
        };
        draw("phone-refused", Internet::Failed("Turn on Allow Others to Join on the iPhone".into()), None, "");
        draw("phone-slow", Internet::Idle, Some(Kind::Bluetooth), "A song with a title that is far too long for the row");
        draw("phone-joining", Internet::Joining, Some(Kind::Bluetooth), "Midnight City");
    }
}
