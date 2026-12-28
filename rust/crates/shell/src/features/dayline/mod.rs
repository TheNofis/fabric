//! Dayline: the month, a day's notes, the undated ones, and a line to write a new one.

#[cfg(test)]
mod tests;
mod view;

use crate::{feature::{Action, Cx, Effect, Feature}, month::{self, Month, day_name}};
use iced::{Element, Rectangle, Subscription, Task, Vector, advanced::widget::{Id, Operation, operate, operation::{Scrollable, scrollable::RelativeOffset}}, keyboard::{Key, Modifiers, key::Named}, widget::operation};
use jiff::civil::{Date, Time};
use shell_core::{Update, services::dayline::{Command, Draft, List, NotATime, Note, Priority, parse_time, split_time, step_time}};
use std::time::Duration;

const TEXT: &str = "dayline-text";
const TIME: &str = "dayline-time";
const DESC: &str = "dayline-desc";
/// How long a deleted note can be brought back.
const UNDO: Duration = Duration::from_secs(6);

/// Everything is reset in `closed`, not in `opened`: `Show` may come first.
#[derive(Default)]
pub struct Dayline {
    month: Month,
    /// "No date" is the target, not the picked day.
    undated: bool,
    /// The list on screen; `None` is all of them.
    tab: Option<String>,
    text: String,
    /// As typed.
    time: String,
    desc: String,
    priority: Priority,
    /// Chosen in the composer; `None` follows the tab.
    list: Option<String>,
    /// The note being edited as it was last seen.
    editing: Option<Note>,
    drawer: Option<Drawer>,
    details: bool,
    /// Enter was pressed on a time that is none.
    invalid: bool,
    /// Gone from the screen, but the service does not know yet.
    deleted: Option<Note>,
    /// A timer of an earlier deletion is ignored.
    deletion: u64,
    /// The service was told, its answer is on the way.
    gone: Vec<u64>,
    /// The three fields before the last letter, until its key arrives.
    before: Option<[String; 3]>,
}

/// What unfolds over the text field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drawer {
    Time,
    Priority,
    List,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// The calendar sent the user here for a day.
    Show(Date),
    Month(month::Message),
    /// The new notes, or the edited one, go to "No date".
    Undated,
    Tab(Option<String>),
    Text(String),
    Time(String),
    Desc(String),
    /// Unfolds it, or folds it.
    Drawer(Drawer),
    Hour(i8),
    Minute(i8),
    NoTime,
    /// By minutes.
    Step(i32),
    Priority(Priority),
    List(String),
    /// Unfolds the second field, or folds it while it is empty.
    Details,
    Submit,
    Edit(u64),
    Done(u64),
    Delete(u64),
    Expired(u64),
    Undo,
    SignIn,
}

