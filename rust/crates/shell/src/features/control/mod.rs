//! Control center (Super+S): a home page of switches and amounts; a tile opens its section in the same panel,
//! Esc or the header goes back. Every section is a `Feature` of its own, in its own file.

mod bluetooth;
mod display;
mod home;
mod network;
mod phone;
mod sound;

use crate::feature::{Cx, Effect, Feature};
use iced::{Element, Subscription, Task, keyboard::{Key, Modifiers, key::Named}, widget::{column, container}};
use shell_core::Update;
use shell_ui::{page_header, panel, scroll};

pub const WIDTH: f32 = 400.0;
const PADDING: f32 = 12.0;
/// Of the screen's height: the bar, the header and the margins around the panel.
const AROUND: f32 = 220.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section { Network, Bluetooth, Phone, Sound, Display }

#[derive(Default)]
pub struct Control {
    section: Option<Section>,
    home: home::Home,
    network: network::Network,
    bluetooth: bluetooth::Bluetooth,
    phone: phone::Phone,
    sound: sound::Sound,
    display: display::Display,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// `None`: home.
    Go(Option<Section>),
    Home(home::Message),
    Network(network::Message),
    Bluetooth(bluetooth::Message),
    Phone(phone::Message),
    Sound(sound::Message),
    Display(display::Message),
}

macro_rules! of_section { ($section:expr, |$feature:ident, $wrap:ident| $call:expr, $network:expr, $bluetooth:expr, $phone:expr, $sound:expr, $display:expr) => {
    match $section {
        Section::Network => { let ($feature, $wrap) = ($network, Message::Network); $call }
        Section::Bluetooth => { let ($feature, $wrap) = ($bluetooth, Message::Bluetooth); $call }
        Section::Phone => { let ($feature, $wrap) = ($phone, Message::Phone); $call }
        Section::Sound => { let ($feature, $wrap) = ($sound, Message::Sound); $call }
        Section::Display => { let ($feature, $wrap) = ($display, Message::Display); $call }
    }
} }

impl Control {
    fn go(&mut self, to: Option<Section>, cx: Cx<'_>) -> Effect<Message> {
        if let Some(section) = self.section {
            of_section!(section, |feature, _wrap| feature.closed(cx), &mut self.network, &mut self.bluetooth, &mut self.phone, &mut self.sound, &mut self.display);
        }
        self.section = to;
        match to {
            Some(section) => of_section!(section, |feature, wrap| feature.opened(cx).map(wrap), &mut self.network, &mut self.bluetooth, &mut self.phone, &mut self.sound, &mut self.display),
            None => Effect::none(),
        }
    }
}

impl Feature for Control {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        match message {
            Message::Go(to) => self.go(to, cx),
            Message::Home(home::Message::Open(section)) => self.go(Some(section), cx),
            Message::Home(message) => self.home.update(message, cx).map(Message::Home),
            Message::Network(message) => self.network.update(message, cx).map(Message::Network),
            Message::Bluetooth(message) => self.bluetooth.update(message, cx).map(Message::Bluetooth),
            Message::Phone(message) => self.phone.update(message, cx).map(Message::Phone),
            Message::Sound(message) => self.sound.update(message, cx).map(Message::Sound),
            Message::Display(message) => self.display.update(message, cx).map(Message::Display),
        }
    }

    fn opened(&mut self, cx: Cx<'_>) -> Effect<Message> {
        self.home.opened(cx).map(Message::Home)
    }

    fn closed(&mut self, cx: Cx<'_>) {
        let _ = self.go(None, cx);
        self.home.closed(cx);
    }

    fn changed(&mut self, update: &Update, cx: Cx<'_>) -> Effect<Message> {
        let mut effect = self.home.changed(update, cx).map(Message::Home);
        if let Some(section) = self.section {
            let own = of_section!(section, |feature, wrap| feature.changed(update, cx).map(wrap), &mut self.network, &mut self.bluetooth, &mut self.phone, &mut self.sound, &mut self.display);
            effect.task = Task::batch([effect.task, own.task]);
            effect.actions.extend(own.actions);
        }
        effect
    }

    fn subscription(&self, cx: Cx<'_>) -> Subscription<Message> {
        self.section.map_or_else(Subscription::none, |section| {
            of_section!(section, |feature, wrap| feature.subscription(cx).map(wrap), &self.network, &self.bluetooth, &self.phone, &self.sound, &self.display)
        })
    }

    fn key(&mut self, key: &Key, modifiers: Modifiers, cx: Cx<'_>) -> Option<Effect<Message>> {
        let section = self.section?;
        let own = of_section!(section, |feature, wrap| feature.key(key, modifiers, cx).map(|effect| effect.map(wrap)), &mut self.network, &mut self.bluetooth, &mut self.phone, &mut self.sound, &mut self.display);
        own.or_else(|| (*key == Key::Named(Named::Escape)).then(|| self.go(None, cx)))
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let content = match self.section {
            None => self.home.view(cx).map(Message::Home),
            Some(section) => {
                let title = match section { Section::Network => "Network", Section::Bluetooth => "Bluetooth", Section::Phone => "iPhone", Section::Sound => "Sound", Section::Display => "Display" };
                let body = of_section!(section, |feature, wrap| feature.view(cx).map(wrap), &self.network, &self.bluetooth, &self.phone, &self.sound, &self.display);
                let body = scroll(body, cx.output.height as f32 - AROUND, cx.tokens);
                column![page_header(title, Some(Message::Go(None)), None, cx.tokens), body].spacing(8).into()
            }
        };
        panel(container(content).width(WIDTH - 2.0 * PADDING), shell_ui::theme::PANEL, PADDING, cx.tokens)
    }
}

