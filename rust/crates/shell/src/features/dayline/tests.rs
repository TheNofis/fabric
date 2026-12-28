use super::*;
use crate::testing::{Bench, bench, shot};
use iced_test::{Simulator, selector::id};
use jiff::civil::{date, time};
use shell_core::services::{clock::Clock, dayline::{self, mock}};
use tokio::sync::mpsc::UnboundedReceiver;

struct Harness {
    dayline: Dayline,
    bench: Bench,
    commands: UnboundedReceiver<Command>,
}

/// Thursday, 1 October 2026, 10:30.
fn harness() -> Harness {
    let mut bench = bench();
    let (service, commands) = mock();
    bench.services.dayline = service;
    Harness { dayline: Dayline::default(), bench, commands }
}

impl Harness {
    fn send(&mut self, message: Message) -> Vec<Action> {
        self.dayline.update(message, self.bench.cx()).actions
    }

    fn act(&mut self, act: impl FnOnce(&mut Simulator<'_, Message>)) {
        let mut ui = Simulator::with_size(iced::Settings::default(), (1000.0, 700.0), self.dayline.view(self.bench.cx()));
        act(&mut ui);
        for message in ui.into_messages().collect::<Vec<_>>() {
            let _ = self.dayline.update(message, self.bench.cx());
        }
    }

    fn world(&mut self, change: impl FnOnce(&mut dayline::Dayline)) {
        change(self.bench.world.dayline.as_mut().unwrap());
        let news = Update::Dayline(self.bench.world.dayline.clone());
        let _ = self.dayline.changed(&news, self.bench.cx());
    }

    fn notes(&mut self, change: impl FnOnce(&mut Vec<Note>)) {
        self.world(|dayline| {
            let mut notes = dayline.notes.to_vec();
            change(&mut notes);
            dayline.notes = notes.into();
        });
    }

    fn shot(&self, name: &str) {
        let output = &self.bench.output;
        shot(name, (832.0, (output.height as f32 * 0.84 - 8.0).min(676.0)), self.dayline.view(self.bench.cx()));
    }

    fn sent(&mut self) -> Vec<Command> {
        std::iter::from_fn(|| self.commands.try_recv().ok()).collect()
    }

    fn press(&mut self, key: impl Into<Key>, modifiers: Modifiers) -> bool {
        self.dayline.key(&key.into(), modifiers, self.bench.cx()).is_some()
    }

    fn letter(&mut self, letter: &str, modifiers: Modifiers) -> bool {
        self.press(Key::Character(letter.into()), modifiers)
    }

    fn caption(&self) -> String {
        self.dayline.caption(self.bench.cx(), month::now(self.bench.cx()).unwrap().date()).0
    }

    fn clock(&mut self, day: Date) {
        self.bench.world.clock = Some(Clock(day.at(10, 30, 0, 0)));
    }

    fn picked(&self) -> Date {
        self.dayline.month.day(month::now(self.bench.cx()).unwrap().date())
    }

    /// Enter in the text field.
    fn submit(&mut self) -> Vec<Command> {
        self.act(|ui| {
            ui.click(id(TEXT)).unwrap();
            ui.tap_key(Named::Enter);
        });
        self.sent()
    }

    fn pick(&mut self, day: Date) {
        self.send(Message::Month(month::Message::Pick(day)));
    }
}

const TODAY: Date = date(2026, 10, 1);

/// For the list used last.
fn draft(text: &str) -> Draft {
    Draft { day: Some(TODAY), text: text.into(), list: "personal".into(), ..Draft::default() }
}

/// Timers need a runtime.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Runtime::new().unwrap()
}