impl Feature for Dayline {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        let Some(now) = month::now(cx) else { return Effect::none() };
        let today = now.date();
        let before = self.month.day(today);
        match message {
            Message::Show(day) => (self.month, self.undated) = (Month::at(day, today), false),
            Message::Month(message @ (month::Message::Turn(_) | month::Message::Frame)) => {
                self.month.update(message, today);
                return Effect::none();
            }
            Message::Month(message) => {
                self.month.update(message, today);
                (self.undated, self.invalid) = (false, false);
                if self.editing.is_some() {
                    self.month.picked = Some(self.month.day(today)); // midnight must not move the note
                }
            }
            Message::Undated => {
                (self.undated, self.invalid) = (!self.undated || self.editing.is_some(), false);
                self.drawer = self.drawer.filter(|drawer| *drawer != Drawer::Time);
            }
            Message::Tab(tab) => {
                self.tab = tab;
                if self.editing.is_none() {
                    self.list = None;
                }
            }
            Message::Text(text) => {
                self.typing();
                self.text = text;
                return Effect::none();
            }
            Message::Time(time) => {
                self.typing();
                self.time = time.chars().take(5).collect();
                return Effect::none();
            }
            Message::Desc(desc) => {
                self.typing();
                self.desc = desc;
                return Effect::none();
            }
            Message::Drawer(drawer) if self.drawer == Some(drawer) => self.drawer = None,
            Message::Drawer(drawer) => {
                self.drawer = Some(drawer);
                if drawer == Drawer::Time {
                    self.lift();
                    return Effect::task(Task::batch([operation::focus(TIME), operation::select_all(TIME)]));
                }
            }
            Message::Hour(hour) => {
                self.lift();
                self.set_time(Time::constant(hour, self.typed().map_or(0, |time| time.minute()), 0, 0));
                return Effect::task(operation::focus(TIME));
            }
            Message::Minute(minute) => {
                self.lift();
                self.set_time(Time::constant(self.typed().unwrap_or(now.time()).hour(), minute, 0, 0));
                self.drawer = None;
            }
            Message::NoTime => {
                self.lift();
                self.time.clear();
                (self.drawer, self.invalid) = (None, false);
            }
            Message::Step(minutes) => {
                if !self.undated {
                    self.lift();
                    self.set_time(step_time(self.typed(), minutes, now.time()));
                }
                return Effect::none();
            }
            Message::Priority(priority) => (self.priority, self.drawer) = (priority, None),
            Message::List(list) => (self.list, self.drawer) = (Some(list), None),
            Message::Details => {
                // words are never hidden: Enter would save them unseen
                self.details = !self.details || !self.desc.is_empty();
                if self.details {
                    return Effect::task(operation::focus(DESC));
                }
            }
            Message::Submit => {
                let Ok((time, text)) = self.composed() else {
                    (self.invalid, self.drawer) = (true, Some(Drawer::Time));
                    return Effect::task(Task::batch([operation::focus(TIME), operation::select_all(TIME)]));
                };
                if !text.is_empty() {
                    let draft = Draft {
                        day: self.target(today), time, text: text.to_owned(), desc: self.desc.trim().to_owned(), priority: self.priority, list: self.list_id(cx).to_owned(),
                    };
                    cx.services.dayline.send(match &self.editing { Some(note) => Command::Update(note.id, draft), None => Command::Add(draft) });
                    self.clear(today);
                }
            }
            Message::Edit(id) => {
                let Some(note) = self.notes(cx).find(|note| note.id == id).cloned() else { return Effect::none() };
                self.edit(note, today);
                let top = if self.month.day(today) == before { Task::none() } else { operate(ToTop) };
                return Effect::task(Task::batch([operation::focus(TEXT), operation::move_cursor_to_end(TEXT), top]));
            }
            Message::Done(id) => {
                cx.services.dayline.send(Command::Toggle(id));
                return Effect::none();
            }
            Message::Delete(id) => {
                let Some(note) = self.notes(cx).find(|note| note.id == id).cloned() else { return Effect::none() };
                if self.editing.as_ref().is_some_and(|note| note.id == id) {
                    self.clear(today);
                }
                self.commit(cx);
                (self.deleted, self.deletion) = (Some(note), self.deletion + 1);
                let deletion = self.deletion;
                let expire = Task::perform(async { tokio::time::sleep(UNDO).await }, move |()| Message::Expired(deletion));
                return Effect::task(Task::batch([keep_focus(), expire]));
            }
            Message::Expired(deletion) => {
                if deletion == self.deletion {
                    self.commit(cx);
                }
                return Effect::none();
            }
            Message::Undo => self.deleted = None,
            Message::SignIn => {
                cx.services.dayline.send(Command::SignIn);
                return Action::Close.into(); // the terminal gets the keyboard
            }
        }
        Effect::task(if self.month.day(today) == before { keep_focus() } else { Task::batch([keep_focus(), operate(ToTop)]) })
    }

    fn opened(&mut self, cx: Cx<'_>) -> Effect<Message> {
        cx.services.dayline.send(Command::Sync);
        Effect::task(operation::focus(TEXT))
    }

    fn closed(&mut self, cx: Cx<'_>) {
        self.commit(cx);
        *self = Self { deletion: self.deletion, ..Self::default() };
    }

    fn changed(&mut self, update: &Update, cx: Cx<'_>) -> Effect<Message> {
        if let Update::Dayline(Some(dayline)) = update {
            let find = |id| dayline.notes.iter().find(|note| note.id == id);
            self.gone.retain(|id| find(*id).is_some());
            self.deleted = self.deleted.take().filter(|note| find(note.id).is_some());
            if let (Some(old), Some(now)) = (self.editing.clone(), month::now(cx)) {
                self.editing = None;
                let new = find(old.id).cloned();
                self.follow(old, new, now.date());
            }
        }
        Effect::none()
    }

    fn key(&mut self, key: &Key, modifiers: Modifiers, cx: Cx<'_>) -> Option<Effect<Message>> {
        let before = self.before.take();
        let today = month::now(cx)?.date();
        let message = match key {
            Key::Character(letter) if modifiers.control() && matches!(letter.to_lowercase().as_str(), "z" | "я") => {
                // iced types a Cyrillic letter even with Ctrl held
                if let Some(before) = before.filter(|_| !letter.is_ascii()) {
                    [self.text, self.time, self.desc] = before;
                }
                if self.deleted.is_none() {
                    return Some(Effect::none());
                }
                Message::Undo
            }
            Key::Named(Named::Escape) if self.drawer.take().is_some() => return Some(Effect::task(keep_focus())),
            Key::Named(Named::Escape) if self.editing.is_some() => {
                self.clear(today);
                return Some(Effect::task(keep_focus()));
            }
            Key::Named(Named::Tab) if modifiers.control() && lists(cx).len() > 1 => {
                let lists = lists(cx);
                let count = lists.len() + 1; // All is the first
                let at = self.tab(cx).and_then(|tab| lists.iter().position(|list| list.id == tab)).map_or(0, |at| at + 1);
                let next = (at + if modifiers.shift() { count - 1 } else { 1 }) % count;
                Message::Tab(next.checked_sub(1).map(|at| lists[at].id.clone()))
            }
            Key::Named(Named::PageUp | Named::PageDown) => Message::Month(self.month.key(key, today)?),
            _ if modifiers.alt() => Message::Month(self.month.key(key, today)?),
            Key::Named(arrow @ (Named::ArrowUp | Named::ArrowDown)) if !modifiers.control() => {
                let step = Message::Step(if modifiers.shift() { 60 } else { 15 } * if *arrow == Named::ArrowUp { 1 } else { -1 });
                if self.details {
                    return Some(Effect::task(operation::is_focused(DESC).then(move |there| if there { Task::none() } else { Task::done(step.clone()) })));
                }
                step
            }
            _ => return None,
        };
        Some(self.update(message, cx))
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        self.panel(cx)
    }

    fn subscription(&self, _cx: Cx<'_>) -> Subscription<Message> {
        self.month.subscription().map(Message::Month)
    }
}

