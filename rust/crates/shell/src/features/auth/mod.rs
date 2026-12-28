//! The password dialog: opens itself when the system asks, closes when the question is answered.

mod view;

use crate::feature::{Action, Cx, Effect, Feature, Page};
use iced::{Element, Task, keyboard::{Key, Modifiers, key::Named}, widget::operation};
use shell_core::{Update, services::auth::{Command, Prompt, Secret}};

const FIELD: &str = "auth-password";
const REPEAT: &str = "auth-repeat";
const ACCEPT: &str = "auth-accept";

/// What is typed lives here and in the messages as `Secret`, wiped on every change.
// shortcut: iced's text field keeps copies of its own (letters, shaped text) that are freed but not wiped;
// a field widget of ours would close that
#[derive(Default)]
pub struct Auth {
    /// Of the question the rest belongs to.
    id: u64,
    password: Secret,
    repeat: Secret,
    choice: bool,
    revealed: bool,
    mismatch: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    Password(Secret),
    Repeat(Secret),
    Reveal,
    Choice,
    /// Enter in the first of two fields.
    Next,
    Submit,
    Cancel,
}

fn prompt<'a>(cx: Cx<'a>) -> Option<&'a Prompt> {
    cx.world.auth.as_ref()?.0.as_ref()
}

fn focus(prompt: &Prompt) -> Task<Message> {
    operation::focus(if prompt.password { FIELD } else { ACCEPT })
}

impl Feature for Auth {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        let Some(prompt) = prompt(cx) else { return Effect::none() };
        if let Message::Cancel = message {
            cx.services.auth.send(Command::Cancel(prompt.id));
            return Effect::none(); // the dialog closes when the question is gone
        }
        if prompt.busy {
            return Effect::none();
        }
        match message {
            Message::Password(text) => (self.password, self.mismatch) = (text, false),
            Message::Repeat(text) => (self.repeat, self.mismatch) = (text, false),
            Message::Reveal => {
                self.revealed = !self.revealed;
                return Effect::task(Task::batch([operation::focus(FIELD), operation::move_cursor_to_end(FIELD)]));
            }
            Message::Choice => self.choice = !self.choice,
            Message::Next if self.repeat.expose().is_empty() => return Effect::task(operation::focus(REPEAT)),
            Message::Next | Message::Submit => return self.submit(prompt, cx),
            Message::Cancel => {}
        }
        Effect::none()
    }

    fn opened(&mut self, cx: Cx<'_>) -> Effect<Message> {
        prompt(cx).map_or_else(Effect::none, |prompt| Effect::task(focus(prompt)))
    }

    fn closed(&mut self, _cx: Cx<'_>) {
        (self.password, self.repeat) = Default::default();
    }

    fn changed(&mut self, update: &Update, cx: Cx<'_>) -> Effect<Message> {
        if !matches!(update, Update::Auth(_)) {
            return Effect::none();
        }
        let Some(prompt) = prompt(cx) else {
            *self = Self::default();
            return if cx.open.top() == Some(Page::Auth) { Action::Close.into() } else { Effect::none() };
        };
        let mut effect = Effect::from(Action::Open(Page::Auth));
        if prompt.id != self.id {
            *self = Self { id: prompt.id, choice: prompt.choice.as_ref().is_some_and(|(_, on)| *on), revealed: prompt.echo, ..Self::default() };
            effect.task = focus(prompt); // for a dialog that is open already
        }
        effect
    }

    fn key(&mut self, key: &Key, _modifiers: Modifiers, cx: Cx<'_>) -> Option<Effect<Message>> {
        prompt(cx)?;
        matches!(key, Key::Named(Named::Escape)).then(|| self.update(Message::Cancel, cx))
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        self.dialog(cx)
    }
}

impl Auth {
    /// An empty password opens nothing, but a new keyring may have none, and "press Enter" wants just that.
    fn ready(&self, prompt: &Prompt) -> bool {
        !prompt.busy && (!prompt.password || prompt.repeat || prompt.echo || !self.password.expose().is_empty())
    }

    fn submit(&mut self, prompt: &Prompt, cx: Cx<'_>) -> Effect<Message> {
        if !self.ready(prompt) {
            return Effect::none();
        }
        if prompt.repeat && self.password != self.repeat {
            self.mismatch = true;
            return Effect::task(operation::focus(REPEAT));
        }
        let secret = std::mem::take(&mut self.password);
        self.repeat = Secret::default();
        cx.services.auth.send(Command::Answer { id: prompt.id, secret, choice: self.choice });
        Effect::none()
    }
}

#[cfg(test)]
mod tests;
