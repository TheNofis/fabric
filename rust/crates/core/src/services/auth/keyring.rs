//! gnome-keyring's system prompter: the dialog that unlocks or creates a keyring (browsers, Secret Service applications).
//!
//! The protocol is gcr's (gcr/gcr-system-prompter.c):
//!   BeginPrompting(callback)                       the caller queues; at its turn we call PromptReady("", {}, exchange)
//!   PerformPrompt(callback, type, props, exchange) one question; its answer is PromptReady("yes" | "no", changed, exchange)
//!   StopPrompting(callback)                        the end, we call PromptDone()
//! Without the shell, D-Bus starts gcr-prompter instead.

use super::{Desk, Prompt, exchange::Exchange, gone, serve};
use std::{collections::HashMap, sync::{Arc, Mutex, MutexGuard}};
use tokio::{sync::oneshot, task::AbortHandle};
use zbus::{Connection, Message, connection::Builder, fdo::{self, RequestNameFlags}, message::{Flags, Header}, zvariant::{ObjectPath, OwnedValue, Value}};

const NAME: &str = "org.gnome.keyring.SystemPrompter";
const PATH: &str = "/org/gnome/keyring/Prompter";
const CALLBACK: &str = "org.gnome.keyring.internal.Prompter.Callback";

pub(super) async fn follow(builder: zbus::Result<Builder<'static>>, desk: Desk) -> zbus::Result<()> {
    // a gcr-prompter that happens to run gives the name away
    let flags = [RequestNameFlags::AllowReplacement, RequestNameFlags::ReplaceExisting];
    serve(builder, PATH, Prompter { desk, queue: Arc::default(), sessions: Arc::default() }, NAME, &flags).await
}

/// Bus name and callback path: one process may prompt several times.
type Caller = (String, String);

struct Session {
    task: AbortHandle,
    exchange: Exchange,
    /// There while we wait for a question.
    next: Option<oneshot::Sender<Question>>,
}

struct Question {
    password: bool,
    changed: HashMap<String, OwnedValue>,
}

#[derive(Clone)]
struct Prompter {
    desk: Desk,
    /// Callers take turns here and only a question takes a turn at the desk: a caller that begins and
    /// then says nothing must not hold up polkit and ssh.
    queue: Arc<tokio::sync::Mutex<()>>,
    sessions: Arc<Mutex<HashMap<Caller, Session>>>,
}

#[zbus::interface(name = "org.gnome.keyring.internal.Prompter")]
impl Prompter {
    fn begin_prompting(&self, callback: ObjectPath<'_>, #[zbus(header)] header: Header<'_>, #[zbus(connection)] bus: &Connection) -> fdo::Result<()> {
        let caller = caller(&header, &callback)?;
        let exchange = Exchange::new().map_err(|error| fdo::Error::Failed(error.to_string()))?;
        let mut sessions = self.sessions();
        if sessions.contains_key(&caller) {
            return Err(fdo::Error::Failed("Already begun prompting for this prompt callback".into()));
        }
        let (this, bus, key) = (self.clone(), bus.clone(), caller.clone());
        let task = tokio::spawn(async move {
            tokio::select! {
                () = gone(&bus, &key.0) => {}
                Err(error) = this.prompt(&bus, &key) => eprintln!("keyring prompter: {error}"),
            }
            this.sessions().remove(&key);
        });
        sessions.insert(caller, Session { task: task.abort_handle(), exchange, next: None });
        Ok(())
    }

    fn perform_prompt(&self, callback: ObjectPath<'_>, kind: &str, properties: HashMap<String, OwnedValue>, exchange: &str, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        let mut sessions = self.sessions();
        let session = sessions.get_mut(&caller(&header, &callback)?).filter(|session| session.next.is_some());
        let session = session.ok_or_else(|| fdo::Error::Failed("Not ready for a prompt from this callback".into()))?;
        if !matches!(kind, "password" | "confirm") {
            return Err(fdo::Error::InvalidArgs("Invalid type argument".into()));
        }
        if !session.exchange.receive(exchange) {
            return Err(fdo::Error::InvalidArgs("Invalid secret exchange received".into()));
        }
        if let Some(next) = session.next.take() {
            let _ = next.send(Question { password: kind == "password", changed: properties });
        }
        Ok(())
    }

    async fn stop_prompting(&self, callback: ObjectPath<'_>, #[zbus(header)] header: Header<'_>, #[zbus(connection)] bus: &Connection) -> fdo::Result<()> {
        let caller = caller(&header, &callback)?;
        let session = self.sessions().remove(&caller);
        if let Some(session) = session {
            session.task.abort(); // its question leaves the screen with it
            let done = Message::method_call(callback, "PromptDone")?.destination(caller.0)?.interface(CALLBACK)?
                .with_flags(Flags::NoReplyExpected)?.with_flags(Flags::NoAutoStart)?.build(&())?;
            bus.send(&done).await?;
        }
        Ok(())
    }
}

