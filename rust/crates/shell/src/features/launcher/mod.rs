//! Launcher (Super+D): a search field that grows a list of results.

mod view;

use crate::feature::{Action, Cx, Effect, Feature};
use iced::{Element, Task, keyboard::{Key, Modifiers, key::Named}, widget::{operation, scrollable::RelativeOffset}};
use shell_core::launcher::{self as sources, Clipboard, Found, Item};
use std::time::Duration;

const FIELD: &str = "launcher-field";
const LIST: &str = "launcher-list";
/// How long a destructive row waits for the second activation.
const CONFIRM: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Launcher {
    sources: sources::Launcher,
    query: String,
    items: Vec<Item>,
    selected: usize,
    /// The selected row is destructive and was activated once.
    armed: bool,
    /// Counters: an answer or a timer of an earlier list, opening or arming is ignored.
    list: u64,
    opening: u64,
    arming: u64,
}

#[derive(Debug, Clone)]
pub enum Message {
    Input(String),
    /// A shortcut under the empty field: its prefix becomes the query.
    Prefix(&'static str),
    Hover(usize),
    /// Enter or a click on a row.
    Activate(usize),
    Focus,
    /// The pointer left the list.
    Left,
    Expired(u64),
    Found(Found),
    Clipboard(u64, Clipboard),
}

impl Feature for Launcher {
    type Message = Message;

    fn update(&mut self, message: Message, _cx: Cx<'_>) -> Effect<Message> {
        Effect::task(match message {
            Message::Input(query) => self.input(query),
            Message::Prefix(prefix) => Task::batch([self.input(prefix.to_owned()), operation::focus(FIELD), operation::move_cursor_to_end(FIELD)]),
            Message::Hover(index) => {
                self.select(index);
                Task::none()
            }
            Message::Activate(index) => match self.activate(index) {
                Some(action) => {
                    self.sources.run(action);
                    return Action::Close.into();
                }
                None => {
                    let arming = self.arming;
                    let expire = Task::perform(async { tokio::time::sleep(CONFIRM).await }, move |()| Message::Expired(arming));
                    Task::batch([keep_focus(), if self.armed { expire } else { Task::none() }])
                }
            },
            Message::Focus => keep_focus(),
            Message::Left => {
                self.armed = false;
                Task::none()
            }
            Message::Expired(arming) => {
                self.armed &= arming != self.arming;
                Task::none()
            }
            Message::Found(found) => {
                // the same as last time: leave the selection alone
                if found != self.sources.found {
                    self.sources.found = found;
                    self.refresh();
                }
                Task::none()
            }
            Message::Clipboard(opening, clipboard) => {
                if opening == self.opening {
                    self.sources.clipboard = clipboard;
                    self.refresh();
                }
                Task::none()
            }
        })
    }

    fn opened(&mut self, _cx: Cx<'_>) -> Effect<Message> {
        self.reset();
        let scan = Task::perform(async { tokio::task::spawn_blocking(Found::scan).await.ok() }, |found| found);
        Effect::task(Task::batch([operation::focus(FIELD), scan.and_then(|found| Task::done(Message::Found(found)))]))
    }

    fn closed(&mut self, _cx: Cx<'_>) {
        self.reset();
    }

    fn key(&mut self, key: &Key, modifiers: Modifiers, _cx: Cx<'_>) -> Option<Effect<Message>> {
        let count = self.items.len();
        let next = match key {
            _ if count == 0 => return None,
            Key::Named(Named::Tab) if modifiers.shift() => self.selected + count - 1,
            Key::Named(Named::ArrowUp) => self.selected + count - 1,
            Key::Named(Named::ArrowDown | Named::Tab) => self.selected + 1,
            _ => return None,
        } % count;
        self.armed = false;
        self.select(next);
        // the first row at the top, the last at the bottom: every row between them is fully visible
        let y = next as f32 / (count - 1).max(1) as f32;
        Some(Effect::task(Task::batch([keep_focus(), operation::snap_to(LIST, RelativeOffset { x: 0.0, y })])))
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        self.panel(cx)
    }
}

/// A click beside the field takes its focus away. A focused one is left alone: focusing moves the cursor.
fn keep_focus() -> Task<Message> {
    operation::is_focused(FIELD).then(|focused| if focused { Task::none() } else { operation::focus(FIELD) })
}

impl Launcher {
    /// Everything but the applications: the next opening shows the old list until the new one is read.
    fn reset(&mut self) {
        self.query.clear();
        self.opening += 1;
        self.sources.clipboard = Clipboard::Unasked;
        self.refresh();
    }

