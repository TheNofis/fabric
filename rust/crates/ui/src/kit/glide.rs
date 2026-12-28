//! Glide: children in a line with a thumb under the picked one; the thumb slides instead of jumping.

use crate::{Element, motion::Tween};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::time::{Duration, Instant};
use iced::{Border, Color, Event, Length, Rectangle, Renderer, Size, Theme, Vector, widget::{column, row}, window};

/// Picks that follow each other faster than this (a held arrow key) are chased at a steady speed.
const CHASE: Duration = Duration::from_millis(80);

pub struct Glide<'a, M> {
    children: Vec<Element<'a, M>>,
    selected: Option<usize>,
    vertical: bool,
    spacing: f32,
    fill: Color,
    radius: f32,
    version: u64,
}

pub fn glide<'a, M: 'a>(children: Vec<Element<'a, M>>, selected: Option<usize>, fill: Color, radius: f32) -> Glide<'a, M> {
    Glide { children, selected, vertical: false, spacing: 0.0, fill, radius, version: 0 }
}

impl<M> Glide<'_, M> {
    pub fn vertical(mut self) -> Self { self.vertical = true; self }
    pub fn spacing(mut self, spacing: f32) -> Self { self.spacing = spacing; self }
    /// A new version means a new list: the thumb lands at once instead of gliding.
    pub fn version(mut self, version: u64) -> Self { self.version = version; self }
}

impl<'a, M: 'a> From<Glide<'a, M>> for Element<'a, M> {
    fn from(g: Glide<'a, M>) -> Self {
        let Glide { selected, fill, radius, version, .. } = g;
        let line = if g.vertical { column(g.children).spacing(g.spacing).into() } else { row(g.children).spacing(g.spacing).into() };
        Element::new(Thumbed { line, selected, fill, radius, version })
    }
}

/// The row or column with the thumb painted beneath it.
struct Thumbed<'a, M> {
    line: Element<'a, M>,
    selected: Option<usize>,
    fill: Color,
    radius: f32,
    version: u64,
}

struct Thumb {
    selected: usize,
    version: u64,
    /// x, y, width, height from the line's corner: a line that moves as a whole takes its thumb along.
    place: Tween,
    moved: Instant,
}

#[derive(Default)]
struct State(Option<Thumb>);

impl State {
    fn aim(&mut self, target: Option<(usize, [f32; 4])>, version: u64, now: Instant) {
        let Some((selected, target)) = target else { return self.0 = None };
        match &mut self.0 {
            Some(thumb) if thumb.version == version => {
                thumb.place.now = now;
                if thumb.selected != selected {
                    let gap = now - thumb.moved;
                    // a slower hand gets the easing: it is mostly there in a third of the time, a leg only at the next row
                    if thumb.place.running() && gap < CHASE { thumb.place.chase(target, gap) } else { thumb.place.go(target) }
                    (thumb.selected, thumb.moved) = (selected, now);
                }
                thumb.place.to = target; // the picked child itself may have moved or grown
            }
            thumb => *thumb = Some(Thumb { selected, version, place: Tween::still(target, now), moved: now }),
        }
    }
}

