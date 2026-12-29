//! A short look at what a key just changed: volume, brightness, layout; the charger and the iPhone too. Voice input stays
//! here while it is on.

use crate::feature::{Cx, Effect, Feature};
use iced::{Alignment::Center, Color, Element, Length::Fill, Subscription, Task, font::Weight, widget::{container, row}};
use shell_core::{Update, services::{battery::Status, display::Command, phone::Link, voice::Voice}};
use shell_ui::{digits, glide, glyph, label, line, meter, panel, pill, theme::size};
use std::time::{Duration, Instant};

const SHOWN: Duration = Duration::from_millis(1500);
/// The brightness keys come from the ACPI Video Bus, which never repeats like a keyboard: a held key is a fresh press
/// every 385 ms or so. A press this soon after the last one means "held", and the steps go on here at a keyboard's rate...
const HELD: Duration = Duration::from_millis(500);
const REPEAT: Duration = Duration::from_millis(33);
/// ...until the firmware is quiet for this long: released. So a hold overshoots by as much.
const QUIET: Duration = Duration::from_millis(420);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind { Volume, Brightness, Power, Phone, Layout }

#[derive(Default)]
pub struct Osd {
    shown: Option<Kind>,
    /// Counts the showings: the timer of an earlier one is ignored.
    showing: u64,
    /// The last brightness key and its direction; `held`: it repeats.
    pressed: Option<(Instant, bool)>,
    held: bool,
    /// The last known values. `None`: the next one is a start, not a change.
    layout: Option<String>,
    plugged: Option<bool>,
    phone: Option<bool>,
    /// Every layout met so far: the compositor names only the active one.
    layouts: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// The volume keys.
    ShowVolume,
    /// The brightness keys: changes it and shows it.
    Brightness(bool),
    Repeat,
    Expired(u64),
}

