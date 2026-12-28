//! Brightness, warmth and presets.

use super::brightness_icon;
use crate::feature::{Cx, Effect, Feature};
use iced::{Alignment::{Center, End}, Element, Length::Fill, Padding, Task, font::Weight, widget::{column, container, row}};
use shell_core::services::display::{Command, Display as Values, NAME, Preset, WARMTH};
use shell_ui::{block, Kind, Slider, Tokens, button, digits, glyph, heading, hint, icon_button, list_row, note, slider, text_field, theme::size};
use std::time::Duration;

/// How long a question waits for the second press.
const CONFIRM: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Display {
    /// Of the new preset.
    name: String,
    /// What would lose a preset and was pressed once: `Delete`, or `Save` over another one.
    asked: Option<Command>,
    /// The timer of an earlier question is ignored.
    asking: u64,
}

#[derive(Debug, Clone)]
pub enum Message {
    Send(Command),
    /// The first press asks, the same one again does it.
    Ask(Command),
    Expired(u64),
    Name(String),
    /// Enter in the field or the button beside it.
    Save,
}

impl Feature for Display {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        let asked = if let Message::Expired(_) = message { None } else { self.asked.take() };
        match message {
            Message::Send(command) => cx.services.display.send(command),
            Message::Ask(command) if asked.as_ref() == Some(&command) => {
                if matches!(command, Command::Save(_)) {
                    self.name.clear();
                }
                cx.services.display.send(command);
            }
            Message::Ask(command) => {
                self.asked = Some(command);
                self.asking += 1;
                let asking = self.asking;
                return Effect::task(Task::perform(async { tokio::time::sleep(CONFIRM).await }, move |()| Message::Expired(asking)));
            }
            Message::Expired(asking) => if asking == self.asking { self.asked = None },
            Message::Name(name) => self.name = name.chars().take(NAME).collect(),
            Message::Save => {
                let name = self.name.trim().to_owned();
                if cx.world.display.as_ref().is_some_and(|display| known(display, &name)) {
                    self.asked = asked; // Ask compares with it
                    return self.update(Message::Ask(Command::Save(name)), cx);
                }
                if !name.is_empty() {
                    self.name.clear();
                    cx.services.display.send(Command::Save(name));
                }
            }
        }
        Effect::none()
    }

    fn closed(&mut self, _cx: Cx<'_>) {
        self.name.clear();
        self.asked = None;
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let Some(display) = &cx.world.display else { return note("…", t.muted, t) };
        if display.brightness.is_none() && display.warmth.is_none() {
            return note("This screen cannot be dimmed from here. Turn on DDC/CI in the monitor's own menu, then restart the shell", t.muted, t);
        }
        let brightness = display.brightness.map(|percent| {
            let slider = slider(percent as f32 / 100.0, |share| Message::Send(Command::SetBrightness((share * 100.0).round() as u32)), t);
            block(column![heading("Brightness", None, t), amount(brightness_icon(percent), slider, format!("{percent}%"), t)].spacing(4), t)
        });
        let warmth = display.warmth.map(|kelvin| {
            let slider = slider(warmth(kelvin), |share| Message::Send(Command::SetWarmth(kelvins(share))), t).step(100.0 / SPAN);
            block(column![heading("Warmth", None, t), amount("󰔏", slider, shown(kelvin), t)].spacing(4), t)
        });
        column![].push(brightness).push(warmth).push(self.presets(display, t)).spacing(8).into()
    }
}

fn known(display: &Values, name: &str) -> bool {
    display.presets.iter().any(|preset| preset.name == name)
}

const SPAN: f32 = (*WARMTH.end() - *WARMTH.start()) as f32;

/// The slider grows with the warmth, the kelvins fall.
fn warmth(kelvin: u32) -> f32 {
    WARMTH.end().saturating_sub(kelvin) as f32 / SPAN
}

fn kelvins(share: f32) -> u32 {
    WARMTH.end() - (share * SPAN / 50.0).round() as u32 * 50
}

fn shown(kelvin: u32) -> String {
    if kelvin >= *WARMTH.end() { "Neutral".into() } else { format!("{kelvin} K") }
}

fn amount<'a>(icon: &'a str, slider: Slider<'a, Message>, value: String, t: &Tokens) -> Element<'a, Message> {
    let value = container(digits(value, size::BODY, Weight::Medium, t.fg, t)).width(52).align_x(End);
    row![container(glyph(icon, 17.0, 20.0, t.icon, t)).center(32), container(Element::from(slider)).width(Fill), value]
        .spacing(4).align_y(Center).padding(Padding::ZERO.left(4).right(10)).into()
}

