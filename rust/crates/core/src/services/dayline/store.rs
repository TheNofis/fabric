//! notes.json: the notes, the iCloud lists and where the sync stopped. The Python shell reads and writes the same file.

use super::{Dayline, List, Note, Priority};
use crate::{paths, store::JsonFile};
use jiff::{Span, Timestamp, civil::{Date, DateTime, Time}};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::{collections::{BTreeMap, HashMap, HashSet}, fs, io, path::Path};

/// A done note stays visible this long.
const KEEP_DONE: i64 = 7;

/// "2026-09-28" and no other spelling: days are compared with what iCloud and the Python shell write.
pub(super) fn parse_day(text: &str) -> Option<Date> {
    text.parse::<Date>().ok().filter(|day| day.year() > 0 && day.to_string() == text)
}

mod day {
    use super::*;

    pub fn serialize<S: Serializer>(day: &Option<Date>, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&day.map(|day| day.to_string()).unwrap_or_default())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Date>, D::Error> {
        let text = String::deserialize(from)?;
        if text.is_empty() { Ok(None) } else { parse_day(&text).map(Some).ok_or_else(|| D::Error::custom("not a day")) }
    }
}

mod clock {
    use super::*;

    pub fn serialize<S: Serializer>(time: &Option<Time>, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&time.map(|time| time.strftime("%H:%M").to_string()).unwrap_or_default())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Time>, D::Error> {
        let text = String::deserialize(from)?;
        if text.is_empty() { Ok(None) } else { Time::strptime("%H:%M", &text).map(Some).map_err(|_| D::Error::custom("not a time")) }
    }
}

/// A note with what iCloud needs to know about it. The names and the order are the file's; a reminder in an answer of
/// scripts/icloud.py has the same shape.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub(super) struct Entry {
    pub id: u64,
    #[serde(with = "day")]
    pub day: Option<Date>,
    #[serde(with = "clock")]
    pub time: Option<Time>,
    pub text: String,
    /// The reminder notification went out.
    #[serde(default)]
    pub fired: bool,
    #[serde(default, with = "day")]
    pub done: Option<Date>,
    #[serde(default)]
    pub desc: String,
    /// Apple's: 0 none, 1 high, 5 medium, 9 low.
    #[serde(default)]
    pub priority: i64,
    #[serde(default)]
    pub flagged: bool,
    /// [frequency, interval] in iCloud, empty for none.
    #[serde(default)]
    pub repeat: Vec<i64>,
    #[serde(default)]
    pub list_id: String,
    /// Empty until pushed.
    #[serde(default)]
    pub remote_id: String,
    #[serde(default)]
    pub modified: String,
    /// Counts the local edits: a round that carried an older one does not make the note clean.
    #[serde(default)]
    pub revision: i64,
    /// The reminder created for it in a round that did not finish: the next one goes on with it.
    #[serde(default)]
    pub copy_id: String,
    /// Changed here, iCloud has not heard yet.
    #[serde(default)]
    pub dirty: bool,
    /// Kept until iCloud hears about the delete.
    #[serde(default)]
    pub deleted: bool,
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

impl Entry {
    pub fn when(&self) -> Option<DateTime> {
        Some(self.day?.to_datetime(self.time?))
    }

    /// The date after this one; `None` when it does not repeat, or never again.
    fn next(&self) -> Option<Result<Date, String>> {
        let (day, &[frequency @ 1..=4, interval]) = (self.day?, self.repeat.as_slice()) else { return None };
        let span = match frequency {
            1 => Span::new().try_days(interval),
            2 => Span::new().try_weeks(interval),
            3 => Span::new().try_months(interval),
            _ => Span::new().try_years(interval),
        };
        Some(span.and_then(|span| day.checked_add(span)).map_err(|error| error.to_string()))
    }

    /// A note written for a time already gone is not announced; the current minute still is.
    fn arm(&mut self, now: DateTime) {
        self.fired = self.when().is_some_and(|when| when < now.date().at(now.hour(), now.minute(), 0, 0));
    }

    fn touch(&mut self) {
        self.modified = Timestamp::now().strftime("%Y-%m-%dT%H:%M:%S+00:00").to_string();
        self.revision = self.revision.wrapping_add(1);
        self.dirty = true;
    }

