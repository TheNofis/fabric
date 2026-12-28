//! Messages (Super+T): the iPhone's conversations, and one of them.

mod format;
mod view;

use crate::feature::{Action, Cx, Effect, Feature, Page};
use format::{Found, phone, search};
use iced::{Element, Task, keyboard::{Key, Modifiers, key::Named}, widget::{operation, scrollable::{AbsoluteOffset, RelativeOffset, Viewport}}};
use jiff::Timestamp;
use shell_core::{Update, process, services::messages::{self as service, Command, Reach}};
use std::{collections::HashMap, time::Duration};

const SEARCH: &str = "messages-search";
const REPLY: &str = "messages-reply";
const LIST: &str = "messages-list";
const TEXTS: &str = "messages-texts";
/// A long conversation opens on its latest texts; "Earlier messages" shows the rest.
const SHOWN: usize = 120;
/// Scrolled up less than this, a conversation still follows its newest text.
const NEAR: f32 = 24.0;
/// How long a copy button says so.
const COPIED: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub struct Messages {
    search: String,
    /// Counts searches: a new list, not a moved selection.
    list: u64,
    /// Id of the row Enter opens; the first one unless it is in the list.
    selected: String,
    /// Kept while the panel is closed: it opens where it was.
    open: Option<Open>,
    /// By conversation, for as long as the shell runs.
    drafts: HashMap<String, String>,
    /// Someone to open once the conversations are loaded.
    wanted: Option<String>,
    /// What was copied last, for a moment, and the number of that copy.
    copied: Option<String>,
    copies: u64,
    rows: Place,
    texts: Place,
}

struct Open {
    id: String,
    /// The first text shown. Fixed once the texts are there, so that new ones only add to the end.
    first: Option<Timestamp>,
}

/// Where a list is scrolled to: from its top, a conversation from its end.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    offset: f32,
    height: f32,
    content: f32,
}

impl From<Viewport> for Place {
    fn from(viewport: Viewport) -> Self {
        Self { offset: viewport.absolute_offset().y, height: viewport.bounds().height, content: viewport.content_bounds().height }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// "Reply" on a notification: the conversation with this person, or the list searched for them. May come before `opened`.
    Find(String),
    Search(String),
    Select(String),
    Open(String),
    OpenSelected,
    Back,
    /// A new conversation: the empty search field asks with whom.
    Compose,
    Draft(String),
    Send,
    Retry(u64),
    Earlier,
    Copy { text: String, code: bool },
    Forget(u64),
    Link(String),
    RowsScrolled(Place),
    TextsScrolled(Place),
    /// A click beside the controls.
    Focus,
}

/// Whom a conversation is with.
struct Person {
    name: String,
    /// The number, when the name is not the number.
    detail: Option<String>,
    repliable: bool,
}

impl Feature for Messages {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        Effect::task(match message {
            // refused behind a password question: then nothing may be opened, and marked as read, unseen
            Message::Find(_) if !cx.open.is(&Page::Messages) => Task::none(),
            Message::Find(name) => {
                self.wanted = Some(name);
                self.find(cx)
            }
            Message::Search(text) => {
                self.wanted = None;
                self.search(text)
            }
            Message::Select(id) => {
                self.selected = id;
                Task::none()
            }
            Message::Open(id) => self.open(id, cx),
            Message::OpenSelected => match self.ids(cx).get(self.index(cx)) {
                Some(id) => self.open(id.clone(), cx),
                None => Task::none(),
            },
            Message::Back => self.back(cx),
            Message::Compose => Task::batch([self.back(cx), self.search(String::new())]),
            Message::Draft(text) => {
                if let Some(open) = &self.open {
                    self.drafts.insert(open.id.clone(), text);
                }
                Task::none()
            }
            Message::Send => self.send(cx),
            Message::Retry(id) => {
                cx.services.messages.send(Command::Retry(id));
                operation::focus(REPLY)
            }
            Message::Earlier => {
                if let Some(open) = &mut self.open {
                    open.first = Some(Timestamp::MIN);
                }
                self.texts = Place::default(); // what grows now grows at the top
                operation::focus(REPLY)
            }
            Message::Copy { text, code } => {
                process::copy(text.clone(), code);
                (self.copied, self.copies) = (Some(text), self.copies + 1);
                let copy = self.copies;
                let forget = Task::perform(async { tokio::time::sleep(COPIED).await }, move |()| Message::Forget(copy));
                Task::batch([self.keep_focus(), forget])
            }
            Message::Forget(copy) => {
                if copy == self.copies {
                    self.copied = None;
                }
                Task::none()
            }
            Message::Link(address) => {
                process::launch("xdg-open", &[&address]);
                return Action::Close.into(); // the browser gets the keyboard
            }
            Message::RowsScrolled(place) => {
                self.rows = place;
                Task::none()
            }
            Message::TextsScrolled(place) => {
                let before = std::mem::replace(&mut self.texts, place);
                let grown = place.content - before.content;
                if before.content == 0.0 || grown == 0.0 || place.offset != before.offset || place.offset == 0.0 {
                    Task::none()
                } else if place.offset <= NEAR {
                    operation::snap_to(TEXTS, RelativeOffset::START)
                } else {
                    // counted from the end: what is being read stays where it is
                    operation::scroll_by(TEXTS, AbsoluteOffset { x: 0.0, y: grown })
                }
            }
            Message::Focus => self.keep_focus(),
        })
    }