#[test]
fn type_and_enter() {
    let mut h = harness();
    h.act(|ui| {
        ui.click(id(TEXT)).unwrap();
        ui.typewrite("x");
    });
    assert_eq!(h.dayline.text, "x");
    h.send(Message::Text("Call Anna 15:30".into()));
    assert_eq!(h.caption(), "Enter adds to today at 15:30");
    let call = Draft { time: Some(time(15, 30, 0, 0)), ..draft("Call Anna") };
    assert_eq!(h.submit(), [Command::Add(call.clone())]);
    assert_eq!((h.submit(), h.dayline.text.as_str()), (vec![], ""), "nothing to add");

    // the time field wins; stepping takes the time out of the text
    h.send(Message::Text("Call Anna 15:30".into()));
    assert!(h.press(Named::ArrowUp, Modifiers::empty()) && h.press(Named::ArrowDown, Modifiers::SHIFT));
    assert_eq!((h.dayline.text.as_str(), h.dayline.time.as_str()), ("Call Anna", "14:45"));
    for message in [Message::Hour(9), Message::Minute(15), Message::Priority(Priority::High), Message::List("work".into()), Message::Desc(" her number ".into())] {
        h.send(message);
    }
    h.pick(date(2026, 10, 2));
    assert_eq!(h.caption(), "Enter adds to tomorrow at 09:15 in Work");
    let full = Draft { day: Some(date(2026, 10, 2)), time: Some(time(9, 15, 0, 0)), desc: "her number".into(), priority: Priority::High, list: "work".into(), ..call.clone() };
    assert_eq!(h.submit(), [Command::Add(full)]);
    assert_eq!((h.dayline.priority, h.dayline.list.as_ref(), h.picked()), (Priority::None, None, date(2026, 10, 2)), "the day stays");

    // without a date there is no time
    h.send(Message::Undated);
    h.send(Message::Text("Call Anna 15:30".into()));
    h.press(Named::ArrowUp, Modifiers::empty());
    assert_eq!(h.submit(), [Command::Add(Draft { day: None, ..draft("Call Anna 15:30") })]);
    h.pick(TODAY);
    assert!(!h.dayline.undated);
}

#[test]
fn a_wrong_time_is_shown_and_nothing_is_lost() {
    let mut h = harness();
    h.send(Message::Text("Call".into()));
    h.send(Message::Drawer(Drawer::Time));
    h.act(|ui| {
        ui.click(id(TIME)).unwrap();
        ui.typewrite("9");
        ui.tap_key(Named::Enter);
    });
    assert_eq!(h.sent(), [Command::Add(Draft { time: Some(time(9, 0, 0, 0)), ..draft("Call") })]);
    h.send(Message::Text("Call".into()));
    h.send(Message::Time("25:00".into()));
    assert_eq!(h.caption(), "Enter adds to today", "not while it is typed");
    assert_eq!(h.submit(), []);
    assert_eq!((h.dayline.drawer, h.dayline.text.as_str()), (Some(Drawer::Time), "Call"));
    assert!(h.caption().starts_with("Not a time"));
    h.send(Message::NoTime);
    assert_eq!(h.submit(), [Command::Add(draft("Call"))]);
}

#[test]
fn editing_and_moving() {
    let mut h = harness();
    h.act(|ui| { ui.click("Ship the new shell panels").unwrap(); });
    assert_eq!((h.dayline.text.as_str(), h.dayline.time.as_str(), h.dayline.priority), ("Ship the new shell panels", "14:00", Priority::High));
    assert_eq!(h.caption(), "Enter saves · pick a day to move it · Esc cancels");
    assert!(h.press(Named::ArrowRight, Modifiers::ALT));
    assert_eq!(h.caption(), "Enter moves it to tomorrow at 14:00 · Esc cancels");
    let ship = Draft { time: Some(time(14, 0, 0, 0)), priority: Priority::High, ..draft("Ship the new shell panels") };
    assert_eq!(h.submit(), [Command::Update(2, Draft { day: Some(date(2026, 10, 2)), ..ship.clone() })]);
    h.send(Message::Edit(2));
    h.send(Message::Undated);
    assert_eq!(h.caption(), "Enter moves it to “No date” · Esc cancels");
    h.send(Message::Undated);
    assert_eq!(h.submit(), [Command::Update(2, Draft { day: None, time: None, ..ship.clone() })], "a second press does not take it back");
    assert!(!h.dayline.undated, "the next one goes to the day again");

    // Esc goes back a level at a time
    h.send(Message::Edit(2));
    h.send(Message::Drawer(Drawer::Priority));
    assert!(h.press(Named::Escape, Modifiers::empty()) && h.dayline.editing.is_some());
    assert!(h.press(Named::Escape, Modifiers::empty()) && h.dayline.editing.is_none() && h.dayline.text.is_empty());
    assert!(!h.press(Named::Escape, Modifiers::empty()), "the application closes the page");

    // words that look like a time belong to an old note
    h.notes(|notes| notes.retain_mut(|note| { note.text = "Gate 12:30".into(); note.time = None; note.id == 2 }));
    h.send(Message::Edit(2));
    assert_eq!(h.submit(), [Command::Update(2, Draft { text: "Gate 12:30".into(), time: None, ..ship })]);
    // a missed one opens its own day
    let mut h = harness();
    h.act(|ui| { ui.click("Renew the domain").unwrap(); });
    assert_eq!((h.picked(), h.dayline.editing.as_ref().map(|note| note.id)), (date(2026, 9, 29), Some(5)));
}

