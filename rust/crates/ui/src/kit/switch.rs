//! Switch: the track is a pressable, the knob slides over it.

use crate::{Element, Pressable, Tokens, motion::Tween, pressable, pressable::{GAP, Look}};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, renderer};
use iced::{Border, Color, Event, Length, Rectangle, Renderer, Size, Theme, window};

const TRACK: Size = Size::new(36.0, 20.0);
const INSET: f32 = 2.0;

/// `None`: disabled, or its change is on the way.
pub fn switch<'a, M: Clone + 'a>(on: bool, message: Option<M>, t: &Tokens) -> Element<'a, M> {
    let look = |rest, hover, pressed| Look { rest, hover, pressed, radius: 999.0 };
    let look = if on { look(t.accent, t.accent_fill_hover, t.accent_fill_active) } else { look(t.track, t.track.scale_alpha(1.4), t.track.scale_alpha(0.7)) };
    let reach = (32.0 - TRACK.height) / 2.0;
    let mut track = pressable(Element::new(Knob { on }), look, t).padding([reach, 0.0]);
    if let Some(message) = message {
        track = track.on_press(message);
    }
    Pressable { reach, gap: GAP, ink: Some(if on { t.ink } else { Color::WHITE }), ..track }.into()
}

struct Knob {
    on: bool,
}

/// 0: at the left end, 1: at the right.
#[derive(Default)]
struct State(Option<Tween>);

impl<M> Widget<M, Theme, Renderer> for Knob {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(TRACK.width), Length::Fixed(TRACK.height))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, _limits: &layout::Limits) -> layout::Node {
        layout::Node::new(TRACK)
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, _layout: Layout<'_>, _cursor: mouse::Cursor, _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, _viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && Tween::frame(&mut tree.state.downcast_mut::<State>().0, [f32::from(self.on); 4], *now)
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let place = tree.state.downcast_ref::<State>().0.map_or(f32::from(self.on), |tween| tween.current()[0]);
        let (corner, side) = (layout.position(), TRACK.height - 2.0 * INSET);
        let bounds = Rectangle { x: corner.x + INSET + place * (TRACK.width - TRACK.height), y: corner.y + INSET, width: side, height: side };
        renderer.fill_quad(renderer::Quad { bounds, border: Border::default().rounded(side / 2.0), ..Default::default() }, style.text_color);
    }
}
