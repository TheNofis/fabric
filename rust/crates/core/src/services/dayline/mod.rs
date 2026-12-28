//! Dayline: notes with a day and a time, kept in ~/.local/share/dayline/notes.json and in step with iCloud Reminders.

mod api;
mod mcp;
mod store;
mod sync;
mod times;
#[cfg(test)]
mod tests;

use super::fixed;
use crate::service::{Service, channel, supervise};
use jiff::civil::{Date, DateTime, Time, date, time};
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

pub use mcp::mcp;
pub use times::{NotATime, parse_time, split_time, step_time, up_next};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Priority {
    #[default]
    None,
    Low,
    Medium,
    High,
}

/// A note as it is shown. What iCloud needs to know about it stays in the service.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Note {
    pub id: u64,
    /// `None`: undated, then there is no time either.
    pub day: Option<Date>,
    /// `None`: all day.
    pub time: Option<Time>,
    pub text: String,
    pub desc: String,
    pub priority: Priority,
    pub flagged: bool,
    /// Done moves it to its next date.
    pub repeats: bool,
    /// Done ones stay for a week.
    pub done: Option<Date>,
    /// Id of its `List`; empty without iCloud.
    pub list: String,
}

impl Note {
    /// Open, and its moment has passed: a timed note at its time, an all-day one once its day is over.
    pub fn overdue(&self, now: DateTime) -> bool {
        self.done.is_none() && self.day.is_some_and(|day| self.time.map_or(day < now.date(), |time| day.to_datetime(time) <= now))
    }
}

/// A list of iCloud Reminders. New ones are made on the iPhone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    pub id: String,
    pub title: String,
    pub color: Option<(u8, u8, u8)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dayline {
    /// By day and time: undated first, all-day ones lead their day.
    pub notes: Arc<[Note]>,
    /// Empty without iCloud.
    pub lists: Arc<[List]>,
    /// Id of the list used last: new notes go there.
    pub list: String,
    /// iCloud wants the user to sign in again.
    pub sign_in: bool,
}

/// What the composer says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Draft {
    pub day: Option<Date>,
    /// Dropped without a day.
    pub time: Option<Time>,
    pub text: String,
    pub desc: String,
    pub priority: Priority,
    /// Empty: the list used last.
    pub list: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Add(Draft),
    Update(u64, Draft),
    /// Done or not; a repeating one moves to its next date and stays open.
    Toggle(u64),
    Delete(u64),
    /// The panel opened: fresh from iCloud.
    Sync,
    /// Opens a terminal with the iCloud sign-in.
    SignIn,
}

pub fn live() -> Service<Dayline, Command> {
    let (service, publisher, commands) = channel();
    let (calls, asked) = unbounded_channel();
    tokio::spawn(async move {
        let (sender, mut opened) = unbounded_channel();
        // unknown, not empty, until the notes can be read
        supervise("dayline", move || std::future::ready(store::Store::open_ours().map(|store| drop(sender.send(store))))).await;
        if let Some(store) = opened.recv().await {
            sync::run(store, sync::Programs::default(), commands, asked, publisher).await;
        }
    });
    tokio::spawn(supervise("dayline on the bus", move || mcp::serve(zbus::connection::Builder::session(), calls.clone())));
    service
}

/// The day of `clock::mock()`.
pub fn mock() -> (Service<Dayline, Command>, UnboundedReceiver<Command>) {
    let today = super::clock::mock().0.watch().borrow().map_or(date(2026, 9, 28), |clock| clock.0.date());
    let day = |days: i64| today.checked_add(jiff::Span::new().days(days)).ok();
    let note = |id, day, at: Option<(i8, i8)>, text: &str| Note { id, day, time: at.map(|(hour, minute)| time(hour, minute, 0, 0)), text: text.into(), list: "personal".into(), ..Note::default() };
    let notes = [
        Note { desc: "Keep the bar quiet and useful".into(), ..note(4, None, None, "Ideas for the next iteration") },
        Note { priority: Priority::High, ..note(5, day(-2), None, "Renew the domain") },
        Note { priority: Priority::Medium, desc: "README, screenshots and the final commit".into(), ..note(1, day(0), Some((9, 30)), "Review the release checklist") },
        Note { done: day(0), ..note(7, day(0), Some((10, 0)), "Water the plants") },
        Note { priority: Priority::High, ..note(2, day(0), Some((14, 0)), "Ship the new shell panels") },
        Note { list: "work".into(), repeats: true, ..note(6, day(0), Some((16, 0)), "Sprint review") },
        Note { flagged: true, ..note(3, day(1), None, "Team demo") },
    ];
    let lists = [("personal", "Personal", (74, 144, 226)), ("work", "Work", (255, 149, 0))];
    let lists = lists.map(|(id, title, color)| List { id: id.into(), title: title.into(), color: Some(color) });
    fixed(Some(Dayline { notes: notes.into(), lists: lists.into(), list: "personal".into(), sign_in: false }))
}
