//! Amounts to look at.

use crate::{Element, Tokens, motion::Tween};
use iced::advanced::svg::{Handle, Renderer as _, Svg};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer};
use iced::{Border, Color, Event, Length, Rectangle, Renderer, Size, Theme, window};

/// 0 to 1, whatever came in.
#[allow(clippy::manual_clamp)] // `clamp` keeps NaN
pub(super) fn share(value: f32) -> f32 {
    value.max(0.0).min(1.0)
}

/// A mark across a bar at `x`, longer than the bar is thick: it shows on the fill and beside it.
pub(super) fn tick(x: f32, bar: Rectangle) -> Rectangle {
    Rectangle { x: x.round() - 1.0, width: 2.0, ..bar.expand([3.0, 0.0]) }
}

fn paint(renderer: &mut Renderer, bounds: Rectangle, radius: f32, color: Color) {
    renderer.fill_quad(renderer::Quad { bounds, border: Border::default().rounded(radius), ..Default::default() }, color);
}

const THICK: f32 = 6.0;

/// A bar, 0 to 1. `tick`: where it would be at an even pace.
pub fn meter<'a, M: 'a>(fraction: f32, color: Color, tick: Option<f32>, t: &Tokens) -> Element<'a, M> {
    Element::new(Meter { value: share(fraction), color, tick: tick.map(share), track: t.track, mark: t.fg })
}

struct Meter {
    value: f32,
    color: Color,
    tick: Option<f32>,
    track: Color,
    mark: Color,
}

#[derive(Default)]
struct State(Option<Tween>);

impl<M> Widget<M, Theme, Renderer> for Meter {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(THICK))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, THICK)
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, _layout: Layout<'_>, _cursor: mouse::Cursor, _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, _viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && Tween::frame(&mut tree.state.downcast_mut::<State>().0, [self.value; 4], *now)
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let value = tree.state.downcast_ref::<State>().0.map_or(self.value, |tween| tween.current()[0]);
        let bounds = layout.bounds();
        paint(renderer, bounds, THICK / 2.0, self.track);
        if value > 0.0 {
            paint(renderer, Rectangle { width: (bounds.width * value).max(bounds.height), ..bounds }, THICK / 2.0, self.color); // a little is still a dot
        }
        if let Some(at) = self.tick {
            paint(renderer, tick(bounds.x + 1.0 + (bounds.width - 2.0) * at, bounds), 1.0, self.mark);
        }
    }
}

/// A line over a soft area, oldest first, 0 to 1; `slots` values fill the width, fewer stand at the right.
pub fn graph<'a, M: 'a>(values: Vec<f32>, slots: usize, height: f32, color: Color, t: &Tokens) -> Element<'a, M> {
    Element::new(Chart { values, slots: Some(slots.max(2)), height, color, track: t.card_border })
}

/// Thin columns side by side, 0 to 1: the load of every core.
pub fn columns<'a, M: 'a>(values: Vec<f32>, height: f32, color: Color, t: &Tokens) -> Element<'a, M> {
    Element::new(Chart { values, slots: None, height, color, track: t.card_border })
}

struct Chart {
    values: Vec<f32>,
    /// `None`: columns.
    slots: Option<usize>,
    height: f32,
    color: Color,
    track: Color,
}

impl<M> Widget<M, Theme, Renderer> for Chart {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, self.height)
    }

    fn draw(
        &self, _tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if bounds.width < 1.0 || bounds.height < 1.0 {
            return;
        }
        if let Some(slots) = self.slots {
            paint(renderer, Rectangle { y: bounds.y + bounds.height - 1.0, height: 1.0, ..bounds }, 0.0, self.track);
            let values = &self.values[self.values.len().saturating_sub(slots)..];
            if values.len() > 1 {
                renderer.draw_svg(Svg::new(area(values, slots, bounds.size(), self.color)), bounds, *viewport);
            }
            return;
        }
        let pitch = bounds.width / self.values.len() as f32;
        let width = pitch - (pitch / 4.0).min(3.0);
        // the gap after the last one is given to all, so the row ends where the panel's text does
        let pitch = pitch + (pitch - width) / (self.values.len() as f32 - 1.0).max(1.0);
        for (index, value) in self.values.iter().enumerate() {
            let slot = Rectangle { x: bounds.x + pitch * index as f32, width, ..bounds };
            let filled = (bounds.height * share(*value)).max(2.0);
            paint(renderer, slot, 2.0, self.track);
            paint(renderer, Rectangle { y: slot.y + slot.height - filled, height: filled, ..slot }, 2.0, self.color);
        }
    }
}

/// tiny-skia draws no paths for widgets without the `canvas` feature; an SVG it draws smoothly and keeps between frames.
fn area(values: &[f32], slots: usize, size: Size, color: Color) -> Handle {
    let (width, height) = (size.width.round(), size.height.round());
    let gap = width / (slots - 1) as f32;
    let start = width - gap * (values.len() - 1) as f32;
    let points: Vec<String> = values.iter().enumerate()
        .map(|(index, value)| format!("{:.1} {:.1}", start + gap * index as f32, 1.0 + (height - 2.0) * (1.0 - share(*value)))).collect();
    let line = points.join("L");
    let ([r, g, b, _], alpha) = (color.into_rgba8(), color.a);
    Handle::from_memory(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><linearGradient id="a" x2="0" y2="1">
<stop stop-color="rgb({r},{g},{b})" stop-opacity="{}"/><stop offset="1" stop-color="rgb({r},{g},{b})" stop-opacity="{}"/></linearGradient>
<path d="M{line}L{width} {height}L{start:.1} {height}Z" fill="url(#a)"/>
<path d="M{line}" fill="none" stroke="rgb({r},{g},{b})" stroke-opacity="{alpha}" stroke-width="1.75" stroke-linejoin="round"/></svg>"##,
        alpha * 0.35, 0.0,
    ).into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::MOTION;
    use iced::time::Instant;
    use iced::{Font, window::RedrawRequest};

    #[test]
    fn a_meter_eases_and_then_rests() {
        let t = Tokens::new(Font::DEFAULT, Color::BLACK, 0.5, 0.7);
        let renderer = Renderer::new(Font::DEFAULT, 16.into());
        let node = layout::Node::new(Size::new(100.0, 6.0));
        let mut tree = Tree::new(meter::<()>(0.0, t.focus, None, &t));
        let mut frame = |value: f32, now| {
            let mut messages: Vec<()> = Vec::new();
            let mut shell = Shell::new(&mut messages);
            let event = Event::Window(window::Event::RedrawRequested(now));
            meter(value, t.focus, None, &t).as_widget_mut().update(
                &mut tree, &event, Layout::new(&node), mouse::Cursor::Unavailable, &renderer, &mut iced::advanced::clipboard::Null, &mut shell, &Rectangle::INFINITE,
            );
            shell.redraw_request() == RedrawRequest::NextFrame
        };
        let now = Instant::now();
        assert!(!frame(0.2, now), "the first show lands at once");
        assert!(!frame(0.2, now));
        assert!(frame(0.8, now) && frame(0.8, now + MOTION / 2));
        assert!(!frame(0.8, now + MOTION));
        assert!(frame(f32::NAN, now + MOTION));
        assert!(!frame(f32::NAN, now + MOTION * 2), "not a number is nothing, and not an endless animation");
    }
}