    fn input(&mut self, query: String) -> Task<Message> {
        self.query = query;
        let mut tasks = vec![operation::snap_to(LIST, RelativeOffset::START)];
        if self.sources.wants_clipboard(&self.query) {
            self.sources.clipboard = Clipboard::Loading;
            let opening = self.opening;
            tasks.push(Task::perform(Clipboard::read(), move |clipboard| Message::Clipboard(opening, clipboard)));
        }
        self.refresh();
        Task::batch(tasks)
    }

    fn refresh(&mut self) {
        self.items = self.sources.search(&self.query);
        self.selected = 0;
        self.armed = false;
        self.list += 1;
    }

    fn select(&mut self, index: usize) {
        if index != self.selected {
            self.selected = index;
            self.armed = false;
        }
    }

    /// What to run. `None`: no such row, or a destructive one that now waits for the second activation.
    fn activate(&mut self, index: usize) -> Option<sources::Action> {
        let (confirm, action) = self.items.get(index).map(|item| (item.confirm, item.action.clone()))?;
        self.select(index);
        if confirm && !self.armed {
            self.armed = true;
            self.arming += 1;
            return None;
        }
        Some(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surfaces::Open;
    use iced_test::{selector::id, simulator};
    use shell_core::{Services, World, icon::Icon, launcher::{Entry, Power, Usage}, services::outputs::Output};
    use shell_ui::Tokens;

    struct Harness {
        launcher: Launcher,
        world: World,
        services: Services,
        tokens: Tokens,
        open: Open,
        output: Output,
    }

    /// With three applications, so nothing is read from this machine.
    fn harness() -> Harness {
        let entries = ["Files", "Firefox", "Chromium"].map(|name| Entry {
            id: name.into(), name: name.into(), generic: String::new(), executable: String::new(), icon: Icon::glyph("x"), detail: None, argv: vec![name.to_lowercase()],
        });
        let mut launcher = Launcher::default();
        launcher.sources.found = Found { entries: entries.into(), usage: Usage::from([("Chromium".into(), 2), ("Files".into(), 1)]), web: None };
        launcher.reset();
        Harness {
            launcher, world: World::default(), services: Services::mock(), open: Open::default(),
            tokens: Tokens::new(iced::Font::DEFAULT, iced::Color::BLACK, 0.5, 0.7), output: Output { name: "DP-1".into(), width: 1920, height: 1080 },
        }
    }

    impl Harness {
        /// Acts on the view, then handles its messages like the application would. Nothing is launched: returns what would be.
        fn act(&mut self, act: impl FnOnce(&mut iced_test::Simulator<'_, Message>)) -> Vec<sources::Action> {
            let cx = Cx { world: &self.world, services: &self.services, tokens: &self.tokens, open: &self.open, output: &self.output };
            let mut ui = simulator(self.launcher.view(cx));
            act(&mut ui);
            let messages: Vec<_> = ui.into_messages().collect();
            messages.into_iter().filter_map(|message| {
                if let Message::Activate(index) = message {
                    return self.launcher.activate(index);
                }
                let _ = self.launcher.update(message, cx);
                None
            }).collect()
        }

        fn enter(&mut self) -> Vec<sources::Action> {
            self.act(|ui| {
                ui.click(id(FIELD)).unwrap();
                ui.tap_key(Named::Enter);
            })
        }

        fn write(&mut self, text: &str) {
            self.act(|ui| {
                ui.click(id(FIELD)).unwrap();
                ui.typewrite(text);
            });
        }

        fn key(&mut self, key: Named, modifiers: Modifiers) -> bool {
            let cx = Cx { world: &self.world, services: &self.services, tokens: &self.tokens, open: &self.open, output: &self.output };
            self.launcher.key(&Key::Named(key), modifiers, cx).is_some()
        }

        fn labels(&self) -> Vec<&str> {
            self.launcher.items.iter().map(|item| &*item.label).collect()
        }
    }

    fn launch(name: &str) -> Vec<sources::Action> {
        vec![sources::Action::Launch { id: name.into(), argv: vec![name.to_lowercase()] }]
    }

    #[test]
    fn shots() {
        let mut h = harness();
        h.write("fi");
        crate::testing::shot("launcher-found", (600.0, 240.0), h.launcher.view(Cx { world: &h.world, services: &h.services, tokens: &h.tokens, open: &h.open, output: &h.output }));
    }

    #[test]
    fn typing_arrows_and_enter() {
        let mut h = harness();
        assert_eq!(h.labels(), ["Chromium", "Files"]); // the most launched
        h.write("fi");
        assert_eq!(h.labels(), ["Files", "Firefox"]);
        assert_eq!(h.enter(), launch("Files"));
        assert!(h.key(Named::ArrowDown, Modifiers::empty()));
        assert_eq!(h.enter(), launch("Firefox"));
        assert!(h.key(Named::Tab, Modifiers::empty())); // wraps
        assert_eq!(h.launcher.selected, 0);
        assert!(h.key(Named::Tab, Modifiers::SHIFT) && h.launcher.selected == 1);
        assert!(h.key(Named::ArrowUp, Modifiers::empty()) && h.launcher.selected == 0);
        assert!(!h.key(Named::Escape, Modifiers::empty()));
        h.key(Named::ArrowDown, Modifiers::empty());
        h.write("r"); // "fir": a new list starts from its first row
        assert_eq!((h.labels()[0], h.launcher.selected), ("Firefox", 0));
        assert_eq!(h.act(|ui| { ui.click("Firefox").unwrap(); }), launch("Firefox"));
        h.launcher.reset();
        assert_eq!(h.labels(), ["Chromium", "Files"]);
    }

    #[test]
    fn a_destructive_row_asks_first() {
        let mut h = harness();
        h.write("reboot");
        assert!(h.enter().is_empty() && h.launcher.armed);
        h.act(|ui| { ui.find("Reboot · Click again or press Enter to confirm").unwrap(); });
        assert_eq!(h.enter(), [sources::Action::Power(Power::Reboot)]);

        h.launcher.reset();
        h.write("lo"); // Lock, Logout
        h.key(Named::ArrowDown, Modifiers::empty());
        for disarm in [Message::Hover(0), Message::Left, Message::Expired(0), Message::Input("lo".into())] {
            h.launcher.select(1);
            assert!(h.launcher.activate(1).is_none() && h.launcher.armed);
            let cx = Cx { world: &h.world, services: &h.services, tokens: &h.tokens, open: &h.open, output: &h.output };
            let _ = h.launcher.update(Message::Expired(h.launcher.arming - 1), cx); // the timer of an earlier arming
            assert!(h.launcher.armed);
            let disarm = if let Message::Expired(_) = disarm { Message::Expired(h.launcher.arming) } else { disarm };
            let _ = h.launcher.update(disarm, cx);
            assert!(!h.launcher.armed);
        }
        assert_eq!(h.launcher.activate(0), Some(sources::Action::Power(Power::Lock)));
    }

    #[test]
    fn hints_and_stale_answers() {
        let mut h = harness();
        h.act(|ui| { ui.click("Clipboard").unwrap(); });
        assert_eq!((&*h.launcher.query, h.launcher.sources.clipboard.clone()), ("c:", Clipboard::Loading));
        h.act(|ui| { ui.find("Loading clipboard history…").unwrap(); });
        assert!(!h.key(Named::Tab, Modifiers::empty())); // nothing to pick: Tab walks the controls
        let cx = Cx { world: &h.world, services: &h.services, tokens: &h.tokens, open: &h.open, output: &h.output };
        let opening = h.launcher.opening;
        let _ = h.launcher.update(Message::Clipboard(opening - 1, Clipboard::Unavailable), cx);
        assert_eq!(h.launcher.sources.clipboard, Clipboard::Loading);
        let _ = h.launcher.update(Message::Clipboard(opening, Clipboard::Ready(vec!["one".into()])), cx);
        assert_eq!(h.labels(), ["one"]);
    }
}
