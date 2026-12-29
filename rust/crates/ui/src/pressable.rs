//! Pressable: mouse, Tab focus, Enter/Space and the ring under every control of the kit.

use crate::{Element, Tokens, motion::Tween};
use iced::advanced::widget::{Operation, Tree, operation::Focusable, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::{Border, Color, Event, Length, Padding, Point, Rectangle, Renderer, Size, Theme, Vector, widget::Id, window};

/// Touchpad pixels that make one wheel notch.
const NOTCH: f32 = 40.0;
const RING: f32 = 2.0;
/// From a filled control to its ring, the ring included: on the fill itself it would not show.
pub(crate) const GAP: f32 = 4.0;
/// Of a disabled control.
const DIM: f32 = 0.4;

/// Fills by state. The transitions between them are eased.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub rest: Color,
    pub hover: Color,
    pub pressed: Color,
    pub radius: f32,
}

impl Look {
    /// Invisible until hovered: bar buttons, rows.
    pub fn quiet(t: &Tokens, radius: f32) -> Self {
        Self { rest: Color::TRANSPARENT, hover: t.hover, pressed: t.pressed, radius }
    }

    pub fn card(t: &Tokens, radius: f32) -> Self {
        Self { rest: t.card, hover: t.card_hover, pressed: t.pressed, radius }
    }
}

pub struct Pressable<'a, M> {
    pub(crate) content: Element<'a, M>,
    pub(crate) look: Look,
    pub(crate) ring: Color,
    pub(crate) id: Option<Id>,
    pub(crate) padding: Padding,
    pub(crate) press: Option<Box<dyn Fn(Rectangle) -> M + 'a>>,
    pub(crate) middle: Option<M>,
    pub(crate) right: Option<Box<dyn Fn(Rectangle) -> M + 'a>>,
    pub(crate) scroll: Option<Box<dyn Fn(bool) -> M + 'a>>,
    pub(crate) hover: Option<M>,
    pub(crate) focusable: bool,
    /// What is pressed reaches this far above and below what is drawn.
    pub(crate) reach: f32,
    /// Between the shape and its ring; 0 draws the ring inside.
    pub(crate) gap: f32,
    /// The content's own colour. A control that sets it fades while it is disabled.
    pub(crate) ink: Option<Color>,
}

/// Without a handler it is disabled: no hover, no focus.
pub fn pressable<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, look: Look, t: &Tokens) -> Pressable<'a, M> {
    Pressable {
        content: content.into(), look, ring: t.focus, id: None, padding: Padding::ZERO,
        press: None, middle: None, right: None, scroll: None, hover: None, focusable: true, reach: 0.0, gap: 0.0, ink: None,
    }
}

impl<'a, M: Clone + 'a> Pressable<'a, M> {
    pub fn on_press(self, message: M) -> Self {
        self.on_press_at(move |_| message.clone())
    }
    /// The message gets the control's bounds in its surface: a panel opens under them.
    pub fn on_press_at(mut self, message: impl Fn(Rectangle) -> M + 'a) -> Self { self.press = Some(Box::new(message)); self }
    pub fn on_middle(mut self, message: M) -> Self { self.middle = Some(message); self }
    pub fn on_right_at(mut self, message: impl Fn(Rectangle) -> M + 'a) -> Self { self.right = Some(Box::new(message)); self }
    /// true: up. One message per wheel notch; touchpad pixels add up to notches.
    pub fn on_scroll(mut self, message: impl Fn(bool) -> M + 'a) -> Self { self.scroll = Some(Box::new(message)); self }
    /// The pointer moved onto it, or moved again after a key press (arrows may have taken the selection away).
    /// Not sent when the control appears under a resting pointer.
    pub fn on_hover(mut self, message: M) -> Self { self.hover = Some(message); self }
    pub fn id(mut self, id: impl Into<Id>) -> Self { self.id = Some(id.into()); self }
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self { self.padding = padding.into(); self }
    /// Left out of the Tab order (rows driven by arrows from a search field).
    pub fn skip_focus(mut self) -> Self { self.focusable = false; self }
}

impl<M> Pressable<'_, M> {
    fn takes_focus(&self) -> bool {
        self.focusable && self.press.is_some()
    }

    fn enabled(&self) -> bool {
        self.press.is_some() || self.middle.is_some() || self.right.is_some() || self.scroll.is_some() || self.hover.is_some()
    }

    fn fill(&self, state: &State) -> Color {
        match (state.hovered, state.pressed) {
            (true, true) => self.look.pressed,
            (true, false) => self.look.hover,
            _ => self.look.rest,
        }
    }
}

/// The focus of one control and the ring that shows it.
#[derive(Default)]
pub(crate) struct Focus {
    pub on: bool,
    /// Focus came from the keyboard.
    ring: bool,
    drawn: bool,
}

impl Focus {
    /// The mouse was pressed: on this control or elsewhere.
    pub fn click(&mut self, here: bool) {
        (self.on, self.ring) = (here, false);
    }

    /// Called after every event; true: a frame must show the change. iced_layershell draws nothing after an operation,
    /// so the key's release catches up.
    pub fn outdated(&mut self, event: &Event) -> bool {
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            self.drawn = self.ring;
        }
        self.ring != self.drawn
    }

    pub fn draw(&self, renderer: &mut Renderer, around: Rectangle, gap: f32, radius: f32, color: Color) {
        if self.ring {
            let border = Border { color, width: RING, radius: (radius + gap).into() };
            renderer.fill_quad(renderer::Quad { bounds: around.expand(gap), border, ..Default::default() }, Color::TRANSPARENT);
        }
    }
}

