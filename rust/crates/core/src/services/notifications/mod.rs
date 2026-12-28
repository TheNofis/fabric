//! org.freedesktop.Notifications: the history, which cards are popped up, and Focus (do not disturb).

mod hub;
mod picture;
mod server;
mod text;

pub use text::code_in;

use super::fixed;
use crate::{icon::Icon, paths, service::{Service, channel, supervise}};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedReceiver;

/// Characters of an application's name and of a button; buttons of a notification.
const APP: usize = 60;
const ACTION: usize = 40;
const ACTIONS: usize = 6;

// Eq: two Arcs of one record are equal without comparing its pictures
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// The bus's id; negative for one restored from the last session.
    pub id: i64,
    pub app: String,
    pub title: String,
    /// Plain text: the markup is already parsed away.
    pub body: String,
    pub critical: bool,
    pub time: jiff::Timestamp,
    /// The application's.
    pub icon: Option<Icon>,
    /// The sender's picture or a cover, square.
    pub avatar: Option<Icon>,
    /// A picture in the body.
    pub image: Option<Icon>,
    /// Clicking the card does something.
    pub default_action: bool,
    /// (id, label)
    pub actions: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Notifications {
    /// Newest first.
    pub history: Vec<Arc<Record>>,
    /// On the screen now, newest first.
    pub popups: Vec<Arc<Record>>,
    pub focus: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// "default" for a click on the card.
    Invoke { id: i64, action: String },
    /// Out of the history and off the screen.
    Delete(i64),
    /// Off the screen, kept in the history.
    Hide(i64),
    /// The pointer rests on a popup: its time stands still.
    Hold(i64, bool),
    Clear,
    SetFocus(bool),
}

pub fn live() -> Service<Notifications, Command> {
    let (service, publisher, commands) = channel();
    tokio::spawn(async move {
        let directory = paths::state();
        // off the runtime: fifty records with their pictures
        let load = { let directory = directory.clone(); move || hub::Hub::load(&server::file(&directory), server::focus(&directory)) };
        let hub = tokio::task::spawn_blocking(load).await.unwrap_or_default();
        let kept = Arc::new(tokio::sync::Mutex::new((hub, commands)));
        supervise("notifications", move || server::session(zbus::connection::Builder::session(), directory.clone(), kept.clone(), publisher.clone())).await;
    });
    service
}

pub fn mock() -> (Service<Notifications, Command>, UnboundedReceiver<Command>) {
    let now = jiff::civil::date(2026, 10, 1).at(10, 29, 0, 0).in_tz("UTC").map_or(jiff::Timestamp::UNIX_EPOCH, |time| time.timestamp());
    let record = |id: i64, minutes: i64, app: &str, title: &str, body: &str| Arc::new(Record {
        id, app: app.into(), title: title.into(), body: body.into(), critical: id == 4, time: now - jiff::SignedDuration::from_mins(minutes),
        icon: None, avatar: None, image: None, default_action: true, actions: if id == 1 { vec![("reply".into(), "Reply".into())] } else { Vec::new() },
    });
    let history = vec![
        record(1, 0, "Messages", "Anna", "Are we still on for lunch? I can book the place on the corner, they have a table at one."),
        record(2, 3, "Messages", "Anna", "Morning!"),
        record(3, 29, "Dayline", "Reminder in 30 minutes", "Ship the new shell panels"),
        record(4, 44, "Battery", "Battery at 8%", "Plug in the charger"),
        record(5, 1500, "Claude", "Usage is on pace", "Session 63%, resets today 12:48"),
    ];
    fixed(Some(Notifications { popups: history[..1].to_vec(), history, focus: false }))
}