impl Feature for Osd {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        match message {
            Message::ShowVolume => self.show(Kind::Volume),
            Message::Brightness(up) => {
                if brightness(cx).is_none() {
                    return Effect::none(); // nothing can dim this screen
                }
                let now = Instant::now();
                self.held = self.pressed.is_some_and(|(last, _)| now - last < HELD);
                self.pressed = Some((now, up));
                if self.held { Effect::none() } else { self.step(up, cx) }
            }
            Message::Repeat => match self.pressed {
                Some((last, up)) if self.held && last.elapsed() < QUIET => self.step(up, cx),
                _ => {
                    self.held = false;
                    Effect::none()
                }
            },
            Message::Expired(showing) => {
                if showing == self.showing {
                    self.shown = None;
                }
                Effect::none()
            }
        }
    }

    fn changed(&mut self, update: &Update, _cx: Cx<'_>) -> Effect<Message> {
        match update {
            Update::Compositor(Some(compositor)) => {
                let Some(layout) = &compositor.layout else { return Effect::none() };
                if !self.layouts.contains(layout) {
                    self.layouts.push(layout.clone());
                }
                if differs(&mut self.layout, layout.clone()) { self.show(Kind::Layout) } else { Effect::none() }
            }
            Update::Battery(Some(battery)) if battery.status != Status::Unknown => {
                if differs(&mut self.plugged, battery.status != Status::Discharging) { self.show(Kind::Power) } else { Effect::none() }
            }
            Update::Phone(phone) => match phone.as_ref().map(|phone| phone.link) {
                None | Some(Link::Away) => {
                    self.phone = None; // no news from it
                    Effect::none()
                }
                Some(link) => if differs(&mut self.phone, link == Link::Connected) { self.show(Kind::Phone) } else { Effect::none() }
            },
            _ => Effect::none(),
        }
    }

    fn subscription(&self, _cx: Cx<'_>) -> Subscription<Message> {
        if self.held { iced::time::every(REPEAT).map(|_| Message::Repeat) } else { Subscription::none() }
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let (t, world) = (cx.tokens, cx.world);
        // icon, share, its colour, value
        let amount = |icon: &str, share: f32, fill: Color, value: String, color: Color| -> Element<'a, Message> {
            let value = container(digits(value, size::BODY, Weight::Semibold, color, t)).width(40).align_x(iced::Alignment::End);
            row![glyph(icon, 20.0, 24.0, t.icon, t), container(meter(share, fill, None, t)).width(Fill), value].spacing(12).align_y(Center).into()
        };
        let share = |percent: u32| percent.min(100) as f32 / 100.0;
        let content = match self.shown {
            Some(Kind::Volume) => match world.audio {
                None => amount("󰕾", 0.0, t.accent, "…".into(), t.muted),
                Some(audio) if audio.muted => amount("󰖁", share(audio.volume), t.faint, "Off".into(), t.muted),
                Some(audio) => {
                    let icon = match audio.volume { 0..34 => "󰕿", 34..67 => "󰖀", _ => "󰕾" };
                    let (fill, color) = if audio.volume > 100 { (t.warning, t.warning) } else { (t.accent, t.fg) };
                    amount(icon, share(audio.volume), fill, format!("{}%", audio.volume), color)
                }
            },
            Some(Kind::Brightness) => {
                let value = brightness(cx).unwrap_or(0);
                let icon = match value { 0..34 => "󰃞", 34..67 => "󰃟", _ => "󰃠" };
                amount(icon, share(value), t.accent, format!("{value}%"), t.fg)
            }
            Some(Kind::Power) => {
                let (percent, plugged) = (world.battery.map_or(0, |battery| battery.percent), self.plugged == Some(true));
                // the glyphs of 10% to 90% follow the full one
                let level = match percent / 10 { 0 => '󰂎', 10.. => '󰁹', tens => char::from_u32('󰁹' as u32 + tens).unwrap_or('󰁹') };
                let (icon, words) = if plugged { ('󰂄', "Charger connected") } else { (level, "On battery") };
                let color = match percent { _ if plugged => t.fg, 0..=10 => t.critical, 11..=20 => t.warning, _ => t.fg };
                words_with(icon, words, t.fg, Some(digits(format!("{percent}%"), size::BODY, Weight::Semibold, color, t)), cx)
            }
            Some(Kind::Phone) if self.phone == Some(true) => words_with('󰄜', "iPhone connected", t.fg, None, cx),
            Some(Kind::Phone) => words_with('󰥐', "iPhone disconnected", t.muted, None, cx),
            Some(Kind::Layout) => return short(self.layout_row(cx)),
            None => return container(self.voice(cx)).center(Fill).into(),
        };
        short(panel(container(content).center(Fill).padding([0, 8]), RADIUS, 12.0, t))
    }
}

/// Of its surface.
pub const SIZE: (u32, u32) = (460, 64);
/// Everything but the voice.
const WIDTH: f32 = 260.0;
const RADIUS: f32 = shell_ui::theme::PANEL;

impl Osd {
    pub fn visible(&self, cx: Cx<'_>) -> bool {
        self.shown.is_some() || cx.world.voice.as_ref().is_some_and(|voice| *voice != Voice::Off)
    }

    /// Clicks go through to the window that is being typed into, so the key that turned it on is the way to turn it off.
    fn voice<'a>(&self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let (icon, tint, words, color) = match cx.world.voice.as_ref() {
            None | Some(Voice::Off) => return iced::widget::space().into(),
            Some(Voice::Loading) => ('󰍬', t.muted, "Loading the model… Super+V stops".to_owned(), t.muted),
            Some(Voice::Listening(last)) if last.is_empty() => ('󰍬', t.icon, "Listening. Super+V stops".to_owned(), t.muted),
            Some(Voice::Listening(last)) => ('󰍬', t.icon, tail(last), t.muted),
            Some(Voice::Speaking(partial)) if partial.is_empty() => ('󰍬', t.focus, "…".to_owned(), t.fg),
            Some(Voice::Speaking(partial)) => ('󰍬', t.focus, tail(partial), t.fg),
            Some(Voice::Failed(why)) => ('󰍭', t.critical, why.clone(), t.critical),
        };
        let words = container(line(words, size::BODY, Weight::Medium, color, t)).width(Fill);
        panel(container(row![glyph(icon, 20.0, 24.0, tint, t), words].spacing(12).align_y(Center)).center(Fill).padding([0, 8]), RADIUS, 12.0, t)
    }

    fn show(&mut self, kind: Kind) -> Effect<Message> {
        self.shown = Some(kind);
        self.showing += 1;
        let showing = self.showing;
        Effect::task(Task::perform(async { tokio::time::sleep(SHOWN).await }, move |()| Message::Expired(showing)))
    }

    fn step(&mut self, up: bool, cx: Cx<'_>) -> Effect<Message> {
        cx.services.display.send(Command::Step(up));
        self.show(Kind::Brightness)
    }

    fn layout_row<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        const INSET: f32 = 6.0;
        let t = cx.tokens;
        let active = self.layouts.iter().position(|layout| Some(layout) == self.layout.as_ref());
        let names = self.layouts.iter().enumerate().map(|(index, layout)| {
            let (weight, color) = if Some(index) == active { (Weight::Semibold, t.ink) } else { (Weight::Medium, t.muted) };
            container(label(layout.to_uppercase(), size::BODY, weight, color, t)).center(Fill).into()
        });
        let caps = cx.world.keyboard.is_some_and(|keyboard| keyboard.caps)
            .then(|| container(pill(label("CAPS", size::SMALL, Weight::Bold, t.ink, t), t.accent_fill)).padding([0, 6]));
        let row = row![container(glide(names.collect(), active, t.accent_fill, RADIUS - INSET)).width(Fill)].push(caps).align_y(Center);
        panel(row, RADIUS, INSET, t)
    }
}

