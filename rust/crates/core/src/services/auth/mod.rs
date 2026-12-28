//! Password questions of the system, one at a time: polkit, gnome-keyring, ssh.

mod askpass;
mod exchange;
mod keyring;
mod polkit;

use super::fixed;
use crate::service::{Publisher, Service, channel, supervise};
use futures_util::StreamExt;
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard, mpsc::UnboundedReceiver};
use zbus::{Connection, connection::Builder, fdo::{DBusProxy, RequestNameFlags}, object_server::Interface};
use zeroize::Zeroizing;

/// A password. Not printed, wiped when dropped.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Prompt {
    /// Every question has its own; an answer to an older one is ignored.
    pub id: u64,
    /// "Authentication required", "Unlock keyring", "SSH".
    pub title: String,
    pub message: String,
    /// "Password for anna"; empty when the message says it all.
    pub label: String,
    /// Asks for a password (twice when `repeat`), otherwise yes or no.
    pub password: bool,
    pub repeat: bool,
    /// What is typed is no secret (a one-time code, "press Enter"): shown, and may be empty.
    pub echo: bool,
    /// A checkbox: its label and state ("Unlock when I log in").
    pub choice: Option<(String, bool)>,
    pub accept: String,
    pub cancel: String,
    /// "Wrong password". While busy: what to do meanwhile ("Place your finger on the reader").
    pub error: Option<String>,
    /// The answer is being checked.
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Auth(pub Option<Prompt>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Answer { id: u64, secret: Secret, choice: bool },
    Cancel(u64),
}

pub fn live() -> Service<Auth, Command> {
    let (service, publisher, commands) = channel();
    let desk = Desk::new(publisher, commands);
    let (keyring, askpass) = (desk.clone(), desk.clone());
    tokio::spawn(supervise("polkit agent", move || polkit::follow(Builder::system(), desk.clone(), polkit::HELPER)));
    tokio::spawn(supervise("keyring prompter", move || keyring::follow(Builder::session(), keyring.clone())));
    tokio::spawn(supervise("askpass", move || askpass::follow(Builder::session(), askpass.clone())));
    service
}

/// Nothing is asked: tests make their own `Prompt`.
pub fn mock() -> (Service<Auth, Command>, UnboundedReceiver<Command>) {
    fixed(Some(Auth(None)))
}

/// Where the questions queue up.
#[derive(Clone)]
struct Desk(Arc<Mutex<Asker>>);

struct Asker {
    publisher: Publisher<Auth>,
    commands: UnboundedReceiver<Command>,
    /// The id of the question on the screen, or of the last one.
    id: u64,
}

impl Desk {
    fn new(publisher: Publisher<Auth>, commands: UnboundedReceiver<Command>) -> Self {
        publisher.set(Auth(None));
        Self(Arc::new(Mutex::new(Asker { publisher, commands, id: 0 })))
    }

    /// In the order of the calls. Dropping the future leaves the queue.
    async fn turn(&self) -> Turn {
        let mut asker = self.0.clone().lock_owned().await;
        asker.id += 1;
        Turn(asker)
    }
}

/// The right to ask. The question leaves the screen with it, also when the asking task is dropped halfway.
struct Turn(OwnedMutexGuard<Asker>);

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.publisher.set(Auth(None));
    }
}

impl Turn {
    /// The secret and the checkbox, or `None` when cancelled. An answered question stays, busy, until the next one or the end of the turn.
    async fn ask(&mut self, question: Prompt) -> Option<(Secret, bool)> {
        let Asker { publisher, commands, id } = &mut *self.0;
        *id += 1;
        let mut prompt = Prompt { id: *id, busy: false, ..question };
        publisher.set(Auth(Some(prompt.clone())));
        // shortcut: an answer sent just as its question went away waits here, unwiped, for the next question
        while let Some(command) = commands.recv().await {
            match command {
                Command::Answer { id, secret, choice } if id == prompt.id => {
                    (prompt.error, prompt.busy) = (None, true);
                    publisher.set(Auth(Some(prompt)));
                    return Some((secret, choice));
                }
                Command::Cancel(id) if id == prompt.id => break,
                _ => {} // to an older question
            }
        }
        publisher.set(Auth(None));
        None
    }

    /// Shows a question that waits for something else than the keyboard.
    fn tell(&self, notice: Prompt) {
        self.0.publisher.set(Auth(Some(Prompt { id: self.0.id, busy: true, ..notice })));
    }

    /// Ends when the user cancels while the answer is being checked.
    async fn cancelled(&mut self) {
        let id = self.0.id;
        while self.0.commands.recv().await.is_some_and(|command| command != Command::Cancel(id)) {}
    }
}

/// Ends when a caller has left the bus, or when the bus is gone: nobody waits for the answer any more.
async fn gone(bus: &Connection, caller: &str) {
    let left = async {
        let proxy = DBusProxy::new(bus).await?;
        let mut changes = proxy.receive_name_owner_changed_with_args(&[(0, caller)]).await?;
        if proxy.name_has_owner(caller.try_into()?).await? {
            changes.next().await; // a unique name is never given twice
        }
        zbus::Result::Ok(())
    };
    let _ = left.await;
}

/// Offers an object under a well-known name until the bus goes away. While the name is taken we stand in its queue.
async fn serve(builder: zbus::Result<Builder<'static>>, path: &'static str, object: impl Interface, name: &'static str, flags: &[RequestNameFlags]) -> zbus::Result<()> {
    let bus = builder?.serve_at(path, object)?.build().await?;
    match bus.request_name_with_flags(name, flags.iter().copied().collect()).await {
        Ok(_) | Err(zbus::Error::NameTaken) => {}
        Err(error) => return Err(error),
    }
    bus.closed().await;
    Err(closed())
}

fn closed() -> zbus::Error {
    zbus::Error::Failure("the bus closed the connection".into())
}

#[cfg(test)]
mod tests;
