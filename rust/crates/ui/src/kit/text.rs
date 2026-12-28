//! Text in the shell's font.

use crate::{Element, Tokens};
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Layout, Widget, layout, mouse, renderer};
use iced::widget::{column, space, text::Wrapping};
use iced::{Alignment, Color, Font, Length, Point, Rectangle, Renderer, Size, Theme, Vector, alignment, font::Weight};

type Paragraph = <Renderer as text::Renderer>::Paragraph;

pub(super) fn weighted(font: Font, weight: Weight) -> Font {
    Font { weight, ..font }
}

fn shape(content: &str, size: f32, font: Font) -> Paragraph {
    Paragraph::with_text(text::Text {
        content, bounds: Size::INFINITE, size: size.into(), line_height: text::LineHeight::default(), font,
        align_x: text::Alignment::Default, align_y: alignment::Vertical::Top, shaping: text::Shaping::default(), wrapping: Wrapping::None,
    })
}

/// One line of text at its natural width.
pub fn label<'a, M: 'a>(value: impl ToString, size: f32, weight: Weight, color: Color, t: &Tokens) -> Element<'a, M> {
    iced::widget::text(value.to_string()).size(size).font(weighted(t.font, weight)).color(color).wrapping(Wrapping::None).into()
}

/// One line that takes the width it is given and ends in "…" when it does not fit.
pub fn line<'a, M: 'a>(value: impl ToString, size: f32, weight: Weight, color: Color, t: &Tokens) -> Element<'a, M> {
    let value = value.to_string().replace(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'), " ");
    Element::new(Line { value, size, font: weighted(t.font, weight), color, end: false })
}

/// The same, at the right edge of its place.
pub fn line_end<'a, M: 'a>(value: impl ToString, size: f32, weight: Weight, color: Color, t: &Tokens) -> Element<'a, M> {
    Element::new(Line { value: value.to_string(), size, font: weighted(t.font, weight), color, end: true })
}

/// A Nerd Font icon in a slot at least `slot` wide, centred: labels after different icons start equally far.
pub fn glyph<'a, M: 'a>(icon: impl ToString, size: f32, slot: f32, color: Color, t: &Tokens) -> Element<'a, M> {
    let icon = iced::widget::text(icon.to_string()).size(size).font(t.icons).color(color).wrapping(Wrapping::None);
    column![icon, space().width(slot)].align_x(Alignment::Center).into()
}

/// Text whose digits all take the same width, so a ticking value does not jitter (iced cannot ask for `tnum`).
pub fn digits<'a, M: 'a>(value: impl ToString, size: f32, weight: Weight, color: Color, t: &Tokens) -> Element<'a, M> {
    Element::new(Digits { value: value.to_string(), size, font: weighted(t.font, weight), color })
}

struct Line {
    value: String,
    size: f32,
    font: Font,
    color: Color,
    end: bool,
}

/// Shaped once per text; the cut one also once per width.
#[derive(Default)]
struct LineState {
    shaped: Option<(String, f32, Font, Paragraph)>,
    cut: Option<(f32, Paragraph)>,
}

impl Line {
    fn cut(&self, full: &Paragraph, width: f32) -> Paragraph {
        let room = (width - shape("…", self.size, self.font).min_width()).max(0.0);
        let mut end = full.hit_test(Point::new(room, full.min_height() / 2.0)).map_or(0, text::Hit::cursor);
        loop {
            // the hit is the nearest gap between letters, so it may be one letter too far
            let kept = &self.value[..self.value.floor_char_boundary(end)];
            let paragraph = shape(&format!("{}…", kept.trim_end()), self.size, self.font);
            if kept.is_empty() || paragraph.min_width() <= width {
                return paragraph;
            }
            end = kept.len() - 1;
        }
    }
}

impl<M> Widget<M, Theme, Renderer> for Line {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<LineState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(LineState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let state = tree.state.downcast_mut::<LineState>();
        let width = limits.max().width;
        if !state.shaped.as_ref().is_some_and(|(value, size, font, _)| *value == self.value && (*size, *font) == (self.size, self.font)) {
            *state = LineState { shaped: Some((self.value.clone(), self.size, self.font, shape(&self.value, self.size, self.font))), cut: None };
        }
        let mut natural = Size::ZERO;
        if let Some((.., full)) = &state.shaped {
            natural = full.min_bounds();
            if natural.width <= width {
                state.cut = None;
            } else if state.cut.as_ref().is_none_or(|(at, _)| *at != width) {
                state.cut = Some((width, self.cut(full, width)));
            }
        }
        layout::Node::new(limits.resolve(Length::Fill, Length::Shrink, natural))
    }