fn caller(header: &Header<'_>, callback: &ObjectPath<'_>) -> fdo::Result<Caller> {
    let sender = header.sender().ok_or_else(|| fdo::Error::Failed("no sender".into()))?;
    Ok((sender.to_string(), callback.to_string()))
}

impl Prompter {
    fn sessions(&self) -> MutexGuard<'_, HashMap<Caller, Session>> {
        self.sessions.lock().unwrap_or_else(|broken| broken.into_inner())
    }

    /// The questions of one caller, one after another; ends only with an error, or dropped.
    async fn prompt(&self, bus: &Connection, caller: &Caller) -> zbus::Result<()> {
        let _first = self.queue.lock().await;
        let mut turn = None;
        let mut properties = HashMap::new();
        let mut next = self.ready(bus, caller, "", None, HashMap::new()).await?;
        loop {
            // the answered question stays, busy, until the next one (wrong password) or the end
            let question = match &mut turn {
                None => (&mut next).await,
                Some(asking) => tokio::select! {
                    question = &mut next => question,
                    () = super::Turn::cancelled(asking) => {
                        turn = None;
                        (&mut next).await
                    }
                },
            };
            let Question { password, changed } = question.map_err(|_| zbus::Error::Failure("the prompt was stopped".into()))?;
            properties.extend(changed); // only what changed since the last question
            let asking = match &mut turn {
                Some(asking) => asking,
                None => turn.insert(self.desk.turn().await),
            };
            let prompt = describe(&properties, password);
            let (new, choice) = (prompt.repeat, prompt.choice.is_some());
            next = match asking.ask(prompt).await {
                Some((secret, chosen)) => {
                    // gcr wraps the values twice
                    let twice = |value| Value::Value(Box::new(value));
                    let mut changed = HashMap::new();
                    if choice {
                        changed.insert("choice-chosen", twice(Value::Bool(chosen)));
                    }
                    if new {
                        changed.insert("password-strength", twice(Value::I32(i32::from(!secret.expose().is_empty()))));
                    }
                    self.ready(bus, caller, "yes", password.then(|| secret.expose()), changed).await?
                }
                None => {
                    turn = None;
                    self.ready(bus, caller, "no", None, HashMap::new()).await?
                }
            };
        }
    }

    /// Tells the caller our answer and that it may ask (again).
    async fn ready(&self, bus: &Connection, (name, path): &Caller, reply: &str, secret: Option<&str>, changed: HashMap<&str, Value<'_>>) -> zbus::Result<oneshot::Receiver<Question>> {
        let (sender, next) = oneshot::channel();
        let exchange = self.sessions().get_mut(&(name.clone(), path.clone())).and_then(|session| {
            session.next = Some(sender); // the question may come before the call below returns
            session.exchange.send(secret)
        });
        let exchange = exchange.ok_or_else(|| zbus::Error::Failure("no secret exchange".into()))?;
        bus.call_method(Some(name.as_str()), path.as_str(), Some(CALLBACK), "PromptReady", &(reply, changed, exchange)).await?;
        Ok(next)
    }
}

fn describe(properties: &HashMap<String, OwnedValue>, password: bool) -> Prompt {
    // gcr wraps the values it changes, and only those
    fn plain<'a>(value: &'a Value<'a>) -> &'a Value<'a> {
        if let Value::Value(inner) = value { plain(inner) } else { value }
    }
    let text = |name: &str| match properties.get(name).map(|value| plain(value)) {
        Some(Value::Str(text)) if !text.is_empty() => Some(text.to_string()),
        _ => None,
    };
    let flag = |name: &str| matches!(properties.get(name).map(|value| plain(value)), Some(Value::Bool(true)));
    let button = |name: &str| text(name).map(|label| label.replace('_', "")); // GTK's mnemonics: "_Unlock"
    let new = password && flag("password-new");
    Prompt {
        title: text("message").or_else(|| text("title")).unwrap_or_else(|| "Authentication required".into()),
        message: text("description").unwrap_or_default(),
        label: if new { "New keyring password" } else if password { "Password" } else { "" }.into(),
        password,
        repeat: new,
        choice: button("choice-label").map(|label| (label, flag("choice-chosen"))),
        accept: button("continue-label").unwrap_or_else(|| if password { "Unlock" } else { "Continue" }.into()),
        cancel: button("cancel-label").unwrap_or_else(|| "Cancel".into()),
        error: text("warning"),
        ..Prompt::default()
    }
}
