//! The store, the rounds, the API and the task, with invented notes: a cloud made up by scripts/icloud.py, a bus of the
//! test's own, and scripts in place of notify-send and the terminal. Nothing here reaches the user's notes or iCloud.

use super::{*, api::answer as api, mcp::Call, store::{Entry, Round, Store}, sync::{Programs, run}};
use jiff::{Span, Zoned};
use serde_json::{Value, from_value, json};
use std::{fs, path::{Path, PathBuf}, process::Stdio, sync::atomic::{AtomicU32, Ordering}, time::Duration};
use tokio::{sync::{mpsc::UnboundedSender, watch}, time::{sleep, timeout}};

struct Temporary(PathBuf);

impl Temporary {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let directory = std::env::temp_dir().join(format!("shell-dayline-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&directory).unwrap();
        Self(directory)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn store(&self) -> Store {
        Store::open(&self.file("notes.json"), &self.file("old.json")).unwrap()
    }

    /// From now on nothing can be saved, until `disk_free`.
    fn disk_full(&self) {
        fs::create_dir(self.file("notes.tmp")).unwrap();
    }

    fn disk_free(&self) {
        fs::remove_dir(self.file("notes.tmp")).unwrap();
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MONDAY: Date = date(2026, 9, 28);

fn at(hour: i8, minute: i8) -> DateTime {
    MONDAY.at(hour, minute, 0, 0)
}

fn put(day: Option<Date>, clock: Option<(i8, i8)>, text: &str) -> impl FnOnce(&mut Entry) + use<> {
    let text = text.to_owned();
    move |note| (note.day, note.time, note.text) = (day, clock.map(|(hour, minute)| time(hour, minute, 0, 0)), text)
}

fn texts<'a>(notes: impl IntoIterator<Item = &'a Entry>) -> Vec<&'a str> {
    notes.into_iter().map(|note| note.text.as_str()).collect()
}

fn named<'a>(store: &'a Store, text: &str) -> &'a Entry {
    store.visible(Zoned::now().date()).find(|note| note.text == text).unwrap_or_else(|| panic!("no {text}"))
}

#[test]
fn reminders_are_announced_once() {
    let files = Temporary::new();
    let mut store = files.store();
    let (today, tomorrow) = (Some(MONDAY), MONDAY.tomorrow().ok());
    let dentist = store.add(at(8, 0), put(today, Some((14, 0)), "Dentist")).unwrap();
    store.add(at(8, 0), put(today, None, "Buy milk")).unwrap();
    store.add(at(8, 0), put(tomorrow, Some((9, 30)), "Standup")).unwrap();
    let late = store.add(at(8, 0), put(today, Some((7, 0)), "Written after the fact")).unwrap();
    assert!(store.find(late).unwrap().fired && store.due(at(8, 0)).is_empty());
    store.delete(late, at(8, 0)).unwrap();
    assert_eq!(texts(store.visible(MONDAY)), ["Buy milk", "Dentist", "Standup"]);
    assert_eq!(texts(&store.due(at(14, 0))), ["Dentist"]);
    assert!(store.due(at(14, 1)).is_empty());
    store.update(dentist, at(14, 2), put(today, Some((15, 0)), "Dentist")).unwrap(); // moved later: armed again
    assert_eq!(texts(&store.due(at(15, 0))), ["Dentist"]);
    store.update(dentist, at(15, 1), put(today, Some((15, 0)), "Dentist, floor 2")).unwrap(); // the same time: not again
    assert!(store.due(at(15, 2)).is_empty());
    store.update(dentist, at(8, 0), put(tomorrow, Some((15, 0)), "Dentist")).unwrap();
    assert!(!store.find(dentist).unwrap().fired);
    store.delete(dentist, at(8, 0)).unwrap();
    store.delete(999_999, at(8, 0)).unwrap();
    assert_eq!(texts(files.store().visible(MONDAY)), ["Buy milk", "Standup"]);

    // a reminder is not lost to a full disk, and not repeated either
    files.disk_full();
    assert_eq!(texts(&store.due(MONDAY.tomorrow().unwrap().at(9, 30, 0, 0))), ["Standup"]);
    assert!(store.due(MONDAY.tomorrow().unwrap().at(9, 31, 0, 0)).is_empty());
}

