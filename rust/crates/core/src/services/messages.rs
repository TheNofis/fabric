//! The iPhone's texts through tetherd: conversations, one open conversation, replies. The link itself: `phone`.

use super::{fixed, phone::{connect, request}};
use crate::{paths, service::{Publisher, Service, channel}};
use jiff::{SignedDuration, Timestamp, ToSpan};
use serde_json::{Value, json};
use std::{cmp::Reverse, collections::HashSet, path::{Path, PathBuf}, sync::Arc, time::Duration};
use tokio::{io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt}, sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel}, task::JoinSet, time::{Instant, sleep, sleep_until, timeout}};

pub use super::notifications::code_in;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    /// "tel:+7…" or "sender:apple".
    pub id: String,
    /// The address when the phone does not know the sender.
    pub name: String,
    pub address: String,
    pub preview: String,
    pub time: Timestamp,
    pub unread: u32,
    /// Services and groups take no replies.
    pub repliable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    pub body: String,
    pub outgoing: bool,
    pub time: Timestamp,
}

/// Someone to start a conversation with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub name: String,
    /// "tel:+7…", the id of the conversation.
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reach {
    /// tetherd is not running.
    #[default]
    Away,
    /// The iPhone is not linked: saved messages only, nothing can be sent.
    Offline,
    Online,
}

/// A reply that is not among the texts yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub id: u64,
    /// Id of its conversation.
    pub thread: String,
    pub body: String,
    pub failed: bool,
}

/// The conversation on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    /// Of its `Thread`, or of a contact without one.
    pub id: String,
    /// Oldest first. `None`: still loading.
    pub texts: Option<Arc<[Text]>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Messages {
    pub reach: Reach,
    /// Newest first. `None`: still loading.
    pub threads: Option<Arc<[Thread]>>,
    /// Read when the panel first opens.
    pub contacts: Arc<[Contact]>,
    pub open: Option<Conversation>,
    pub outgoing: Vec<Outgoing>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// The panel opened: fresh conversations, and the contacts.
    Refresh,
    /// A conversation is on the screen until `Close`: its texts are loaded, kept fresh and marked as read.
    Open(String),
    Close,
    Send { thread: String, body: String },
    /// A failed reply once more.
    Retry(u64),
}

/// Between the attempts to reach tetherd while it is away, or to repeat what it didn't answer.
const RETRY: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 5000 });
/// A burst of events is one refetch.
const BURST: Duration = Duration::from_millis(250);
/// The iPhone answers a reply over Bluetooth: a slow link takes a while.
const SENDING: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 45 });
/// How far the clocks of the phone and of this machine may differ.
const SKEW: SignedDuration = SignedDuration::from_mins(2);

// What is kept of tetherd's answers, whatever it sends: bytes of one line, items, characters.
const LINE: u64 = 32 << 20;
const THREADS: usize = 500;
const TEXTS: usize = 400;
const CONTACTS: usize = 5000;
const NAME: usize = 200;
const PREVIEW: usize = 300;
const BODY: usize = 4000;

/// Without control characters and those that turn the direction of the text around them.
fn clean(text: &str, limit: usize) -> String {
    let visible = |c: &char| *c == '\n' || !c.is_control() && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let mut rest = text.trim().chars().map(|c| if c == '\t' { ' ' } else { c }).filter(visible);
    let mut kept: String = rest.by_ref().take(limit).collect();
    if rest.next().is_some() {
        kept.push('…');
    }
    kept
}

fn word(value: &Value, limit: usize) -> String {
    clean(value.as_str().unwrap_or_default(), limit).replace('\n', " ")
}

fn time(item: &Value) -> Timestamp {
    Timestamp::from_second(item["timestamp"].as_f64().unwrap_or_default() as i64).unwrap_or_default()
}

/// What goes back to tetherd as it came. One that is too long is dropped, not cut.
fn id(value: &Value) -> Option<String> {
    value.as_str().filter(|id| !id.is_empty() && id.len() <= 1000).map(str::to_owned)
}

