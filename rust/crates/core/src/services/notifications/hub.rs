//! What is kept and what is on the screen. Knows neither the bus nor the clock: both are given to it.

use super::{Command, Notifications, Record, picture::{self, Picture}, text};
use crate::store::JsonFile;
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use tokio::time::Instant;

const MAX_POPUPS: usize = 4;
const MAX_HISTORY: usize = 50;
const LIFETIME: Duration = Duration::from_secs(8);
/// A popup that opened under a resting pointer, or missed its leaving, must still go away.
const LONGEST_HOLD: Duration = Duration::from_secs(10);
/// Never vanish the instant the pointer leaves.
const AFTER_HOLD: Duration = Duration::from_millis(1500);
/// A burst is one write.
const SAVE_AFTER: Duration = Duration::from_millis(500);

/// The specification's numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Expired = 1,
    Dismissed = 2,
    ByClient = 3,
}

/// What the world has to hear of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Closed(u32, Reason),
    Invoked(u32, String),
    Copy(String),
    Focus(bool),
}

/// Read, checked and cut to size.
pub struct Incoming {
    /// Its id is not known yet.
    pub record: Record,
    /// Icon, avatar, image as they are saved.
    pub pictures: [Option<Arc<str>>; 3],
    /// The application's own name and its connection: who may replace it.
    pub sender: [String; 2],
    pub replaces: u32,
    /// Milliseconds; 0: never, negative: ours to choose.
    pub timeout: i32,
    pub transient: bool,
    pub resident: bool,
}

struct Entry {
    record: Arc<Record>,
    pictures: [Option<Arc<str>>; 3],
    sender: [String; 2],
    /// The sender waits for its actions and its end.
    alive: bool,
    /// Never in the history.
    transient: bool,
    /// Stays when its action is invoked.
    resident: bool,
    shown: bool,
    /// Of the popup, or of a transient one that Focus held back.
    ends: Option<Instant>,
    /// The time that was left when the pointer came.
    held: Option<Duration>,
}

impl Entry {
    fn close(&mut self, reason: Reason) -> Option<Outcome> {
        let id = u32::try_from(self.record.id).ok().filter(|_| std::mem::take(&mut self.alive))?;
        if self.record.default_action || !self.record.actions.is_empty() {
            let record = Arc::make_mut(&mut self.record);
            (record.default_action, record.actions) = (false, Vec::new());
        }
        Some(Outcome::Closed(id, reason))
    }

    fn hold(&mut self, now: Instant) {
        if let (Some(ends), None) = (self.ends, self.held) {
            (self.held, self.ends) = (Some(ends.saturating_duration_since(now)), Some(now + LONGEST_HOLD));
        }
    }
}

#[derive(Default)]
pub struct Hub {
    /// Newest first.
    entries: Vec<Entry>,
    last_id: u32,
    pub focus: bool,
    save_at: Option<Instant>,
}

