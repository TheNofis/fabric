//! Dayline for programs (`fabric-shell mcp`, over D-Bus): JSON in, {"result": …} or {"error": …} out. As strict as can be: a
//! program that is wrong about a task must hear it, not change another one.

use super::{parse_time, store::{Entry, Store, parse_day}};
use jiff::civil::{Date, DateTime};
use serde_json::{Map, Value, json};

const PRIORITY: [(&str, i64); 4] = [("none", 0), ("high", 1), ("medium", 5), ("low", 9)]; // Apple's numbers

pub(super) fn answer(store: &mut Store, command: &str, args: &str, now: DateTime) -> String {
    let result = serde_json::from_str(args).map_err(|error| error.to_string()).and_then(|args| call(store, command, &args, now));
    match result { Ok(result) => json!({ "result": result }), Err(error) => json!({ "error": error }) }.to_string()
}

fn call(store: &mut Store, command: &str, args: &Value, now: DateTime) -> Result<Value, String> {
    let args = Args::check(command, args)?;
    match command {
        "lists" => Ok(store.lists().iter().map(|[_, title, _]| title.as_str()).collect()),
        "tasks" => {
            let bound = |key| args.text(key).filter(|day| !day.is_empty()).map(|day| parse_day(day).ok_or("want YYYY-MM-DD")).transpose();
            let (from, to, list) = (bound("from")?, bound("to")?, args.list(store)?);
            let all = args.flag("include_done") == Some(true);
            let within = |day: Option<Date>| day.map_or(from.is_none() && to.is_none(), |day| from.is_none_or(|from| day >= from) && to.is_none_or(|to| day <= to));
            let wanted = |note: &&Entry| (all || note.done.is_none()) && list.as_ref().is_none_or(|list| *list == note.list_id) && within(note.day);
            Ok(store.visible(now.date()).filter(wanted).map(|note| shown(store, note)).collect())
        }
        "add" => {
            let write = args.fields(store, &Entry::default())?;
            let id = store.add(now, write)?;
            Ok(task(store, id))
        }
        "update" => {
            let note = args.note(store)?;
            let (id, write) = (note.id, args.fields(store, note)?);
            store.update(id, now, write)?;
            Ok(task(store, id))
        }
        "done" => {
            let note = args.note(store)?;
            let id = note.id;
            if note.done.is_some() != args.flag("done").unwrap_or(true) {
                store.toggle(id, now)?;
            }
            Ok(task(store, id))
        }
        "delete" => {
            let id = args.note(store)?.id;
            store.delete(id, now)?;
            Ok("deleted".into())
        }
        _ => Err(format!("unknown command '{command}'")),
    }
}

struct Args<'a>(&'a Map<String, Value>);

impl<'a> Args<'a> {
    /// Every argument is known to the command and of its type.
    fn check(command: &str, args: &'a Value) -> Result<Self, String> {
        let args = args.as_object().ok_or("arguments must be an object")?;
        const TASK: [&str; 7] = ["text", "day", "time", "desc", "priority", "flagged", "list"];
        for (key, value) in args {
            let known = match command {
                "tasks" => ["list", "from", "to", "include_done"].contains(&key.as_str()),
                "add" => TASK.contains(&key.as_str()),
                "update" => key == "id" || TASK.contains(&key.as_str()),
                "done" => key == "id" || key == "done",
                "delete" => key == "id",
                _ => false,
            };
            if !known {
                return Err(format!("unexpected argument '{key}' for {command}"));
            }
            let (fits, kind) = match key.as_str() {
                "from" | "to" if value.is_null() => continue,
                "id" => (value.is_i64() || value.is_u64(), "int"),
                "flagged" | "done" | "include_done" => (value.is_boolean(), "bool"),
                _ => (value.is_string(), "str"),
            };
            if !fits {
                return Err(format!("{key} must be {kind}"));
            }
            if value.as_str().is_some_and(|text| text.contains('\0')) {
                return Err(format!("invalid {key}"));
            }
        }
        Ok(Self(args))
    }

