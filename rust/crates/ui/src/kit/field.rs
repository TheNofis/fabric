//! Text entry.

use crate::{Element, Tokens};
use iced::{Border, Color, widget::{Id, text_input}};

/// The large search entry: no frame of its own, the placeholder stays until something is typed.
pub fn search_field<'a, M: Clone + 'a>(hint: &'a str, value: &'a str, id: Id, on_input: impl Fn(String) -> M + 'a, on_submit: M, t: &Tokens) -> Element<'a, M> {
    let style = text_input::Style {
        background: Color::TRANSPARENT.into(), border: Border::default(), icon: t.muted, placeholder: t.hint, value: t.fg, selection: t.accent_fill.scale_alpha(0.35),
    };
    text_input(hint, value).id(id).on_input(on_input).on_submit(on_submit).size(20).font(t.font).padding(0).style(move |_, _| style).into()
}