    fn opened(&mut self, cx: Cx<'_>) -> Effect<Message> {
        cx.services.messages.send(Command::Refresh);
        Effect::task(match self.open.take() {
            Some(open) => self.open(open.id, cx),
            None => operation::focus(SEARCH),
        })
    }

    fn closed(&mut self, cx: Cx<'_>) {
        cx.services.messages.send(Command::Close);
        let open = self.open.take().map(|open| Open { first: None, ..open });
        *self = Self { open, drafts: std::mem::take(&mut self.drafts), list: self.list + 1, copies: self.copies, ..Self::default() };
    }

    fn changed(&mut self, update: &Update, cx: Cx<'_>) -> Effect<Message> {
        if !matches!(update, Update::Messages(_)) || !cx.open.is(&Page::Messages) {
            return Effect::none();
        }
        if let (Some(open), Some(texts)) = (&mut self.open, texts(cx)) && open.first.is_none() {
            open.first = texts.get(texts.len().saturating_sub(SHOWN)).map(|text| text.time);
        }
        Effect::task(self.find(cx))
    }

    fn key(&mut self, key: &Key, modifiers: Modifiers, cx: Cx<'_>) -> Option<Effect<Message>> {
        let control = modifiers.control() && !modifiers.alt();
        Some(Effect::task(match key.as_ref() {
            // the same key in the Russian layout
            Key::Character("n" | "т") if control => return Some(self.update(Message::Compose, cx)),
            Key::Named(Named::Escape) if self.open.is_some() => self.back(cx),
            Key::Named(Named::ArrowLeft) if self.open.is_some() && modifiers.alt() => self.back(cx),
            Key::Named(Named::Escape) if !self.search.is_empty() => Task::batch([self.search(String::new()), operation::focus(SEARCH)]),
            Key::Named(key @ (Named::ArrowUp | Named::ArrowDown | Named::PageUp | Named::PageDown)) => {
                let up = matches!(key, Named::ArrowUp | Named::PageUp);
                let page = matches!(key, Named::PageUp | Named::PageDown);
                if self.open.is_some() {
                    let y = self.texts.height * if page { 0.8 } else { 0.2 };
                    operation::scroll_by(TEXTS, AbsoluteOffset { x: 0.0, y: if up { y } else { -y } })
                } else {
                    self.step(if page { 6 } else { 1 }, up, cx)
                }
            }
            _ => return None,
        }))
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        self.panel(cx)
    }
}

fn world(cx: Cx<'_>) -> Option<&service::Messages> {
    cx.world.messages.as_ref()
}

/// Of the open conversation, once loaded.
fn texts(cx: Cx<'_>) -> Option<&[service::Text]> {
    world(cx)?.open.as_ref()?.texts.as_deref()
}

fn person(id: &str, cx: Cx<'_>) -> Person {
    let address = id.split_once(':').map_or(id, |(_, address)| address);
    let state = world(cx);
    let thread = state.and_then(|state| state.threads.as_deref()?.iter().find(|thread| thread.id == id));
    let contact = || Some(&state?.contacts.iter().find(|contact| contact.id == id)?.name);
    let name = thread.map(|thread| &thread.name).or_else(contact).filter(|name| !name.is_empty() && *name != address);
    let shown = phone(address);
    Person {
        detail: (name.is_some() && id.starts_with("tel:")).then(|| shown.clone()),
        name: name.cloned().unwrap_or(shown),
        repliable: thread.map_or(id.starts_with("tel:"), |thread| thread.repliable),
    }
}

