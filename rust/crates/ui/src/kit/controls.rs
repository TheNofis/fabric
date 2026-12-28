//! What the user presses, drags and types into.

use super::{label, text::weighted};
use crate::{Element, Pressable, Tokens, pressable, pressable::{GAP, Look}, theme::{CONTROL, size}};
use iced::{Border, Color, Length, font::Weight, widget::{Id, container, text, text::Wrapping, text_input}};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The one main action of a panel.
    Primary,
    Plain,
    /// It cannot be undone.
    Danger,
    /// Text alone until hovered.
    Quiet,
}

/// A text button. Without `on_press` it is disabled and looks so.
pub fn button<'a, M: Clone + 'a>(title: impl ToString, kind: Kind, t: &Tokens) -> Pressable<'a, M> {
    let look = |rest, hover, pressed| Look { rest, hover, pressed, radius: CONTROL };
    let red = |share: f32| { let c = t.critical_fill; Color { r: c.r * share, g: c.g * share, b: c.b * share, ..c } };
    let (look, color) = match kind {
        Kind::Primary => (look(t.accent_fill, t.accent_fill_hover, t.accent_fill_active), t.ink),
        Kind::Danger => (look(red(1.0), red(0.88), red(0.76)), Color::WHITE),
        Kind::Plain => (look(t.hover, t.track, t.pressed), t.fg),
        Kind::Quiet => (Look::quiet(t, CONTROL), t.accent_text),
    };
    let title = text(title.to_string()).size(size::BODY).font(weighted(t.font, Weight::Semibold)).wrapping(Wrapping::None);
    let button = pressable(container(title).center_y(32), look, t).padding([0, 14]);
    Pressable { gap: GAP, ink: Some(color), ..button }
}

/// A round 32 px button. `lit`: what it switches is on.
pub fn icon_button<'a, M: Clone + 'a>(icon: impl ToString, lit: bool, t: &Tokens) -> Pressable<'a, M> {
    let (look, color) = if lit { (Look { rest: t.accent_fill, hover: t.accent_fill_hover, pressed: t.accent_fill_active, radius: 999.0 }, t.ink) } else { (Look::quiet(t, 999.0), t.icon) };
    let icon = text(icon.to_string()).size(17).font(t.icons).wrapping(Wrapping::None);
    Pressable { gap: GAP, ink: Some(color), ..pressable(container(icon).center(32), look, t) }
}

/// One of a few, side by side.
pub fn segmented<'a, M: Clone + 'a>(options: &[&str], selected: usize, pick: impl Fn(usize) -> M, t: &Tokens) -> Element<'a, M> {
    let segments = options.iter().enumerate().map(|(index, name)| {
        let picked = index == selected;
        let name = container(label(name, size::BODY, Weight::Medium, if picked { t.ink } else { t.fg }, t)).center_x(Length::Fill).center_y(30);
        let segment = pressable(name, Look::quiet(t, 7.0), t).on_press(pick(index));
        // on the thumb the ring would hardly show
        Pressable { ring: if picked { t.ink } else { t.focus }, ..segment }.into()
    });
    let bed = container::Style { background: Some(t.card_border.into()), border: Border::default().rounded(9), ..Default::default() };
    container(super::glide(segments.collect(), Some(selected), t.accent_fill, 7.0)).padding(2).style(move |_| bed).into()
}

pub struct TextField<'a, M> {
    input: text_input::TextInput<'a, M>,
    invalid: bool,
    tokens: Tokens,
}

/// A framed one-line entry. The caller shows what is wrong beside it.
pub fn text_field<'a, M: Clone + 'a>(hint: &str, value: &str, id: impl Into<Id>, on_input: impl Fn(String) -> M + 'a, t: &Tokens) -> TextField<'a, M> {
    TextField { input: text_input(hint, value).id(id).on_input(on_input).size(size::BODY).font(t.font).padding([9, 12]), invalid: false, tokens: *t }
}

impl<M: Clone> TextField<'_, M> {
    /// Dots instead of letters.
    pub fn secure(mut self) -> Self { self.input = self.input.secure(true); self }
    pub fn invalid(mut self, invalid: bool) -> Self { self.invalid = invalid; self }
    pub fn on_submit(mut self, message: M) -> Self { self.input = self.input.on_submit(message); self }
}

impl<'a, M: Clone + 'a> From<TextField<'a, M>> for Element<'a, M> {
    fn from(field: TextField<'a, M>) -> Self {
        let (t, invalid) = (field.tokens, field.invalid);
        field.input.style(move |_, status| {
            let color = if invalid { t.critical } else if matches!(status, text_input::Status::Focused { .. }) { t.focus } else { Color::TRANSPARENT };
            text_input::Style {
                background: t.card_hover.into(), border: iced::Border { color, width: 2.0, radius: CONTROL.into() }, icon: t.muted,
                placeholder: t.hint, value: t.fg, selection: t.accent_fill.scale_alpha(0.35),
            }
        }).into()
    }
}