impl Hub {
    pub fn add(&mut self, incoming: Incoming, now: Instant) -> (u32, Vec<Outcome>) {
        let Incoming { mut record, pictures, sender, replaces, timeout, transient, resident } = incoming;
        let known = self.entries.iter().position(|entry| replaces != 0 && entry.record.id == i64::from(replaces));
        let mut held = false;
        let id = match known {
            // an id from before our restart may be another application's by now
            Some(at) if self.entries[at].sender.iter().zip(&sender).any(|(old, new)| old == new) => {
                held = self.entries.remove(at).held.is_some();
                replaces
            }
            None if replaces != 0 => replaces,
            _ => self.next_id(),
        };
        record.id = id.into();
        let shown = !self.focus || record.critical;
        let stays = record.critical || timeout == 0;
        let lifetime = u64::try_from(timeout).ok().filter(|timeout| *timeout > 0).map_or(LIFETIME, Duration::from_millis);
        let ends = (if shown { !stays } else { transient }).then(|| now + lifetime);
        let mut entry = Entry { record: Arc::new(record), pictures, sender, alive: true, transient, resident, shown, ends, held: None };
        if held {
            entry.hold(now); // the pointer still rests there
        }
        self.entries.insert(0, entry);

        let mut outcomes = Vec::new();
        while self.entries.iter().filter(|entry| entry.shown).count() > MAX_POPUPS {
            let oldest = |critical: bool| self.entries.iter().rposition(|entry| entry.shown && (critical || !entry.record.critical)).filter(|at| *at > 0);
            let Some(at) = oldest(false).or_else(|| oldest(true)) else { break };
            outcomes.extend(self.take_down(at, Reason::Expired));
        }
        let unseen = |entry: &Entry| entry.transient && !entry.shown;
        if self.entries.iter().filter(|entry| unseen(entry)).count() > MAX_POPUPS && let Some(at) = self.entries.iter().rposition(unseen) {
            outcomes.extend(self.take_down(at, Reason::Expired));
        }
        while self.entries.len() > MAX_HISTORY && let Some(at) = self.entries.iter().rposition(|entry| !entry.shown) {
            outcomes.extend(self.entries.remove(at).close(Reason::Expired)); // what is on the screen stays
        }
        self.save_soon(now);
        (id, outcomes)
    }

    fn next_id(&mut self) -> u32 {
        loop {
            self.last_id = self.last_id.wrapping_add(1).max(1);
            if self.entries.iter().all(|entry| entry.record.id != i64::from(self.last_id)) {
                return self.last_id;
            }
        }
    }

    /// Off the screen. The bus hears nothing of it: a closed notification loses its actions, and they must work from the history.
    fn take_down(&mut self, at: usize, reason: Reason) -> Option<Outcome> {
        let entry = &mut self.entries[at];
        (entry.shown, entry.ends, entry.held) = (false, None, None);
        if entry.transient { self.entries.remove(at).close(reason) } else { None }
    }

    /// The sender takes it back; it stays in the history.
    pub fn closed_by_client(&mut self, id: u32) -> Vec<Outcome> {
        let Some(at) = self.find(id.into()).filter(|at| self.entries[*at].alive) else { return Vec::new() };
        let closed = self.entries[at].close(Reason::ByClient);
        closed.into_iter().chain(self.take_down(at, Reason::ByClient)).collect()
    }

    /// The bus went away, and with it everyone who waited.
    pub fn disconnected(&mut self) {
        for entry in &mut self.entries {
            entry.close(Reason::Expired);
        }
    }

    fn find(&self, id: i64) -> Option<usize> {
        self.entries.iter().position(|entry| entry.record.id == id)
    }

    fn delete(&mut self, at: usize, now: Instant) -> Option<Outcome> {
        self.save_soon(now);
        self.entries.remove(at).close(Reason::Dismissed)
    }

