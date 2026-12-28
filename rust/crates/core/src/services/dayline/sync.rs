//! The task that owns the notes: commands, due reminders, and the rounds with iCloud. The network part is scripts/icloud.py,
//! one process per round.

use super::{Command, Dayline, Draft, api, mcp::Call, store::{Entry, Round, Store, apple, priority}};
use crate::{launcher::TERMINAL, paths, process, service::Publisher};
use jiff::{SignedDuration, Zoned, civil::{Date, DateTime}};
use serde::Deserialize;
use std::{fs, path::PathBuf, time::{Duration, SystemTime}};
use tokio::{sync::mpsc::UnboundedReceiver, task::JoinSet, time::{Instant, sleep_until}};

const EVERY: Duration = Duration::from_secs(300);
/// A burst of edits goes out as one round.
const BURST: Duration = Duration::from_millis(1500);
/// A reminder missed for longer (the computer was off) says nothing any more.
const STALE: SignedDuration = SignedDuration::from_hours(12);
/// pyicloud gives a request up to 70 s, and a reminder being created is not cut short.
const GRACE: Duration = Duration::from_secs(80);

/// What the task starts and reads, so that the tests can bring their own.
pub(super) struct Programs {
    /// The Apple ID, written by the sign-in. Without it there is no iCloud.
    pub account: PathBuf,
    pub icloud: Vec<String>,
    pub notify: String,
    pub terminal: String,
}

impl Default for Programs {
    fn default() -> Self {
        let path = |path: PathBuf| path.to_string_lossy().into_owned();
        Self {
            account: paths::dayline().join("icloud/account"), icloud: vec![path(paths::python()), path(paths::script("icloud.py"))],
            notify: "notify-send".into(), terminal: TERMINAL.into(),
        }
    }
}

/// What scripts/icloud.py answers.
#[derive(Deserialize)]
struct Reply {
    /// Reminders created for a note, with its id. They count also when the rest went wrong.
    #[serde(default)]
    copies: Vec<(u64, String)>,
    result: Option<serde_json::Value>,
    /// "login": a person has to sign in. Otherwise the next round tries again.
    error: Option<String>,
    #[serde(default)]
    message: String,
}

/// What a round brought and the notes have not taken over yet.
enum News {
    Round(Round),
    Copies(Vec<(u64, String)>),
}

enum Event {
    /// The account file's time when the round began, and its answer.
    Round(SystemTime, Result<Reply, String>),
    /// The terminal with the sign-in is closed.
    SignedIn,
    /// The button on the notification.
    SignIn,
    Nothing,
}

struct Desk {
    store: Store,
    programs: Programs,
    tasks: JoinSet<Event>,
    busy: bool,
    /// Something came while a round was running.
    again: bool,
    /// The account file's time at a refused sign-in: no round until it changes.
    blocked: Option<SystemTime>,
    signing_in: bool,
    /// Kept while the disk refuses it. No round goes out before it is in: it would create the same reminders twice.
    unsaved: Option<News>,
}

pub(super) async fn run(store: Store, programs: Programs, mut commands: UnboundedReceiver<Command>, mut calls: UnboundedReceiver<Call>, publisher: Publisher<Dayline>) {
    let mut desk = Desk { store, programs, tasks: JoinSet::new(), busy: false, again: false, blocked: None, signing_in: false, unsaved: None };
    let (mut regular, mut soon) = (Instant::now(), None);
    loop {
        if regular <= Instant::now() {
            regular = Instant::now() + EVERY;
            desk.sync();
        }
        if soon.is_some_and(|soon| soon <= Instant::now()) {
            soon = None;
            desk.sync();
        }
        if std::mem::take(&mut desk.store.edited) {
            soon = Some(Instant::now() + BURST);
        }
        let now = Zoned::now().datetime();
        desk.remind(now);
        publisher.set(desk.store.shown(now.date(), desk.blocked.is_some()));
        // on every minute: reminders, midnight, and a sleep knows nothing of a suspend or a changed clock
        let minute = Instant::now() + Duration::from_secs(60).saturating_sub(Duration::new(now.second() as u64, now.subsec_nanosecond() as u32));
        tokio::select! {
            command = commands.recv() => match command {
                Some(command) => desk.command(command),
                None => return, // the shell is ending; a running round ends with `tasks`
            },
            Some(call) = calls.recv() => {
                let _ = call.reply.send(api::answer(&mut desk.store, &call.command, &call.args, Zoned::now().datetime()));
            }
            Some(event) = desk.tasks.join_next() => desk.event(event.unwrap_or(Event::Nothing)),
            () = sleep_until(soon.map_or(minute, |soon| soon.min(minute)).min(regular)) => {}
        }
    }
}

impl Desk {
    fn command(&mut self, command: Command) {
        let now = Zoned::now().datetime();
        let (result, text) = match command {
            Command::Add(draft) => (self.store.add(now, |note| write(note, &draft)).map(|_| ()), draft.text),
            Command::Update(id, draft) => (self.store.update(id, now, |note| write(note, &draft)), draft.text),
            Command::Toggle(id) => (self.store.toggle(id, now), String::new()),
            Command::Delete(id) => (self.store.delete(id, now), String::new()),
            Command::Sync => return self.sync(),
            Command::SignIn => return self.sign_in(),
        };
        if let Err(error) = result {
            eprintln!("dayline: {error}");
            // what was typed is no longer on the screen: it must not be gone without a word
            self.notify("The change was not saved", &if text.is_empty() { error } else { format!("{text}\n{error}") });
        }
    }

