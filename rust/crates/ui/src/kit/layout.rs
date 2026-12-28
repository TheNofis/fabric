//! How a panel is put together.

use crate::{Element, Pressable, Tokens, kit::{glyph, label, line}, pressable, pressable::Look, theme::{CONTROL, size}};
use iced::{Alignment::Center, Border, Color, Length::Fill, font::Weight, time::Duration, widget::{column, container, row, rule, scrollable, space, text, tooltip}};

/// The top line of a panel or a section: the way back, the title, its controls.
pub fn page_header<'a, M: Clone + 'a>(title: impl ToString, back: Option<M>, trailing: Option<Element<'a, M>>, t: &Tokens) -> Element<'a, M> {
    let title = label(title, size::TITLE, Weight::Semibold, t.fg, t);
    let title: Element<'a, M> = match back {
        Some(back) => pressable(row![glyph("󰅁", 18.0, 20.0, t.icon, t), title].spacing(4).align_y(Center), Look::quiet(t, CONTROL), t).padding([6, 10]).on_press(back).into(),
        None => container(title).padding([6, 10]).into(),
    };
    // the controls end where those of the rows below do
    container(row![title, space::horizontal()].push(trailing).align_y(Center)).padding(iced::Padding::ZERO.right(10)).into()
}

/// The name of a group of rows, with what switches the group.
pub fn heading<'a, M: 'a>(title: impl ToString, trailing: Option<Element<'a, M>>, t: &Tokens) -> Element<'a, M> {
    container(row![label(title, size::SMALL, Weight::Semibold, t.muted, t), space::horizontal()].push(trailing).align_y(Center)).padding([4, 10]).into()
}

/// A row of a list: device, network, preset. `selected`: it is the one in use.
pub fn list_row<'a, M: Clone + 'a>(icon: Element<'a, M>, title: impl ToString, detail: Option<String>, trailing: Option<Element<'a, M>>, selected: bool, t: &Tokens) -> Pressable<'a, M> {
    let weight = if selected { Weight::Semibold } else { Weight::Normal };
    let mut words = column![line(title, size::BODY, weight, t.fg, t)].spacing(2).width(Fill);
    if let Some(detail) = detail {
        words = words.push(line(detail, size::SMALL, Weight::Normal, t.muted, t));
    }
    let fill = t.track;
    let chip = container(icon).center(32).style(move |_| container::Style { background: Some(fill.into()), border: Border::default().rounded(16), ..container::Style::default() });
    let content = container(row![chip, words].push(trailing).spacing(10).align_y(Center)).center_y(iced::Length::Shrink);
    let rest = if selected { t.selected } else { Color::TRANSPARENT };
    pressable(content, Look { rest, ..Look::quiet(t, CONTROL) }, t).padding(8)
}

/// A short explanation or an error, wrapped.
pub fn note<'a, M: 'a>(value: impl ToString, color: Color, t: &Tokens) -> Element<'a, M> {
    container(text(value.to_string()).size(size::SMALL).font(t.font).color(color).line_height(1.4)).padding([2, 10]).into()
}

pub fn separator<'a, M: 'a>(t: &Tokens) -> Element<'a, M> {
    let color = t.card_border;
    rule::horizontal(1).style(move |_| rule::Style { color, radius: 0.0.into(), fill_mode: rule::FillMode::Full, snap: true }).into()
}

/// Takes the height it needs, up to `max`, then scrolls. No tooltip or ring is cut at its sides.
pub fn scroll<'a, M: 'a>(content: impl Into<Element<'a, M>>, max: f32, t: &Tokens) -> Element<'a, M> {
    let (rest, held) = (t.track, t.faint);
    let bar = scrollable::Scrollbar::new().width(4).scroller_width(4).margin(3).spacing(2); // the margins can be grabbed too
    let list = scrollable(content).direction(scrollable::Direction::Vertical(bar)).style(move |theme, status| {
        let color = match status {
            scrollable::Status::Hovered { is_vertical_scrollbar_hovered: true, .. } | scrollable::Status::Dragged { .. } => held,
            _ => rest,
        };
        let scroller = scrollable::Scroller { background: color.into(), border: Border::default().rounded(2) };
        let rail = scrollable::Rail { background: None, border: Border::default(), scroller };
        scrollable::Style { container: container::Style::default(), vertical_rail: rail, ..scrollable::default(theme, status) }
    });
    container(list).max_height(max).into()
}

/// What an icon alone does not say: shown after a rest of the pointer.
pub fn hint<'a, M: 'a>(content: impl Into<Element<'a, M>>, words: impl ToString, t: &Tokens) -> Element<'a, M> {
    let words = text(words.to_string()).size(size::SMALL).font(t.font).color(t.fg);
    // it lies on the panel's own text
    let glass = Color { a: 1.0, ..t.surface };
    let border = Border { color: t.track, width: 1.0, radius: 8.0.into() };
    let bubble = container::Style { background: Some(glass.into()), border, ..container::Style::default() };
    // an overlay of the surface: the panel cannot clip it
    tooltip(content, container(words).max_width(280).padding([1, 4]), tooltip::Position::Bottom)
        .gap(4).padding(5).delay(Duration::from_millis(500)).style(move |_| bubble).into()
}