/// Back to the text after everything done beside it. A focused field is left alone: focusing moves the cursor.
fn keep_focus() -> Task<Message> {
    operation::is_focused(TEXT).then(|focused| if focused { Task::none() } else { operation::focus(TEXT) })
}

/// Another day starts from its first note. The list of `shell_ui::scroll` has no id; no other page is open to be moved.
struct ToTop;

impl<T> Operation<T> for ToTop {
    fn traverse(&mut self, walk: &mut dyn FnMut(&mut dyn Operation<T>)) {
        walk(self);
    }

    fn scrollable(&mut self, _id: Option<&Id>, _bounds: Rectangle, _content: Rectangle, _translation: Vector, state: &mut dyn Scrollable) {
        state.snap_to(RelativeOffset { x: None, y: Some(0.0) });
    }
}

fn lists<'a>(cx: Cx<'a>) -> &'a [List] {
    cx.world.dayline.as_ref().map_or(&[], |dayline| &dayline.lists)
}

fn typed(time: Option<Time>) -> String {
    time.map_or(String::new(), |time| time.strftime("%H:%M").to_string())
}

impl Dayline {
    /// The list on screen, if there are several and it still exists.
    fn tab<'a>(&'a self, cx: Cx<'a>) -> Option<&'a str> {
        self.tab.as_deref().filter(|tab| lists(cx).len() > 1 && lists(cx).iter().any(|list| list.id == *tab))
    }

    /// Where the composer writes: the chosen list, the tab's, or the one used last.
    fn list_id<'a>(&'a self, cx: Cx<'a>) -> &'a str {
        let lists = lists(cx);
        let last = cx.world.dayline.as_ref().map(|dayline| dayline.list.as_str());
        let wanted = [self.list.as_deref(), self.tab(cx), last];
        let wanted = wanted.into_iter().flatten().find(|id| lists.iter().any(|list| list.id == *id));
        wanted.or(lists.first().map(|list| list.id.as_str())).unwrap_or_default()
    }

    /// The notes of the tab, without the deleted ones.
    fn notes<'a>(&'a self, cx: Cx<'a>) -> impl Iterator<Item = &'a Note> + Clone {
        let tab = self.tab(cx);
        let hidden = |id| self.gone.contains(&id) || self.deleted.as_ref().is_some_and(|note| note.id == id);
        let notes: &[Note] = cx.world.dayline.as_ref().map_or(&[], |dayline| &dayline.notes);
        notes.iter().filter(move |note| !hidden(note.id) && tab.is_none_or(|tab| note.list == tab))
    }

    fn target(&self, today: Date) -> Option<Date> {
        (!self.undated).then(|| self.month.day(today))
    }

    /// The time and the text Enter would save: the time field wins over one typed into the note ("Call 15:30").
    fn composed(&self) -> Result<(Option<Time>, &str), NotATime> {
        let text = self.text.trim();
        if self.undated {
            return Ok((None, text));
        }
        Ok(match parse_time(&self.time)? {
            // an old note keeps the words it had
            None if self.editing.as_ref().is_none_or(|note| note.text.trim() != text) => split_time(text),
            time => (time, text),
        })
    }