impl Messages {
    fn found<'a>(&self, cx: Cx<'a>) -> Found<'a> {
        world(cx).map_or_else(Found::default, |state| search(&self.search, state.threads.as_deref().unwrap_or_default(), &state.contacts))
    }

    /// Of the rows of the list, from the top.
    fn ids(&self, cx: Cx<'_>) -> Vec<String> {
        let found = self.found(cx);
        found.threads.iter().map(|thread| &thread.id).chain(found.contacts.iter().map(|contact| &contact.id)).chain(&found.number).cloned().collect()
    }

    fn index(&self, cx: Cx<'_>) -> usize {
        self.ids(cx).iter().position(|id| *id == self.selected).unwrap_or_default()
    }

    fn search(&mut self, text: String) -> Task<Message> {
        self.search = text;
        self.selected.clear();
        self.list += 1;
        self.rows.offset = 0.0;
        operation::snap_to(LIST, RelativeOffset::START)
    }

    fn step(&mut self, by: usize, up: bool, cx: Cx<'_>) -> Task<Message> {
        let ids = self.ids(cx);
        let index = self.index(cx);
        let next = if up { index.saturating_sub(by) } else { (index + by).min(ids.len().saturating_sub(1)) };
        let Some(id) = ids.into_iter().nth(next) else { return Task::none() };
        self.selected = id;
        // the list may still have an older place: it is scrolled to where this row is seen, not by so much
        let (top, bottom) = view::extent(next, self.found(cx).threads.len());
        let y = if top < self.rows.offset { top } else { self.rows.offset.max(bottom - self.rows.height) };
        if y == self.rows.offset || self.rows.height == 0.0 {
            return Task::none();
        }
        self.rows.offset = y;
        operation::scroll_to(LIST, AbsoluteOffset { x: 0.0, y })
    }

    fn open(&mut self, id: String, cx: Cx<'_>) -> Task<Message> {
        self.wanted = None;
        self.texts = Place::default();
        self.selected.clone_from(&id);
        cx.services.messages.send(Command::Open(id.clone()));
        self.open = Some(Open { id, first: None });
        // the reply field may have the place of another one, or of the search
        Task::batch([operation::snap_to(TEXTS, RelativeOffset::START), operation::focus(REPLY), operation::move_cursor_to_end(REPLY)])
    }

    fn back(&mut self, cx: Cx<'_>) -> Task<Message> {
        self.wanted = None;
        if self.open.take().is_some() {
            cx.services.messages.send(Command::Close);
        }
        let place = AbsoluteOffset { x: 0.0, y: self.rows.offset };
        Task::batch([operation::scroll_to(LIST, place), operation::focus(SEARCH), operation::move_cursor_to_end(SEARCH)])
    }

    /// Opens the conversation with who is wanted, as soon as the conversations are known.
    fn find(&mut self, cx: Cx<'_>) -> Task<Message> {
        let Some(threads) = world(cx).and_then(|state| state.threads.as_deref()) else {
            // someone else's conversation is not what was asked for
            return if self.wanted.is_some() && self.open.take().is_some() { cx.services.messages.send(Command::Close); operation::focus(SEARCH) } else { Task::none() };
        };
        let Some(name) = self.wanted.take() else { return Task::none() };
        match threads.iter().find(|thread| thread.name == name || thread.address == name) {
            Some(thread) => self.open(thread.id.clone(), cx),
            None => Task::batch([self.back(cx), self.search(name)]),
        }
    }

    fn draft(&self) -> &str {
        self.open.as_ref().and_then(|open| self.drafts.get(&open.id)).map_or("", String::as_str)
    }

    /// The reply as it would go out now.
    fn ready(&self, cx: Cx<'_>) -> Option<Command> {
        let open = self.open.as_ref()?;
        let body = self.draft().trim();
        let can = !body.is_empty() && world(cx)?.reach == Reach::Online && person(&open.id, cx).repliable;
        can.then(|| Command::Send { thread: open.id.clone(), body: body.to_owned() })
    }

    fn send(&mut self, cx: Cx<'_>) -> Task<Message> {
        let Some(command) = self.ready(cx) else { return self.keep_focus() };
        if let Command::Send { thread, .. } = &command {
            self.drafts.remove(thread);
        }
        cx.services.messages.send(command);
        self.texts = Place::default();
        Task::batch([operation::snap_to(TEXTS, RelativeOffset::START), self.keep_focus()])
    }

    /// A click beside the field takes its focus away. A focused one is left alone: focusing moves the cursor.
    fn keep_focus(&self) -> Task<Message> {
        let field = if self.open.is_some() { REPLY } else { SEARCH };
        operation::is_focused(field).then(move |focused| if focused { Task::none() } else { operation::focus(field) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Bench, bench, shot};
    use iced_test::{Simulator, selector::id, simulator};
    use jiff::ToSpan;
    use service::{Outgoing, Text, Thread, mock};
    use tokio::sync::mpsc::UnboundedReceiver;

    const GLEB: &str = "tel:+79000000001";

    struct Harness {
        feature: Messages,
        bench: Bench,
        commands: UnboundedReceiver<Command>,
    }

    fn harness() -> Harness {
        process::disable();
        let mut bench = bench();
        let (service, commands) = mock();
        bench.services.messages = service;
        bench.open.page = Some(Page::Messages);
        Harness { feature: Messages::default(), bench, commands }
    }

    impl Harness {
        fn state(&mut self) -> &mut service::Messages {
            self.bench.world.messages.as_mut().unwrap()
        }

        fn sent(&mut self) -> Vec<Command> {
            std::iter::from_fn(|| self.commands.try_recv().ok()).collect()
        }

        fn update(&mut self, message: Message) -> Vec<Command> {
            let _ = self.feature.update(message, self.bench.cx());
            self.sent()
        }

        /// The world changed.
        fn changed(&mut self) -> Vec<Command> {
            let update = Update::Messages(self.bench.world.messages.clone());
            let _ = self.feature.changed(&update, self.bench.cx());
            self.sent()
        }

        fn act(&mut self, act: impl FnOnce(&mut Simulator<'_, Message>)) -> Vec<Command> {
            let mut ui = simulator(self.feature.view(self.bench.cx()));
            act(&mut ui);
            let messages: Vec<_> = ui.into_messages().collect();
            messages.into_iter().flat_map(|message| self.update(message)).collect()
        }

        fn sees(&mut self, words: &str) -> bool {
            let mut found = false;
            self.act(|ui| found = ui.find(words).is_ok());
            found
        }

        fn write(&mut self, field: &'static str, text: &str) -> Vec<Command> {
            self.act(|ui| {
                ui.click(id(field)).unwrap();
                ui.typewrite(text);
            })
        }

        fn enter(&mut self, field: &'static str) -> Vec<Command> {
            self.act(|ui| {
                ui.click(id(field)).unwrap();
                ui.tap_key(Named::Enter);
            })
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) -> bool {
            self.feature.key(&key, modifiers, self.bench.cx()).is_some()
        }

        fn named(&mut self, key: Named) -> bool {
            self.key(Key::Named(key), Modifiers::empty())
        }

        fn is_open(&self) -> Option<&str> {
            self.feature.open.as_ref().map(|open| &*open.id)
        }
    }

    fn open(id: &str) -> Command {
        Command::Open(id.into())
    }

    #[test]
    fn the_list_and_its_keys() {
        let mut h = harness();
        let _ = h.feature.opened(h.bench.cx());
        assert_eq!(h.sent(), [Command::Refresh], "nothing is opened, so nothing is marked as read");
        assert_eq!(h.enter(SEARCH), [open(GLEB)]);
        assert!(h.named(Named::Escape) && h.is_open().is_none());
        assert_eq!(h.sent(), [Command::Close]);
        h.update(Message::Select("sender:apple".into()));
        assert!(h.named(Named::ArrowDown));
        assert_eq!(h.feature.selected, "tel:+79000000002");
        h.state().threads = h.state().threads.as_ref().map(|threads| threads.iter().rev().cloned().collect());
        assert_eq!(h.enter(SEARCH), [open("tel:+79000000002")], "the picked person, not the picked place");
        h.named(Named::Escape);
        h.named(Named::PageDown);
        assert_eq!(h.feature.selected, GLEB, "stops at the last one");
        h.sent();

        h.write(SEARCH, "арт");
        assert!(h.sees("New conversation") && h.sees("Артём Лис") && !h.sees("Глеб Орлов"));
        assert_eq!(h.enter(SEARCH), [open("tel:+79000000004")]);
        assert!(h.sees("+7 900 000-00-04"));
        h.named(Named::Escape);
        assert!(h.named(Named::Escape) && h.feature.search.is_empty(), "then the search");
        assert!(!h.named(Named::Escape), "then the application closes it");
        h.sent();
        h.write(SEARCH, "+7 999 000 11 22");
        assert_eq!(h.enter(SEARCH), [open("tel:+79990001122")]);
        h.named(Named::Escape);
        h.write(SEARCH, "zzz");
        assert!(h.sees("No matches"));
    }

    #[test]
    fn typing_is_not_a_shortcut() {
        let mut h = harness();
        h.update(Message::Open(GLEB.into()));
        for letter in ["n", "т", " ", "j"] {
            assert!(!h.key(Key::Character(letter.into()), Modifiers::empty()));
        }
        assert!(!h.key(Key::Character("n".into()), Modifiers::CTRL | Modifiers::ALT), "AltGr types");
        for letter in ["n", "т"] {
            h.update(Message::Open(GLEB.into()));
            assert!(h.key(Key::Character(letter.into()), Modifiers::CTRL) && h.is_open().is_none());
        }
    }

    #[test]
    fn replies_and_drafts() {
        let mut h = harness();
        h.update(Message::Open(GLEB.into()));
        assert_eq!(h.enter(REPLY), []);
        h.write(REPLY, "Ок, буду");
        h.named(Named::Escape);
        h.update(Message::Open("tel:+79000000002".into()));
        assert_eq!(h.feature.draft(), "");
        h.write(REPLY, "hi");
        h.feature.closed(h.bench.cx());
        h.sent();
        let _ = h.feature.opened(h.bench.cx());
        assert_eq!(h.sent(), [Command::Refresh, open("tel:+79000000002")], "it opens where it was");
        assert_eq!(h.feature.draft(), "hi");
        h.update(Message::Open(GLEB.into()));
        h.state().reach = Reach::Offline;
        assert_eq!(h.enter(REPLY), [], "kept until the phone is back");
        h.state().reach = Reach::Online;
        let reply = Command::Send { thread: GLEB.into(), body: "Ок, буду".into() };
        assert_eq!(h.act(|ui| {
            ui.click(id(REPLY)).unwrap();
            ui.tap_key(Named::Enter);
            ui.tap_key(Named::Enter);
        }), [reply], "once");
        assert_eq!(h.feature.draft(), "");

        h.state().outgoing = vec![Outgoing { id: 7, thread: GLEB.into(), body: "Ок, буду".into(), failed: true }];
        assert_eq!(h.act(|ui| { ui.click("Retry").unwrap(); }), [Command::Retry(7)]);
        h.state().outgoing[0].failed = false;
        assert!(h.sees("Sending…") && !h.sees("Retry"));
        h.update(Message::Open("tel:+79000000002".into()));
        assert!(!h.sees("Sending…"), "only in its own conversation");
        assert!(h.sees("Loading…"), "not the texts of the previous one");
        h.update(Message::Open("sender:apple".into()));
        assert!(h.sees("Apple doesn't take replies"));
        h.feature.drafts.insert("sender:apple".into(), "x".into());
        assert_eq!(h.update(Message::Send), []);
    }

    #[test]
    fn from_a_notification() {
        let mut h = harness();
        h.bench.open.page = None;
        assert_eq!(h.update(Message::Find("Аня".into())), [], "the panel was not opened: a password question stands there");
        h.bench.open.page = Some(Page::Messages);
        assert_eq!(h.update(Message::Find("Аня".into())), [open("tel:+79000000002")]);
        assert_eq!(h.update(Message::Find("+79000000003".into())), [open("tel:+79000000003")]);
        assert_eq!(h.update(Message::Find("Артём Лис".into())), [Command::Close]);
        assert_eq!((h.is_open(), &*h.feature.search), (None, "Артём Лис"));

        let threads = h.state().threads.take();
        h.feature.search.clear();
        h.update(Message::Find("Аня".into()));
        let _ = h.feature.opened(h.bench.cx());
        h.sent();
        assert_eq!(h.changed(), []);
        h.state().threads = threads;
        assert_eq!(h.changed(), [open("tel:+79000000002")], "once they are loaded");
        assert_eq!(h.changed(), []);
    }

    #[test]
    fn codes_and_texts_are_copied() {
        let mut h = harness();
        h.act(|ui| { ui.click("136438").unwrap(); });
        assert_eq!((h.feature.copied.as_deref(), h.is_open()), (Some("136438"), None), "not a press on the row");
        assert!(h.sees("Copied"));
        h.update(Message::Forget(h.feature.copies - 1));
        assert!(h.sees("Copied"), "the timer of an earlier copy");
        h.update(Message::Forget(h.feature.copies));
        assert!(h.sees("136438"));
        assert!(!h.sees("7110"), "days old");

        h.update(Message::Open(GLEB.into()));
        h.act(|ui| {
            let text = ui.find("Во сколько начало?").unwrap().bounds();
            ui.point_at((text.x - 12.0 - 4.0 - 16.0, text.center_y()));
            let _ = ui.simulate(iced_test::simulator::click());
        });
        assert_eq!(h.feature.copied.as_deref(), Some("Во сколько начало?"));
    }

    fn long(h: &mut Harness, count: i64) {
        let lines = ["Привет! Как съездили?", "Отлично, погода была супер 🌤️", "We stayed in the little house by the lake, the one you told us about last spring. Fog over the water every morning 😍", "Ок",
            "Фотки: https://photos.example.org/albums/2026/lake-house?shared=yes&sort=newest, потом скину остальные", "👍", "Давай в октябре вместе, как раз будет свободнее\nИ Аню позовём"];
        let end = h.state().open.as_ref().unwrap().texts.as_ref().unwrap()[0].time;
        let texts = (0..count).map(|n| Text { body: if n % 9 == 8 { format!("Номер {n}") } else { lines[n as usize % 7].into() }, outgoing: n % 5 < 2, time: end - (40 * (count - n)).minutes() });
        h.state().open.as_mut().unwrap().texts = Some(texts.collect());
    }

    #[test]
    fn a_long_conversation_opens_on_its_end() {
        let mut h = harness();
        long(&mut h, 200);
        h.update(Message::Open(GLEB.into()));
        h.changed();
        assert!(h.sees("Номер 197") && !h.sees("Номер 71"));
        let mut texts = h.state().open.as_ref().unwrap().texts.as_ref().unwrap().to_vec();
        texts.push(Text { body: "Новое".into(), outgoing: false, time: texts[199].time + 1.hours() });
        h.state().open.as_mut().unwrap().texts = Some(texts.into());
        h.changed();
        assert!(h.sees("Earlier messages · 80") && h.sees("Новое"), "a new text does not push one out at the top");
        // the newest text is on the screen, the oldest is far above it
        let mut places = Vec::new();
        h.act(|ui| places = ["Новое", "Earlier messages · 80"].map(|words| ui.find(words).unwrap().visible_bounds().is_some()).into());
        assert_eq!(places, [true, false]);
        h.feature.texts = Place { offset: 300.0, height: 400.0, content: 9000.0 };
        h.update(Message::Earlier);
        assert!(h.sees("Номер 8") && h.feature.texts == Place::default());
    }

    #[test]
    fn rows_are_where_the_keys_think() {
        let mut h = harness();
        h.write(SEARCH, "а");
        let shown = h.feature.ids(h.bench.cx());
        let threads = h.feature.found(h.bench.cx()).threads.len();
        assert!(threads > 0 && shown.len() > threads);
        let mut found = Vec::new();
        h.act(|ui| found = ["Аня", "Артём Лис"].map(|name| ui.find(name).unwrap().bounds().y).into());
        let index = |id: &str| shown.iter().position(|shown| shown == id).unwrap();
        let (one, two) = (index("tel:+79000000002"), index("tel:+79000000004"));
        let apart = view::extent(two, threads).1 - view::extent(one, threads).1;
        assert!((found[1] - found[0] - apart).abs() < 0.1, "{found:?}, {apart}");
    }

    /// The panel as it lives in the application: its tasks run, and its widgets keep their state between the views.
    struct Live {
        h: Harness,
        cache: Option<iced_test::runtime::user_interface::Cache>,
        renderer: iced::Renderer,
    }

    impl Live {
        fn new(h: Harness) -> Self {
            Self { h, cache: Some(Default::default()), renderer: iced::Renderer::new(iced::Font::with_name("Inter"), 16.into()) }
        }

        fn ui<R>(&mut self, act: impl FnOnce(&mut iced_test::runtime::UserInterface<'_, Message, iced::Theme, iced::Renderer>, &mut iced::Renderer) -> R) -> R {
            let view = self.h.feature.view(self.h.bench.cx());
            let mut ui = iced_test::runtime::UserInterface::build(view, iced::Size::new(480.0, 700.0), self.cache.take().unwrap(), &mut self.renderer);
            let result = act(&mut ui, &mut self.renderer);
            self.cache = Some(ui.into_cache());
            result
        }

        /// Runs what an update asks for, with the frames between, until nothing more happens.
        fn run(&mut self, task: Task<Message>) {
            use iced::{advanced::widget::operation::Outcome, futures::{StreamExt, executor::block_on}};
            use iced_test::runtime::{Action, task::into_stream};
            let mut tasks = vec![task];
            for _ in 0..20 {
                let mut messages = Vec::new();
                for task in std::mem::take(&mut tasks) {
                    let mut actions = into_stream(task).unwrap_or_else(|| iced::futures::stream::empty().boxed());
                    while let Some(action) = block_on(actions.next()) {
                        match action {
                            Action::Output(message) => messages.push(message),
                            Action::Widget(operation) => self.ui(|ui, renderer| {
                                let mut next = Some(operation);
                                while let Some(mut operation) = next.take() {
                                    ui.operate(renderer, operation.as_mut());
                                    if let Outcome::Chain(chained) = operation.finish() { next = Some(chained); }
                                }
                            }),
                            _ => {}
                        }
                    }
                }
                self.ui(|ui, renderer| {
                    let frame = iced::Event::Window(iced::window::Event::RedrawRequested(iced::time::Instant::now()));
                    let _ = ui.update(&[frame], iced::mouse::Cursor::Unavailable, renderer, &mut iced::advanced::clipboard::Null, &mut messages);
                });
                if messages.is_empty() {
                    return;
                }
                tasks = messages.into_iter().map(|message| self.h.feature.update(message, self.h.bench.cx()).task).collect();
            }
            panic!("it never comes to rest");
        }

        fn update(&mut self, message: Message) {
            let task = self.h.feature.update(message, self.h.bench.cx()).task;
            self.run(task);
        }

        fn key(&mut self, key: Named) {
            let task = self.h.feature.key(&Key::Named(key), Modifiers::empty(), self.h.bench.cx()).unwrap().task;
            self.run(task);
        }

        fn changed(&mut self) {
            let update = Update::Messages(self.h.bench.world.messages.clone());
            let task = self.h.feature.changed(&update, self.h.bench.cx()).task;
            self.run(task);
        }
    }

    #[test]
    fn a_conversation_follows_its_end_until_scrolled_up() {
        let mut h = harness();
        long(&mut h, 200);
        let mut live = Live::new(h);
        let newer = |live: &mut Live| {
            let open = live.h.state().open.as_mut().unwrap();
            let mut texts = open.texts.as_ref().unwrap().to_vec();
            texts.push(Text { body: "Новое".into(), outgoing: false, time: texts.last().unwrap().time + 1.hours() });
            open.texts = Some(texts.into());
            live.changed();
        };
        live.update(Message::Open(GLEB.into()));
        live.changed();
        let start = live.h.feature.texts;
        assert!(start.offset == 0.0 && start.content > 5000.0, "{start:?}");
        newer(&mut live);
        let grown = live.h.feature.texts;
        assert!(grown.offset == 0.0 && grown.content > start.content, "{grown:?}");
        live.key(Named::PageUp);
        let read = live.h.feature.texts;
        assert!((read.offset - 0.8 * read.height).abs() < 1.0, "{read:?}");
        newer(&mut live);
        let held = live.h.feature.texts;
        assert!(held.content > read.content && (held.content - held.offset - (read.content - read.offset)).abs() < 1.0, "{read:?} {held:?}");
        live.update(Message::Earlier);
        let all = live.h.feature.texts;
        assert!(all.content > held.content + 2000.0 && all.offset == held.offset, "{held:?} {all:?}");
        live.key(Named::PageDown);
        live.key(Named::PageDown);
        assert_eq!(live.h.feature.texts.offset, 0.0);
        live.key(Named::ArrowUp);
        live.update(Message::Draft("ok".into()));
        live.update(Message::Send);
        assert_eq!(live.h.feature.texts.offset, 0.0, "one's own reply is always seen");
    }

    #[test]
    fn the_list_scrolls_to_the_picked_row_and_stays_there() {
        let mut h = harness();
        let one = h.state().threads.as_ref().unwrap()[0].clone();
        h.state().threads = Some((0..40).map(|n| Thread { id: format!("tel:+{n}"), ..one.clone() }).collect());
        let mut live = Live::new(h);
        live.run(Task::none());
        let seen = |live: &Live| {
            let (index, place) = (live.h.feature.index(live.h.bench.cx()), live.h.feature.rows);
            let (top, bottom) = view::extent(index, 40);
            assert!(place.offset <= top && bottom <= place.offset + place.height, "{index} {place:?}");
            (index, place.offset)
        };
        for _ in 0..3 { live.key(Named::ArrowDown); }
        assert_eq!(seen(&live), (3, 0.0));
        for _ in 0..3 { live.key(Named::PageDown); }
        let (index, offset) = seen(&live);
        assert!(index == 21 && offset > 0.0);
        live.update(Message::OpenSelected);
        live.key(Named::Escape);
        assert_eq!(seen(&live), (21, offset), "back where it was");
        live.key(Named::ArrowUp);
        assert_eq!(seen(&live), (20, offset));
        for _ in 0..4 { live.key(Named::PageUp); }
        assert_eq!(seen(&live), (0, 0.0));
    }

    #[test]
    fn shots() {
        let mut h = harness();
        let size = (512.0, 712.0);
        let draw = |h: &mut Harness, name: &str, size| shot(name, size, h.feature.view(h.bench.cx()));
        h.feature.selected = "sender:apple".into();
        draw(&mut h, "list", size);
        h.feature.search = "а".into();
        draw(&mut h, "search", size);
        h.feature.search = "+7 999 123 45 67".into();
        draw(&mut h, "number", size);
        h.feature.search = "zzz".into();
        draw(&mut h, "no-matches", size);
        h.feature.search.clear();
        h.feature.open = Some(Open { id: GLEB.into(), first: None });
        draw(&mut h, "conversation", size);
        h.feature.drafts.insert(GLEB.into(), "Захвати, пожалуйста, зарядку".into());
        h.state().outgoing = [(1, "Я уже рядом, захожу за кофе. Тебе взять?", true), (2, "ау", false), (3, "Ок 👌", false)].map(|(id, body, failed)| Outgoing { id, thread: GLEB.into(), body: body.into(), failed }).into();
        draw(&mut h, "sending", size);
        h.state().reach = Reach::Offline;
        draw(&mut h, "offline", size);
        h.state().outgoing.clear();
        h.state().reach = Reach::Online;
        long(&mut h, 200);
        draw(&mut h, "long", size);
        h.bench.output.height = 768;
        draw(&mut h, "small", (512.0, 640.0));
        h.feature.open = None;
        let many: Vec<_> = (0..40).map(|n| Thread { id: format!("tel:+7900000{n:04}"), name: ["Очень Длинное Имя Человека Которое Никуда Не Влезает Совсем", "Мария 🌸 Соколова", "+447700900123", "Dr. Benjamin Featherstone", "bank_info"][n % 5].into(),
            unread: [0, 120, 3][n % 3], ..h.bench.world.messages.as_ref().unwrap().threads.as_ref().unwrap()[n % 6].clone() }).collect();
        h.state().threads = Some(many.into());
        h.state().reach = Reach::Offline;
        draw(&mut h, "small-list", (512.0, 640.0));
        h.bench.output.height = 1080;
        let Some(open) = &mut h.state().open else { return };
        *open = service::Conversation { id: "sender:apple".into(), texts: Some([
            Text { body: "Your Apple Account Code is: 136438. Don't share it with anyone.".into(), outgoing: false, time: open.texts.as_ref().unwrap()[0].time },
            Text { body: String::new(), outgoing: false, time: open.texts.as_ref().unwrap()[0].time },
        ].into()) };
        h.feature.open = Some(Open { id: "sender:apple".into(), first: None });
        h.feature.copied = Some("136438".into());
        draw(&mut h, "service", size);
        h.state().open = None;
        draw(&mut h, "loading", size);
        h.feature.open = None;
        *h.state() = service::Messages::default();
        draw(&mut h, "away", size);
        h.state().threads = Some([].into());
        h.state().reach = Reach::Online;
        draw(&mut h, "none", size);
    }
}