#[test]
fn news_from_the_phone_while_editing() {
    let mut h = harness();
    h.send(Message::Edit(2));
    h.send(Message::Text("Ship them".into()));
    let change = |h: &mut Harness| h.notes(|notes| {
        let note = notes.iter_mut().find(|note| note.id == 2).unwrap();
        (note.day, note.time, note.text) = (Some(date(2026, 10, 5)), Some(time(8, 0, 0, 0)), "Ship".into());
    });
    change(&mut h);
    assert_eq!((h.dayline.text.as_str(), h.dayline.time.as_str(), h.picked()), ("Ship them", "08:00", date(2026, 10, 5)), "only what was not touched follows");
    h.notes(|notes| notes.retain(|note| note.id != 2));
    assert_eq!(h.caption(), "Enter adds to Monday at 08:00 in Personal", "what was written is not lost");
    let mut h = harness();
    h.send(Message::Edit(2));
    h.notes(|notes| notes.retain(|note| note.id != 2));
    assert!(h.dayline.text.is_empty() && h.dayline.editing.is_none(), "nothing was written");
    // a new note is nobody else's business
    h.send(Message::Text("Mine".into()));
    h.notes(Vec::clear);
    assert_eq!(h.dayline.text, "Mine");
}

#[test]
fn a_deleted_note_waits() {
    let _runtime = runtime();
    let _guard = _runtime.enter();
    let mut h = harness();
    h.send(Message::Edit(2));
    h.send(Message::Delete(2));
    assert!(h.dayline.editing.is_none() && h.sent().is_empty());
    h.act(|ui| {
        assert!(ui.find("14:00").is_err());
        ui.click("Undo").unwrap();
    });
    h.act(|ui| { ui.find("14:00").unwrap(); });

    h.send(Message::Delete(2));
    let first = h.dayline.deletion;
    h.send(Message::Delete(6));
    assert_eq!(h.sent(), [Command::Delete(2)], "the second commits the first");
    h.act(|ui| { assert!(ui.find("14:00").is_err(), "it does not come back before the service answers"); });
    h.send(Message::Expired(first));
    assert_eq!(h.sent(), [], "a timer of the first");
    assert!(h.letter("z", Modifiers::CTRL));
    h.send(Message::Expired(h.dayline.deletion));
    assert_eq!(h.sent(), [], "it was brought back");

    h.send(Message::Delete(6));
    h.send(Message::Expired(h.dayline.deletion));
    assert_eq!(h.sent(), [Command::Delete(6)]);
    h.send(Message::Delete(3));
    let stale = h.dayline.deletion;
    h.dayline.closed(h.bench.cx());
    assert_eq!(h.sent(), [Command::Delete(3)], "closing does not lose it");
    h.send(Message::Delete(5));
    h.send(Message::Expired(stale));
    assert_eq!(h.sent(), [], "a timer from before the closing");
}

#[test]
fn letters_are_not_shortcuts() {
    let _runtime = runtime();
    let _guard = _runtime.enter();
    let mut h = harness();
    h.send(Message::Delete(2));
    for letter in ["z", "я", "Я", " "] {
        assert!(!h.letter(letter, Modifiers::empty()), "{letter}");
    }
    assert!(!h.press(Named::Home, Modifiers::empty()) && !h.press(Named::ArrowLeft, Modifiers::empty()) && !h.press(Named::Enter, Modifiers::empty()));
    assert!(h.dayline.deleted.is_some());
    // iced puts the letter into the field before the key arrives
    h.send(Message::Text("При".into()));
    assert!(!h.letter("и", Modifiers::empty()));
    h.send(Message::Text("Прия".into()));
    assert!(h.letter("я", Modifiers::CTRL));
    assert_eq!((h.dayline.text.as_str(), h.dayline.deleted.is_none()), ("При", true));
    assert!(h.letter("я", Modifiers::CTRL));
    assert_eq!(h.dayline.text, "При");
}

