//! Tab order inside one surface: iced's own focus operations walk every open surface at once.

use crate::pressable::GAP;
use iced::{Rectangle, Task, Vector};
use iced::advanced::widget::{Id, Operation, operate, operation::{Focusable, Outcome, Scrollable, scrollable::AbsoluteOffset}};

/// Focuses the next (or previous) control inside the container `scope`, wrapping around, and scrolls to it.
pub fn step<M: Send + 'static>(scope: Id, backwards: bool) -> Task<M> {
    operate(Step::new(scope, backwards))
}

/// A list's number in tree order and the part of its content that shows.
type List = (usize, Rectangle);

/// Walks the tree twice: the first pass counts, the second moves the focus.
struct Step {
    scope: Id,
    backwards: bool,
    /// The container named last is the scope; the traversal that follows goes into it.
    entered: bool,
    inside: bool,
    seen: usize,
    focused: Option<usize>,
    moving: bool,
    target: Option<usize>,
    lists: usize,
    /// As `entered` and `inside`, for the nearest list that scrolls.
    list_entered: Option<List>,
    list: Option<List>,
    reveal: Option<Reveal>,
}

impl Step {
    fn new(scope: Id, backwards: bool) -> Self {
        Self { scope, backwards, entered: false, inside: false, seen: 0, focused: None, moving: false, target: None, lists: 0, list_entered: None, list: None, reveal: None }
    }
}

impl<T> Operation<T> for Step {
    fn container(&mut self, id: Option<&Id>, _bounds: Rectangle) {
        self.entered = id == Some(&self.scope);
    }

    fn traverse(&mut self, walk: &mut dyn FnMut(&mut dyn Operation<T>)) {
        let outer = (self.inside, self.list);
        self.inside |= std::mem::take(&mut self.entered);
        self.list = self.list_entered.take().or(self.list);
        walk(self);
        (self.inside, self.list) = outer;
    }

    fn scrollable(&mut self, _id: Option<&Id>, bounds: Rectangle, _content: Rectangle, translation: Vector, _state: &mut dyn Scrollable) {
        self.list_entered = Some((self.lists, bounds + translation));
        self.lists += 1;
    }

    fn focusable(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        let index = self.inside.then_some(self.seen);
        self.seen += usize::from(self.inside);
        if !self.moving {
            if index.is_some() && state.is_focused() {
                self.focused = index;
            }
        } else if index.is_some() && index == self.target {
            state.focus();
            self.reveal = self.list.map(|(list, shown)| {
                let (above, below) = (bounds.y - GAP - shown.y, bounds.y + bounds.height + GAP - shown.y - shown.height);
                Reveal { list, by: if above < 0.0 { above } else { below.max(0.0) }, seen: 0 }
            });
        } else {
            state.unfocus();
        }
    }

    fn finish(&self) -> Outcome<T> {
        if self.moving {
            return self.reveal.filter(|reveal| reveal.by != 0.0).map_or(Outcome::None, |reveal| Outcome::Chain(Box::new(reveal)));
        }
        let total = self.seen;
        let target = (total > 0).then(|| match (self.focused, self.backwards) {
            (Some(focused), false) => (focused + 1) % total,
            (Some(focused), true) => (focused + total - 1) % total,
            (None, false) => 0,
            (None, true) => total - 1,
        });
        Outcome::Chain(Box::new(Self { moving: true, target, ..Self::new(self.scope.clone(), self.backwards) }))
    }
}

/// Scrolls one list: its state is only at hand before the walk through its rows.
#[derive(Clone, Copy)]
struct Reveal {
    list: usize,
    by: f32,
    seen: usize,
}

impl<T> Operation<T> for Reveal {
    fn traverse(&mut self, walk: &mut dyn FnMut(&mut dyn Operation<T>)) {
        walk(self);
    }

    fn scrollable(&mut self, _id: Option<&Id>, bounds: Rectangle, content: Rectangle, _translation: Vector, state: &mut dyn Scrollable) {
        if self.seen == self.list {
            state.scroll_by(AbsoluteOffset { x: 0.0, y: self.by }, bounds, content);
        }
        self.seen += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Element, Tokens, pressable, pressable::Look, search_field};
    use iced::widget::{column, container};
    use iced::{Color, Font, Renderer, Theme};
    use iced_test::runtime::{UserInterface, user_interface::Cache};

    type Ui<'a> = UserInterface<'a, u8, Theme, Renderer>;

    /// Focus states in tree order.
    struct Focused(Vec<bool>);

    impl Operation for Focused {
        fn traverse(&mut self, walk: &mut dyn FnMut(&mut dyn Operation)) {
            walk(self);
        }
        fn focusable(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
            self.0.push(state.is_focused());
        }
    }