impl<M> Widget<M, Theme, Renderer> for Thumbed<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.line)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.line));
    }

    fn size(&self) -> Size<Length> {
        self.line.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.line.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.line.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer,
        clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle,
    ) {
        self.line.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let corner = layout.position();
            let target = self.selected.and_then(|index| {
                let child = layout.children().nth(index)?.bounds();
                Some((index, [child.x - corner.x, child.y - corner.y, child.width, child.height]))
            });
            let state = tree.state.downcast_mut::<State>();
            state.aim(target, self.version, *now);
            if state.0.as_ref().is_some_and(|thumb| thumb.place.running()) {
                shell.request_redraw();
            }
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.line.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Some(thumb) = &tree.state.downcast_ref::<State>().0 {
            let [x, y, width, height] = thumb.place.current();
            let bounds = Rectangle { x, y, width, height } + (layout.position() - iced::Point::ORIGIN);
            let border = Border { radius: self.radius.into(), ..Border::default() };
            renderer.fill_quad(renderer::Quad { bounds, border, ..Default::default() }, self.fill);
        }
        self.line.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.line.as_widget_mut().overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumb_glides_between_picks_and_jumps_to_a_new_list() {
        let place = |state: &State| state.0.as_ref().map(|thumb| (thumb.place.current()[0], thumb.place.running()));
        let at = |index: usize| Some((index, [index as f32 * 40.0, 0.0, 40.0, 32.0]));
        let (mut state, mut now) = (State::default(), Instant::now());
        state.aim(at(1), 0, now);
        assert_eq!(place(&state), Some((40.0, false)), "the first show lands at once");
        state.aim(at(2), 0, now);
        now += Duration::from_millis(40);
        state.aim(at(2), 0, now);
        let (x, running) = place(&state).unwrap();
        assert!(running && x > 40.0 && x < 80.0);
        state.aim(at(0), 0, now);
        assert_eq!(place(&state), Some((x, true)), "a new target starts from the drawn place");
        state.aim(at(3), 1, now);
        assert_eq!(place(&state), Some((120.0, false)), "a new list lands at once");
        state.aim(Some((3, [130.0, 0.0, 40.0, 32.0])), 1, now);
        assert_eq!(place(&state), Some((130.0, false)), "it follows a child that moved");
        state.aim(None, 1, now);
        assert_eq!(place(&state), None);
    }

    /// The runtime's part: frames come only when something asks for one. Whatever the pointer did in between, when they
    /// stop the thumb lies under the picked row.
    #[test]
    fn the_thumb_rests_only_under_the_picked_row() {
        let renderer = Renderer::new(iced::Font::DEFAULT, 16.into());
        let list = |selected: usize| -> Element<'static, ()> {
            glide((0..6).map(|_| iced::widget::space().width(100).height(40).into()).collect(), Some(selected), Color::WHITE, 0.0).vertical().into()
        };
        let mut element = list(0);
        let mut tree = Tree::new(&element);
        let mut now = Instant::now();
        let mut frame = |selected: usize, now: Instant| {
            element = list(selected);
            tree.diff(&element);
            let node = element.as_widget_mut().layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, Size::new(400.0, 400.0)));
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            element.as_widget_mut().update(
                &mut tree, &Event::Window(window::Event::RedrawRequested(now)), Layout::new(&node), mouse::Cursor::Unavailable, &renderer,
                &mut iced::advanced::clipboard::Null, &mut shell, &Rectangle::INFINITE,
            );
            let more = shell.redraw_request() == window::RedrawRequest::NextFrame;
            (more, tree.state.downcast_ref::<State>().0.as_ref().unwrap().place.current()[1] / 40.0)
        };
        frame(0, now);
        let mut random = 7_u64;
        let mut next = |below: u64| { random = random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1); (random >> 33) % below };
        for _ in 0..2000 {
            let mut selected = 0;
            for _ in 0..=next(4) {
                for _ in 0..=next(2) { selected = next(6) as usize } // several picks may fall between two frames
                now += Duration::from_millis([0, 1, 16, 100, 230, 5000][next(6) as usize]);
                frame(selected, now);
            }
            let started = now;
            let (mut more, mut row) = frame(selected, now);
            while more {
                now += Duration::from_millis([4, 16, 700][next(3) as usize]);
                (more, row) = frame(selected, now);
            }
            assert_eq!(row, selected as f32);
            assert!(now - started < Duration::from_millis(220 + 700), "it takes one MOTION, not longer");
        }
    }

    /// The pointer goes down the rows, one every 160 ms.
    #[test]
    fn a_moving_pointer_mostly_sees_the_thumb_under_its_row() {
        let (mut state, mut now, mut wrong) = (State::default(), Instant::now(), 0);
        for row in 0..20 {
            for _ in 0..160 {
                state.aim(Some((row, [0.0, row as f32, 1.0, 1.0])), 0, now);
                wrong += i32::from((state.0.as_ref().unwrap().place.current()[1] - row as f32).abs() > 0.5);
                now += Duration::from_millis(1);
            }
        }
        assert!(wrong < 20 * 160 / 4, "{wrong} ms of 3200 it was nearer to another row"); // chasing: 34 %
    }
}