fn threads(items: &[Value]) -> Arc<[Thread]> {
    let mut threads: Vec<_> = items.iter().filter_map(|item| {
        let id = id(&item["thread"])?;
        let address = word(&item["address"], NAME);
        let name = [word(&item["name"], NAME), address.clone(), word(&item["thread"], NAME)].into_iter().find(|name| !name.is_empty())?;
        let unread = item["unread"].as_u64().unwrap_or_default().try_into().unwrap_or(u32::MAX);
        Some(Thread { id, name, address, preview: word(&item["preview"], PREVIEW), time: time(item), unread, repliable: item["repliable"] == true })
    }).collect();
    threads.sort_by_key(|thread| Reverse(thread.time));
    threads.truncate(THREADS);
    threads.into()
}

fn contacts(items: &[Value]) -> Arc<[Contact]> {
    items.iter().flat_map(|item| {
        let ids = item["addresses"].as_array().into_iter().flatten().filter_map(id).filter(|id| id.starts_with("tel:"));
        ids.map(|id| Contact { name: word(&item["name"], NAME), id })
    }).take(CONTACTS).collect()
}

/// The latest texts, oldest first, and the handles of the unread ones.
fn texts(items: &[Value]) -> (Arc<[Text]>, Vec<String>) {
    let unread = items.iter().filter(|item| item["outgoing"] != true && item["read"] == false).filter_map(|item| id(&item["handle"])).collect();
    let mut texts: Vec<_> = items.iter().map(|item| {
        let local = item["handle"].as_str().is_some_and(|handle| handle.starts_with("local-"));
        (local, Text { body: clean(item["body"].as_str().unwrap_or_default(), BODY), outgoing: item["outgoing"] == true, time: time(item) })
    }).collect();
    texts.sort_by_key(|(_, text)| text.time);
    texts.drain(..texts.len().saturating_sub(TEXTS));
    (without_echoes(&texts), unread)
}

/// tetherd keeps its own copy of a sent text ("local-…"); once the phone lists the same text as sent, both arrive.
fn without_echoes(texts: &[(bool, Text)]) -> Arc<[Text]> {
    let twin = |echo: &Text| texts.iter().any(|(local, text)| !local && text.outgoing && text.body == echo.body && text.time.duration_since(echo.time).abs() <= SKEW);
    texts.iter().filter(|(local, text)| !local || !twin(text)).map(|(_, text)| text.clone()).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Waiting,
    Sending,
    /// The phone took it; stays until its text is among the others.
    Sent,
    Refused,
    /// No answer: it may still have gone out. The texts like it that were there by then.
    Unknown(usize),
}

#[derive(Debug)]
struct Reply {
    id: u64,
    thread: String,
    body: String,
    since: Timestamp,
    stage: Stage,
}

impl Reply {
    fn alike(&self, texts: &[Text]) -> usize {
        let body = clean(&self.body, BODY);
        texts.iter().filter(|text| text.outgoing && text.body == body && self.since.duration_since(text.time) <= SKEW).count()
    }

    fn arrived(&self, texts: &[Text]) -> bool {
        match self.stage {
            Stage::Sent => self.alike(texts) > 0,
            Stage::Unknown(before) => self.alike(texts) > before,
            _ => false,
        }
    }
}

enum Event {
    Up,
    Down,
    /// The iPhone is linked for messages.
    Linked(bool),
    /// Something came, was sent or read.
    Changed,
    /// `None`: tetherd didn't answer.
    Threads(Option<Arc<[Thread]>>),
    Texts(String, Option<(Arc<[Text]>, Vec<String>)>),
    Contacts(Arc<[Contact]>),
}

fn linked(event: &Value) -> bool {
    event["classic_connected"] == true && event["map_open"] == true
}

/// `None`: the end. What is not JSON (a bare "OK") is null.
async fn line(stream: &mut (impl AsyncBufRead + Unpin)) -> Option<Value> {
    let mut line = Vec::new();
    stream.take(LINE).read_until(b'\n', &mut line).await.ok()?;
    line.ends_with(b"\n").then(|| serde_json::from_slice(&line).unwrap_or_default())
}