    fn text(&self, key: &str) -> Option<&'a str> {
        self.0.get(key)?.as_str()
    }

    fn flag(&self, key: &str) -> Option<bool> {
        self.0.get(key)?.as_bool()
    }

    fn note<'s>(&self, store: &'s Store) -> Result<&'s Entry, String> {
        let id = self.0.get("id");
        let found = id.and_then(Value::as_u64).and_then(|id| store.find(id)).filter(|note| !note.deleted);
        found.ok_or_else(|| format!("no task {}", id.unwrap_or(&Value::Null)))
    }

    /// The id of the list meant by its title.
    fn list(&self, store: &Store) -> Result<Option<String>, String> {
        let Some(typed) = self.text("list").filter(|title| !title.is_empty()) else { return Ok(None) };
        let wanted = typed.trim().to_lowercase();
        let found = store.lists().iter().find(|[id, title, _]| wanted == title.to_lowercase() || wanted == id.to_lowercase());
        found.map(|[id, ..]| Some(id.clone())).ok_or_else(|| {
            let titles: Vec<_> = store.lists().iter().map(|[_, title, _]| title.as_str()).collect();
            format!("no list '{typed}'; lists: {}", if titles.is_empty() { "none (iCloud not synced yet)".to_owned() } else { titles.join(", ") })
        })
    }

    /// Writes the given fields over the note's own, once all of them are right.
    fn fields(&self, store: &Store, note: &Entry) -> Result<impl FnOnce(&mut Entry) + use<>, String> {
        let text = self.text("text").unwrap_or(&note.text).trim().to_owned();
        if text.is_empty() {
            return Err("empty text".into());
        }
        let day = match self.text("day").map(str::trim) {
            None => note.day,
            Some("") => None,
            Some(day) => Some(parse_day(day).ok_or_else(|| format!("bad day '{day}', want YYYY-MM-DD"))?),
        };
        let time = match self.text("time") {
            None => note.time,
            Some(time) => parse_time(time).map_err(|_| format!("bad time '{time}', want HH:MM"))?,
        };
        if time.is_some() && day.is_none() {
            return Err("a time needs a day".into());
        }
        let priority = self.text("priority").map(|name| {
            PRIORITY.iter().find(|(known, _)| *known == name).map(|(_, number)| *number).ok_or_else(|| format!("bad priority '{name}', want one of none, high, medium, low"))
        }).transpose()?;
        let (desc, flagged, list) = (self.text("desc").map(str::to_owned), self.flag("flagged"), self.list(store)?);
        Ok(move |note: &mut Entry| {
            (note.text, note.day, note.time) = (text, day, time);
            note.desc = desc.unwrap_or(std::mem::take(&mut note.desc));
            note.priority = priority.unwrap_or(note.priority);
            note.flagged = flagged.unwrap_or(note.flagged);
            note.list_id = list.unwrap_or(std::mem::take(&mut note.list_id));
        })
    }
}

fn task(store: &Store, id: u64) -> Value {
    store.find(id).map_or(Value::Null, |note| shown(store, note))
}

/// What is empty is left out.
fn shown(store: &Store, note: &Entry) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), note.id.into());
    out.insert("text".into(), note.text.as_str().into());
    let list = store.lists().iter().find(|[id, ..]| *id == note.list_id).map(|[_, title, _]| title.clone());
    let priority = PRIORITY[1..].iter().find(|(_, number)| *number == note.priority).map(|(name, _)| (*name).to_owned());
    let texts = [
        ("day", note.day.map(|day| day.to_string())), ("time", note.time.map(|time| time.strftime("%H:%M").to_string())), ("list", list),
        ("desc", Some(note.desc.clone())), ("priority", priority), ("done", note.done.map(|day| day.to_string())),
    ];
    for (key, text) in texts {
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            out.insert(key.into(), text.into());
        }
    }
    if note.flagged {
        out.insert("flagged".into(), true.into());
    }
    out.into()
}