    fn typing(&mut self) {
        self.before = Some([self.text.clone(), self.time.clone(), self.desc.clone()]);
        self.invalid = false;
    }

    /// The time of the time field.
    fn typed(&self) -> Option<Time> {
        parse_time(&self.time).ok().flatten()
    }

    fn set_time(&mut self, time: Time) {
        (self.time, self.invalid) = (typed(Some(time)), false);
    }

    /// Moves a time typed into the note to its field: there it is about to change.
    fn lift(&mut self) {
        if self.time.trim().is_empty() && let Ok((Some(time), text)) = self.composed() {
            (self.text, self.time) = (text.to_owned(), typed(Some(time)));
        }
    }

    /// The edited note's day: pinned, or midnight would move a note of today.
    fn aim(&mut self, day: Option<Date>, today: Date) {
        self.undated = day.is_none();
        if let Some(day) = day {
            self.month = Month::at(day, today);
            self.month.picked = Some(day);
        }
    }

    fn edit(&mut self, note: Note, today: Date) {
        self.aim(note.day, today);
        (self.text, self.time, self.desc) = (note.text.clone(), typed(note.time), note.desc.clone());
        (self.priority, self.list) = (note.priority, Some(note.list.clone()));
        (self.details, self.drawer, self.invalid) = (!note.desc.is_empty(), None, false);
        self.editing = Some(note);
    }

    /// An empty composer; the day stays.
    fn clear(&mut self, today: Date) {
        for field in [&mut self.text, &mut self.time, &mut self.desc] {
            field.clear();
        }
        (self.priority, self.list, self.drawer) = (Priority::None, None, None);
        (self.details, self.invalid) = (false, false);
        if self.editing.take().is_some() {
            self.undated = false;
            self.month.picked = self.month.picked.filter(|day| *day != today);
        }
    }

    /// The edited note has news, or is gone: what the user has not touched follows it, the rest of the draft stays.
    fn follow(&mut self, old: Note, new: Option<Note>, today: Date) {
        fn take<T: PartialEq>(mine: &mut T, old: T, new: T) {
            if *mine == old { *mine = new }
        }
        let day = self.target(today);
        let Some(new) = new else {
            let untouched = (&self.text, &self.time, &self.desc, self.priority, day, self.list.as_ref()) == (&old.text, &typed(old.time), &old.desc, old.priority, old.day, Some(&old.list));
            if untouched {
                self.editing = Some(old);
                self.clear(today);
            }
            return; // what was written becomes a new note
        };
        if day == old.day && new.day != old.day {
            self.aim(new.day, today);
        }
        take(&mut self.time, typed(old.time), typed(new.time));
        take(&mut self.text, old.text, new.text.clone());
        take(&mut self.desc, old.desc, new.desc.clone());
        take(&mut self.priority, old.priority, new.priority);
        take(&mut self.list, Some(old.list), Some(new.list.clone()));
        self.editing = Some(new);
    }

    /// The held back deletion goes to the service.
    fn commit(&mut self, cx: Cx<'_>) {
        if let Some(note) = self.deleted.take() {
            cx.services.dayline.send(Command::Delete(note.id));
            self.gone.push(note.id);
        }
    }

    /// What Enter will do, and whether something is wrong.
    fn caption(&self, cx: Cx<'_>, today: Date) -> (String, bool) {
        let day = self.target(today);
        let list = self.list.as_deref().filter(|list| self.editing.as_ref().is_none_or(|note| note.list != *list));
        let list = list.and_then(|id| lists(cx).iter().find(|list| list.id == id)).map_or(String::new(), |list| format!(" in {}", list.title));
        let place = day.map_or("“No date”".into(), |day| day_name(day, today));
        if self.invalid {
            return ("Not a time. Try 14:30, 9:15 or 930".into(), true);
        }
        let (time, text) = self.composed().unwrap_or((None, self.text.trim())); // still typing it
        let time = time.map_or(String::new(), |time| time.strftime(" at %H:%M").to_string());
        let words = match (&self.editing, &self.deleted) {
            (_, Some(note)) => format!("Deleted “{}”", note.text),
            (Some(_), _) if text.is_empty() => "A note needs some words · Esc cancels".into(),
            (Some(note), _) if note.day != day || !list.is_empty() => format!("Enter moves it to {place}{time}{list} · Esc cancels"),
            (Some(_), _) => "Enter saves · pick a day to move it · Esc cancels".into(),
            (None, _) if text.is_empty() && time.is_empty() && day.is_some() && list.is_empty() => format!("Enter adds to {place} · “Call 15:30” sets the time"),
            (None, _) => format!("Enter adds to {place}{time}{list}"),
        };
        (words, false)
    }
}
