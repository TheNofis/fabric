//! A card whose top right corner shows the time, and the delete button while the pointer is on the card or the
//! button has the focus.

use iced::advanced::widget::{Operation, Tree, operation::{self, Outcome, focusable}, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, window};

/// `end`: how far the right edge and the middle of both are from the top right corner of the card.
pub fn corner<'a, M: 'a>(card: impl Into<Element<'a, M>>, rest: impl Into<Element<'a, M>>, active: impl Into<Element<'a, M>>, end: Vector) -> Element<'a, M> {
    Element::new(Corner { parts: [card.into(), rest.into(), active.into()], end })
}

struct Corner<'a, M> {
    /// The card, the time, the button.
    parts: [Element<'a, M>; 3],
    end: Vector,
}

#[derive(Default)]
struct State {
    focused: bool,
    hovered: bool,
}

impl<M> Widget<M, Theme, Renderer> for Corner<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.parts.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.parts);
    }

    fn size(&self) -> Size<Length> {
        self.parts[0].as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let [card, small @ ..] = &mut self.parts;
        let card = card.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        let size = card.size();
        let mut nodes = vec![card];
        for (part, tree) in small.iter_mut().zip(&mut tree.children[1..]) {
            let node = part.as_widget_mut().layout(tree, renderer, &layout::Limits::new(Size::ZERO, size));
            let at = Point::new(size.width - self.end.x - node.size().width, self.end.y - node.size().height / 2.0);
            nodes.push(node.move_to(at));
        }
        layout::Node::with_children(size, nodes)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        operation.traverse(&mut |operation| {
            for ((part, tree), layout) in self.parts.iter_mut().zip(&mut tree.children).zip(layout.children()) {
                part.as_widget_mut().operate(tree, layout, renderer, operation);
            }
        });
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &Renderer,
        clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, M>, viewport: &Rectangle,
    ) {
        let hovered = cursor.is_over(layout.bounds());
        // the button first: the card is pressed only beside it
        for ((part, tree), layout) in self.parts.iter_mut().zip(&mut tree.children).zip(layout.children()).rev() {
            part.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        }
        let focused = if matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            let mut count = focusable::count();
            if let Some(layout) = layout.children().nth(2) {
                self.parts[2].as_widget_mut().operate(&mut tree.children[2], layout, renderer, &mut operation::black_box(&mut count));
            }
            matches!(count.finish(), Outcome::Some(count) if count.focused.is_some())
        } else {
            tree.state.downcast_ref::<State>().focused
        };
        let state = tree.state.downcast_mut::<State>();
        if (state.focused, state.hovered) != (focused, hovered) {
            *state = State { focused, hovered };
            shell.request_redraw();
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.parts.iter().zip(&tree.children).zip(layout.children()).rev()
            .map(|((part, tree), layout)| part.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer))
            .find(|interaction| *interaction != mouse::Interaction::None).unwrap_or_default()
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, theme: &Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let hidden = if state.focused || state.hovered { 1 } else { 2 };
        for (index, ((part, tree), layout)) in self.parts.iter().zip(&tree.children).zip(layout.children()).enumerate() {
            if index != hidden {
                part.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
            }
        }
    }

    fn overlay<'b>(
        &'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &Renderer, viewport: &Rectangle, translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        overlay::from_children(&mut self.parts, tree, layout, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Font, widget::space};
    use shell_ui::{icon_button, Tokens};

    #[test]
    fn the_focused_button_shows() {
        let t = Tokens::new(Font::DEFAULT, iced::Color::BLACK, 0.5, 0.7);
        let button = icon_button("x", false, &t).on_press(());
        let mut widget = corner(space().width(200).height(80), space().width(20).height(10), button, Vector::new(4.0, 20.0));
        let renderer = Renderer::new(Font::DEFAULT, 16.into());
        let mut tree = Tree::new(&widget);
        let node = widget.as_widget_mut().layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, Size::new(400.0, 400.0)));
        let middles: Vec<_> = node.children()[1..].iter().map(|node| (node.bounds().x + node.bounds().width, node.bounds().center_y())).collect();
        assert_eq!(middles, [(196.0, 20.0); 2], "one place for both");
        let frame = |widget: &mut Element<'_, ()>, tree: &mut Tree, at: Point| {
            let (mut messages, mut clipboard) = (Vec::new(), iced::advanced::clipboard::Null);
            let event = Event::Window(window::Event::RedrawRequested(iced::time::Instant::now()));
            let cursor = mouse::Cursor::Available(at);
            widget.as_widget_mut().update(tree, &event, Layout::new(&node), cursor, &renderer, &mut clipboard, &mut Shell::new(&mut messages), &Rectangle::INFINITE);
            let state = tree.state.downcast_ref::<State>();
            (state.focused, state.hovered)
        };
        let away = Point::new(300.0, 300.0);
        assert_eq!(frame(&mut widget, &mut tree, away), (false, false));
        assert_eq!(frame(&mut widget, &mut tree, Point::new(5.0, 5.0)), (false, true));
        let mut next: Option<Box<dyn Operation<()>>> = Some(Box::new(focusable::focus_next()));
        while let Some(mut operation) = next.take() {
            widget.as_widget_mut().operate(&mut tree, Layout::new(&node), &renderer, &mut operation::black_box(&mut *operation));
            next = if let Outcome::Chain(operation) = operation.finish() { Some(operation) } else { None };
        }
        assert_eq!(frame(&mut widget, &mut tree, away), (true, false));
    }
}