/// Every focus operation is the keyboard's (Tab, a field focused by the app); a click sets `on` alone.
impl Focusable for Focus {
    fn is_focused(&self) -> bool {
        self.on
    }
    fn focus(&mut self) {
        (self.on, self.ring) = (true, true);
    }
    fn unfocus(&mut self) {
        (self.on, self.ring) = (false, false);
    }
}

/// Whole wheel notches of one event, up is positive. `rest`: touchpad pixels short of a notch.
pub(crate) fn notches(rest: &mut f32, delta: mouse::ScrollDelta) -> i32 {
    match delta {
        // a wheel sends its notch and then the same turn in pixels: the pixels must not add up to more notches
        mouse::ScrollDelta::Lines { y, .. } => {
            *rest = 0.0;
            if y == 0.0 { 0 } else { (y.abs().round().max(1.0) * y.signum()) as i32 }
        }
        mouse::ScrollDelta::Pixels { y, .. } => {
            if y * *rest < 0.0 {
                *rest = 0.0;
            }
            *rest += y;
            let notches = (*rest / NOTCH).trunc();
            *rest -= notches * NOTCH;
            notches as i32
        }
    }
}

/// Sideways turns are left to whoever wants them.
pub(crate) fn turns(delta: mouse::ScrollDelta) -> bool {
    matches!(delta, mouse::ScrollDelta::Lines { y, .. } | mouse::ScrollDelta::Pixels { y, .. } if y != 0.0)
}

#[derive(Default)]
struct State {
    focus: Focus,
    pressed: bool,
    hovered: bool,
    pointer: Option<Point>,
    /// Touchpad pixels short of a notch.
    scrolled: f32,
    fill: Option<Tween>,
}

/// Premultiplied, so a fill fading in from transparent does not pass through grey.
fn premultiplied(c: Color) -> [f32; 4] {
    [c.r * c.a, c.g * c.a, c.b * c.a, c.a]
}

fn color([r, g, b, a]: [f32; 4]) -> Color {
    if a <= 0.0 { Color::TRANSPARENT } else { Color::from_rgba((r / a).min(1.0), (g / a).min(1.0), (b / a).min(1.0), a) }
}