    fn note(&self) -> Note {
        Note {
            id: self.id, day: self.day, time: self.time, text: self.text.clone(), desc: self.desc.clone(), priority: priority(self.priority),
            flagged: self.flagged, repeats: self.next().is_some(), done: self.done, list: self.list_id.clone(),
        }
    }
}

pub(super) fn priority(apple: i64) -> Priority {
    match apple { 1 => Priority::High, 5 => Priority::Medium, 9 => Priority::Low, _ => Priority::None }
}

pub(super) fn apple(priority: Priority) -> i64 {
    match priority { Priority::None => 0, Priority::High => 1, Priority::Medium => 5, Priority::Low => 9 }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    next_id: u64,
    notes: Vec<Entry>,
    /// [id, title, colour] of every iCloud list.
    lists: Vec<[String; 3]>,
    /// Where new notes go: the list used last.
    list: String,
    /// iCloud's sync token, `None` before the first round.
    cursor: Option<String>,
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}

/// The file as it was read: checked, or an error (then `JsonFile` sets it aside).
#[derive(Default)]
struct Checked(Data);

impl<'de> Deserialize<'de> for Checked {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(from)?;
        // before iCloud the file was a bare list
        let value = if value.is_array() { serde_json::json!({ "notes": value }) } else { value };
        let mut data: Data = serde_json::from_value(value).map_err(D::Error::custom)?;
        let mut ids = HashSet::new();
        if !data.notes.iter().all(|note| (1..i64::MAX as u64).contains(&note.id) && ids.insert(note.id)) || data.next_id > i64::MAX as u64 {
            return Err(D::Error::custom("invalid or duplicate note id"));
        }
        data.next_id = data.next_id.max(ids.into_iter().max().unwrap_or(0) + 1);
        for note in &mut data.notes {
            note.time = note.time.filter(|_| note.day.is_some());
        }
        data.notes.sort_by_key(order);
        Ok(Self(data))
    }
}

/// Undated first, all-day ones lead their day.
fn order(note: &Entry) -> (Option<Date>, Option<Time>, u64) {
    (note.day, note.time, note.id)
}

/// What a round of scripts/icloud.py brought.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Round {
    /// Note, its revision then, the reminder it became; `None` once deleted.
    pushed: Vec<(u64, i64, Option<Entry>)>,
    /// What changed in iCloud: reminder id, `None` if deleted.
    changes: Vec<(String, Option<Entry>)>,
    lists: Vec<[String; 3]>,
    cursor: String,
}

/// All notes, tombstones and long-done ones included. Every change is on the disk before it is taken over: after a failed
/// save everything is as it was.
#[derive(Debug)]
pub(super) struct Store {
    file: JsonFile,
    data: Data,
    /// There is something for iCloud since this was last reset.
    pub edited: bool,
}

impl Store {
    pub fn open_ours() -> io::Result<Self> {
        Self::open(&paths::dayline().join("notes.json"), &paths::data().join("notes.json"))
    }

