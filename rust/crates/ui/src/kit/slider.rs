//! Slider: one amount by drag, click, wheel or arrows.

use super::gauges::{share, tick};
use crate::{Element, Tokens, pressable::{Focus, GAP, notches, turns}};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::time::{Duration, Instant};
use iced::{Background, Border, Color, Event, Length, Rectangle, Renderer, Size, Theme, window};

const HEIGHT: f32 = 32.0;
const TRACK: f32 = 6.0;
const THUMB: f32 = 16.0;
/// After the last change the world has this long to follow; then the slider shows what the world says.
const GRACE: Duration = Duration::from_millis(500);

/// An amount the user sets: drag, click, wheel, arrows. Values are 0 to 1.
pub struct Slider<'a, M> {
    value: f32,
    change: Box<dyn Fn(f32) -> M + 'a>,
    fill: Color,
    step: f32,
    mark: Option<f32>,
    tokens: Tokens,
}

/// The message comes for every move; services take the latest of a burst.
pub fn slider<'a, M: Clone + 'a>(value: f32, change: impl Fn(f32) -> M + 'a, t: &Tokens) -> Slider<'a, M> {
    Slider { value: share(value), change: Box::new(change), fill: t.accent, step: 0.05, mark: None, tokens: *t }
}

impl<M> Slider<'_, M> {
    pub fn fill(mut self, color: Color) -> Self { self.fill = color; self }
    /// Of an arrow key or a wheel notch.
    pub fn step(mut self, step: f32) -> Self { self.step = step; self }
    /// A tick: "100%" on a volume that goes further.
    pub fn mark(mut self, at: f32) -> Self { self.mark = Some(at); self }

    fn shown(&self, state: &State) -> f32 {
        state.set.map_or(self.value, |(value, _)| value)
    }

    /// Where a value stands along the slider, in the surface.
    fn place(&self, value: f32, bounds: Rectangle) -> f32 {
        bounds.x + THUMB / 2.0 + (bounds.width - THUMB).max(0.0) * value
    }

    fn value_at(&self, place: f32, bounds: Rectangle) -> f32 {
        let (start, end) = (self.place(0.0, bounds), self.place(1.0, bounds));
        share((place - start) / (end - start))
    }

    fn choose(&self, value: f32, state: &mut State, shell: &mut Shell<'_, M>) {
        let value = share(value);
        if value != self.shown(state) {
            shell.publish((self.change)(value));
            shell.request_redraw();
        }
        state.set = Some((value, Instant::now()));
    }
}

#[derive(Default)]
struct State {
    focus: Focus,
    hovered: bool,
    /// While dragged: how far from the value's place the pointer took hold.
    grab: Option<f32>,
    /// What the user chose last and when: shown until the world has it, and the next step counts from here.
    set: Option<(f32, Instant)>,
    /// Touchpad pixels short of a notch.
    scrolled: f32,
}