#[test]
fn days_months_and_midnight() {
    let mut h = harness();
    h.send(Message::Show(date(2026, 10, 2)));
    let _ = h.dayline.opened(h.bench.cx());
    assert_eq!((h.picked(), h.sent()), (date(2026, 10, 2), vec![Command::Sync]), "the day survives the opening");
    h.act(|ui| { ui.click("14").unwrap(); });
    assert_eq!(h.picked(), date(2026, 10, 14));
    assert!(h.press(Named::ArrowDown, Modifiers::ALT) && h.press(Named::PageDown, Modifiers::empty()));
    assert_eq!(h.picked(), date(2026, 10, 21));
    h.act(|ui| {
        ui.find("November 2026").unwrap();
        ui.click("Today").unwrap();
    });
    assert_eq!(h.picked(), TODAY);
    h.clock(date(2026, 10, 2));
    assert_eq!(h.picked(), date(2026, 10, 2), "midnight");

    let mut h = harness();
    h.send(Message::Edit(2));
    h.pick(TODAY);
    h.clock(date(2026, 10, 2));
    assert_eq!(h.caption(), "Enter saves · pick a day to move it · Esc cancels", "midnight does not move a note");
    h.dayline.closed(h.bench.cx());
    assert_eq!(h.picked(), date(2026, 10, 2));
}

#[test]
fn lists_and_tabs() {
    let mut h = harness();
    h.act(|ui| { ui.click("Work").unwrap(); });
    h.act(|ui| {
        ui.find("Sprint review").unwrap();
        assert!(ui.find("Renew the domain").is_err());
    });
    h.send(Message::Text("Standup".into()));
    assert_eq!(h.submit(), [Command::Add(Draft { list: "work".into(), ..draft("Standup") })]);
    assert!(h.press(Named::Tab, Modifiers::CTRL));
    assert_eq!(h.dayline.tab, None, "around to All");
    assert!(h.press(Named::Tab, Modifiers::CTRL | Modifiers::SHIFT));
    assert_eq!(h.dayline.tab.as_deref(), Some("work"));
    assert!(!h.press(Named::Tab, Modifiers::empty()));
    // a list deleted on the phone
    h.world(|dayline| dayline.lists = dayline.lists[..1].into());
    h.act(|ui| { ui.find("Renew the domain").unwrap(); assert!(ui.find("All").is_err()); });
    h.send(Message::Text("Milk".into()));
    assert_eq!(h.submit(), [Command::Add(draft("Milk"))]);
    assert!(!h.press(Named::Tab, Modifiers::CTRL));
    h.world(|dayline| dayline.lists = [].into());
    h.send(Message::Text("Milk".into()));
    assert_eq!(h.submit(), [Command::Add(Draft { list: String::new(), ..draft("Milk") })]);
}

#[test]
fn done_and_sign_in() {
    let mut h = harness();
    h.act(|ui| { ui.click("󰗠").unwrap(); });
    assert_eq!((h.sent(), h.dayline.editing.is_none()), (vec![Command::Toggle(7)], true), "the circle is not the row");
    h.world(|dayline| dayline.sign_in = true);
    h.act(|ui| { ui.find("Sign in to iCloud").unwrap(); });
    assert_eq!((h.send(Message::SignIn), h.sent()), (vec![Action::Close], vec![Command::SignIn]));
}

/// The text field is the same widget in every state, or it would lose the focus and the cursor.
#[test]
fn nothing_takes_the_focus_from_the_text() {
    use iced::{Rectangle, Size, advanced::widget::{Id, Operation, operation::{Focusable, focusable}}};
    use iced_test::runtime::{UserInterface, user_interface::Cache};

    struct Focused(Option<Id>);
    impl Operation for Focused {
        fn traverse(&mut self, walk: &mut dyn FnMut(&mut dyn Operation)) {
            walk(self);
        }
        fn focusable(&mut self, id: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
            if state.is_focused() { self.0 = id.cloned(); }
        }
    }

    let _runtime = runtime();
    let _guard = _runtime.enter();
    let mut h = harness();
    let mut renderer = iced::Renderer::new(iced::Font::DEFAULT, 16.into());
    let mut cache = Some(Cache::default());
    let mut frame = |h: &Harness, focus: bool| {
        let mut ui = UserInterface::build(h.dayline.view(h.bench.cx()), Size::new(1000.0, 700.0), cache.take().unwrap(), &mut renderer);
        if focus { ui.operate(&renderer, &mut focusable::focus::<()>(TEXT.into())); }
        let mut focused = Focused(None);
        ui.operate(&renderer, &mut focused);
        cache = Some(ui.into_cache());
        focused.0
    };
    assert_eq!(frame(&h, true), Some(TEXT.into()));
    for message in [Message::Drawer(Drawer::Time), Message::Drawer(Drawer::List), Message::Details, Message::Undated, Message::Delete(2), Message::Undo, Message::Edit(5), Message::Tab(Some("work".into()))] {
        h.send(message.clone());
        assert_eq!(frame(&h, false), Some(TEXT.into()), "{message:?}");
    }
    h.world(|dayline| (dayline.lists, dayline.sign_in) = ([].into(), true));
    assert_eq!(frame(&h, false), Some(TEXT.into()), "a sync round");
    h.notes(Vec::clear);
    assert_eq!(frame(&h, false), Some(TEXT.into()));
}