    fn remind(&mut self, now: DateTime) {
        for note in self.store.due(now) {
            if let (Some(day), Some(time), Some(when)) = (note.day, note.time, note.when()) && now.duration_since(when) < STALE {
                self.notify(&note.text, &format!("{} · {}", time.strftime("%H:%M"), relative(day, now.date())));
            }
        }
    }

    fn notify(&mut self, title: &str, body: &str) {
        self.notification(&[], title, body, |_| Event::Nothing);
    }

    fn notification(&mut self, options: &[&str], title: &str, body: &str, then: impl FnOnce(String) -> Event + Send + 'static) {
        let args = [&["--pdeathsig", "TERM", &self.programs.notify, "-a", "Dayline", "-i", "x-office-calendar"], options, &["--", title, body]].concat();
        let args: Vec<String> = args.iter().map(|arg| arg.replace('\0', " ")).collect(); // a program takes no NUL
        self.tasks.spawn(async move {
            match process::output("setpriv", &args.iter().map(String::as_str).collect::<Vec<_>>()).await {
                Ok(said) => then(said),
                Err(error) => {
                    eprintln!("dayline: {error}");
                    Event::Nothing
                }
            }
        });
    }

    /// Starts a round, or leaves word for the running one.
    fn sync(&mut self) {
        // without an account there is nothing to do
        let Ok(account) = fs::metadata(&self.programs.account).and_then(|file| file.modified()) else { return };
        if self.blocked == Some(account) {
            return;
        }
        if self.busy {
            self.again = true;
            return;
        }
        if let Some(news) = self.unsaved.take() && !self.take_in(news) {
            return;
        }
        // the first round reads everything
        let limit = Duration::from_secs(if self.store.never_synced() { 900 } else { 300 });
        let (request, command) = (self.store.request().to_string(), self.programs.icloud.clone());
        self.busy = true;
        self.tasks.spawn(async move {
            let args: Vec<&str> = command.iter().map(String::as_str).collect();
            let answer = process::ask(args[0], &args[1..], &request, limit, GRACE).await;
            // serde's own words would quote the notes
            Event::Round(account, answer.and_then(|text| serde_json::from_str(&text).map_err(|_| "icloud.py: unreadable answer".to_owned())))
        });
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Round(account, reply) => {
                self.busy = false;
                match reply {
                    Ok(reply) => self.reply(account, reply),
                    Err(error) => eprintln!("dayline sync: {error}"),
                }
                if std::mem::take(&mut self.again) {
                    self.sync();
                }
            }
            Event::SignedIn => {
                self.signing_in = false;
                self.sync();
            }
            Event::SignIn => self.sign_in(),
            Event::Nothing => {}
        }
    }

    fn reply(&mut self, account: SystemTime, reply: Reply) {
        match reply.result.map(serde_json::from_value) {
            Some(Ok(round)) => {
                self.blocked = None;
                self.take_in(News::Round(round));
                return;
            }
            Some(Err(_)) => eprintln!("dayline sync: icloud.py: unreadable result"),
            None if reply.error.as_deref() == Some("login") => {
                self.blocked = Some(account);
                let then = |said: String| if said.trim() == "sign-in" { Event::SignIn } else { Event::Nothing };
                self.notification(&["-A", "sign-in=Sign in to iCloud"], "iCloud sign-in required", "Sign in to resume syncing Reminders.", then);
            }
            None => eprintln!("dayline sync: {}", reply.message),
        }
        if !reply.copies.is_empty() {
            self.take_in(News::Copies(reply.copies));
        }
    }

    /// False: it could not be saved and waits for the next try.
    fn take_in(&mut self, news: News) -> bool {
        let now = Zoned::now().datetime();
        let result = match &news {
            News::Round(round) => self.store.applied(round, now),
            News::Copies(copies) => self.store.remember_copies(copies, now),
        };
        if let Err(error) = &result {
            eprintln!("dayline sync: {error}");
            self.unsaved = Some(news);
        }
        result.is_ok()
    }

    /// Only when iCloud asked for it, and one at a time.
    fn sign_in(&mut self) {
        if self.blocked.is_none() || self.signing_in {
            return;
        }
        self.signing_in = true;
        // the terminal outlives the shell, setsid waits for it
        let login = r#""$@" login --saved || { printf '\nPress Enter to close. '; read -r _; }"#;
        let args = ["-f", "-w", &self.programs.terminal, "-T", "Dayline iCloud Login", "-e", "sh", "-c", login, "dayline-login"];
        let args: Vec<String> = args.into_iter().map(str::to_owned).chain(self.programs.icloud.iter().cloned()).collect();
        self.tasks.spawn(async move {
            if let Err(error) = process::output("setsid", &args.iter().map(String::as_str).collect::<Vec<_>>()).await {
                eprintln!("dayline: {error}");
            }
            Event::SignedIn
        });
    }
}

fn write(note: &mut Entry, draft: &Draft) {
    (note.day, note.time, note.text, note.desc) = (draft.day, draft.time, draft.text.clone(), draft.desc.clone());
    // Apple knows more numbers than we show: left alone unless the user chose another
    if priority(note.priority) != draft.priority {
        note.priority = apple(draft.priority);
    }
    if !draft.list.is_empty() {
        note.list_id = draft.list.clone();
    }
}

fn relative(day: Date, today: Date) -> String {
    match (day.duration_since(today)).as_hours() / 24 {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        days @ 1.. => format!("In {days} days"),
        days => format!("{} days ago", -days),
    }
}
