use super::{ACCEPT, Auth, FIELD, Message, REPEAT, prompt};
use crate::feature::Cx;
use iced::{Alignment::Center, Color, Element, Font, Length::Fill, font::Weight, widget::{column, container, row, space, text, text::Wrapping}};
use shell_core::services::auth::{Prompt, Secret};
use shell_ui::{Kind, Tokens, button, glyph, hint, icon_button, panel, pressable, pressable::Look, scroll, text_field, theme::size};

const WIDTH: f32 = 400.0;
const PADDING: f32 = 12.0;
/// The text of a row starts this far inside it.
const INSET: f32 = 10.0;

impl Auth {
    pub(super) fn dialog<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let Some(prompt) = prompt(cx) else { return space().into() };
        let mut why = column![wrapped(&prompt.title, size::TITLE, Weight::Semibold, t.fg, t)].spacing(6).padding([6.0, INSET]).width(Fill);
        if !prompt.message.is_empty() {
            why = why.push(wrapped(&prompt.message, size::BODY, Weight::Normal, t.fg, t));
        }
        // a caller may say a lot: the buttons stay on the screen
        let mut content = column![scroll(why, cx.output.height as f32 * 0.4, t)].spacing(8).width(WIDTH - 2.0 * PADDING);
        if prompt.password {
            content = content.push(self.fields(prompt, t));
        }
        content = content.push(self.status(prompt, cx));
        if let Some((title, _)) = &prompt.choice {
            content = content.push(self.checkbox(title, prompt.busy, t));
        }

        let mut accept = button(&prompt.accept, Kind::Primary, t).id(ACCEPT);
        if self.ready(prompt) {
            accept = accept.on_press(Message::Submit);
        }
        let buttons = row![space::horizontal(), button(&prompt.cancel, Kind::Plain, t).on_press(Message::Cancel), accept].spacing(8).padding(iced::Padding::ZERO.top(4));
        panel(content.push(buttons), shell_ui::theme::PANEL, PADDING, t)
    }

    fn fields<'a>(&'a self, prompt: &'a Prompt, t: &Tokens) -> Element<'a, Message> {
        let field = |value: &'a Secret, id, message: fn(Secret) -> Message, enter, invalid| {
            let field = text_field("", value.expose(), id, move |text| message(Secret::new(text)), t).on_submit(enter).invalid(invalid);
            if self.revealed { field } else { field.secure() }
        };
        let name = |title: &'a str| container(wrapped(title, size::SMALL, Weight::Normal, t.muted, t)).padding([0.0, INSET]);
        let failed = prompt.error.is_some() && !prompt.busy && self.password.expose().is_empty();
        let mut line = row![field(&self.password, FIELD, Message::Password, if prompt.repeat { Message::Next } else { Message::Submit }, failed)].spacing(4).align_y(Center);
        if !prompt.echo {
            let (icon, words) = if self.revealed { ("\u{F0209}", "Hide password") } else { ("\u{F0208}", "Show password") };
            line = line.push(hint(icon_button(icon, false, t).on_press(Message::Reveal), words, t));
        }
        let mut fields = column![].spacing(6);
        if !prompt.label.is_empty() {
            fields = fields.push(name(&prompt.label));
        }
        fields = fields.push(line);
        if prompt.repeat {
            let again = field(&self.repeat, REPEAT, Message::Repeat, Message::Submit, self.mismatch);
            fields = fields.push(name("Confirm password")).push(row![again, space().width(32)].spacing(4)); // as wide as the first
        }
        fields.into()
    }

    fn checkbox<'a>(&self, title: &'a str, busy: bool, t: &Tokens) -> Element<'a, Message> {
        let (icon, color) = if self.choice { ("\u{F0132}", t.focus) } else { ("\u{F0131}", t.muted) };
        let content = row![glyph(icon, 18.0, 20.0, color, t), wrapped(title, size::BODY, Weight::Normal, t.fg, t)].spacing(8).align_y(Center).width(Fill);
        let row = pressable(content, Look::quiet(t, 8.0), t).padding([8.0, INSET]);
        if busy { row } else { row.on_press(Message::Choice) }.into()
    }

    /// What went wrong, what is going on, and what the keyboard does to a hidden password. Its line is always there:
    /// the dialog does not jump.
    fn status<'a>(&'a self, prompt: &'a Prompt, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let mut lines = column![].spacing(2);
        if self.mismatch {
            lines = lines.push(wrapped("Passwords do not match", size::SMALL, Weight::Normal, t.critical, t));
        } else if let Some(error) = &prompt.error {
            lines = lines.push(wrapped(error, size::SMALL, Weight::Normal, if prompt.busy { t.muted } else { t.critical }, t));
        } else if prompt.busy {
            lines = lines.push(wrapped("Checking…", size::SMALL, Weight::Normal, t.muted, t));
        }
        if prompt.password && !prompt.busy {
            let caps = cx.world.keyboard.as_ref().is_some_and(|keyboard| keyboard.caps);
            let layout = cx.world.compositor.as_ref().and_then(|c| c.layout.as_deref()).filter(|name| *name != "us").map(|name| format!("Layout: {}", name.to_uppercase()));
            let words: Vec<_> = caps.then(|| "Caps Lock is on".to_owned()).into_iter().chain(layout).collect();
            if !words.is_empty() {
                lines = lines.push(wrapped(words.join(" · "), size::SMALL, Weight::Normal, if caps { t.warning } else { t.muted }, t));
            }
        }
        let height = if prompt.password { 18.0 } else { 0.0 };
        row![lines.width(Fill), space().height(height)].padding([0.0, INSET]).into()
    }
}

fn wrapped<'a>(value: impl text::IntoFragment<'a>, size: f32, weight: Weight, color: Color, t: &Tokens) -> Element<'a, Message> {
    text(value).size(size).font(Font { weight, ..t.font }).color(color).line_height(1.4).wrapping(Wrapping::WordOrGlyph).into()
}