    pub fn command(&mut self, command: Command, now: Instant) -> Vec<Outcome> {
        match command {
            Command::Invoke { id, action } => {
                let Some(at) = self.find(id) else { return Vec::new() };
                let entry = &self.entries[at];
                let known = if action == "default" { entry.record.default_action } else { entry.record.actions.iter().any(|(id, _)| *id == action) };
                let Some(id) = u32::try_from(id).ok().filter(|_| entry.alive && known) else { return Vec::new() };
                let code = if action == "copy-code" { text::code_in(&format!("{} {}", entry.record.title, entry.record.body)) } else { None };
                if let Some(code) = code {
                    return std::iter::once(Outcome::Copy(code)).chain(self.delete(at, now)).collect();
                }
                let resident = entry.resident;
                let closed = if resident { None } else { self.delete(at, now) };
                std::iter::once(Outcome::Invoked(id, action)).chain(closed).collect()
            }
            Command::Delete(id) => self.find(id).and_then(|at| self.delete(at, now)).into_iter().collect(),
            Command::Hide(id) => {
                let Some(at) = self.find(id) else { return Vec::new() };
                let entry = &mut self.entries[at];
                // nothing can be done with it later: do not let the sender wait
                let closed = if entry.record.default_action || !entry.record.actions.is_empty() { None } else { entry.close(Reason::Dismissed) };
                closed.into_iter().chain(self.take_down(at, Reason::Dismissed)).collect()
            }
            Command::Hold(id, true) => {
                if let Some(at) = self.find(id) {
                    self.entries[at].hold(now);
                }
                Vec::new()
            }
            Command::Hold(id, false) => {
                if let Some(entry) = self.find(id).map(|at| &mut self.entries[at]) && let Some(left) = entry.held.take() {
                    entry.ends = Some(now + left.max(AFTER_HOLD));
                }
                Vec::new()
            }
            Command::Clear => {
                self.save_soon(now);
                std::mem::take(&mut self.entries).iter_mut().filter_map(|entry| entry.close(Reason::Dismissed)).collect()
            }
            Command::SetFocus(on) => {
                self.focus = on;
                vec![Outcome::Focus(on)]
            }
        }
    }

    /// When `expire` or a save is due.
    pub fn next(&self) -> Option<Instant> {
        self.entries.iter().filter_map(|entry| entry.ends).chain(self.save_at).min()
    }

    pub fn expire(&mut self, now: Instant) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        while let Some(at) = self.entries.iter().position(|entry| entry.ends.is_some_and(|ends| ends <= now)) {
            outcomes.extend(self.take_down(at, Reason::Expired));
        }
        outcomes
    }

    pub fn state(&self) -> Notifications {
        let pick = |wanted: fn(&Entry) -> bool| self.entries.iter().filter(|entry| wanted(entry)).map(|entry| Arc::clone(&entry.record)).collect();
        Notifications { history: pick(|entry| !entry.transient), popups: pick(|entry| entry.shown), focus: self.focus }
    }

    fn save_soon(&mut self, now: Instant) {
        self.save_at.get_or_insert(now + SAVE_AFTER);
    }

    /// The history to write, once it is time.
    pub fn save(&mut self, now: Instant) -> Option<Vec<Saved>> {
        self.save_at.take_if(|at| *at <= now)?;
        Some(self.entries.iter().filter(|entry| !entry.transient).map(Saved::new).collect())
    }

    /// Reads and decodes: slow.
    pub fn load(file: &JsonFile, focus: bool) -> Self {
        let items: Vec<serde_json::Value> = file.load();
        let saved = items.into_iter().filter_map(|item| serde_json::from_value::<Saved>(item).ok()).take(MAX_HISTORY);
        // negative ids never meet the bus's
        Self { entries: saved.zip(1..).filter_map(|(saved, index)| saved.entry(-index)).collect(), focus, ..Self::default() }
    }
}

/// A record in the file, as the Python shell wrote it: newest first, the body with markup, pictures as PNG in base64.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    id: i64,
    app: String,
    title: String,
    body: String,
    urgency: u8,
    /// Always empty, like `buttons`: actions die with the session.
    action: String,
    time: f64,
    icon: Option<Arc<str>>,
    persistent: bool,
    image: Option<Arc<str>>,
    avatar: Option<Arc<str>>,
    buttons: Vec<(String, String)>,
    icon_buttons: bool,
}

impl Saved {
    fn new(entry: &Entry) -> Self {
        let (record, [icon, avatar, image]) = (&entry.record, entry.pictures.clone());
        Self {
            id: record.id, app: record.app.clone(), title: record.title.clone(), body: text::markup(&record.body),
            urgency: if record.critical { 2 } else { 1 }, persistent: record.critical, time: record.time.as_millisecond() as f64 / 1000.0,
            icon, avatar, image, ..Self::default()
        }
    }