#[test]
fn shots() {
    let _runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = _runtime.enter();
    let mut h = harness();
    h.shot("dayline");
    h.send(Message::Edit(1));
    h.shot("dayline-editing");
    h.send(Message::Month(month::Message::Pick(date(2026, 10, 9))));
    h.shot("dayline-moving");
    let mut h = harness();
    h.send(Message::Text("Call Anna 15:30".into()));
    h.shot("dayline-typed");
    h.send(Message::Drawer(Drawer::Time));
    h.shot("dayline-time");
    h.send(Message::Time("25:9".into()));
    h.send(Message::Submit);
    h.shot("dayline-invalid");
    let mut h = harness();
    h.send(Message::Text("A place to go".into()));
    h.send(Message::Undated);
    h.send(Message::Drawer(Drawer::Priority));
    h.shot("dayline-undated");
    h.send(Message::Drawer(Drawer::List));
    h.send(Message::Delete(2));
    h.shot("dayline-undo");
    let mut h = harness();
    h.world(|dayline| dayline.sign_in = true);
    h.shot("dayline-sign-in");
    h.world(|dayline| dayline.lists = [].into());
    h.shot("dayline-sign-in-no-lists");
    h.world(|dayline| dayline.sign_in = false);
    h.shot("dayline-no-lists");
    h.notes(Vec::clear);
    h.shot("dayline-empty");
    h.bench.world.dayline = None;
    h.shot("dayline-unknown");
    let mut h = harness();
    h.world(|dayline| dayline.lists = dayline.lists[..1].into());
    h.shot("dayline-one-list");
    let mut h = harness();
    let (long, russian) = ("The landlord wants the meter readings, the signed act and a photo of the seal before Friday. ".repeat(3), "Позвонить в управляющую компанию и узнать, когда придут менять стояк в ванной комнате. ".repeat(3));
    h.world(|dayline| {
        let day = Some(date(2026, 10, 1));
        let mut notes: Vec<_> = (0..12).map(|n| Note { id: 100 + n, day, time: Some(time(9 + n as i8, 0, 0, 0)), text: format!("Meeting number {n}"), list: "work".into(), ..Note::default() }).collect();
        (notes[2].text, notes[2].desc, notes[2].priority) = (long[..200].into(), long.clone(), Priority::High);
        (notes[3].text, notes[3].desc, notes[3].flagged, notes[3].repeats) = (russian.chars().take(200).collect(), russian.clone(), true, true);
        (notes[4].text, notes[4].done) = (long[..120].into(), day);
        notes[1].text = format!("https://example.org/{}", "path".repeat(40));
        notes.insert(0, Note { id: 1, text: russian.clone(), day: Some(date(2025, 9, 3)), list: "personal".into(), ..Note::default() });
        dayline.notes = notes.into();
        dayline.lists = ["Personal", "Work", "Дом и ремонт на даче у родителей", "Shopping", "Reading and watching", "Ideas", "Travel"].map(|title| List { id: title.to_lowercase(), title: title.into(), color: Some((255, 60, 48)) }).into();
    });
    h.shot("dayline-long");
    h.send(Message::Edit(102));
    h.send(Message::Drawer(Drawer::Time));
    h.bench.output = shell_core::services::outputs::Output { name: "eDP-1".into(), width: 1366, height: 768 };
    h.shot("dayline-long-small");
    let mut h = harness();
    h.bench.output = shell_core::services::outputs::Output { name: "eDP-1".into(), width: 1366, height: 768 };
    h.send(Message::Show(date(2027, 3, 5)));
    h.shot("dayline-small");
}