    fn operate(&mut self, _tree: &mut Tree, layout: Layout<'_>, _renderer: &Renderer, operation: &mut dyn Operation) {
        operation.text(None, layout.bounds(), &self.value);
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<LineState>();
        let shown = state.cut.as_ref().map(|(_, cut)| cut).or(state.shaped.as_ref().map(|(.., full)| full));
        if let Some(paragraph) = shown {
            let free = if self.end { (layout.bounds().width - paragraph.min_width()).max(0.0) } else { 0.0 };
            renderer.fill_paragraph(paragraph, layout.position() + Vector::new(free, 0.0), self.color, *viewport);
        }
    }
}

struct Digits {
    value: String,
    size: f32,
    font: Font,
    color: Color,
}

/// The ten digits are shaped once; a new value only puts them in new places.
struct DigitsState {
    size: f32,
    font: Font,
    digits: [Paragraph; 10],
    value: String,
    pieces: Vec<(Paragraph, f32)>,
    width: f32,
}

impl DigitsState {
    fn new(size: f32, font: Font) -> Self {
        Self { size, font, digits: std::array::from_fn(|n| shape(&n.to_string(), size, font)), value: String::new(), pieces: Vec::new(), width: 0.0 }
    }

    fn place(&mut self, value: &str) {
        let slot = self.digits.iter().map(Paragraph::min_width).fold(0.0, f32::max);
        (self.pieces, self.width) = (Vec::new(), 0.0);
        for run in value.split_inclusive(|c: char| c.is_ascii_digit()) {
            let digit = run.bytes().last().filter(u8::is_ascii_digit);
            let between = &run[..run.len() - usize::from(digit.is_some())];
            if !between.is_empty() {
                let paragraph = shape(between, self.size, self.font);
                let width = paragraph.min_width();
                self.pieces.push((paragraph, self.width));
                self.width += width;
            }
            if let Some(digit) = digit {
                let paragraph = &self.digits[usize::from(digit - b'0')];
                self.pieces.push((paragraph.clone(), self.width + (slot - paragraph.min_width()) / 2.0));
                self.width += slot;
            }
        }
        self.value = value.to_owned();
    }
}

impl<M> Widget<M, Theme, Renderer> for Digits {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<DigitsState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(DigitsState::new(self.size, self.font))
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let state = tree.state.downcast_mut::<DigitsState>();
        if (state.size, state.font) != (self.size, self.font) {
            *state = DigitsState::new(self.size, self.font);
        }
        if state.value != self.value {
            state.place(&self.value);
        }
        let natural = Size::new(state.width, state.digits[0].min_height());
        layout::Node::new(limits.resolve(Length::Shrink, Length::Shrink, natural))
    }

    fn operate(&mut self, _tree: &mut Tree, layout: Layout<'_>, _renderer: &Renderer, operation: &mut dyn Operation) {
        operation.text(None, layout.bounds(), &self.value);
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for (paragraph, x) in &tree.state.downcast_ref::<DigitsState>().pieces {
            renderer.fill_paragraph(paragraph, layout.position() + Vector::new(*x, 0.0), self.color, *viewport);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FONT: Font = Font::with_name("Fira Sans"); // iced_test brings it: the same widths on every machine

    #[test]
    fn a_long_line_is_cut_and_a_short_one_is_not() {
        let line = |value: &str| Line { value: value.into(), size: 13.0, font: FONT, color: Color::WHITE, end: false };
        for value in ["A notification title that cannot fit", "Ни одна длинная строка сюда не влезет", "👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦", "WWWWWWWWWWWWWWWWWWWWWWWWW"] {
            let full = shape(value, 13.0, FONT);
            for width in [12.0, 40.0, 77.0, 90.0] {
                let cut = line(value).cut(&full, width);
                assert!(cut.min_width() <= width, "{value} at {width}: {}", cut.min_width());
            }
            assert!(line(value).cut(&full, 90.0).min_width() > 60.0, "{value}: cut too early");
        }
        assert!(line("abc").cut(&shape("abc", 13.0, FONT), 0.0).min_width() > 0.0, "no room at all: only the dots, and no endless loop");
    }

    #[test]
    fn digits_do_not_change_the_width() {
        let mut state = DigitsState::new(13.0, FONT);
        let mut width = |value: &str| { state.place(value); state.width };
        assert_eq!(width("11:11"), width("08:45"));
        assert!(width("8%") > width("8"));
        assert_eq!(width(""), 0.0);
        assert!(width("Thu 01 Oct") > width("01"));
    }
}