    fn entry(self, id: i64) -> Option<Entry> {
        let time = jiff::Timestamp::from_millisecond((self.time * 1000.0) as i64).ok()?;
        let (title, body) = (text::title(&self.title), text::plain(&self.body).0);
        if title.is_empty() && body.is_empty() {
            return None;
        }
        let [icon, avatar, image] = [self.icon, self.avatar, self.image].map(|png| png.and_then(picture::restore));
        let pictures = [&icon, &avatar, &image].map(|picture| picture.as_ref().map(|picture| Arc::clone(&picture.png)));
        let [icon, avatar, image] = [icon, avatar, image].map(|picture| picture.map(|Picture { icon, .. }| icon));
        let app = picture::app_name(&text::line(&self.app, super::APP));
        let record = Record { id, app, title, body, critical: self.urgency == 2, time, icon, avatar, image, default_action: false, actions: Vec::new() };
        Some(Entry {
            record: Arc::new(record), pictures, sender: Default::default(), alive: false, transient: false, resident: false, shown: false, ends: None, held: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Outcome::*;

    fn incoming(title: &str) -> Incoming {
        let record = Record {
            id: 0, app: "App".into(), title: title.into(), body: "a <b> & c".into(), critical: false, time: jiff::Timestamp::from_second(1_760_000_000).unwrap(),
            icon: None, avatar: None, image: None, default_action: true, actions: vec![("reply".into(), "Reply".into())],
        };
        Incoming { record, pictures: Default::default(), sender: ["app".into(), ":1.5".into()], replaces: 0, timeout: -1, transient: false, resident: false }
    }

    fn critical(title: &str) -> Incoming {
        let mut incoming = incoming(title);
        incoming.record.critical = true;
        incoming
    }

    fn silent(title: &str) -> Incoming {
        let mut incoming = incoming(title);
        (incoming.record.default_action, incoming.record.actions) = (false, Vec::new());
        incoming
    }

    fn titles(records: &[Arc<Record>]) -> String {
        records.iter().map(|record| record.title.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// (history, popups)
    fn seen(hub: &Hub) -> (String, String) {
        let state = hub.state();
        (titles(&state.history), titles(&state.popups))
    }

    fn pair(history: &str, popups: &str) -> (String, String) {
        (history.into(), popups.into())
    }

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn popups_live_and_history_stays() {
        let (mut hub, now) = (Hub::default(), Instant::now());
        assert_eq!(hub.add(incoming("a"), now), (1, vec![]));
        hub.add(Incoming { timeout: 2000, ..incoming("b") }, now);
        hub.add(Incoming { timeout: 0, ..incoming("c") }, now);
        hub.add(critical("d"), now);
        assert_eq!(seen(&hub), pair("d c b a", "d c b a"));
        assert_eq!(hub.expire(now + 2 * SECOND), [], "the bus hears nothing: the actions still work");
        assert_eq!(seen(&hub).1, "d c a");
        hub.expire(now + 3600 * SECOND);
        assert_eq!(seen(&hub), pair("d c b a", "d c"));
        assert_eq!(hub.command(Command::Invoke { id: 1, action: "default".into() }, now), [Invoked(1, "default".into()), Closed(1, Reason::Dismissed)]);
        assert_eq!(hub.command(Command::Invoke { id: 2, action: "no-such".into() }, now), []);
        assert_eq!(seen(&hub).0, "d c b");
        assert_eq!(hub.command(Command::Hide(3), now), [], "its buttons work from the history");
        assert_eq!(hub.command(Command::Delete(3), now), [Closed(3, Reason::Dismissed)]);
        assert_eq!(hub.command(Command::Clear, now), [Closed(4, Reason::Dismissed), Closed(2, Reason::Dismissed)]);
        assert_eq!(seen(&hub), pair("", ""));
    }

    #[test]
    fn the_pointer_holds_a_popup_but_not_for_ever() {
        let (mut hub, now) = (Hub::default(), Instant::now());
        hub.add(incoming("a"), now);
        for second in [7, 9] { // a repeated enter must not extend the limit
            hub.command(Command::Hold(1, true), now + second * SECOND);
        }
        hub.expire(now + 16 * SECOND);
        assert_eq!((hub.entries[0].shown, hub.entries[0].ends), (true, Some(now + 17 * SECOND)));
        hub.command(Command::Hold(1, false), now + 16 * SECOND);
        hub.command(Command::Hold(1, false), now + 20 * SECOND);
        assert_eq!(hub.entries[0].ends, Some(now + 16 * SECOND + AFTER_HOLD));
        hub.command(Command::Hold(1, true), now + 16 * SECOND);
        hub.add(Incoming { replaces: 1, ..incoming("b") }, now + 16 * SECOND);
        assert_eq!((seen(&hub), hub.entries[0].held), (pair("b", "b"), Some(LIFETIME)), "replaced under the pointer");
        hub.expire(now + 26 * SECOND);
        assert_eq!(seen(&hub), pair("b", ""));
    }

    #[test]
    fn replacing() {
        let (mut hub, now) = (Hub::default(), Instant::now());
        hub.add(incoming("a"), now);
        hub.add(incoming("b"), now);
        assert_eq!(hub.add(Incoming { replaces: 1, ..incoming("c") }, now).0, 1);
        assert_eq!(seen(&hub), pair("c b", "c b"));
        assert_eq!(hub.add(Incoming { replaces: 7, ..incoming("d") }, now).0, 7, "a script's own number");
        let stranger = Incoming { replaces: 2, sender: ["other".into(), ":1.9".into()], ..incoming("e") };
        assert_eq!(hub.add(stranger, now).0, 3, "only its own application replaces it");
        hub.last_id = 6;
        assert_eq!(hub.add(incoming("f"), now).0, 8, "7 is taken");
        assert_eq!(seen(&hub).0, "f e d c b");
    }

    #[test]
    fn focus_and_transient() {
        let (mut hub, now) = (Hub::default(), Instant::now());
        let transient = || Incoming { transient: true, timeout: 0, ..incoming("t") };
        assert_eq!(hub.command(Command::SetFocus(true), now), [Focus(true)]);
        hub.add(incoming("a"), now);
        hub.add(critical("b"), now);
        assert_eq!(seen(&hub), pair("b a", "b"));
        hub.add(transient(), now);
        assert_eq!(seen(&hub), pair("b a", "b"));
        assert_eq!(hub.expire(now + LIFETIME), [Closed(3, Reason::Expired)], "nobody waits for it for ever");
        hub.command(Command::SetFocus(false), now);
        hub.add(transient(), now);
        assert_eq!(seen(&hub), pair("b a", "t b"));
        assert_eq!(hub.command(Command::Hide(4), now), [Closed(4, Reason::Dismissed)]);
        hub.command(Command::SetFocus(true), now);
        for _ in 0..500 {
            hub.add(transient(), now);
        }
        assert_eq!((seen(&hub).0.as_str(), hub.entries.len()), ("b a", 2 + MAX_POPUPS), "a flood does not wash the history away");
    }

    #[test]
    fn limits() {
        let (mut hub, now) = (Hub::default(), Instant::now());
        hub.add(critical("!"), now);
        let closed: Vec<_> = (0..60).flat_map(|index| hub.add(incoming(&index.to_string()), now).1).collect();
        assert_eq!(seen(&hub).1, "59 58 57 !");
        assert_eq!((hub.entries.len(), closed.len(), &closed[0]), (MAX_HISTORY, 11, &Closed(2, Reason::Expired)));
        for _ in 0..6 {
            hub.add(critical("!"), now);
        }
        assert_eq!(seen(&hub).1, "! ! ! !");
    }

    #[test]
    fn the_client_ends_it() {
        let (mut hub, now) = (Hub::default(), Instant::now());
        hub.add(incoming("a"), now);
        assert_eq!(hub.closed_by_client(1), [Closed(1, Reason::ByClient)]);
        assert_eq!((hub.closed_by_client(1), hub.closed_by_client(9)), (vec![], vec![]));
        assert_eq!(seen(&hub), pair("a", ""));
        assert!(!hub.entries[0].record.default_action && hub.entries[0].record.actions.is_empty(), "nobody listens any more");
        hub.add(silent("b"), now);
        assert_eq!(hub.command(Command::Hide(2), now), [Closed(2, Reason::Dismissed)]);
        assert_eq!((seen(&hub), hub.command(Command::Delete(2), now)), (pair("b a", ""), vec![]), "closed once");
        hub.add(Incoming { resident: true, ..incoming("c") }, now);
        assert_eq!(hub.command(Command::Invoke { id: 3, action: "reply".into() }, now), [Invoked(3, "reply".into())]);
        assert_eq!(seen(&hub), pair("c a", "c"));
        hub.disconnected();
        assert_eq!(hub.command(Command::Invoke { id: 3, action: "reply".into() }, now), []);
    }

    #[test]
    fn a_code_is_copied() {
        let (mut hub, now) = (Hub::default(), Instant::now());
        let mut message = incoming("Bank");
        (message.record.body, message.record.actions) = ("code 1234".into(), vec![("copy-code".into(), "Copy 1234".into())]);
        hub.add(message, now);
        assert_eq!(hub.command(Command::Invoke { id: 1, action: "copy-code".into() }, now), [Copy("1234".into()), Closed(1, Reason::Dismissed)]);
    }

    #[test]
    fn the_file() {
        let path = std::env::temp_dir().join(format!("shell-history-{}.json", std::process::id()));
        let file = JsonFile::new(&path);
        let (mut hub, now) = (Hub::load(&file, true), Instant::now());
        assert!(hub.focus && hub.next().is_none());
        hub.add(critical("a"), now);
        hub.add(Incoming { transient: true, ..incoming("t") }, now);
        hub.add(incoming("b"), now + SAVE_AFTER / 2);
        assert!(hub.save(now + SAVE_AFTER / 2).is_none());
        file.save(&hub.save(now + SAVE_AFTER).unwrap()).unwrap();
        assert!(hub.save(now + 9 * SAVE_AFTER).is_none(), "written once");
        let mut loaded = Hub::load(&file, false);
        assert_eq!(seen(&loaded), pair("b a", ""));
        let old = &loaded.entries[1].record;
        assert_eq!((old.id, old.critical, old.default_action, old.body.as_str(), old.time), (-2, true, false, "a <b> & c", hub.entries[2].record.time));
        assert_eq!(loaded.command(Command::Invoke { id: -1, action: "default".into() }, now), []);
        assert_eq!(loaded.command(Command::Delete(-1), now), []);
        assert_eq!((loaded.add(incoming("c"), now).0, seen(&loaded)), (1, pair("c a", "c")));

        // as Python writes it, beside what no version wrote
        let python = r#"[null, 1, "bad", {}, {"title": 5}, {"id": 3, "app": "vesktop", "title": "Ann", "body": "Tom & <b>Jerry</b>", "urgency": 0, "action": "",
            "time": 1760000000.0, "icon": "broken", "persistent": false, "image": null, "avatar": null, "buttons": [], "icon_buttons": false}]"#;
        std::fs::write(&path, python).unwrap();
        let hub = Hub::load(&file, false);
        assert_eq!((seen(&hub).0.as_str(), hub.entries[0].record.app.as_str(), hub.entries[0].record.body.as_str()), ("Ann", "Vesktop", "Tom & Jerry"));
        std::fs::write(&path, "{}").unwrap();
        assert!(Hub::load(&file, false).entries.is_empty());
        std::fs::remove_file(path.with_extension("broken.json")).unwrap();
    }
}