/// At `after` from now, or earlier if that was planned.
fn soon(due: Option<Instant>, after: Duration) -> Option<Instant> {
    let at = Instant::now() + after;
    Some(due.map_or(at, |due| due.min(at)))
}

/// The list `key` of the answer.
async fn list(socket: &Path, command: Value, key: &str) -> Option<Vec<Value>> {
    let answer = async { line(&mut connect(socket, &command).await.ok()?.into_inner()).await };
    match timeout(Duration::from_secs(15), answer).await.ok()??[key].take() {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

/// The open conversation first: it is on the screen.
async fn fetch(socket: PathBuf, open: Option<String>, tell: UnboundedSender<Event>) {
    if let Some(id) = open {
        let found = list(&socket, json!({ "command": "bt_list_messages", "thread": id }), "messages").await;
        let _ = tell.send(Event::Texts(id, found.map(|items| texts(&items))));
    }
    let found = list(&socket, json!({ "command": "bt_list_threads" }), "threads").await;
    let _ = tell.send(Event::Threads(found.map(|items| threads(&items))));
}

/// The events of tetherd, through its restarts.
async fn listen(socket: PathBuf, tell: UnboundedSender<Event>) {
    loop {
        if let Ok(stream) = connect(&socket, &json!({ "command": "subscribe" })).await {
            let mut stream = stream.into_inner();
            let _ = tell.send(Event::Up);
            while let Some(event) = line(&mut stream).await {
                let event = match event["command"].as_str().unwrap_or_default() {
                    "bt_connection_changed" => Event::Linked(linked(&event)),
                    kind if kind.starts_with("bt_message") || matches!(kind, "bt_threads" | "bt_send_result") => Event::Changed,
                    _ => continue,
                };
                let _ = tell.send(event);
            }
        }
        if tell.send(Event::Down).is_err() {
            return;
        }
        sleep(RETRY).await;
    }
}

/// Whether the phone took it; `None`: no answer. The result is an event, so subscribe first on the same connection.
/// shortcut: it names only the conversation, so another program's reply there at the same moment counts as ours; ask
/// tetherd for an id if that ever happens.
async fn send(socket: &Path, thread: &str, body: &str) -> Option<bool> {
    let Ok(stream) = connect(socket, &json!({ "command": "subscribe" })).await else { return Some(false) };
    let mut stream = stream.into_inner();
    let command = json!({ "command": "bt_send_message", "thread": thread, "body": body });
    stream.write_all(format!("{command}\n").as_bytes()).await.ok()?;
    loop {
        let event = line(&mut stream).await?;
        if event["command"] == "bt_send_result" && event["thread"].as_str().is_none_or(|of| of == thread) {
            return Some(event["success"] == true);
        }
    }
}

async fn run(socket: PathBuf, publisher: Publisher<Messages>, mut commands: UnboundedReceiver<Command>) {
    let (tell, mut events) = unbounded_channel();
    tokio::spawn(listen(socket.clone(), tell.clone()));
    let mut state = Messages::default();
    let (mut known, mut up) = (false, false);
    let (mut fetching, mut due) = (JoinSet::new(), None);
    // read on the phone since the conversation was opened: one that stays unread there is not asked for again and again
    let mut marked = HashSet::new();
    let (mut replies, mut last): (Vec<Reply>, u64) = (Vec::new(), 0);
    let mut sending = JoinSet::new(); // one at a time: they arrive in the order they were written
    loop {
        if sending.is_empty() && let Some(reply) = replies.iter_mut().find(|reply| reply.stage == Stage::Waiting) {
            reply.stage = Stage::Sending;
            let (socket, id, thread, body) = (socket.clone(), reply.id, reply.thread.clone(), reply.body.clone());
            sending.spawn(async move { (id, timeout(SENDING, send(&socket, &thread, &body)).await.ok().flatten()) });
        }
        state.outgoing = replies.iter().map(|reply| {
            Outgoing { id: reply.id, thread: reply.thread.clone(), body: reply.body.clone(), failed: matches!(reply.stage, Stage::Refused | Stage::Unknown(_)) }
        }).collect();
        if known {
            publisher.set(state.clone());
        }
        // what is being fetched is already old
        let now = |fetching: &mut JoinSet<()>| { *fetching = JoinSet::new(); Some(Instant::now()) };
        tokio::select! {
            () = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() && fetching.is_empty() => {
                due = None;
                fetching.spawn(fetch(socket.clone(), state.open.as_ref().map(|open| open.id.clone()), tell.clone()));
            }
            Some(_) = fetching.join_next() => {}
            Some(result) = sending.join_next() => {
                let Ok((id, sent)) = result else { continue };
                if let Some(reply) = replies.iter_mut().find(|reply| reply.id == id) {
                    let texts = state.open.as_ref().filter(|open| open.id == reply.thread).and_then(|open| open.texts.as_ref());
                    reply.stage = match sent {
                        Some(true) => Stage::Sent,
                        None if let Some(texts) = texts => Stage::Unknown(reply.alike(texts)),
                        _ => Stage::Refused,
                    };
                }
                due = now(&mut fetching);
            }
            Some(event) = events.recv() => match event {
                Event::Up => {
                    up = true;
                    due = now(&mut fetching);
                    let (socket, tell) = (socket.clone(), tell.clone());
                    // "subscribe" streams changes only; switched off, tetherd answers without the link
                    tokio::spawn(async move {
                        let answer = request(&socket, json!({ "command": "bt_connection" })).await;
                        let _ = tell.send(Event::Linked(answer.is_ok_and(|answer| linked(&answer))));
                    });
                }
                Event::Down => (up, known, due, state.reach) = (false, true, None, Reach::Away),
                Event::Linked(_) if !up => {} // from before tetherd went away
                Event::Linked(on) => {
                    if on && state.reach != Reach::Online {
                        marked.clear();
                        due = now(&mut fetching);
                    }
                    (known, state.reach) = (true, if on { Reach::Online } else { Reach::Offline });
                }
                Event::Changed => due = soon(due, BURST),
                Event::Threads(Some(threads)) => state.threads = Some(threads),
                Event::Texts(id, Some((texts, unread))) => if let Some(open) = state.open.as_mut().filter(|open| open.id == id) {
                    replies.retain(|reply| reply.thread != id || !reply.arrived(&texts));
                    open.texts = Some(texts);
                    let unread: Vec<_> = unread.into_iter().filter(|handle| !marked.contains(handle)).collect();
                    if state.reach == Reach::Online && !unread.is_empty() {
                        marked.extend(unread.iter().cloned());
                        let socket = socket.clone();
                        tokio::spawn(async move { request(&socket, json!({ "command": "bt_mark_read", "thread": id, "handles": unread })).await });
                    }
                }
                Event::Threads(None) | Event::Texts(_, None) => if up { due = soon(due, RETRY) },
                Event::Contacts(contacts) => state.contacts = contacts,
            },
            command = commands.recv() => match command {
                None => return,
                Some(Command::Refresh) => {
                    due = now(&mut fetching);
                    if state.contacts.is_empty() {
                        let (socket, tell) = (socket.clone(), tell.clone());
                        tokio::spawn(async move {
                            // without a limit tetherd stops at 100
                            if let Some(items) = list(&socket, json!({ "command": "bt_list_contacts", "limit": CONTACTS }), "contacts").await {
                                let _ = tell.send(Event::Contacts(contacts(&items)));
                            }
                        });
                    }
                }
                Some(Command::Open(id)) => {
                    if state.open.as_ref().is_none_or(|open| open.id != id) {
                        marked.clear();
                        state.open = Some(Conversation { id, texts: None });
                    }
                    due = now(&mut fetching);
                }
                Some(Command::Close) => {
                    marked.clear();
                    state.open = None;
                }
                Some(Command::Send { thread, body }) => if !body.trim().is_empty() {
                    last += 1;
                    replies.push(Reply { id: last, thread, body, since: Timestamp::now(), stage: Stage::Waiting });
                },
                Some(Command::Retry(id)) => {
                    let failed = |reply: &Reply| reply.id == id && matches!(reply.stage, Stage::Refused | Stage::Unknown(_));
                    if let Some(index) = replies.iter().position(failed) {
                        let reply = replies.remove(index);
                        replies.push(Reply { since: Timestamp::now(), stage: Stage::Waiting, ..reply });
                    }
                }
            }
        }
    }
}

pub fn live() -> Service<Messages, Command> {
    let (service, publisher, commands) = channel();
    tokio::spawn(run(paths::runtime().join("tether/tetherd.sock"), publisher, commands));
    service
}

pub fn mock() -> (Service<Messages, Command>, UnboundedReceiver<Command>) {
    let now = super::clock::mock().0.watch().borrow().and_then(|clock| clock.0.to_zoned(jiff::tz::TimeZone::system()).ok()).map_or(Timestamp::UNIX_EPOCH, |now| now.timestamp());
    let ago = |minutes: i64| now - minutes.minutes();
    let thread = |id: &str, name: &str, preview: &str, minutes, unread| Thread {
        id: id.into(), name: name.into(), address: id.split_once(':').map_or(id, |(_, address)| address).into(), preview: preview.into(), time: ago(minutes), unread, repliable: id.starts_with("tel:"),
    };
    let threads = [
        thread("tel:+79000000001", "Глеб Орлов", "Тогда в семь у входа, я возьму билеты", 4, 2),
        thread("sender:apple", "Apple", "Your Apple Account Code is: 136438. Don't share it with anyone.", 15, 1),
        thread("tel:+79000000002", "Аня", "Скинь потом фотки с выходных", 90, 0),
        thread("sender:telecom", "Telecom", "Внимание! Мошенники могут звонить и представляться сотрудниками банка", 25 * 60, 6),
        thread("sender:cloud.example", "Cloud.example", "7110 - код подтверждения", 5 * 24 * 60, 0),
        thread("tel:+79000000003", "+79000000003", "Звонил вам. Перезвоните, пожалуйста", 8 * 24 * 60, 1),
    ];
    let text = |outgoing, minutes, body: &str| Text { body: body.into(), outgoing, time: ago(minutes) };
    let texts = [
        text(false, 24 * 60 + 120, "Ты в субботу свободен?"),
        text(true, 24 * 60 + 117, "Да, после обеда"),
        text(true, 24 * 60 + 116, "А что планируешь?"),
        text(false, 24 * 60 + 100, "Концерт в «Космонавте», есть два билета"),
        text(true, 10, "Во сколько начало?"),
        text(false, 5, "В восемь, но лучше прийти пораньше"),
        text(false, 4, "Тогда в семь у входа, я возьму билеты"),
    ];
    let contacts = [("Аня", "tel:+79000000002"), ("Артём Лис", "tel:+79000000004"), ("Глеб Орлов", "tel:+79000000001")];
    fixed(Some(Messages {
        reach: Reach::Online, threads: Some(threads.into()), contacts: contacts.map(|(name, id)| Contact { name: name.into(), id: id.into() }).into(),
        open: Some(Conversation { id: "tel:+79000000001".into(), texts: Some(texts.into()) }), outgoing: Vec::new(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::{io::BufReader, net::{UnixListener, UnixStream}, sync::broadcast, task::JoinHandle};

    fn text(outgoing: bool, body: &str, second: i64) -> Text {
        Text { body: body.into(), outgoing, time: Timestamp::from_second(second).unwrap() }
    }

    #[test]
    fn echoes() {
        let all = [(false, text(true, "hi", 100)), (true, text(true, "hi", 101)), (false, text(false, "hi", 102)), (true, text(true, "pending", 200)), (true, text(true, "hi", 400))];
        let kept: Vec<_> = without_echoes(&all).iter().map(|text| (text.body.clone(), text.time.as_second())).collect();
        assert_eq!(kept, [("hi".into(), 100), ("hi".into(), 102), ("pending".into(), 200), ("hi".into(), 400)]);
    }

    #[test]
    fn whatever_tetherd_sends() {
        assert_eq!(clean(" a\tb\r\nc\u{202E}\u{7}👩‍👧 ", 100), "a b\nc👩‍👧");
        assert_eq!(clean(&"я".repeat(9000), BODY).chars().count(), BODY + 1);
        let odd = json!([null, 1, "x", [], {}, { "thread": 5 }, { "thread": "" }, { "thread": "tel:+1", "timestamp": 1e300, "unread": -4, "name": ["x"], "preview": "a\nb" },
            { "thread": "x".repeat(5000) }, { "thread": "sender:bank", "address": "bank", "timestamp": "soon", "unread": 1_u64 << 40, "repliable": "yes" }]);
        let odd = odd.as_array().unwrap();
        let found = threads(odd);
        let found: Vec<_> = found.iter().map(|thread| (&*thread.id, &*thread.name, &*thread.preview, thread.unread, thread.repliable)).collect();
        assert_eq!(found, [("tel:+1", "tel:+1", "a b", 0, false), ("sender:bank", "bank", "", u32::MAX, false)]);
        assert_eq!((contacts(odd).len(), texts(odd).1.len()), (0, 0));
        let many: Vec<_> = (0..1000).map(|n| json!({ "handle": n.to_string(), "body": n.to_string(), "timestamp": 1000 - n, "read": false })).collect();
        let (kept, unread) = texts(&many);
        assert_eq!((kept.len(), &*kept[TEXTS - 1].body, unread.len()), (TEXTS, "0", 1000), "the latest ones");
        let found = contacts(&[json!({ "name": "Ada", "addresses": ["tel:+1", "email:a@b.c", 7, "tel:+2"] })]);
        assert_eq!(found.iter().map(|contact| &*contact.id).collect::<Vec<_>>(), ["tel:+1", "tel:+2"]);
    }

    /// A tetherd with one conversation.
    struct Fake {
        socket: PathBuf,
        texts: Mutex<Vec<Value>>,
        log: Mutex<Vec<String>>,
        /// Of the next reply; `None`: silence.
        takes: Mutex<Option<bool>>,
        events: broadcast::Sender<String>,
    }

    impl Fake {
        fn new(name: &str) -> Arc<Self> {
            let socket = std::env::temp_dir().join(format!("fabric-messages-{name}-{}.sock", std::process::id()));
            let texts = vec![json!({ "handle": "1", "body": "Hello", "timestamp": Timestamp::now().as_second() - 60, "read": false })];
            Arc::new(Self { socket, texts: texts.into(), log: Mutex::default(), takes: Some(true).into(), events: broadcast::channel(64).0 })
        }

        fn start(self: &Arc<Self>) -> JoinHandle<()> {
            let _ = std::fs::remove_file(&self.socket);
            let (fake, listener) = (self.clone(), UnixListener::bind(&self.socket).unwrap());
            tokio::spawn(async move {
                let mut connections = JoinSet::new(); // they end with the daemon
                while let Ok((stream, _)) = listener.accept().await {
                    connections.spawn(fake.clone().serve(stream));
                }
            })
        }

        fn tell(&self, event: Value) {
            let _ = self.events.send(format!("{event}\n"));
        }

        fn log(&self) -> Vec<String> {
            std::mem::take(&mut *self.log.lock().unwrap())
        }

        async fn serve(self: Arc<Self>, stream: UnixStream) {
            let mut stream = BufReader::new(stream);
            let mut events: Option<broadcast::Receiver<String>> = None;
            loop {
                let command = tokio::select! {
                    Some(command) = line(&mut stream) => command,
                    Ok(event) = async { match &mut events { Some(events) => events.recv().await, None => std::future::pending().await } } => {
                        if stream.write_all(event.as_bytes()).await.is_err() { return }
                        continue;
                    }
                    else => return,
                };
                let name = command["command"].as_str().unwrap();
                let (thread, body) = (&command["thread"], &command["body"]);
                self.log.lock().unwrap().push([name, thread.as_str().unwrap_or_default(), body.as_str().unwrap_or_default()].join(" ").trim().to_owned());
                let answer = match name {
                    "subscribe" => { events = Some(self.events.subscribe()); continue }
                    "bt_connection" => json!({ "command": "bt_connection_changed", "classic_connected": true, "map_open": true }),
                    "bt_list_threads" => json!({ "command": "bt_threads", "threads": [{ "thread": "tel:+1", "name": "Ada", "address": "+1", "repliable": true }] }),
                    "bt_list_messages" => json!({ "command": "bt_messages", "messages": *self.texts.lock().unwrap() }),
                    "bt_list_contacts" => json!({ "command": "bt_contacts", "contacts": [{ "name": "Ada", "addresses": ["tel:+1"] }] }),
                    "bt_mark_read" => {
                        // the phone refused: the text stays unread
                        self.tell(json!({ "command": "bt_message_read", "success": false }));
                        Value::Null
                    }
                    "bt_send_message" => {
                        let took = *self.takes.lock().unwrap();
                        if took == Some(true) {
                            self.texts.lock().unwrap().push(json!({ "handle": "local-1", "body": body, "timestamp": Timestamp::now().as_second(), "outgoing": true }));
                            self.tell(json!({ "command": "bt_message" }));
                        }
                        self.tell(json!({ "command": "bt_send_result", "thread": "tel:+2", "success": true })); // someone else's
                        if let Some(success) = took {
                            self.tell(json!({ "command": "bt_send_result", "thread": thread, "success": success }));
                        }
                        continue;
                    }
                    other => panic!("{other}"),
                };
                if stream.write_all(format!("{answer}\n").as_bytes()).await.is_err() { return }
            }
        }
    }

    struct Client {
        service: Service<Messages, Command>,
        state: tokio::sync::watch::Receiver<Option<Messages>>,
    }

    impl Client {
        fn new(fake: &Fake) -> Self {
            let (service, publisher, commands) = channel();
            tokio::spawn(run(fake.socket.clone(), publisher, commands));
            Self { state: service.watch(), service }
        }

        async fn until(&mut self, what: &str, ready: impl Fn(&Messages) -> bool) -> Messages {
            let found = timeout(Duration::from_secs(5), self.state.wait_for(|state| state.as_ref().is_some_and(&ready))).await;
            found.unwrap_or_else(|_| panic!("{what}")).unwrap().clone().unwrap()
        }

        fn send(&self, body: &str) {
            self.service.send(Command::Send { thread: "tel:+1".into(), body: body.into() });
        }
    }

    fn bodies(state: &Messages) -> Vec<String> {
        state.open.iter().flat_map(|open| &open.texts).flat_map(|texts| texts.iter()).map(|text| text.body.clone()).collect()
    }

    #[tokio::test]
    async fn conversations_events_and_a_restart() {
        let fake = Fake::new("read");
        let _ = std::fs::remove_file(&fake.socket);
        let mut client = Client::new(&fake);
        assert_eq!(client.until("away", |_| true).await, Messages::default());
        let daemon = fake.start();
        client.until("online", |state| state.reach == Reach::Online && state.threads.is_some()).await;
        sleep(BURST).await;
        assert!(fake.log().iter().all(|request| matches!(&**request, "subscribe" | "bt_connection" | "bt_list_threads")), "nothing else before the panel opens");

        client.service.send(Command::Refresh);
        client.service.send(Command::Open("tel:+1".into()));
        assert_eq!(bodies(&client.until("texts", |state| !bodies(state).is_empty() && !state.contacts.is_empty()).await), ["Hello"]);
        sleep(3 * BURST).await;
        let count = |log: &[String], what: &str| log.iter().filter(|request| request.starts_with(what)).count();
        let log = fake.log();
        assert_eq!(count(&log, "bt_mark_read tel:+1"), 1, "a text that stays unread is not marked again and again: {log:?}");

        fake.texts.lock().unwrap().push(json!({ "handle": "2", "body": "Are you there?", "timestamp": Timestamp::now().as_second(), "read": false }));
        for _ in 0..20 { fake.tell(json!({ "command": "bt_message" })); }
        client.until("a new text", |state| bodies(state).len() == 2).await;
        sleep(3 * BURST).await;
        let log = fake.log();
        assert_eq!((count(&log, "bt_list_messages"), count(&log, "bt_mark_read")), (2, 1), "one for the burst, one for the mark: {log:?}");

        client.service.send(Command::Close);
        client.until("closed", |state| state.open.is_none()).await;
        fake.tell(json!({ "command": "bt_message" }));
        sleep(2 * BURST).await;
        assert_eq!(fake.log(), ["bt_list_threads"]);
        fake.tell(json!({ "command": "bt_connection_changed", "classic_connected": true, "map_open": false }));
        client.until("offline", |state| state.reach == Reach::Offline).await;

        daemon.abort();
        assert!(client.until("away", |state| state.reach == Reach::Away).await.threads.is_some(), "the saved ones stay");
        let _daemon = fake.start();
        client.until("back", |state| state.reach == Reach::Online).await;
        let _ = std::fs::remove_file(&fake.socket);
    }

    #[tokio::test]
    async fn replies_go_out_once_and_in_order() {
        let fake = Fake::new("send");
        let daemon = fake.start();
        let mut client = Client::new(&fake);
        client.service.send(Command::Open("tel:+1".into()));
        client.until("texts", |state| state.reach == Reach::Online && !bodies(state).is_empty()).await;
        let sent = |fake: &Fake| fake.log().iter().filter_map(|request| Some(request.strip_prefix("bt_send_message tel:+1 ")?.to_owned())).collect::<Vec<_>>();

        for body in ["one", "two", " \n", "ok", "ok"] { client.send(body); }
        assert_eq!(client.until("on the way", |state| state.outgoing.len() == 4).await.outgoing[0].body, "one");
        let state = client.until("delivered", |state| state.outgoing.is_empty() && bodies(state).len() == 5).await;
        assert_eq!(bodies(&state)[1..], ["one", "two", "ok", "ok"]);
        assert_eq!(sent(&fake), ["one", "two", "ok", "ok"]);

        *fake.takes.lock().unwrap() = Some(false);
        client.send("ok");
        let failed = client.until("refused", |state| state.outgoing.iter().any(|reply| reply.failed)).await.outgoing;
        sleep(2 * BURST).await;
        assert_eq!(client.until("still there", |_| true).await.outgoing, failed, "an earlier \"ok\" is not this one");
        *fake.takes.lock().unwrap() = None;
        client.service.send(Command::Retry(failed[0].id));
        client.service.send(Command::Retry(failed[0].id));
        client.until("trying", |state| !state.outgoing[0].failed).await;
        client.until("no answer", |state| state.outgoing[0].failed).await;
        assert_eq!(sent(&fake), ["ok", "ok"], "one more for one Retry, nothing for the silence");

        fake.texts.lock().unwrap().push(json!({ "handle": "local-9", "body": "ok", "timestamp": Timestamp::now().as_second(), "outgoing": true }));
        fake.tell(json!({ "command": "bt_message" }));
        client.until("it was delivered after all", |state| state.outgoing.is_empty()).await;

        client.send("cut off");
        client.until("trying", |state| !state.outgoing.is_empty()).await;
        while !sent(&fake).contains(&"cut off".to_owned()) { sleep(Duration::from_millis(10)).await; }
        daemon.abort();
        client.until("failed", |state| state.reach == Reach::Away && state.outgoing[0].failed).await;
        let _daemon = fake.start();
        client.until("back", |state| state.reach == Reach::Online).await;
        sleep(2 * BURST).await;
        assert_eq!(sent(&fake), Vec::<String>::new(), "a reconnect sends nothing");
        let _ = std::fs::remove_file(&fake.socket);
    }
}