impl Display {
    fn presets<'a>(&'a self, display: &'a Values, t: &Tokens) -> Element<'a, Message> {
        let rows = display.presets.iter().map(|preset| {
            let edited = display.active.as_ref().filter(|(name, _)| *name == preset.name).map(|(_, edited)| *edited);
            self.preset(preset, edited, display.warmth.is_some(), t)
        });
        let empty = display.presets.is_empty().then(|| note("Save the current look to come back to it in one press", t.muted, t));
        let name = self.name.trim();
        let title = match &self.asked {
            Some(Command::Save(_)) => "Replace?",
            _ if known(display, name) => "Replace",
            _ => "Save",
        };
        let save = button(title, if title == "Replace?" { Kind::Danger } else { Kind::Primary }, t);
        let save = if name.is_empty() { save } else { save.on_press(Message::Save) };
        let field = text_field("Name the current look", &self.name, "display-preset", Message::Name, t).on_submit(Message::Save);
        block(column![
            heading("Presets", None, t),
            column(rows).spacing(2).push(empty),
            row![container(Element::from(field)).width(Fill), save].spacing(8).align_y(Center).padding(Padding::ZERO.top(4)),
        ].spacing(4), t)
    }

    /// `edited`: it is the active one, and whether the screen has moved away from it.
    fn preset<'a>(&self, preset: &'a Preset, edited: Option<bool>, warms: bool, t: &Tokens) -> Element<'a, Message> {
        let mut detail = format!("{}%", preset.brightness);
        if warms {
            detail = format!("{detail} · {}", shown(preset.warmth));
        }
        let mark = match edited {
            Some(true) => {
                detail = format!("Edited, was {detail}");
                Some(hint(button("Update", Kind::Quiet, t).on_press(Message::Send(Command::Save(preset.name.clone()))), "Save the current look into it", t))
            }
            Some(false) => Some(glyph("󰄬", 16.0, 18.0, t.accent_text, t)),
            None => None,
        };
        let delete = Command::Delete(preset.name.clone());
        let delete: Element<'a, Message> = if self.asked.as_ref() == Some(&delete) {
            button("Delete?", Kind::Danger, t).on_press(Message::Ask(delete)).into()
        } else {
            hint(icon_button("󰆴", false, t).on_press(Message::Ask(delete)), "Delete", t)
        };
        let trailing = row![].push(mark).push(delete).spacing(8).align_y(Center).into();
        list_row(glyph(brightness_icon(preset.brightness), 17.0, 20.0, t.icon, t), &preset.name, Some(detail), Some(trailing), edited.is_some(), t)
            .on_press(Message::Send(Command::Apply(preset.name.clone()))).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Bench, bench};
    use iced_test::{selector::id, simulator};
    use shell_core::services::display;

    fn act(page: &mut Display, bench: &Bench, act: impl FnOnce(&mut iced_test::Simulator<'_, Message>)) {
        let mut ui = simulator(page.view(bench.cx()));
        act(&mut ui);
        let messages: Vec<_> = ui.into_messages().collect();
        for message in messages {
            let _ = page.update(message, bench.cx());
        }
    }

    #[test]
    fn what_loses_a_preset_asks_first() {
        let (mut page, mut bench) = (Display::default(), bench());
        let (service, mut commands) = display::mock();
        bench.services.display = service;
        act(&mut page, &bench, |ui| { ui.click("Evening").unwrap(); });
        assert_eq!(commands.try_recv(), Ok(Command::Apply("Evening".into())));

        act(&mut page, &bench, |ui| { ui.click("󰆴").unwrap(); }); // of Day, the first
        assert!(commands.try_recv().is_err());
        let _ = page.update(Message::Expired(page.asking - 1), bench.cx());
        act(&mut page, &bench, |ui| { ui.click("Delete?").unwrap(); });
        assert_eq!(commands.try_recv(), Ok(Command::Delete("Day".into())));
        act(&mut page, &bench, |ui| { ui.click("󰆴").unwrap(); });
        let _ = page.update(Message::Expired(page.asking), bench.cx());
        assert_eq!(page.asked, None);

        let write = |text: &'static str| move |ui: &mut iced_test::Simulator<'_, Message>| {
            ui.click(id("display-preset")).unwrap();
            ui.typewrite(text);
        };
        act(&mut page, &bench, |ui| { ui.click("Save").unwrap(); });
        assert!(commands.try_recv().is_err(), "no name yet");
        act(&mut page, &bench, write("Film"));
        act(&mut page, &bench, |ui| { ui.click("Save").unwrap(); });
        assert_eq!(commands.try_recv(), Ok(Command::Save("Film".into())));
        act(&mut page, &bench, write("Night"));
        act(&mut page, &bench, |ui| { ui.click("Replace").unwrap(); });
        assert!(commands.try_recv().is_err());
        act(&mut page, &bench, |ui| { ui.click("Replace?").unwrap(); });
        assert_eq!((commands.try_recv(), &*page.name), (Ok(Command::Save("Night".into())), ""));
    }

    #[test]
    fn warmth_grows_to_the_right() {
        assert_eq!([0.0, 0.5, 1.0].map(kelvins), [6500, 4500, 2500]);
        assert_eq!([6500, 4500, 2500, 9000].map(warmth), [0.0, 0.5, 1.0, 0.0]);
        assert_eq!([6500, 4000].map(shown), ["Neutral", "4000 K"]);
    }
}