    /// `old`: where the notes were before they were called Dayline. Fails if there is a file that can neither be read nor
    /// set aside: writing would destroy it.
    pub fn open(path: &Path, old: &Path) -> io::Result<Self> {
        if !path.try_exists()? && old.try_exists()? {
            path.parent().map_or(Ok(()), fs::create_dir_all)?;
            fs::rename(old, path)?;
        }
        let file = JsonFile::new(path);
        let read = match fs::read(path) {
            Ok(text) => serde_json::from_slice(&text).ok(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Some(Checked::default()),
            Err(error) => return Err(error),
        };
        let Checked(mut data) = match read {
            Some(data) => data,
            None => {
                let data = file.load();
                if path.try_exists()? {
                    return Err(io::Error::other("the broken file cannot be moved aside"));
                }
                data
            }
        };
        data.next_id = data.next_id.max(1);
        Ok(Self { file, data, edited: false })
    }

    /// What the panel shows on this day.
    pub fn shown(&self, today: Date, sign_in: bool) -> Dayline {
        let lists = self.data.lists.iter().map(|[id, title, color]| List { id: id.clone(), title: title.clone(), color: rgb(color) });
        Dayline { notes: self.visible(today).map(Entry::note).collect(), lists: lists.collect(), list: self.data.list.clone(), sign_in }
    }

    pub fn visible(&self, today: Date) -> impl Iterator<Item = &Entry> {
        let cutoff = week_before(today);
        self.data.notes.iter().filter(move |note| !note.deleted && note.done.is_none_or(|done| done >= cutoff))
    }

    pub fn find(&self, id: u64) -> Option<&Entry> {
        self.data.notes.iter().find(|note| note.id == id)
    }

    pub fn lists(&self) -> &[[String; 3]] {
        &self.data.lists
    }

    /// `write` fills the note in; without a list it goes to the one used last.
    pub fn add(&mut self, now: DateTime, write: impl FnOnce(&mut Entry)) -> Result<u64, String> {
        let mut data = self.data.clone();
        let mut note = Entry { id: data.next_id, ..Entry::default() };
        write(&mut note);
        note.time = note.time.filter(|_| note.day.is_some());
        if note.list_id.is_empty() {
            note.list_id = data.list.clone();
        }
        note.arm(now);
        note.touch();
        let id = note.id;
        data.next_id += 1;
        data.list = note.list_id.clone();
        data.notes.push(note);
        self.edit(data, now).map(|()| id)
    }

    pub fn update(&mut self, id: u64, now: DateTime, write: impl FnOnce(&mut Entry)) -> Result<(), String> {
        self.change(id, now, |note| {
            let (fired, when) = (note.fired, (note.day, note.time));
            write(note);
            note.time = note.time.filter(|_| note.day.is_some());
            // another time re-arms the reminder
            if !(fired && when == (note.day, note.time)) {
                note.arm(now);
            }
            Ok(())
        })
    }

    /// Done or not; a repeating one moves to its next date and stays open, like on the iPhone.
    pub fn toggle(&mut self, id: u64, now: DateTime) -> Result<(), String> {
        self.change(id, now, |note| {
            if note.done.take().is_some() {
                return Ok(());
            }
            match note.next() {
                Some(day) => {
                    note.day = Some(day?);
                    note.arm(now);
                }
                None => note.done = Some(now.date()),
            }
            Ok(())
        })
    }

    pub fn delete(&mut self, id: u64, now: DateTime) -> Result<(), String> {
        // the create may be under way before we know the reminder's id
        if self.data.cursor.is_some() || self.find(id).is_some_and(|note| !note.remote_id.is_empty()) {
            return self.change(id, now, |note| { note.deleted = true; Ok(()) });
        }
        let mut data = self.data.clone();
        data.notes.retain(|note| note.id != id);
        if data.notes.len() == self.data.notes.len() { Ok(()) } else { self.edit(data, now) }
    }

    /// A note that is gone by now is no error.
    fn change(&mut self, id: u64, now: DateTime, change: impl FnOnce(&mut Entry) -> Result<(), String>) -> Result<(), String> {
        let mut data = self.data.clone();
        let Some(note) = data.notes.iter_mut().find(|note| note.id == id) else { return Ok(()) };
        change(note)?;
        note.touch();
        self.edit(data, now)
    }

    /// Notes whose time has come. Each one once, even if that cannot be saved: a reminder is not lost to a full disk.
    pub fn due(&mut self, now: DateTime) -> Vec<Entry> {
        let ready: Vec<Entry> = self.visible(now.date()).filter(|note| !note.fired && note.done.is_none() && note.when().is_some_and(|when| when <= now)).cloned().collect();
        if !ready.is_empty() {
            let mut data = self.data.clone();
            for note in &mut data.notes {
                note.fired |= ready.iter().any(|due| due.id == note.id);
            }
            if let Err(error) = self.save(data.clone(), now) {
                eprintln!("dayline: {error}");
                self.data = data;
            }
        }
        ready
    }

    /// What a round has to carry: the notes iCloud has not heard of, the cursor and the list for new ones.
    pub fn request(&self) -> serde_json::Value {
        let pending: Vec<_> = self.data.notes.iter().filter(|note| note.dirty).collect();
        serde_json::json!({ "pending": pending, "cursor": self.data.cursor, "list": self.data.list })
    }

    /// No round has finished yet: the next one reads everything.
    pub fn never_synced(&self) -> bool {
        self.data.cursor.is_none()
    }

    /// Reminders created in a round that failed later.
    pub fn remember_copies(&mut self, copies: &[(u64, String)], now: DateTime) -> Result<(), String> {
        let mut data = self.data.clone();
        for (id, copy) in copies {
            if let Some(note) = data.notes.iter_mut().find(|note| note.id == *id) {
                note.copy_id = copy.clone();
            }
        }
        if data == self.data { Ok(()) } else { self.save(data, now) }
    }

    /// Takes in a finished round. The notes may have been edited while it ran.
    pub fn applied(&mut self, round: &Round, now: DateTime) -> Result<(), String> {
        let mut data = self.data.clone();
        let first = data.cursor.is_none();
        let known = |list: &str| round.lists.iter().any(|[id, ..]| id == list);
        let mut notes: BTreeMap<u64, Entry> = std::mem::take(&mut data.notes).into_iter().map(|note| (note.id, note)).collect();
        for (id, revision, remote) in &round.pushed {
            let Some(note) = notes.get_mut(id) else { continue };
            let current = note.revision == *revision;
            if let Some(remote) = remote {
                note.remote_id = remote.remote_id.clone();
                note.copy_id.clear();
                if current && (!known(&note.list_id) || remote.list_id == note.list_id) {
                    note.list_id = remote.list_id.clone();
                    note.dirty = false;
                }
            } else if note.deleted && current {
                notes.remove(id);
            }
        }
        let mut by_remote: HashMap<String, u64> = notes.values().filter(|note| !note.remote_id.is_empty()).map(|note| (note.remote_id.clone(), note.id)).collect();
        let cutoff = week_before(now.date());
        for (remote_id, remote) in &round.changes {
            let mut id = by_remote.get(remote_id).copied();
            // still dirty: edited while the round ran. Its echo is ignored, even in the same second
            if let Some(note) = id.and_then(|id| notes.get_mut(&id)).filter(|note| note.dirty) {
                if remote.is_none() && !note.deleted {
                    note.remote_id.clear();
                }
                continue;
            }
            let Some(remote) = remote.as_ref().filter(|remote| remote.done.is_none_or(|done| done >= cutoff)) else {
                if let Some(id) = id {
                    notes.remove(&id);
                    by_remote.remove(remote_id);
                }
                continue;
            };
            if id.is_none() && first {
                // the same note, typed here and on the iPhone before they met
                id = notes.values().find(|note| note.remote_id.is_empty() && (note.day, note.time, &note.text) == (remote.day, remote.time, &remote.text)).map(|note| note.id);
            }
            let old = id.and_then(|id| notes.remove(&id));
            let mut note = Entry { id: old.as_ref().map_or(data.next_id, |old| old.id), ..remote.clone() };
            match old {
                Some(old) if (old.day, old.time) == (note.day, note.time) => (note.fired, note.revision, note.extra) = (old.fired, old.revision, old.extra),
                Some(old) => {
                    (note.revision, note.extra) = (old.revision, old.extra);
                    note.arm(now);
                }
                None => {
                    data.next_id += 1;
                    note.arm(now);
                }
            }
            by_remote.insert(remote_id.clone(), note.id);
            notes.insert(note.id, note);
        }
        if let Some([default, ..]) = round.lists.first() {
            if !known(&data.list) {
                data.list = default.clone();
            }
            // what was written before the first round goes to the default list
            for note in notes.values_mut().filter(|note| note.remote_id.is_empty() && !note.deleted) {
                note.dirty = true;
                if !known(&note.list_id) {
                    note.list_id = data.list.clone();
                }
            }
        }
        data.notes = notes.into_values().collect();
        data.lists = round.lists.clone();
        data.cursor = Some(round.cursor.clone());
        self.save(data, now)?;
        self.edited |= !self.data.lists.is_empty() && self.data.notes.iter().any(|note| note.dirty);
        Ok(())
    }

    fn edit(&mut self, data: Data, now: DateTime) -> Result<(), String> {
        self.save(data, now)?;
        self.edited = true;
        Ok(())
    }

    fn save(&mut self, mut data: Data, now: DateTime) -> Result<(), String> {
        let cutoff = week_before(now.date());
        // done long ago and already in iCloud: forgotten here
        data.notes.retain(|note| note.dirty || note.done.is_none_or(|done| done >= cutoff));
        data.notes.sort_by_key(order);
        self.file.save(&data).map_err(|error| format!("not saved: {error}"))?;
        self.data = data;
        Ok(())
    }
}

fn week_before(today: Date) -> Date {
    today.checked_sub(Span::new().days(KEEP_DONE)).unwrap_or(Date::MIN)
}

/// iCloud sends {"daHexString":"#FF9500FF"}.
fn rgb(color: &str) -> Option<(u8, u8, u8)> {
    color.split('#').skip(1).find_map(|text| {
        let hex = text.get(..6).filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()))?;
        let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
        Some((r, g, b))
    })
}
