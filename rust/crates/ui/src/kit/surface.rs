//! The ground of a panel and the shapes on it.

use crate::{Element, Tokens, theme::{BLOCK, PANEL}};
use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Border, Color, Degrees, Event, Length, Padding, Point, Rectangle, Renderer, Size, Theme, Vector, advanced::Renderer as _, gradient::Linear, widget::{Stack, container}};
use std::sync::LazyLock;

fn filled<'a, M: 'a>(content: impl Into<Element<'a, M>>, fill: Color, radius: f32) -> container::Container<'a, M> {
    container(content).style(move |_| container::Style { background: Some(fill.into()), border: Border { radius: radius.into(), ..Border::default() }, ..container::Style::default() })
}

/// Under a panel or a part of the bar: tinted glass, lit from above. The compositor blurs what is behind it.
struct Glass {
    fill: Color,
    rim: Color,
    radius: f32,
}

fn on_glass<'a, M: 'a>(content: impl Into<Element<'a, M>>, glass: Glass) -> Element<'a, M> {
    Stack::new().push(content).push_under(Element::new(glass)).into()
}

/// A rounded shape as rectangles, for a region of the compositor: the corners row by row, the rest in one.
fn rows(shape: Rectangle, radius: f32) -> Vec<[i32; 4]> {
    let (left, top) = (shape.x.round() as i32, shape.y.round() as i32);
    let (width, height) = ((shape.x + shape.width).round() as i32 - left, (shape.y + shape.height).round() as i32 - top);
    let radius = radius.min(width as f32 / 2.0).min(height as f32 / 2.0).max(0.0);
    let corner = radius as i32;
    let mut rows = vec![[left, top + corner, width, height - 2 * corner]];
    for row in 0..corner {
        let away = radius - row as f32 - 0.5;
        let cut = (radius - (radius * radius - away * away).sqrt()).round() as i32;
        rows.extend([top + row, top + height - 1 - row].map(|y| [left + cut, y, width - 2 * cut, 1]));
    }
    rows.retain(|[.., width, height]| *width > 0 && *height > 0);
    rows
}

impl<M> Widget<M, Theme, Renderer> for Glass {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self, _tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let shape = layout.bounds();
        if self.fill.a < 1.0 {
            rows(shape, self.radius).into_iter().for_each(softbuffer::blur_behind);
        }
        let light = |share: f32| Color { r: self.fill.r + (1.0 - self.fill.r) * share, g: self.fill.g + (1.0 - self.fill.g) * share, b: self.fill.b + (1.0 - self.fill.b) * share, a: self.fill.a };
        let fill = Linear::new(Degrees(180.0)).add_stop(0.0, light(0.07)).add_stop(0.5, light(0.0));
        let border = Border { color: self.rim, width: 1.0, radius: self.radius.into() };
        renderer.fill_quad(renderer::Quad { bounds: shape, border, ..renderer::Quad::default() }, fill);
        let edge = Rectangle { x: shape.x + self.radius, y: shape.y, width: (shape.width - 2.0 * self.radius).max(0.0), height: 1.0 };
        let shine = Linear::new(Degrees(90.0)).add_stop(0.0, self.rim.scale_alpha(0.0)).add_stop(0.5, self.rim).add_stop(1.0, self.rim.scale_alpha(0.0));
        renderer.fill_quad(renderer::Quad { bounds: edge, ..renderer::Quad::default() }, shine);
    }
}

/// A 36 px part of the bar.
pub fn island<'a, M: 'a>(content: impl Into<Element<'a, M>>, padding: f32, t: &Tokens) -> Element<'a, M> {
    let content = container(content).center_y(36).padding(Padding::ZERO.horizontal(padding));
    on_glass(content, Glass { fill: t.bar, rim: t.rim, radius: 18.0 })
}

/// The ground of a panel.
pub fn panel<'a, M: 'a>(content: impl Into<Element<'a, M>>, radius: f32, padding: f32, t: &Tokens) -> Element<'a, M> {
    on_glass(container(content).padding(padding), Glass { fill: t.surface, rim: t.rim, radius })
}

/// Puts the shadow of a panel under a page that is one.
pub fn shadowed<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Stack::new().push(content).push_under(Element::new(Shadow)).into()
}

/// iced's own shadow is computed pixel by pixel in every frame. This one is four pictures of corners, computed once for all
/// sizes, and a gradient along each side. Nothing of it is under the panel, where the glass would show it.
struct Shadow;

/// How far it reaches, how much lower than the panel it lies, how dark it is.
const REACH: f32 = 40.0;
const DROP: f32 = 8.0;
const DARK: f32 = 0.45;
/// Of a corner: past it the shadow no longer changes along a side.
const CORNER: f32 = PANEL + DROP;

/// This far outside the shape that casts it.
fn shade(outside: f32) -> f32 {
    let near = ((REACH - DROP - outside) / (2.0 * (REACH - DROP))).clamp(0.0, 1.0);
    DARK * near * near * (3.0 - 2.0 * near)
}

/// Top left, top right, bottom left, bottom right.
static CORNERS: LazyLock<[Handle; 4]> = LazyLock::new(|| {
    let side = (REACH + CORNER) as u32;
    // from the centre of the corner's circle, outwards
    let outside = |x: f32, y: f32| x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - PANEL;
    std::array::from_fn(|index| {
        let (right, below) = (index % 2 == 1, index > 1);
        let pixels = (0..side * side).flat_map(|pixel| {
            let away = |at: u32, far: bool| (if far { at } else { side - 1 - at }) as f32 + 0.5 - CORNER + PANEL;
            let (x, y) = (away(pixel % side, right), away(pixel / side, below));
            let alpha = shade(outside(x, if below { y - DROP } else { y + DROP })) * (outside(x, y) + 0.5).clamp(0.0, 1.0);
            [0, 0, 0, (alpha * 255.0).round() as u8]
        });
        Handle::from_rgba(side, side, pixels.collect::<Vec<_>>())
    })
});

impl<M> Widget<M, Theme, Renderer> for Shadow {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self, _tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        if bounds.width.min(bounds.height) < 2.0 * CORNER {
            return; // shortcut: a menu of one row has no shadow, its corners would overlap
        }
        // whole pixels, or the pieces would not meet
        let (left, top, right, bottom) = (bounds.x.round(), bounds.y.round(), (bounds.x + bounds.width).round(), (bounds.y + bounds.height).round());
        let (wide, high) = (right - left - 2.0 * CORNER, bottom - top - 2.0 * CORNER);
        // the way out of the panel, and how much deeper in the shadow its edge is there
        for (x, y, width, height, angle, drop) in [
            (left + CORNER, top - REACH, wide, REACH, 0.0, -DROP), (right, top + CORNER, REACH, high, 90.0, 0.0),
            (left + CORNER, bottom, wide, REACH, 180.0, DROP), (left - REACH, top + CORNER, REACH, high, 270.0, 0.0),
        ] {
            let fade = (0..8).map(|stop| stop as f32 / 7.0).fold(Linear::new(Degrees(angle)), |fade, at| fade.add_stop(at, Color::BLACK.scale_alpha(shade(at * REACH - drop))));
            renderer.fill_quad(renderer::Quad { bounds: Rectangle { x, y, width, height }, ..renderer::Quad::default() }, fade);
        }
        for (index, corner) in CORNERS.iter().enumerate() {
            let place = Point::new(if index % 2 == 0 { left - REACH } else { right - CORNER }, if index < 2 { top - REACH } else { bottom - CORNER });
            let place = Rectangle::new(place, Size::new(REACH + CORNER, REACH + CORNER));
            // clipped: a picture that begins above the surface gets a row too many at its end from tiny-skia
            if let Some(shown) = place.intersection(viewport) {
                renderer.with_layer(shown, |renderer| renderer.draw_image(Image::new(corner.clone()), place, *viewport));
            }
        }
    }
}

/// A card of a panel: what belongs together.
pub fn block<'a, M: 'a>(content: impl Into<Element<'a, M>>, t: &Tokens) -> Element<'a, M> {
    filled(content, t.card, BLOCK).padding(12).into()
}

/// A small capsule with text on a solid fill (CAPS).
pub fn pill<'a, M: 'a>(content: impl Into<Element<'a, M>>, fill: Color) -> Element<'a, M> {
    filled(content, fill, 999.0).padding([2, 7]).into()
}

/// A key in a hint: "c:".
pub fn keycap<'a, M: 'a>(content: impl Into<Element<'a, M>>, t: &Tokens) -> Element<'a, M> {
    filled(content, t.card_hover, 5.0).padding([2, 5]).into()
}

/// Puts a panel's top left corner at `at`, moved left as far as needed to stay `margin` away from the right edge
/// (and never taller than the space above the same margin at the bottom).
pub fn anchored<'a, M: 'a>(content: impl Into<Element<'a, M>>, at: Point, margin: f32) -> Element<'a, M> {
    Element::new(Anchored { content: content.into(), at, margin })
}

/// iced's `pin` with the clamp. Events go to the content alone, so clicks beside it reach the layer below.
struct Anchored<'a, M> {
    content: Element<'a, M>,
    at: Point,
    margin: f32,
}

impl<M> Widget<M, Theme, Renderer> for Anchored<'_, M> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let area = limits.max();
        let room = Size::new((area.width - self.margin).max(0.0), (area.height - self.at.y - self.margin).max(0.0));
        let content = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, &layout::Limits::new(Size::ZERO, room));
        let x = self.at.x.min(room.width - content.size().width).max(0.0);
        layout::Node::with_children(area, vec![content.move_to(Point::new(x, self.at.y))])
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        for layout in layout.children() {
            self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
        }
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer,
        clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle,
    ) {
        for layout in layout.children() {
            self.content.as_widget_mut().update(&mut tree.children[0], event, layout, cursor, renderer, clipboard, shell, viewport);
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        layout.children().next().map_or(mouse::Interaction::None, |layout| {
            self.content.as_widget().mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
        })
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_region_is_the_rounded_shape() {
        let shape = |radius| rows(Rectangle { x: 10.4, y: 20.0, width: 100.0, height: 60.0 }, radius);
        assert_eq!(shape(0.0), [[10, 20, 100, 60]]);
        let round = shape(18.0);
        let area: i32 = round.iter().map(|[.., width, height]| width * height).sum();
        let exact = 6000.0 - (4.0 - std::f32::consts::PI) * 18.0 * 18.0;
        assert!((area as f32 - exact).abs() < 20.0, "{area}, {exact}");
        assert!(round.iter().all(|[x, y, width, height]| *x >= 10 && *y >= 20 && x + width <= 110 && y + height <= 80));
        assert!(rows(Rectangle::with_size(Size::ZERO), 18.0).is_empty());
    }
    /// The surface begins closer to a panel than its shadow reaches.
    #[test]
    fn the_shadow_is_the_same_at_the_edge_of_the_surface() {
        use iced::{advanced::renderer::Headless, widget::space};
        use iced_test::runtime::{UserInterface, user_interface::Cache};
        let picture = |at: Point| {
            let mut renderer = iced::futures::executor::block_on(<Renderer as Headless>::new(iced::Font::DEFAULT, 16.0.into(), Some("tiny-skia"))).unwrap();
            let view: Element<'_, ()> = container(shadowed(space().width(100).height(90))).padding(Padding::ZERO.left(at.x).top(at.y)).into();
            let mut ui = UserInterface::build(view, Size::new(300.0, 300.0), Cache::new(), &mut renderer);
            ui.draw(&mut renderer, &Theme::Dark, &renderer::Style { text_color: Color::WHITE }, mouse::Cursor::Unavailable);
            renderer.screenshot(Size::new(300, 300), 1.0, Color::TRANSPARENT)
        };
        let (near, far) = (picture(Point::new(20.0, 12.0)), picture(Point::new(80.0, 72.0)));
        let alpha = |picture: &[u8], x: usize, y: usize| picture[(y * 300 + x) * 4 + 3];
        for (x, y) in (0..180).flat_map(|x| (0..180).map(move |y| (x, y))) {
            assert!(alpha(&near, x, y).abs_diff(alpha(&far, x + 60, y + 60)) <= 1, "{x}, {y}");
        }
        assert!(alpha(&far, 130, 170) > 40 && alpha(&far, 130, 100) == 0, "below the panel, and not under it");
        // the pieces meet: along a side nothing jumps
        assert!((76..158).all(|y| alpha(&far, 75, y).abs_diff(alpha(&far, 75, y + 1)) <= 6), "{:?}", (76..158).map(|y| alpha(&far, 75, y)).collect::<Vec<_>>());
    }
}