impl<M> Widget<M, Theme, Renderer> for Slider<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, HEIGHT.into())
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, HEIGHT)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, _renderer: &Renderer, operation: &mut dyn Operation) {
        operation.focusable(None, layout.bounds(), &mut tree.state.downcast_mut::<State>().focus);
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let over = cursor.is_over(bounds);
        let free = !shell.is_event_captured();
        if !over {
            state.scrolled = 0.0;
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.focus.click(over && free);
                if let Some(point) = cursor.position_over(bounds).filter(|_| free) {
                    let off = point.x - self.place(self.shown(state), bounds);
                    // taking the thumb by its edge must not move it
                    let grab = if off.abs() <= THUMB / 2.0 { off } else { 0.0 };
                    state.grab = Some(grab);
                    self.choose(self.value_at(point.x - grab, bounds), state, shell);
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                // outside a list that scrolls the pointer only "levitates"
                if let (Some(grab), Some(point)) = (state.grab, cursor.land().position()) {
                    self.choose(self.value_at(point.x - grab, bounds), state, shell);
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.grab.take().is_some() => {
                state.set = Some((self.shown(state), Instant::now()));
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if over && free && turns(*delta) => {
                let notches = notches(&mut state.scrolled, *delta);
                if notches != 0 {
                    self.choose(self.shown(state) + notches as f32 * self.step, state, shell);
                }
                shell.capture_event();
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key: Key::Named(key), .. }) if state.focus.on && free => {
                let value = match key {
                    Named::ArrowLeft | Named::ArrowDown => self.shown(state) - self.step,
                    Named::ArrowRight | Named::ArrowUp => self.shown(state) + self.step,
                    Named::Home => 0.0,
                    Named::End => 1.0,
                    _ => return,
                };
                self.choose(value, state, shell);
                shell.capture_event();
            }
            Event::Window(window::Event::RedrawRequested(now)) if state.grab.is_none() => {
                if let Some((value, at)) = state.set {
                    // half a percent: services round
                    if *now >= at + GRACE || (value - self.value).abs() < 0.005 {
                        state.set = None;
                    } else {
                        shell.request_redraw_at(at + GRACE);
                    }
                }
            }
            _ => {}
        }
        let hover_changed = std::mem::replace(&mut state.hovered, over) != over && !matches!(event, Event::Window(_));
        if state.focus.outdated(event) || hover_changed {
            shell.request_redraw();
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, _viewport: &Rectangle, _renderer: &Renderer) -> mouse::Interaction {
        match tree.state.downcast_ref::<State>().grab {
            Some(_) => mouse::Interaction::Grabbing,
            None if cursor.is_over(layout.bounds()) => mouse::Interaction::Pointer,
            None => mouse::Interaction::None,
        }
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let (state, bounds, t) = (tree.state.downcast_ref::<State>(), layout.bounds(), &self.tokens);
        let (value, lit) = (self.shown(state), state.hovered || state.grab.is_some());
        let place = self.place(value, bounds);
        let paint = |renderer: &mut Renderer, bounds: Rectangle, radius: f32, fill: Background| {
            renderer.fill_quad(renderer::Quad { bounds, border: Border::default().rounded(radius), ..Default::default() }, fill);
        };

        let track = Rectangle { y: bounds.center_y() - TRACK / 2.0, height: TRACK, ..bounds };
        let thumb = Rectangle { x: place - THUMB / 2.0, y: bounds.center_y() - THUMB / 2.0, width: THUMB, height: THUMB };
        paint(renderer, track, TRACK / 2.0, if lit { t.track.scale_alpha(1.4) } else { t.track }.into());
        paint(renderer, Rectangle { width: place - bounds.x, ..track }, TRACK / 2.0, self.fill.into());
        if let Some(mark) = self.mark {
            // under the thumb it does not show: the value stands on it
            paint(renderer, tick(self.place(mark, bounds), track), 1.0, t.muted.into());
        }
        if lit || state.focus.on {
            paint(renderer, thumb, THUMB / 2.0, Color::WHITE.into());
        }
        state.focus.draw(renderer, thumb, GAP, THUMB / 2.0, t.focus);
    }
}

impl<'a, M: Clone + 'a> From<Slider<'a, M>> for Element<'a, M> {
    fn from(slider: Slider<'a, M>) -> Self {
        Element::new(slider)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Font, Point, mouse::ScrollDelta, window::RedrawRequest};

    /// A slider 116 px wide: its thumb travels 100. The passed value stays as the lagging world's.
    struct Bench {
        slider: Slider<'static, f32>,
        tree: Tree,
        node: layout::Node,
        renderer: Renderer,
        messages: Vec<f32>,
    }

    impl Bench {
        fn new(value: f32) -> Self {
            let t = Tokens::new(Font::DEFAULT, Color::BLACK, 0.5, 0.7);
            let slider = slider(value, |value| value, &t);
            let tree = Tree::new(&slider as &dyn Widget<f32, Theme, Renderer>);
            Self { slider, tree, node: layout::Node::new(Size::new(116.0, HEIGHT)), renderer: Renderer::new(Font::DEFAULT, 16.into()), messages: Vec::new() }
        }

        fn send(&mut self, event: Event, cursor: mouse::Cursor) -> RedrawRequest {
            let mut shell = Shell::new(&mut self.messages);
            let mut clipboard = iced::advanced::clipboard::Null;
            self.slider.update(&mut self.tree, &event, Layout::new(&self.node), cursor, &self.renderer, &mut clipboard, &mut shell, &Rectangle::INFINITE);
            shell.redraw_request()
        }

        fn mouse(&mut self, event: mouse::Event, x: f32) {
            self.send(Event::Mouse(event), mouse::Cursor::Available(Point::new(x, 16.0)));
        }

        fn frame(&mut self, now: Instant) -> RedrawRequest {
            self.send(Event::Window(window::Event::RedrawRequested(now)), mouse::Cursor::Unavailable)
        }

        fn shown(&self) -> f32 {
            self.slider.shown(self.tree.state.downcast_ref())
        }
    }

    const PRESS: mouse::Event = mouse::Event::ButtonPressed(mouse::Button::Left);
    const RELEASE: mouse::Event = mouse::Event::ButtonReleased(mouse::Button::Left);
    const MOVE: mouse::Event = mouse::Event::CursorMoved { position: Point::ORIGIN };

    #[test]
    fn a_drag_follows_the_pointer_and_then_the_world() {
        let mut bench = Bench::new(0.5);
        bench.mouse(PRESS, 62.0); // the thumb's middle is at 58
        assert!(bench.messages.is_empty(), "taking the thumb does not move it");
        bench.mouse(MOVE, 72.0);
        assert!((bench.shown() - 0.6).abs() < 0.001 && bench.messages.len() == 1);
        bench.frame(Instant::now() + GRACE * 9);
        assert!((bench.shown() - 0.6).abs() < 0.001, "the world lags as long as it likes");
        let away = Event::Mouse(MOVE);
        bench.send(away, mouse::Cursor::Levitating(Point::new(900.0, 300.0)));
        assert_eq!(bench.shown(), 1.0, "the drag goes on outside");
        bench.mouse(RELEASE, 900.0);
        bench.mouse(MOVE, 20.0);
        assert_eq!((bench.shown(), bench.messages.len()), (1.0, 2));

        assert!(matches!(bench.frame(Instant::now()), RedrawRequest::At(_)));
        assert_eq!(bench.shown(), 1.0, "no jump back while the world catches up");
        assert_eq!(bench.frame(Instant::now() + GRACE), RedrawRequest::Wait);
        assert_eq!(bench.shown(), 0.5, "the world did not agree");
    }

    #[test]
    fn a_click_jumps_and_the_ends_hold() {
        let mut bench = Bench::new(0.0);
        bench.mouse(PRESS, 83.0);
        bench.mouse(RELEASE, 83.0);
        bench.slider.value = 0.75;
        assert_eq!(bench.frame(Instant::now()), RedrawRequest::Wait, "the world agrees: nothing to wait for");
        for key in [Named::End, Named::ArrowRight, Named::Home, Named::ArrowDown, Named::ArrowUp] {
            bench.send(iced_test::simulator::press_key(key, None), mouse::Cursor::Unavailable);
        }
        assert_eq!(bench.messages, [0.75, 1.0, 0.0, 0.05]);
        bench.mouse(PRESS, 300.0);
        bench.send(iced_test::simulator::press_key(Named::End, None), mouse::Cursor::Unavailable);
        assert_eq!(bench.messages.len(), 4, "a click elsewhere took the focus");
    }

    #[test]
    fn quick_notches_add_up_before_the_world_follows() {
        let mut bench = Bench::new(0.5);
        let wheel = |delta| mouse::Event::WheelScrolled { delta };
        for _ in 0..3 {
            bench.mouse(wheel(ScrollDelta::Lines { x: 0.0, y: 1.0 }), 50.0);
            bench.mouse(wheel(ScrollDelta::Pixels { x: 0.0, y: 15.0 }), 50.0); // the same turn again
        }
        bench.mouse(wheel(ScrollDelta::Pixels { x: 0.0, y: -30.0 }), 50.0);
        bench.mouse(wheel(ScrollDelta::Pixels { x: 0.0, y: -30.0 }), 50.0);
        let steps: Vec<f32> = bench.messages.iter().map(|value| (value * 100.0).round()).collect();
        assert_eq!(steps, [55.0, 60.0, 65.0, 60.0]);
    }

    #[test]
    fn at_rest_no_frames() {
        let mut bench = Bench::new(0.5);
        assert_eq!(bench.frame(Instant::now()), RedrawRequest::Wait);
    }
}