fn short<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    container(container(content).width(WIDTH)).center_x(Fill).into()
}

/// What was said last matters, not how the phrase began.
fn tail(phrase: &str) -> String {
    const SHOWN: usize = 48;
    let count = phrase.chars().count();
    if count <= SHOWN {
        return phrase.to_owned();
    }
    let end: String = phrase.chars().skip(count - SHOWN).collect();
    format!("… {}", end.split_once(' ').map_or(end.as_str(), |(_, words)| words)) // from a whole word on
}

fn brightness(cx: Cx<'_>) -> Option<u32> {
    cx.world.display.as_ref()?.brightness
}

/// Remembers the value. The first one is where things stand, not a change.
fn differs<T: PartialEq>(known: &mut Option<T>, value: T) -> bool {
    known.replace(value).is_some_and(|old| known.as_ref() != Some(&old))
}

fn words_with<'a>(icon: char, words: &str, color: Color, value: Option<Element<'a, Message>>, cx: Cx<'a>) -> Element<'a, Message> {
    let t = cx.tokens;
    row![glyph(icon, 20.0, 24.0, color, t), line(words, size::BODY, Weight::Semibold, color, t)].push(value).spacing(12).align_y(Center).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{bench, shot};
    use shell_core::services::{compositor::Compositor, display, phone::Phone};

    fn layout(name: &str) -> Update {
        Update::Compositor(Some(Compositor { layout: Some(name.into()), ..Compositor::default() }))
    }

    fn link(link: Link) -> Update {
        Update::Phone(Some(Phone { link, ..Phone::default() }))
    }

    #[test]
    fn only_a_change_shows_up() {
        let bench = bench();
        let battery = |status| Update::Battery(bench.world.battery.map(|battery| shell_core::services::battery::Battery { status, ..battery }));
        let mut osd = Osd::default();
        // what `update` does, and whether it showed
        let mut after = |update: Update| {
            osd.shown = None;
            let _ = osd.changed(&update, bench.cx());
            osd.shown
        };
        assert_eq!([after(layout("us")), after(layout("us")), after(Update::Compositor(None)), after(layout("us"))], [None; 4]);
        assert_eq!([after(layout("ru")), after(layout("ru"))], [Some(Kind::Layout), None]);

        assert_eq!([after(battery(Status::Discharging)), after(battery(Status::Unknown)), after(battery(Status::Discharging))], [None; 3]);
        assert_eq!([after(battery(Status::Charging)), after(battery(Status::Full)), after(Update::Battery(None))], [Some(Kind::Power), None, None]);
        assert_eq!(after(battery(Status::Discharging)), Some(Kind::Power));

        assert_eq!([after(link(Link::Off)), after(link(Link::Connecting))], [None; 2]);
        assert_eq!([after(link(Link::Connected)), after(link(Link::Off))], [Some(Kind::Phone); 2]);
        assert_eq!([after(link(Link::Away)), after(link(Link::Connected))], [None; 2], "tetherd came back: a start again");

        assert_eq!(after(Update::Audio(bench.world.audio)), None, "a slider moved it");
        assert_eq!(osd.layouts, ["us", "ru"]);
    }

    #[test]
    fn a_new_event_restarts_the_time() {
        let bench = bench();
        let mut osd = Osd::default();
        let _ = osd.update(Message::ShowVolume, bench.cx());
        let _ = osd.update(Message::ShowVolume, bench.cx());
        let _ = osd.update(Message::Expired(1), bench.cx());
        assert!(osd.visible(bench.cx()));
        let _ = osd.update(Message::Expired(2), bench.cx());
        assert!(!osd.visible(bench.cx()));
    }

    #[test]
    fn a_held_brightness_key_repeats_until_it_is_quiet() {
        let mut bench = bench();
        let mut commands;
        (bench.services.display, commands) = display::mock();
        let mut steps = || std::iter::from_fn(|| commands.try_recv().ok()).collect::<Vec<_>>();
        let mut osd = Osd::default();
        let _ = osd.update(Message::Brightness(true), bench.cx());
        assert_eq!((steps(), osd.held, osd.shown), (vec![Command::Step(true)], false, Some(Kind::Brightness)));
        let _ = osd.update(Message::Brightness(true), bench.cx());
        assert!(osd.held && steps().is_empty());
        let _ = osd.update(Message::Repeat, bench.cx());
        assert_eq!(steps(), [Command::Step(true)]);
        osd.pressed = osd.pressed.map(|(last, up)| (last - QUIET, up));
        let _ = osd.update(Message::Repeat, bench.cx());
        assert!(!osd.held && steps().is_empty());

        bench.world.display = Some(display::Display::default());
        let mut osd = Osd::default();
        let _ = osd.update(Message::Brightness(false), bench.cx());
        assert!(!osd.visible(bench.cx()) && steps().is_empty(), "no backlight");
    }

    /// SHOTS=/some/dir cargo test -p fabric-shell osd::tests::shots
    #[test]
    fn shots() {
        let mut bench = bench();
        let size = (SIZE.0 as f32 + 32.0, SIZE.1 as f32 + 32.0);
        let mut osd = Osd::default();
        let mut draw = |name: &str, kind, bench: &crate::testing::Bench| {
            osd.shown = Some(kind);
            shot(name, size, osd.view(bench.cx()));
        };
        draw("osd-volume", Kind::Volume, &bench);
        draw("osd-brightness", Kind::Brightness, &bench);
        draw("osd-power", Kind::Power, &bench);
        draw("osd-phone-gone", Kind::Phone, &bench);
        for (name, volume, muted) in [("osd-boost", 129, false), ("osd-muted", 40, true)] {
            bench.world.audio = Some(shell_core::services::audio::Audio { volume, muted });
            draw(name, Kind::Volume, &bench);
        }
        for update in [layout("us"), layout("ru")] {
            let _ = osd.changed(&update, bench.cx());
        }
        (osd.plugged, osd.phone) = (Some(true), Some(true));
        shot("osd-layout", size, osd.view(bench.cx()));
        bench.world.keyboard = Some(shell_core::services::keyboard::Keyboard { caps: true });
        shot("osd-layout-caps", size, osd.view(bench.cx()));
        osd.shown = Some(Kind::Power);
        shot("osd-plugged", size, osd.view(bench.cx()));
        osd.shown = Some(Kind::Phone);
        shot("osd-phone", size, osd.view(bench.cx()));
        osd.shown = None;
        for (name, voice) in [
            ("osd-voice-loading", Voice::Loading), ("osd-voice-listening", Voice::Listening("Открой пулл-реквест, пожалуйста".into())),
            ("osd-voice-speaking", Voice::Speaking("И ещё добавь в описание, что мы переписали весь шелл и теперь он запускается за шесть миллисекунд".into())),
            ("osd-voice-failed", Voice::Failed("Install wtype: voice input types with it".into())),
        ] {
            bench.world.voice = Some(voice);
            assert!(osd.visible(bench.cx()));
            shot(name, size, osd.view(bench.cx()));
        }
    }
}