    fn tab(ui: &mut Ui<'_>, renderer: &Renderer, backwards: bool) -> Option<usize> {
        let mut next: Option<Box<dyn Operation>> = Some(Box::new(Step::new("scope".into(), backwards)));
        while let Some(mut operation) = next.take() {
            ui.operate(renderer, operation.as_mut());
            if let Outcome::Chain(chained) = operation.finish() {
                next = Some(chained);
            }
        }
        focused(ui, renderer)
    }

    fn focused(ui: &mut Ui<'_>, renderer: &Renderer) -> Option<usize> {
        let mut states = Focused(Vec::new());
        ui.operate(renderer, &mut states);
        assert!(states.0.iter().filter(|focused| **focused).count() <= 1, "{:?}", states.0);
        states.0.iter().position(|focused| *focused)
    }

    #[test]
    fn tab_stays_in_the_scope_and_wraps() {
        let t = Tokens::new(Font::DEFAULT, Color::BLACK, 0.5, 0.7);
        let button = |name: &'static str| pressable(name, Look::quiet(&t, 4.0), &t);
        let outer = |name: &'static str| button(name).on_press(0).id(name);
        let page: Element<'_, u8> = container(column![
            search_field("Search", "", "field".into(), |_| 1, 2, &t),
            column![button("row").on_press(3), button("skipped").on_press(4).skip_focus(), button("disabled")],
            button("last").on_press(5),
        ]).id("scope").into();
        let mut renderer = Renderer::new(Font::DEFAULT, 16.into());
        let mut ui = UserInterface::build(column![outer("before"), page, outer("after")], iced::Size::new(400.0, 400.0), Cache::default(), &mut renderer);

        // 0: before, 1: field, 2: row, 3: last, 4: after; the skipped and the disabled do not take part
        for expected in [1, 2, 3, 1] {
            assert_eq!(tab(&mut ui, &renderer, false), Some(expected));
        }
        for expected in [3, 2, 1, 3] {
            assert_eq!(tab(&mut ui, &renderer, true), Some(expected));
        }

        ui.operate(&renderer, &mut iced::advanced::widget::operation::focusable::focus::<()>("after".into()));
        assert_eq!(focused(&mut ui, &renderer), Some(4));
        assert_eq!(tab(&mut ui, &renderer, true), Some(3), "from outside it enters at the end");
    }

    /// How far the list is scrolled.
    struct Offset(f32);

    impl Operation for Offset {
        fn traverse(&mut self, walk: &mut dyn FnMut(&mut dyn Operation)) {
            walk(self);
        }
        fn scrollable(&mut self, _: Option<&Id>, _: Rectangle, _: Rectangle, translation: Vector, _: &mut dyn Scrollable) {
            self.0 = translation.y;
        }
    }

    #[test]
    fn a_list_scrolls_to_the_focused_row() {
        let t = Tokens::new(Font::DEFAULT, Color::BLACK, 0.5, 0.7);
        let row = |_| pressable(iced::widget::space().width(100).height(40), Look::quiet(&t, 4.0), &t).on_press(0).into();
        let page = container(crate::scroll(iced::widget::Column::with_children((0..10).map(row)), 100.0, &t)).id("scope");
        let mut renderer = Renderer::new(Font::DEFAULT, 16.into());
        let mut ui = UserInterface::build(page, iced::Size::new(400.0, 400.0), Cache::default(), &mut renderer);
        let mut offset = |backwards| {
            tab(&mut ui, &renderer, backwards);
            let mut offset = Offset(0.0);
            ui.operate(&renderer, &mut offset);
            offset.0
        };
        assert_eq!([false, false, false, false].map(&mut offset), [0.0, 0.0, 24.0, 64.0], "rows end at 40, 80, 120, 160");
        assert_eq!([true, true, true].map(&mut offset), [64.0, 36.0, 0.0]);
        assert_eq!(offset(true), 300.0, "from the first to the last");
    }

    #[test]
    fn an_empty_scope_only_drops_the_focus() {
        let t = Tokens::new(Font::DEFAULT, Color::BLACK, 0.5, 0.7);
        let mut renderer = Renderer::new(Font::DEFAULT, 16.into());
        let button = pressable("a", Look::quiet(&t, 4.0), &t).on_press(0).id("a");
        let mut ui = UserInterface::build(column![button, container("text").id("scope")], iced::Size::new(400.0, 400.0), Cache::default(), &mut renderer);
        ui.operate(&renderer, &mut iced::advanced::widget::operation::focusable::focus::<()>("a".into()));
        assert_eq!(tab(&mut ui, &renderer, false), None);
    }
}