#[test]
fn an_unreadable_file_is_never_overwritten() {
    let files = Temporary::new();
    let path = files.file("notes.json");
    let note = |fields: &str| format!(r#"{{"notes":[{{"id":1,"day":"","time":"","text":"a"{fields}}}]}}"#);
    let broken = [
        "{broken".to_owned(), "{broken again".into(), "7".into(), r#"{"notes":[{"id":0,"day":"","time":"","text":"a"}]}"#.into(), r#"{"notes":[{"id":true,"day":"","time":"","text":"a"}]}"#.into(),
        r#"{"notes":[{"id":1,"day":"","time":"","text":"a"},{"id":1,"day":"","time":"","text":"b"}]}"#.into(), r#"{"notes":[{"id":1,"day":"","time":""}]}"#.into(),
        r#"{"notes":[{"id":1,"day":"2026-13-01","time":"","text":"a"}]}"#.into(), r#"{"notes":[{"id":1,"day":"","time":"25:00","text":"a"}]}"#.into(),
        note(r#","done":"soon""#), note(r#","revision":"1""#), note(r#","repeat":3"#), note(r#","copy_id":null"#), r#"{"lists":[["a","b"]]}"#.into(), r#"{"next_id":"1"}"#.into(),
    ];
    for (index, text) in broken.iter().enumerate() {
        fs::write(&path, text).unwrap();
        assert_eq!(files.store().visible(MONDAY).count(), 0, "{text}");
        let aside = if index == 0 { "notes.broken.json".to_owned() } else { format!("notes.broken.{index}.json") };
        assert_eq!(fs::read_to_string(files.file(&aside)).unwrap(), *text);
        assert!(!path.exists());
    }
    fs::create_dir(&path).unwrap(); // something that cannot even be read
    assert!(Store::open(&path, &files.file("old.json")).is_err() && path.is_dir());
}

#[test]
fn files_of_older_versions() {
    let files = Temporary::new();
    fs::write(files.file("old.json"), r#"[{"id":7,"day":"","time":"","text":"legacy"}]"#).unwrap();
    let mut store = files.store();
    assert!(!files.file("old.json").exists() && store.find(7).is_some());
    store.delete(7, at(8, 0)).unwrap();
    assert_eq!(files.store().add(at(8, 0), put(None, Some((9, 0)), "new")).unwrap(), 8); // an id is never given twice
    assert_eq!(files.store().find(8).unwrap().time, None); // no time without a day
}

#[test]
fn the_file_is_the_python_shells() {
    let files = Temporary::new();
    let written = json!({
        "next_id": 9,
        "notes": [{
            "id": 3, "day": "2026-09-28", "time": "09:05", "text": "Созвон", "fired": true, "done": "2026-09-27", "desc": "d", "priority": 3, "flagged": true, "repeat": [2, 1],
            "list_id": "L1", "remote_id": "R1", "modified": "2026-09-28T06:00:00+00:00", "revision": 4, "copy_id": "R2", "dirty": true, "deleted": false,
        }],
        "lists": [["L1", "Work", "{\"daHexString\":\"#FF9500FF\"}"]], "list": "L1", "cursor": "token", "of a later version": { "kept": true },
    });
    fs::write(files.file("notes.json"), written.to_string()).unwrap();
    let mut store = files.store();
    assert_eq!(store.shown(MONDAY, false).lists[0].color, Some((255, 149, 0)));
    store.remember_copies(&[(3, "R3".into())], at(8, 0)).unwrap();
    let mut expected = written;
    expected["notes"][0]["copy_id"] = "R3".into();
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(files.file("notes.json")).unwrap()).unwrap(), expected);
    // the names Python's Note(**item) takes, all of them and no other
    store.add(at(8, 0), put(None, None, "new")).unwrap();
    let file: Value = serde_json::from_slice(&fs::read(files.file("notes.json")).unwrap()).unwrap();
    assert!(file["notes"].as_array().unwrap().iter().all(|note| note.as_object().unwrap().keys().eq(expected["notes"][0].as_object().unwrap().keys())));
}

#[test]
fn done_notes_stay_a_week() {
    let files = Temporary::new();
    let mut store = files.store();
    let id = store.add(at(8, 0), put(Some(MONDAY), None, "a")).unwrap();
    store.toggle(id, at(8, 0)).unwrap();
    let after = |days| MONDAY.checked_add(Span::new().days(days)).unwrap();
    assert_eq!([7, 8].map(|days| store.visible(after(days)).count()), [1, 0]);
    store.toggle(id, at(8, 0)).unwrap();
    assert_eq!(store.visible(after(8)).count(), 1);

    let next = |day, repeat: &[i64]| {
        let files = Temporary::new();
        let mut store = files.store();
        let id = store.add(at(8, 0), |note| (note.day, note.repeat) = (Some(day), repeat.to_vec())).unwrap();
        assert_eq!(store.shown(MONDAY, false).notes[0].repeats, [2, 0].contains(&repeat.len()) && !repeat.is_empty());
        store.toggle(id, at(8, 0)).map(|()| (store.find(id).unwrap().day.unwrap(), store.find(id).unwrap().done.is_some()))
    };
    let last = date(2026, 1, 31);
    assert_eq!([[3, 1], [4, 1], [1, 2], [2, 1]].map(|rule| next(last, &rule).unwrap()), [date(2026, 2, 28), date(2027, 1, 31), date(2026, 2, 2), date(2026, 2, 7)].map(|day| (day, false)));
    assert_eq!(next(last, &[]).unwrap(), (last, true));
    assert!(next(last, &[4, 9000]).is_err() && next(last, &[1, i64::MAX]).is_err());
}

#[test]
fn a_failed_save_changes_nothing() {
    let files = Temporary::new();
    let mut store = files.store();
    let id = store.add(at(8, 0), put(Some(MONDAY), None, "a")).unwrap();
    let before = (store.shown(MONDAY, false), store.request());
    store.edited = false;
    files.disk_full();
    let round: Round = from_value(json!({ "pushed": [], "changes": [], "lists": [["L1", "Work", ""]], "cursor": "new" })).unwrap();
    assert!(store.add(at(8, 0), put(None, None, "b")).is_err());
    assert!(store.update(id, at(8, 0), put(None, None, "b")).is_err() && store.toggle(id, at(8, 0)).is_err() && store.delete(id, at(8, 0)).is_err());
    assert!(store.remember_copies(&[(id, "R1".into())], at(8, 0)).is_err() && store.applied(&round, at(8, 0)).is_err());
    assert!((store.shown(MONDAY, false), store.request()) == before && files.store().request() == before.1 && !store.edited);
    files.disk_free();
    store.applied(&round, at(8, 0)).unwrap();
    assert!(!store.never_synced() && store.edited);
}

/// An iCloud in a file: the rounds are run by the real scripts/icloud.py against its FakeReminders.
struct Cloud(PathBuf);

const DRIVER: &str = r#"
import importlib.util, json, pickle, sys
from datetime import UTC, date, datetime, timedelta
from pathlib import Path
sys.dont_write_bytecode = True
_, script, directory, mode, *code = [*sys.argv, "round"][:5]
spec = importlib.util.spec_from_file_location("icloud", script)
icloud = importlib.util.module_from_spec(spec)
spec.loader.exec_module(icloud)
state, fail, cloud = Path(directory, "cloud"), Path(directory, "fail"), icloud.FakeReminders()
if state.exists():
    cloud.items, cloud.log = pickle.loads(state.read_bytes())
if mode == "play":
    later, out = date.today() + timedelta(days=3), None
    exec(code[0], globals())
    print(json.dumps(out))
elif mode == "login":
    Path(directory, "account").write_text("again")
    fail.unlink()
else:
    broken = fail.read_text() if fail.exists() else ""
    def offline(*_, **__):
        raise OSError("offline")
    def connect():
        if broken == "login":
            raise icloud.LoginNeeded
        return cloud
    if broken and broken != "login":
        setattr(cloud, broken, offline)
    print(json.dumps(icloud.answer(connect, json.load(sys.stdin), "UTC")))
state.write_bytes(pickle.dumps((cloud.items, cloud.log)))
"#;

impl Cloud {
    fn new(files: &Temporary) -> Self {
        fs::write(files.file("driver.py"), DRIVER).unwrap();
        Self(files.0.clone())
    }

    fn command(&self) -> Vec<String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let script = ["../../scripts/icloud.py", "../../../scripts/icloud.py"].map(|path| root.join(path)).into_iter().find(|path| path.exists()).unwrap();
        [Path::new("python3"), &self.0.join("driver.py"), &script, &self.0].map(|path| path.to_str().unwrap().to_owned()).into()
    }

    fn call(&self, mode: &[&str], input: &str) -> Value {
        let command = self.command();
        fs::write(self.0.join("input"), input).unwrap();
        let input = fs::File::open(self.0.join("input")).unwrap();
        let out = std::process::Command::new(&command[0]).args(&command[1..]).args(mode).stdin(input).stderr(Stdio::inherit()).output().unwrap();
        assert!(out.status.success(), "{mode:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// On the iPhone, or a look at what iCloud has: `out`.
    fn play(&self, python: &str) -> Value {
        self.call(&["play", python], "")
    }

    /// `method` of the service fails.
    fn fail(&self, method: &str) {
        fs::write(self.0.join("fail"), method).unwrap();
    }

    fn mend(&self) {
        fs::remove_file(self.0.join("fail")).unwrap();
    }

    fn exchange(&self, store: &Store) -> Value {
        self.call(&["round"], &store.request().to_string())
    }

    fn sync(&self, store: &mut Store) {
        store.applied(&from_value(self.exchange(store)["result"].clone()).unwrap(), Zoned::now().datetime()).unwrap();
    }
}

#[test]
fn rounds() {
    let files = Temporary::new();
    let (cloud, mut store) = (Cloud::new(&files), files.store());
    let now = Zoned::now().datetime();
    let later = now.date().checked_add(Span::new().days(3)).unwrap();
    let day = Some(later);
    store.add(now, put(day, Some((9, 30)), "Standup")).unwrap(); // typed before the first sign-in
    let milk = store.add(now, put(day, None, "Buy milk")).unwrap();
    cloud.play(r#"cloud.create("L1", "Standup", due_date=datetime.fromisoformat(f"{later}T09:30").astimezone(), time_zone="UTC"); cloud.create("L0", "Call mom")"#);

    cloud.sync(&mut store); // the first round reads, matches Standup, pushes nothing
    assert_eq!(cloud.play("out = len(cloud.items)"), 2);
    let shown = store.shown(now.date(), false);
    assert_eq!((shown.list.as_str(), shown.lists.iter().map(|list| (list.id.as_str(), list.title.as_str())).collect::<Vec<_>>()), ("L0", vec![("L0", "Home"), ("L1", "Work")]));
    let standup = named(&store, "Standup").clone();
    assert_eq!((standup.id, standup.remote_id.as_str(), standup.list_id.as_str(), standup.dirty), (1, "R1", "L1", false));
    assert_eq!(texts(store.visible(now.date()).filter(|note| note.day.is_none())), ["Call mom"]);
    let note = store.find(milk).unwrap();
    assert!(note.dirty && note.list_id == "L0" && note.remote_id.is_empty() && std::mem::take(&mut store.edited));

    cloud.sync(&mut store); // the milk goes up as an all-day reminder, its echo comes back unchanged
    let note = store.find(milk).unwrap();
    assert_eq!((note.remote_id.as_str(), note.dirty, note.day, note.time), ("R3", false, day, None));
    assert!(cloud.play("out = cloud.items['R3'].all_day") == true && store.visible(now.date()).count() == 3 && !store.edited);

    // done on the iPhone
    cloud.play("phone = cloud.get('R1'); phone.completed, phone.completed_date = True, datetime.now(UTC); cloud.write(phone)");
    cloud.sync(&mut store);
    assert_eq!(named(&store, "Standup").done, Some(now.date()));

    // edited on both sides: what was not pushed yet wins; then the iPhone's edit comes
    store.update(milk, now, put(day, None, "Buy oat milk")).unwrap();
    cloud.play("phone = cloud.get('R3'); phone.title = 'Buy soy milk'; cloud.write(phone)");
    cloud.sync(&mut store);
    assert_eq!((cloud.play("out = cloud.items['R3'].title"), store.find(milk).unwrap().text.as_str()), (json!("Buy oat milk"), "Buy oat milk"));
    cloud.play("phone = cloud.get('R3'); phone.title = 'Buy milk, 2l'; cloud.write(phone)");
    cloud.sync(&mut store);
    assert!(store.find(milk).unwrap().text == "Buy milk, 2l" && !store.find(milk).unwrap().dirty);

    // moved to the other list: a new reminder there, the old one deleted
    store.update(milk, now, |note| note.list_id = "L1".into()).unwrap();
    cloud.sync(&mut store);
    let moved = store.find(milk).unwrap().clone();
    assert!(moved.list_id == "L1" && moved.remote_id != "R3");
    assert_eq!(cloud.play(&format!("out = [cloud.items['R3'].deleted, cloud.items['{}'].list_id]", moved.remote_id)), json!([true, "L1"]));

    // deleted here: kept hidden until iCloud has it, then gone
    store.delete(milk, now).unwrap();
    assert!(store.find(milk).unwrap().deleted && store.visible(now.date()).all(|note| note.id != milk));
    cloud.sync(&mut store);
    assert!(store.find(milk).is_none() && cloud.play(&format!("out = cloud.items['{}'].deleted", moved.remote_id)) == true);

    // deleted on the iPhone
    cloud.play("cloud.delete(cloud.get('R2'))");
    cloud.sync(&mut store);
    assert_eq!(texts(store.visible(now.date())), ["Standup"]);

    // a weekly reminder: done here moves it a week on and keeps it open
    cloud.play(r#"weekly = cloud.create("L0", "Gym", due_date=datetime.fromisoformat(f"{later}T18:00").astimezone(), time_zone="UTC"); weekly.recurrence_rule_ids = ["rule"]; cloud.write(weekly)"#);
    cloud.sync(&mut store);
    let gym = named(&store, "Gym").clone();
    assert_eq!((gym.repeat.as_slice(), gym.time), (&[2, 1][..], Some(time(18, 0, 0, 0))));
    store.toggle(gym.id, now).unwrap();
    let week = later.checked_add(Span::new().weeks(1)).unwrap();
    assert_eq!((store.find(gym.id).unwrap().day, store.find(gym.id).unwrap().done), (Some(week), None));
    cloud.sync(&mut store);
    assert_eq!(cloud.play(&format!("r = cloud.items['{}']; out = [str(r.due_date.astimezone().date()), r.completed]", gym.remote_id)), json!([week.to_string(), false]));

    // a failed move never drops the original, and the next try goes on with the copy it made
    store.update(gym.id, now, |note| (note.day, note.list_id) = (day, "L1".into())).unwrap();
    for method in ["create", "create_recurrence_rule", "delete", "sync_cursor"] {
        cloud.fail(method);
        let reply = cloud.exchange(&store);
        assert_eq!(reply["error"], "temporary");
        store.remember_copies(&from_value::<Vec<_>>(reply["copies"].clone()).unwrap(), now).unwrap();
        store = files.store(); // the shell was started again
        assert!(cloud.play(&format!("out = cloud.items['{}'].deleted", gym.remote_id)) == false || method == "sync_cursor");
    }
    cloud.mend();
    cloud.sync(&mut store);
    let copies = cloud.play("out = [[r.list_id, r.recurrence_rule_ids] for r in cloud.items.values() if r.title == 'Gym' and not r.deleted]");
    assert_eq!(copies, json!([["L1", ["copied"]]]));

    // done over a week ago: not shown at all
    cloud.play("old = cloud.create('L0', 'Old task', completed=True); old.completed_date = datetime.now(UTC) - timedelta(days=9); cloud.write(old)");
    cloud.sync(&mut store);
    assert!(!fs::read_to_string(files.file("notes.json")).unwrap().contains("Old task"));
    assert_eq!(files.store().request(), store.request());
}

#[test]
fn edits_during_a_round_are_kept() {
    let files = Temporary::new();
    let (cloud, mut store) = (Cloud::new(&files), files.store());
    let now = Zoned::now().datetime();
    cloud.sync(&mut store);
    let first = store.add(now, put(None, None, "first")).unwrap();
    let round = |store: &Store| from_value::<Round>(cloud.exchange(store)["result"].clone()).unwrap();
    let running = round(&store);
    store.delete(first, now).unwrap(); // its create is under way
    let second = store.add(now, put(None, None, "second")).unwrap();
    store.applied(&running, now).unwrap();
    assert!(second != first && store.find(second).unwrap().remote_id.is_empty() && store.find(first).unwrap().deleted);
    let running = round(&store);
    store.update(second, now, |note| (note.text, note.list_id) = ("newer".into(), "L1".into())).unwrap();
    store.edited = false;
    store.applied(&running, now).unwrap();
    let note = store.find(second).unwrap();
    assert!(store.find(first).is_none() && note.dirty && note.text == "newer" && note.list_id == "L1" && store.edited);
    cloud.sync(&mut store);
    assert_eq!(cloud.play("out = [[r.title, r.list_id] for r in cloud.items.values() if not r.deleted]"), json!([["newer", "L1"]]));

    // deleted on the iPhone while it was edited here: the edit wins, as a new reminder
    let running = { cloud.play("[cloud.delete(r) for r in cloud.items.values() if not r.deleted]"); round(&store) };
    store.update(second, now, put(None, None, "newest")).unwrap();
    store.applied(&running, now).unwrap();
    cloud.sync(&mut store);
    assert_eq!(cloud.play("out = [r.title for r in cloud.items.values() if not r.deleted]"), json!(["newest"]));
    assert_eq!(texts(store.visible(now.date())), ["newest"]);
}

#[test]
fn programs_are_held_to_the_letter() {
    let files = Temporary::new();
    let mut store = files.store();
    let round = json!({ "pushed": [], "changes": [], "lists": [["L1", "Personal", ""], ["L2", "Work", ""]], "cursor": "1" });
    store.applied(&from_value(round).unwrap(), at(8, 0)).unwrap();
    let mut call = |command: &str, args: Value| serde_json::from_str::<Value>(&api(&mut store, command, &args.to_string(), at(8, 0))).unwrap();
    let mut good = |command: &str, args: Value| { let reply = call(command, args); reply.get("result").unwrap_or_else(|| panic!("{reply}")).clone() };
    let ids = |tasks: Value| tasks.as_array().unwrap().iter().map(|task| task["id"].as_u64().unwrap()).collect::<Vec<_>>();
    assert_eq!(good("add", json!({ "text": " Call mom ", "day": "2026-10-10", "time": "9", "priority": "high" })),
        json!({ "id": 1, "text": "Call mom", "day": "2026-10-10", "time": "09:00", "list": "Personal", "priority": "high" }));
    assert_eq!(good("add", json!({ "text": "Deploy", "list": "work" }))["list"], "Work");
    let changed = good("update", json!({ "id": 1, "time": "10:30", "flagged": true }));
    assert_eq!((&changed["time"], &changed["flagged"], &changed["priority"]), (&json!("10:30"), &json!(true), &json!("high")));
    assert_eq!(ids(good("tasks", json!({ "list": "Work" }))), [2]);
    assert_eq!(ids(good("tasks", json!({ "from": "2026-10-10", "to": "2026-10-10" }))), [1]);
    assert_eq!(ids(good("tasks", json!({ "from": null, "to": "2026-10-10" }))), [1]);
    assert_eq!(good("done", json!({ "id": 1 }))["done"], "2026-09-28");
    assert_eq!(good("done", json!({ "id": 1 }))["done"], "2026-09-28"); // already: not undone
    assert_eq!((ids(good("tasks", json!({}))), ids(good("tasks", json!({ "include_done": true })))), (vec![2], vec![2, 1]));
    assert_eq!((good("delete", json!({ "id": 2 })), good("lists", json!({}))), (json!("deleted"), json!(["Personal", "Work"])));
    let before = fs::read(files.file("notes.json")).unwrap();
    for (command, args) in [
        ("delete", json!({ "id": true })), ("delete", json!({ "id": 2 })), ("delete", json!({})), ("done", json!({ "id": 1, "don": "false" })), ("done", json!({ "id": 1.0 })),
        ("done", json!({ "id": 1, "done": "false" })), ("update", json!({ "id": 1, "flagged": 1 })), ("update", json!({ "id": 99 })), ("update", json!({ "id": -1 })), ("tasks", json!([])),
        ("tasks", json!({ "from": "yesterday" })), ("tasks", json!({ "list": "Nope" })), ("lists", json!({ "id": 1 })), ("add", json!({})), ("add", json!({ "text": null })), ("add", json!({ "text": " " })),
        ("add", json!({ "text": "a\0b" })), ("add", json!({ "text": "x", "day": "2026-13-01" })), ("add", json!({ "text": "x", "day": "2026-10-10", "time": "25" })),
        ("add", json!({ "text": "x", "time": "10:00" })), ("add", json!({ "text": "x", "list": "Nope" })), ("add", json!({ "text": "x", "priority": "urgent" })), ("x", json!({})),
    ] {
        assert!(call(command, args.clone())["error"].is_string(), "{command} {args}");
    }
    assert!(api(&mut store, "lists", "{", at(8, 0)).contains("error"));
    assert_eq!(fs::read(files.file("notes.json")).unwrap(), before);
}

#[tokio::test]
async fn mcp_lines() {
    async fn unasked(_: &str, _: String) -> Result<String, String> {
        panic!("the shell was asked")
    }
    let code = async |line: &str| mcp::answer(line.as_bytes(), unasked).await.unwrap()["error"]["code"].as_i64().unwrap();
    assert_eq!((code("bad").await, code("[]").await), (-32700, -32600));
    assert_eq!(mcp::answer(br#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#, unasked).await, Some(json!({ "jsonrpc": "2.0", "id": 2, "result": {} })));
    let call = |params: Value| json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params }).to_string();
    for params in [json!({ "name": [] }), json!({ "name": "delete_task" }), json!({ "name": "list_tasks", "arguments": { "bad": 1 } }), json!({ "name": "list_tasks", "arguments": null }), json!([])] {
        assert_eq!(code(&call(params)).await, -32602);
    }
    assert_eq!(code(r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#).await, -32600);
    assert_eq!(code(r#"{"jsonrpc":"2.0","id":1,"method":"nope"}"#).await, -32601);
    assert_eq!(mcp::answer(br#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"list_tasks"}}"#, unasked).await, None);
    let hello = mcp::answer(br#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#, unasked).await.unwrap();
    assert_eq!((&hello["id"], &hello["result"]["protocolVersion"]), (&json!("a"), &json!("2024-11-05")));
    let listed = mcp::answer(br#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#, unasked).await.unwrap();
    let names: Vec<_> = listed["result"]["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["list_lists", "list_tasks", "add_task", "update_task", "complete_task", "delete_task"]);

    let line = call(json!({ "name": "complete_task", "arguments": { "id": 3 } }));
    let content = async |reply: Result<String, String>| {
        let response = mcp::answer(line.as_bytes(), async |command: &str, args: String| { assert_eq!((command, args.as_str()), ("done", r#"{"id":3}"#)); reply }).await.unwrap();
        (response["result"]["isError"].as_bool().unwrap(), response["result"]["content"][0]["text"].as_str().unwrap().to_owned())
    };
    assert_eq!(content(mcp::read(r#"{"result":["true","false"]}"#)).await, (false, r#"["true","false"]"#.into()));
    assert_eq!(content(mcp::read(r#"{"error":"no task 3"}"#)).await, (true, "no task 3".into()));
    assert!(content(mcp::read("bad")).await.0 && content(mcp::read("{}")).await.0);
}

/// The running task with everything around it made up.
struct Shell {
    files: Temporary,
    cloud: Cloud,
    service: Service<Dayline, Command>,
    state: watch::Receiver<Option<Dayline>>,
    calls: UnboundedSender<Call>,
}

impl Shell {
    fn start(files: Temporary) -> Self {
        let cloud = Cloud::new(&files);
        for (name, script) in [("notify", "printf '%s|' \"$@\" >> \"$0.log\"; echo >> \"$0.log\"; case \"$*\" in *sign-in=*) echo sign-in;; esac"), ("terminal", "while [ \"$1\" != -e ]; do shift; done; shift; echo x >> \"$0.log\"; exec \"$@\" > /dev/null")] {
            fs::write(files.file(name), format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(files.file(name), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        let path = |name: &str| files.file(name).to_str().unwrap().to_owned();
        let programs = Programs { account: files.file("account"), icloud: cloud.command(), notify: path("notify"), terminal: path("terminal") };
        let (service, publisher, commands) = channel();
        let (calls, asked) = unbounded_channel();
        tokio::spawn(run(files.store(), programs, commands, asked, publisher));
        Self { state: service.watch(), files, cloud, service, calls }
    }

    async fn sees(&mut self, what: &str, ready: impl Fn(&Dayline) -> bool) {
        timeout(Duration::from_secs(20), self.state.wait_for(|dayline| dayline.as_ref().is_some_and(&ready))).await.unwrap_or_else(|_| panic!("never seen: {what}")).unwrap();
    }

    async fn log(&self, name: &str, text: &str) {
        let file = self.files.file(&format!("{name}.log"));
        timeout(Duration::from_secs(20), async { while !fs::read_to_string(&file).unwrap_or_default().contains(text) { sleep(Duration::from_millis(20)).await } }).await.unwrap_or_else(|_| panic!("never in {name}: {text}"));
    }
}

fn draft(text: &str) -> Draft {
    Draft { text: text.into(), ..Draft::default() }
}

#[tokio::test]
async fn an_edit_reaches_the_cloud() {
    let mut shell = Shell::start(Temporary::new());
    let now = Zoned::now().datetime();
    // no account: no round. A reminder of this minute is announced, its text is no option
    shell.service.send(Command::Add(Draft { day: Some(now.date()), time: Some(time(now.hour(), now.minute(), 0, 0)), priority: Priority::High, ..draft("--help me") }));
    shell.log("notify", "|--|--help me|").await;
    shell.log("notify", "· Today|").await;
    fs::write(shell.files.file("account"), "test@example.com").unwrap();
    shell.service.send(Command::Sync);
    shell.sees("the lists", |dayline| dayline.lists.len() == 2 && dayline.list == "L0").await;
    shell.service.send(Command::Add(draft("second")));
    let both = async { while !fs::read_to_string(shell.files.file("notes.json")).unwrap().contains(r#""remote_id":"R2""#) { sleep(Duration::from_millis(50)).await } };
    timeout(Duration::from_secs(20), both).await.expect("not pushed");
    assert_eq!(shell.cloud.play("out = [r.priority for r in cloud.items.values()]"), json!([0, 1]));

    // the disk is full just as a round comes back: the round is not repeated but taken in later
    shell.files.disk_full();
    shell.service.send(Command::Add(draft("lost")));
    shell.log("notify", "The change was not saved|lost").await;
    shell.files.disk_free();
}

#[tokio::test]
async fn a_round_the_disk_refused_is_not_run_again() {
    let files = Temporary::new();
    fs::write(files.file("account"), "test@example.com").unwrap();
    let mut shell = Shell::start(files);
    shell.sees("the first round", |dayline| dayline.lists.len() == 2).await;
    // slow enough to pull the disk away under it
    let driver = shell.files.file("driver.py");
    fs::write(&driver, format!("import time; time.sleep(1)\n{DRIVER}")).unwrap();
    shell.service.send(Command::Add(draft("once")));
    shell.sees("the note", |dayline| dayline.notes.len() == 1).await;
    shell.service.send(Command::Sync);
    sleep(Duration::from_millis(300)).await;
    shell.files.disk_full();
    let cloud = async |ids: Value| {
        let reached = async { while !shell.files.file("cloud").exists() || shell.cloud.play("out = [r.id for r in cloud.items.values()]") != ids { sleep(Duration::from_millis(50)).await } };
        timeout(Duration::from_secs(20), reached).await.expect("not pushed");
    };
    cloud(json!(["R1"])).await;
    sleep(Duration::from_millis(300)).await;
    shell.service.send(Command::Sync); // still full: no round
    sleep(Duration::from_millis(300)).await;
    shell.files.disk_free();
    shell.service.send(Command::Sync);
    let saved = async { while !fs::read_to_string(shell.files.file("notes.json")).unwrap().contains(r#""remote_id":"R1""#) { sleep(Duration::from_millis(50)).await } };
    timeout(Duration::from_secs(20), saved).await.expect("not taken in");
    sleep(Duration::from_millis(1500)).await;
    cloud(json!(["R1"])).await;
}

#[tokio::test]
async fn a_refused_sign_in_waits_for_the_user() {
    let files = Temporary::new();
    fs::write(files.file("account"), "test@example.com").unwrap();
    fs::write(files.file("fail"), "login").unwrap();
    // the notification's button is pressed at once: the terminal opens, the driver's `login` mends it
    let mut shell = Shell::start(files);
    shell.sees("sign in", |dayline| dayline.sign_in).await;
    shell.log("notify", "|-A|sign-in=Sign in to iCloud|--|iCloud sign-in required|").await;
    shell.log("terminal", "x").await;
    shell.sees("signed in", |dayline| !dayline.sign_in && dayline.lists.len() == 2).await;
    shell.service.send(Command::SignIn); // nobody asks for it now
    shell.service.send(Command::Sync);
    sleep(Duration::from_millis(300)).await;
    assert_eq!(fs::read_to_string(shell.files.file("terminal.log")).unwrap(), "x\n");
}

struct Bus(std::process::Child, String);

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn over_the_bus() {
    let mut daemon = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().unwrap();
    let mut address = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(daemon.stdout.take().unwrap()), &mut address).unwrap();
    let bus = Bus(daemon, address.trim().to_owned());
    let builder = || zbus::connection::Builder::address(bus.1.as_str());
    assert!(mcp::request(builder(), "lists", "{}").await.is_err()); // no shell

    let mut shell = Shell::start(Temporary::new());
    let serving = tokio::spawn(mcp::serve(builder(), shell.calls.clone()));
    let ask = async |command: &str, args: Value| {
        for _ in 0..100 {
            if let Ok(reply) = mcp::request(builder(), command, &args.to_string()).await {
                return mcp::read(&reply);
            }
            sleep(Duration::from_millis(20)).await;
        }
        panic!("no answer")
    };
    assert_eq!(ask("add", json!({ "text": "Купить \"молоко\"" })).await.unwrap(), r#"{"id":1,"text":"Купить \"молоко\""}"#);
    shell.sees("the task", |dayline| dayline.notes.len() == 1).await;
    assert_eq!(ask("delete", json!({ "id": 7 })).await, Err("no task 7".into()));
    serving.abort();
}
