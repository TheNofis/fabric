use super::*;
use crate::testing::{Bench, bench, shot};
use iced_test::{selector::id, simulator};
use shell_core::services::{auth, keyboard::Keyboard};
use tokio::sync::mpsc::UnboundedReceiver;

struct Harness {
    auth: Auth,
    bench: Bench,
    commands: UnboundedReceiver<Command>,
}

fn harness() -> Harness {
    let mut bench = bench();
    let (service, commands) = auth::mock();
    bench.services.auth = service;
    Harness { auth: Auth::default(), bench, commands }
}

fn password() -> Prompt {
    Prompt {
        id: 1, title: "Authentication required".into(), message: "Authentication is needed to run `/usr/bin/gparted' as the super user".into(),
        label: "Password for anna".into(), password: true, accept: "Authenticate".into(), cancel: "Cancel".into(), ..Prompt::default()
    }
}

impl Harness {
    /// The service has news; the page opens and closes as the application would do it.
    fn news(&mut self, prompt: Option<Prompt>) -> Vec<Action> {
        let news = Some(auth::Auth(prompt));
        self.bench.world.auth = news.clone();
        let actions = self.auth.changed(&Update::Auth(news), self.bench.cx()).actions;
        for action in &actions {
            self.bench.open.dialog = matches!(action, Action::Open(Page::Auth));
        }
        actions
    }