impl<M: Clone> Widget<M, Theme, Renderer> for Pressable<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        let size = self.content.as_widget().size_hint();
        Size::new(size.width.fluid(), size.height.fluid())
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let Size { width, height } = self.size();
        layout::padded(limits, width, height, self.padding, |limits| self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits))
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        operation.container(self.id.as_ref(), layout.bounds());
        if self.takes_focus() {
            operation.focusable(self.id.as_ref(), layout.bounds(), &mut tree.state.downcast_mut::<State>().focus);
        }
        operation.traverse(&mut |operation| {
            for layout in layout.children() {
                self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
            }
        });
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer,
        clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle,
    ) {
        for layout in layout.children() {
            self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        }
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let over = cursor.is_over(bounds);
        let free = !shell.is_event_captured(); // an inner control did not take the event
        if !over {
            (state.hovered, state.scrolled) = (false, 0.0);
        }
        if !self.takes_focus() {
            state.focus.unfocus();
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                if *button == mouse::Button::Left {
                    state.focus.click(over && free && self.takes_focus());
                }
                let message = match button {
                    _ if !over || !free => None,
                    mouse::Button::Left if self.press.is_some() => {
                        (state.pressed, state.hovered) = (true, true);
                        shell.capture_event();
                        None
                    }
                    mouse::Button::Middle => self.middle.clone(),
                    mouse::Button::Right => self.right.as_ref().map(|message| message(bounds)),
                    _ => None,
                };
                if let Some(message) = message {
                    shell.publish(message);
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                if let Some(press) = self.press.as_ref().filter(|_| over && free) {
                    shell.publish(press(bounds));
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if over && free => {
                if let Some(message) = &self.scroll {
                    let notches = notches(&mut state.scrolled, *delta);
                    for _ in 0..notches.abs() {
                        shell.publish(message(notches > 0));
                    }
                    if turns(*delta) {
                        shell.capture_event();
                    }
                }
            }
            // compositors repeat the last position when a surface opens under the pointer
            Event::Mouse(mouse::Event::CursorMoved { .. }) if over && !state.hovered && state.pointer != cursor.position() => {
                if self.enabled() {
                    state.hovered = true;
                }
                if let Some(message) = &self.hover {
                    shell.publish(message.clone());
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, repeat, .. }) => {
                state.hovered = false;
                let activates = match key {
                    Key::Named(Named::Enter | Named::Space) => true,
                    Key::Character(c) => c == " ",
                    _ => false,
                };
                if let Some(press) = self.press.as_ref().filter(|_| activates && free && state.focus.on) {
                    if !repeat {
                        shell.publish(press(bounds));
                    }
                    shell.capture_event();
                }
            }
            _ => {}
        }
        state.pointer = cursor.position();

        let ring_changed = state.focus.outdated(event);
        let target = premultiplied(self.fill(state));
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let fill = state.fill.get_or_insert_with(|| Tween::still(target, *now));
            fill.now = *now;
            if fill.to != target {
                if state.pressed { *fill = Tween::still(target, *now) } else { fill.go(target) }
            }
            if fill.running() {
                shell.request_redraw();
            }
        } else if ring_changed || state.fill.is_some_and(|fill| fill.to != target) {
            shell.request_redraw();
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        let inner = layout.children().next().map_or(mouse::Interaction::None, |layout| {
            self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
        });
        if inner == mouse::Interaction::None && self.press.is_some() && cursor.is_over(layout.bounds()) { mouse::Interaction::Pointer } else { inner }
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let dim = if self.ink.is_some() && self.press.is_none() { DIM } else { 1.0 };
        let fill = state.fill.map_or(self.look.rest, |fill| color(fill.current())).scale_alpha(dim);
        let shape = layout.bounds().shrink([self.reach, 0.0]);
        if fill.a > 0.0 {
            renderer.fill_quad(renderer::Quad { bounds: shape, border: Border::default().rounded(self.look.radius), ..Default::default() }, fill);
        }
        state.focus.draw(renderer, shape, self.gap, self.look.radius, self.ring);
        let style = &self.ink.map_or(*style, |ink| renderer::Style { text_color: ink.scale_alpha(dim) });
        for layout in layout.children() {
            self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn overlay<'b>(
        &'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout.children().next()?, renderer, viewport, translation)
    }
}

impl<'a, M: Clone + 'a> From<Pressable<'a, M>> for Element<'a, M> {
    fn from(p: Pressable<'a, M>) -> Self {
        Element::new(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::MOTION;
    use iced::time::{Duration, Instant};
    use iced::{Font, window::RedrawRequest};

    /// One pressable on its own, to see its state and its redraw requests.
    struct Bench<'a> {
        widget: Element<'a, u8>,
        tree: Tree,
        node: layout::Node,
        renderer: Renderer,
        messages: Vec<u8>,
    }

    impl<'a> Bench<'a> {
        fn new(widget: Pressable<'a, u8>) -> Self {
            let renderer = Renderer::new(Font::DEFAULT, 16.into());
            let mut widget: Element<'a, u8> = widget.into();
            let mut tree = Tree::new(&widget);
            let node = widget.as_widget_mut().layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, Size::new(400.0, 400.0)));
            Self { widget, tree, node, renderer, messages: Vec::new() }
        }

        /// True when a new frame is asked for.
        fn send(&mut self, event: Event, at: (f32, f32)) -> bool {
            let mut shell = Shell::new(&mut self.messages);
            let cursor = mouse::Cursor::Available(at.into());
            let mut clipboard = iced::advanced::clipboard::Null;
            self.widget.as_widget_mut().update(
                &mut self.tree, &event, Layout::new(&self.node), cursor, &self.renderer, &mut clipboard, &mut shell, &Rectangle::INFINITE,
            );
            shell.redraw_request() == RedrawRequest::NextFrame
        }

        fn frame(&mut self, now: Instant, at: (f32, f32)) -> bool {
            self.send(Event::Window(window::Event::RedrawRequested(now)), at)
        }

        fn state(&mut self) -> &mut State {
            self.tree.state.downcast_mut::<State>()
        }

        fn alpha(&mut self) -> f32 {
            self.state().fill.unwrap().current()[3]
        }
    }

    fn moved(at: (f32, f32)) -> Event {
        Event::Mouse(mouse::Event::CursorMoved { position: at.into() })
    }

    fn sample() -> Pressable<'static, u8> {
        let t = Tokens::new(Font::DEFAULT, Color::BLACK, 0.5, 0.7);
        pressable(iced::widget::space().width(40).height(40), Look::quiet(&t, 8.0), &t).on_press(1)
    }

    const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

    #[test]
    fn only_the_keyboard_shows_the_ring() {
        let mut bench = Bench::new(sample());
        bench.send(PRESS, (5.0, 5.0));
        bench.send(RELEASE, (5.0, 5.0));
        assert!(bench.state().focus.on && !bench.state().focus.ring);
        bench.frame(Instant::now() + MOTION, (5.0, 5.0));
        bench.state().focus.focus();
        assert!(bench.state().focus.ring);
        assert!(bench.send(iced_test::simulator::release_key(Named::Tab), (5.0, 5.0)), "a ring not drawn yet asks for a frame");
        bench.frame(Instant::now(), (5.0, 5.0));
        bench.send(PRESS, (5.0, 5.0));
        assert!(bench.state().focus.on && !bench.state().focus.ring, "a click takes the ring away");
        bench.send(PRESS, (90.0, 90.0));
        assert!(!bench.state().focus.on, "a click elsewhere takes the focus away");
    }

    #[test]
    fn fills_ease_and_a_press_lands_at_once() {
        let (mut bench, mut now) = (Bench::new(sample()), Instant::now());
        assert!(!bench.frame(now, (90.0, 90.0)), "at rest nothing asks for frames");
        assert!(bench.send(moved((5.0, 5.0)), (5.0, 5.0)));
        assert!(bench.frame(now, (5.0, 5.0)));
        now += Duration::from_millis(40);
        assert!(bench.frame(now, (5.0, 5.0)));
        let hover = bench.alpha();
        assert!(hover > 0.0 && hover < 0.1);
        assert!(bench.send(PRESS, (5.0, 5.0)));
        assert!(!bench.frame(now, (5.0, 5.0)));
        assert_eq!(bench.alpha(), 0.05);
        assert!(bench.send(RELEASE, (5.0, 5.0)));
        assert!(bench.frame(now, (5.0, 5.0)), "the release eases back");
        assert!(!bench.frame(now + MOTION, (5.0, 5.0)));
        assert_eq!(bench.alpha(), 0.11);
        assert!(!bench.send(moved((6.0, 5.0)), (6.0, 5.0)), "motion inside changes nothing");
    }

    #[test]
    fn a_resting_pointer_does_not_hover() {
        let mut bench = Bench::new(sample().on_hover(9));
        let at = (5.0, 5.0);
        bench.send(Event::Mouse(mouse::Event::CursorEntered), at);
        bench.frame(Instant::now(), at);
        bench.send(moved(at), at); // the compositor repeats the place
        assert!(!bench.state().hovered && bench.messages.is_empty());
        bench.send(moved((6.0, 5.0)), (6.0, 5.0));
        bench.send(moved((7.0, 5.0)), (7.0, 5.0));
        assert_eq!(bench.messages, [9], "one message per visit");
        bench.send(iced_test::simulator::press_key(Named::ArrowDown, None), (7.0, 5.0));
        bench.send(moved((8.0, 5.0)), (8.0, 5.0));
        assert_eq!(bench.messages, [9, 9], "the arrows moved the selection, the pointer takes it back");
    }

    #[test]
    fn a_press_released_elsewhere_is_dropped() {
        let mut bench = Bench::new(sample());
        bench.send(PRESS, (5.0, 5.0));
        bench.send(RELEASE, (90.0, 90.0));
        bench.send(RELEASE, (5.0, 5.0));
        assert!(bench.messages.is_empty());
    }
}