fn volume_icon(volume: u32, muted: bool) -> &'static str {
    match volume {
        _ if muted => "󰖁",
        0..34 => "󰕿",
        34..67 => "󰖀",
        _ => "󰕾",
    }
}

fn brightness_icon(brightness: u32) -> &'static str {
    match brightness {
        0..34 => "󰃞",
        34..67 => "󰃟",
        _ => "󰃠",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Bench, bench, shot};
    use shell_core::services::{audio, display::Command, mirror, route, sound as sound_service};

    #[test]
    fn a_tile_opens_its_section_and_esc_goes_back() {
        let (bench, mut control) = (bench(), Control::default());
        let escape = Key::Named(Named::Escape);
        let mut ui = iced_test::simulator(control.view(bench.cx()));
        ui.click("AirPods Pro").unwrap();
        let messages: Vec<_> = ui.into_messages().collect();
        for message in messages {
            let _ = control.update(message, bench.cx());
        }
        assert_eq!(control.section, Some(Section::Bluetooth));
        assert!(control.key(&escape, Modifiers::empty(), bench.cx()).is_some());
        assert_eq!(control.section, None);
        assert!(control.key(&escape, Modifiers::empty(), bench.cx()).is_none(), "at home Esc closes the panel");
        let _ = control.go(Some(Section::Sound), bench.cx());
        control.closed(bench.cx());
        assert_eq!(control.section, None, "it opens at home the next time");
    }

    #[test]
    fn shots() {
        let shot = |name: &str, height: f32, control: &Control, bench: &Bench| shot(name, (432.0, height), control.view(bench.cx()));
        let at = |section| Control { section: Some(section), ..Control::default() };
        let mut bench = bench();
        let mut home = Control { home: home::Home::with_cover(&bench), ..Control::default() };
        shot("control-home", 680.0, &home, &bench);
        shot("control-sound", 520.0, &at(Section::Sound), &bench);
        let mut display = at(Section::Display);
        shot("control-display", 620.0, &display, &bench);

        let world = &mut bench.world;
        world.audio = Some(audio::Audio { volume: 120, muted: false });
        world.sound = Some(sound_service::Sound { outputs: vec![sound_service::Device { id: "a".into(), name: "G435 Wireless Gaming Headset with a very long name".into(), kind: "headset", active: true }], ..Default::default() });
        world.mirror = Some(mirror::Mirror::Failed("uxplay is not installed. Install it and try again".into()));
        world.notifications.as_mut().unwrap().focus = true;
        world.bluetooth.as_mut().unwrap().powered = false;
        world.network.as_mut().unwrap().wifi.as_mut().unwrap().stations[0].ssid = "A network with a very long name".into();
        let values = world.display.as_mut().unwrap();
        (values.brightness, values.warmth, values.active) = (Some(10), Some(4500), Some(("Day".into(), true)));
        for message in [display::Message::Name("Night".into()), display::Message::Ask(Command::Delete("Evening".into()))] {
            let _ = display.display.update(message, bench.cx());
        }
        shot("control-home-odd", 720.0, &home, &bench);
        shot("control-sound-odd", 460.0, &at(Section::Sound), &bench);
        shot("control-display-odd", 720.0, &display, &bench);

        let world = &mut bench.world;
        world.display.as_mut().unwrap().brightness = None;
        world.network.as_mut().unwrap().wifi = None;
        world.route.as_mut().unwrap().kind = route::Kind::Ethernet;
        world.audio = Some(audio::Audio { volume: 100, muted: true });
        world.player.as_mut().unwrap().track.as_mut().unwrap().art = None;
        home.home = home::Home::default();
        shot("control-home-desktop", 700.0, &home, &bench);
        bench.world = shell_core::World::default();
        shot("control-home-unknown", 480.0, &home, &bench);
    }
}