    fn act(&mut self, act: impl FnOnce(&mut iced_test::Simulator<'_, Message>)) {
        let mut ui = simulator(self.auth.view(self.bench.cx()));
        act(&mut ui);
        for message in ui.into_messages().collect::<Vec<_>>() {
            let _ = self.auth.update(message, self.bench.cx());
        }
    }

    fn write(&mut self, field: &'static str, text: &str) {
        self.act(|ui| {
            ui.click(id(field)).unwrap();
            ui.typewrite(text);
        });
    }

    fn enter(&mut self, field: &'static str) {
        self.act(|ui| {
            ui.click(id(field)).unwrap();
            ui.tap_key(Named::Enter);
        });
    }

    fn sent(&mut self) -> Option<Command> {
        self.commands.try_recv().ok()
    }
}

fn answer(id: u64, secret: &str, choice: bool) -> Option<Command> {
    Some(Command::Answer { id, secret: Secret::new(secret.into()), choice })
}

#[test]
fn a_password_and_another_try() {
    let mut h = harness();
    assert_eq!(h.news(Some(password())), [Action::Open(Page::Auth)]);
    h.enter(FIELD);
    h.act(|ui| { ui.click("Authenticate").unwrap(); });
    assert_eq!(h.sent(), None, "nothing to send yet");
    h.write(FIELD, "w");
    assert!(!format!("{:?}", Message::Password(h.auth.password.clone())).contains("\"w\""));
    h.enter(FIELD);
    assert_eq!(h.sent(), answer(1, "w", false));
    assert_eq!(h.auth.password, Secret::default(), "it does not stay in the field");

    h.news(Some(Prompt { busy: true, ..password() }));
    h.act(|ui| { ui.find("Checking…").unwrap(); });
    h.write(FIELD, "x");
    h.enter(FIELD);
    assert_eq!((h.sent(), &h.auth.password), (None, &Secret::default()));

    h.news(Some(Prompt { id: 2, error: Some("Wrong password".into()), ..password() }));
    h.act(|ui| { ui.find("Wrong password").unwrap(); });
    h.write(FIELD, "r");
    h.act(|ui| { ui.click("Authenticate").unwrap(); });
    assert_eq!(h.sent(), answer(2, "r", false));
    h.write(FIELD, "half");
    assert_eq!(h.news(None), [Action::Close]);
    assert_eq!(h.auth.password, Secret::default());
    assert_eq!(h.news(None), [], "somebody else's page is not closed");
}

#[test]
fn esc_and_cancel_ask_the_service() {
    let mut h = harness();
    assert!(h.auth.key(&Key::Named(Named::Escape), Modifiers::empty(), h.bench.cx()).is_none(), "no question: the application closes the page");
    h.news(Some(Prompt { busy: true, ..password() }));
    let effect = h.auth.key(&Key::Named(Named::Escape), Modifiers::empty(), h.bench.cx()).unwrap();
    assert!(effect.actions.is_empty());
    assert_eq!(h.sent(), Some(Command::Cancel(1)));
    h.act(|ui| { ui.click("Cancel").unwrap(); });
    assert_eq!(h.sent(), Some(Command::Cancel(1)));
    assert!(h.auth.key(&Key::Named(Named::Enter), Modifiers::empty(), h.bench.cx()).is_none());
}

fn new_keyring() -> Prompt {
    Prompt {
        title: "Choose password for new keyring".into(), message: "An application wants to create a new keyring called “Default”. Choose the password you want to use for it.".into(),
        label: "New keyring password".into(), repeat: true, choice: Some(("Unlock this keyring when I log in".into(), false)), accept: "Create".into(), ..password()
    }
}

#[test]
fn a_new_password_is_typed_twice() {
    let mut h = harness();
    h.news(Some(new_keyring()));
    h.write(FIELD, "a");
    h.enter(FIELD);
    assert_eq!(h.sent(), None, "goes on to the second field");
    assert!(!h.auth.mismatch);
    h.write(REPEAT, "b");
    h.enter(REPEAT);
    assert!(h.auth.mismatch && h.sent().is_none());
    h.act(|ui| { ui.find("Passwords do not match").unwrap(); });
    h.auth.repeat = Secret::default();
    h.write(REPEAT, "a");
    assert!(!h.auth.mismatch);
    h.act(|ui| { ui.click("Unlock this keyring when I log in").unwrap(); });
    h.enter(REPEAT);
    assert_eq!(h.sent(), answer(1, "a", true));
}

fn host() -> Prompt {
    Prompt {
        title: "SSH".into(), label: String::new(), password: false, accept: "Allow".into(), cancel: "Deny".into(),
        message: "The authenticity of host 'example.org (203.0.113.7)' can't be established.\nED25519 key fingerprint is SHA256:Qm9yaW5nVGVzdEtleUZpbmdlcnByaW50MDEyMzQ1Njc4OWFi.\nThis key is not known by any other names.\nAre you sure you want to continue connecting (yes/no/[fingerprint])?".into(),
        ..password()
    }
}

#[test]
fn yes_or_no_and_an_empty_code() {
    let mut h = harness();
    h.news(Some(host()));
    h.act(|ui| { ui.click("Allow").unwrap(); });
    assert_eq!(h.sent(), answer(1, "", false));
    h.news(Some(Prompt { id: 2, echo: true, label: "Insert your key, then press Enter".into(), ..password() }));
    h.enter(FIELD);
    assert_eq!(h.sent(), answer(2, "", false));
}

#[test]
fn shots() {
    let mut h = harness();
    let mut draw = |name: &str, height: f32, prompt: Prompt, typed: (&str, &str), change: fn(&mut Harness)| {
        h.news(None);
        h.news(Some(prompt));
        (h.auth.password, h.auth.repeat) = (Secret::new(typed.0.into()), Secret::new(typed.1.into()));
        change(&mut h);
        shot(&format!("auth-{name}"), (432.0, height), h.auth.view(h.bench.cx()));
        h.bench.world.keyboard = Some(Keyboard { caps: false });
    };
    draw("password", 284.0, password(), ("correct horse", ""), |_| {});
    draw("empty", 284.0, password(), ("", ""), |_| {});
    draw("caps", 284.0, password(), ("Secret", ""), |h| {
        h.bench.world.keyboard = Some(Keyboard { caps: true });
        h.auth.revealed = true;
    });
    draw("wrong", 284.0, Prompt { error: Some("Wrong password".into()), ..password() }, ("", ""), |_| {});
    draw("busy", 284.0, Prompt { busy: true, ..password() }, ("", ""), |_| {});
    draw("finger", 220.0, Prompt { busy: true, password: false, label: String::new(), error: Some("Place your finger on the reader".into()), ..password() }, ("", ""), |_| {});
    draw("mismatch", 420.0, new_keyring(), ("correct horse", "correct hose"), |h| (h.auth.mismatch, h.auth.choice) = (true, true));
    draw("host", 330.0, host(), ("", ""), |_| {});
}
