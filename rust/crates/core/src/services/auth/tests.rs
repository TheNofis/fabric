//! The three agents on a bus of the test's own, with made-up passwords: nothing here reaches the desktop's buses.

use super::{exchange::Exchange, *};
use std::{collections::HashMap, process::{Child, Stdio}, time::Duration};
use tokio::{sync::{mpsc::{UnboundedSender, unbounded_channel}, watch}, task::JoinHandle, time::timeout};
use zbus::{Error, Message, zvariant::{OwnedValue, Value}};

struct Bus(Child, String);

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Bus {
    fn new() -> Self {
        let mut daemon = std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().unwrap();
        let mut address = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(daemon.stdout.take().unwrap()), &mut address).unwrap();
        Self(daemon, address.trim().to_owned())
    }

    fn builder(&self) -> zbus::Result<Builder<'static>> {
        Builder::address(self.1.as_str())
    }

    async fn connect(&self) -> Connection {
        self.builder().unwrap().build().await.unwrap()
    }
}

/// The user in front of the screen.
struct User(Service<Auth, Command>, watch::Receiver<Option<Auth>>);

fn user() -> (User, Desk) {
    let (service, publisher, commands) = channel();
    let state = service.watch();
    (User(service, state), Desk::new(publisher, commands))
}

impl User {
    async fn sees(&mut self, what: &str, ready: impl Fn(&Prompt) -> bool) -> Prompt {
        let found = timeout(Duration::from_secs(10), self.1.wait_for(|auth| auth.as_ref().and_then(|auth| auth.0.as_ref()).is_some_and(&ready))).await;
        found.unwrap_or_else(|_| panic!("never seen: {what}")).unwrap().clone().unwrap().0.unwrap()
    }

    async fn asked(&mut self, what: &str) -> Prompt {
        self.sees(what, |prompt| !prompt.busy).await
    }

    async fn sees_nothing(&mut self) {
        timeout(Duration::from_secs(10), self.1.wait_for(|auth| *auth == Some(Auth(None)))).await.expect("the dialog stays").unwrap();
    }

    fn answer(&self, id: u64, secret: &str, choice: bool) {
        self.0.send(Command::Answer { id, secret: Secret::new(secret.into()), choice });
    }
}

async fn done<T>(task: JoinHandle<T>) -> T {
    timeout(Duration::from_secs(10), task).await.expect("no reply").unwrap()
}

fn error_name(result: zbus::Result<Message>) -> String {
    match result {
        Err(Error::MethodError(name, ..)) => name.to_string(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_secret_is_never_printed() {
    let command = Command::Answer { id: 1, secret: Secret::new("hunter2".into()), choice: false };
    assert!(!format!("{command:?}").contains("hunter2"));
}

#[tokio::test]
async fn questions_wait_for_each_other() {
    let (mut user, desk) = user();
    let ask = |title: &'static str| {
        let desk = desk.clone();
        tokio::spawn(async move { desk.turn().await.ask(Prompt { title: title.into(), ..Prompt::default() }).await.map(|(secret, _)| secret.expose().to_owned()) })
    };
    let first = ask("first");
    let one = user.asked("first").await;
    let (second, third) = (ask("second"), ask("third"));
    tokio::task::yield_now().await;
    second.abort(); // its caller left while it waited
    user.answer(one.id - 1, "late", false);
    user.0.send(Command::Cancel(one.id - 1));
    user.answer(one.id, "a", false);
    assert_eq!(done(first).await.as_deref(), Some("a"));
    let three = user.sees("third", |prompt| prompt.title == "third").await;
    user.answer(one.id, "again", false);
    assert!(timeout(Duration::from_millis(50), user.1.wait_for(|auth| auth.as_ref().unwrap().0.as_ref() != Some(&three))).await.is_err());
    third.abort(); // its caller left while it was on the screen
    user.sees_nothing().await;
}

/// polkitd: takes one agent at a time.
struct Authority(UnboundedSender<(String, String)>, bool);

#[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
impl Authority {
    fn register_authentication_agent(&mut self, subject: (String, HashMap<String, OwnedValue>), _locale: &str, path: &str, #[zbus(header)] header: zbus::message::Header<'_>) -> zbus::fdo::Result<()> {
        if self.1 {
            return Err(zbus::fdo::Error::Failed("An authentication agent already exists for the given subject".into()));
        }
        assert_eq!((subject.0.as_str(), String::try_from(subject.1["session-id"].try_clone().unwrap()).unwrap().as_str()), ("unix-session", "c7"));
        self.0.send((header.sender().unwrap().to_string(), path.to_owned())).unwrap();
        Ok(())
    }

    #[zbus(signal)]
    async fn changed(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;
}

struct Login;

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl Login {
    #[zbus(property)]
    fn id(&self) -> &str {
        "c7"
    }
}

const AUTHORITY: &str = "/org/freedesktop/PolicyKit1/Authority";

#[tokio::test]
async fn polkit_agent() {
    let bus = Bus::new();
    let (registered, mut registrations) = unbounded_channel();
    let polkitd = async |taken| {
        bus.builder().unwrap().serve_at(AUTHORITY, Authority(registered.clone(), taken)).unwrap().serve_at("/org/freedesktop/login1/session/auto", Login).unwrap()
            .name("org.freedesktop.PolicyKit1").unwrap().name("org.freedesktop.login1").unwrap().build().await.unwrap()
    };
    let daemon = polkitd(true).await;
    let (mut user, desk) = user();
    let agent = tokio::spawn(polkit::follow(bus.builder(), desk, concat!(env!("CARGO_MANIFEST_DIR"), "/src/services/auth/fake-helper.sh")));

    // another agent is running: we wait for it to leave
    let mut next = async || timeout(Duration::from_secs(10), registrations.recv()).await.expect("not registered").unwrap();
    assert!(timeout(Duration::from_millis(300), next()).await.is_err());
    assert!(!agent.is_finished());
    let authority = daemon.object_server().interface::<_, Authority>(AUTHORITY).await.unwrap();
    authority.get_mut().await.1 = false;
    Authority::changed(authority.signal_emitter()).await.unwrap();
    next().await;
    // polkitd starts anew
    drop(authority);
    daemon.close().await.unwrap();
    let daemon = polkitd(false).await;
    let (name, path) = next().await;

    let begin = |cookie: &'static str, uids: &'static [u32]| {
        let (daemon, name, path) = (daemon.clone(), name.clone(), path.clone());
        tokio::spawn(async move {
            let identities: Vec<_> = uids.iter().map(|uid| ("unix-user", HashMap::from([("uid", Value::U32(*uid))]))).collect();
            let body = ("org.example.run", "Run a program", "", HashMap::<&str, &str>::new(), cookie, identities);
            daemon.call_method(Some(name.as_str()), path.as_str(), Some("org.freedesktop.PolicyKit1.AuthenticationAgent"), "BeginAuthentication", &body).await
        })
    };
    let cancel = async |cookie: &str| {
        daemon.call_method(Some(name.as_str()), path.as_str(), Some("org.freedesktop.PolicyKit1.AuthenticationAgent"), "CancelAuthentication", &(cookie,)).await.unwrap();
    };
    let own: &'static [u32] = vec![0, rustix::process::getuid().as_raw()].leak();

    // wrong, then right; another request waits meanwhile
    let first = begin("c1", &[0]);
    let prompt = user.asked("c1").await;
    assert_eq!((prompt.label.as_str(), prompt.message.as_str(), prompt.password, prompt.echo, &prompt.error), ("Пароль for root", "Run a program", true, false, &None));
    let second = begin("who", own);
    user.answer(prompt.id, "wrong", false);
    let again = user.sees("wrong password", |now| now.id != prompt.id && !now.busy).await;
    assert_eq!((again.error.as_deref(), again.label.as_str()), (Some("Wrong password"), "Пароль for root"));
    user.answer(again.id, "right", false);
    done(first).await.unwrap();

    // several identities: our own user; the user gives up
    let name_of_ours = crate::process::output("id", &["-nu"]).await.unwrap();
    let prompt = user.sees("who", |prompt| prompt.echo).await;
    assert_eq!(prompt.label, format!("Code of {}", name_of_ours.trim()));
    user.0.send(Command::Cancel(prompt.id));
    assert_eq!(error_name(done(second).await), "org.freedesktop.PolicyKit1.Error.Cancelled");
    user.sees_nothing().await;

    // the requester gives up, on the screen and in the queue
    let (shown, queued) = (begin("c3", &[0]), { user.asked("c3").await; begin("c4", &[0]) });
    tokio::time::sleep(Duration::from_millis(200)).await; // the call above is only on its way
    cancel("c4").await;
    assert_eq!(error_name(done(queued).await), "org.freedesktop.PolicyKit1.Error.Cancelled");
    cancel("c3").await;
    assert_eq!(error_name(done(shown).await), "org.freedesktop.PolicyKit1.Error.Cancelled");
    user.sees_nothing().await;

    // a failure without a question does not spin
    let locked = begin("locked", &[0]);
    let prompt = user.asked("locked").await;
    assert_eq!((prompt.password, prompt.accept.as_str(), prompt.error.as_deref()), (false, "Try again", Some("The account is locked")));
    user.0.send(Command::Cancel(prompt.id));
    assert_eq!(error_name(done(locked).await), "org.freedesktop.PolicyKit1.Error.Cancelled");

    // cancelled while PAM waits for something else
    let finger = begin("finger", &[0]);
    let prompt = user.sees("finger", |prompt| prompt.busy).await;
    assert_eq!(prompt.error.as_deref(), Some("Place your finger on the reader"));
    user.0.send(Command::Cancel(prompt.id));
    assert_eq!(error_name(done(finger).await), "org.freedesktop.PolicyKit1.Error.Cancelled");

    assert_eq!(error_name(done(begin("nobody", &[])).await), "org.freedesktop.PolicyKit1.Error.Failed");

    // polkitd dies, then the bus
    let _lost = begin("c5", &[0]);
    user.asked("c5").await;
    daemon.close().await.unwrap();
    user.sees_nothing().await;
    drop(bus);
    assert!(done(agent).await.is_err());
}

/// gcr's side of a prompt.
struct Callback(UnboundedSender<(String, HashMap<String, OwnedValue>, String)>);

#[zbus::interface(name = "org.gnome.keyring.internal.Prompter.Callback")]
impl Callback {
    fn prompt_ready(&self, reply: String, changed: HashMap<String, OwnedValue>, exchange: String) {
        self.0.send((reply, changed, exchange)).unwrap();
    }

    fn prompt_done(&self) {
        self.0.send(("done".into(), HashMap::new(), String::new())).unwrap();
    }
}

const PROMPTER: &str = "org.gnome.keyring.SystemPrompter";

#[tokio::test]
async fn keyring_prompter() {
    let bus = Bus::new();
    let (mut user, desk) = user();
    let service = tokio::spawn(keyring::follow(bus.builder(), desk.clone()));
    let client = async || {
        let (ready, answers) = unbounded_channel();
        (bus.builder().unwrap().serve_at("/cb", Callback(ready)).unwrap().build().await.unwrap(), answers)
    };
    let (keyring, mut answers) = client().await;
    let call = async |from: &Connection, method: &str, question: Option<(&str, HashMap<&str, Value<'_>>, &str)>| {
        let path = zbus::zvariant::ObjectPath::from_static_str_unchecked("/cb");
        let object = "/org/gnome/keyring/Prompter";
        let interface = Some("org.gnome.keyring.internal.Prompter");
        match question {
            Some((kind, properties, exchange)) => from.call_method(Some(PROMPTER), object, interface, method, &(path, kind, properties, exchange)).await,
            None => from.call_method(Some(PROMPTER), object, interface, method, &(path,)).await,
        }
    };
    while !zbus::fdo::DBusProxy::new(&keyring).await.unwrap().name_has_owner(PROMPTER.try_into().unwrap()).await.unwrap() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    call(&keyring, "BeginPrompting", None).await.unwrap();
    assert!(call(&keyring, "BeginPrompting", None).await.is_err(), "begun already");
    let (reply, _, half) = answers.recv().await.unwrap();
    assert_eq!(reply, "");
    let mut exchange = Exchange::new().unwrap();
    assert!(exchange.receive(&half));

    // it has said nothing yet, so ssh may ask meanwhile
    let mut other = timeout(Duration::from_secs(5), desk.turn()).await.expect("a silent caller holds the desk");
    let ssh = tokio::spawn(async move { other.ask(Prompt::default()).await.is_some() });
    let prompt = user.asked("ssh").await;
    user.answer(prompt.id, "", false);
    assert!(done(ssh).await);
    user.sees_nothing().await;

    // a new keyring, with a checkbox
    let new = HashMap::from([
        ("message", "Create a keyring".into()), ("description", Value::Value(Box::new("For Firefox".into()))), ("password-new", true.into()),
        ("choice-label", "_Unlock at login".into()), ("choice-chosen", true.into()), ("continue-label", "_Create".into()),
    ]);
    assert!(call(&keyring, "PerformPrompt", Some(("password", HashMap::new(), "junk"))).await.is_err());
    let half = exchange.send(None).unwrap();
    call(&keyring, "PerformPrompt", Some(("password", new, &half))).await.unwrap();
    assert!(call(&keyring, "PerformPrompt", Some(("password", HashMap::new(), &half))).await.is_err(), "one at a time");
    let prompt = user.asked("new keyring").await;
    assert_eq!((prompt.title.as_str(), prompt.message.as_str(), prompt.accept.as_str(), prompt.repeat), ("Create a keyring", "For Firefox", "Create", true));
    assert_eq!(prompt.choice, Some(("Unlock at login".into(), true)));
    user.answer(prompt.id, "сезам", false);
    let (reply, changed, sealed) = answers.recv().await.unwrap();
    assert_eq!((reply.as_str(), exchange.open(&sealed).as_deref()), ("yes", Some("сезам")));
    let twice = |value| OwnedValue::try_from(Value::Value(Box::new(value))).unwrap();
    assert_eq!(changed, HashMap::from([("choice-chosen".into(), twice(Value::Bool(false))), ("password-strength".into(), twice(Value::I32(1)))]));

    // it asks again: the rest of the question is remembered. A second caller waits
    let (browser, mut later) = client().await;
    call(&browser, "BeginPrompting", None).await.unwrap();
    let changes = HashMap::from([("warning", "The password was incorrect".into()), ("password-new", false.into()), ("choice-label", "".into())]);
    call(&keyring, "PerformPrompt", Some(("password", changes, &half))).await.unwrap();
    let prompt = user.sees("again", |now| now.id != prompt.id && !now.busy).await;
    assert_eq!((prompt.title.as_str(), prompt.error.as_deref(), prompt.repeat, prompt.choice), ("Create a keyring", Some("The password was incorrect"), false, None));
    user.0.send(Command::Cancel(prompt.id));
    assert_eq!(answers.recv().await.unwrap().0, "no");
    user.sees_nothing().await;
    assert!(later.try_recv().is_err());
    call(&keyring, "StopPrompting", None).await.unwrap();
    assert_eq!(answers.recv().await.unwrap().0, "done");

    // the second caller's turn; it leaves with its question on the screen
    let mut exchange = Exchange::new().unwrap();
    assert!(exchange.receive(&timeout(Duration::from_secs(5), later.recv()).await.unwrap().unwrap().2));
    call(&browser, "PerformPrompt", Some(("confirm", HashMap::new(), &exchange.send(None).unwrap()))).await.unwrap();
    let prompt = user.asked("confirm").await;
    assert_eq!((prompt.password, prompt.accept.as_str()), (false, "Continue"));
    browser.close().await.unwrap();
    user.sees_nothing().await;
    drop(bus);
    assert!(done(service).await.is_err());
}

#[tokio::test]
async fn ssh_askpass() {
    let bus = Bus::new();
    let (mut user, desk) = user();
    let other = bus.connect().await;
    other.request_name("org.fabric.Askpass").await.unwrap(); // the old shell still runs
    let _service = tokio::spawn(askpass::follow(bus.builder(), desk));
    let owner = zbus::fdo::DBusProxy::new(&other).await.unwrap();
    while owner.list_queued_owners("org.fabric.Askpass".try_into().unwrap()).await.unwrap().len() < 2 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    other.release_name("org.fabric.Askpass").await.unwrap();

    let ask = async |prompt: &'static str, confirm: bool| {
        let bus = bus.connect().await;
        let task = tokio::spawn({
            let bus = bus.clone();
            async move { bus.call_method(Some("org.fabric.Askpass"), "/org/fabric/Askpass", Some("org.fabric.Askpass"), "Ask", &(prompt, confirm)).await.unwrap().body().deserialize::<(bool, String)>().unwrap() }
        });
        (bus, task)
    };
    let (_ssh, passphrase) = ask("Enter passphrase for key 'id': ", false).await;
    let prompt = user.asked("passphrase").await;
    user.answer(prompt.id, "a b ", false);
    assert_eq!(done(passphrase).await, (true, "a b ".into()));
    let (_ssh, host) = ask("Continue connecting (yes/no)? ", false).await;
    let prompt = user.sees("host", |prompt| !prompt.password).await;
    user.answer(prompt.id, "", false);
    assert_eq!(done(host).await, (true, "yes".into()));
    let (_ssh, denied) = ask("Allow use of key?", true).await;
    let prompt = user.sees("confirm", |now| now.id != prompt.id && !now.password && !now.busy).await;
    user.0.send(Command::Cancel(prompt.id));
    assert_eq!(done(denied).await, (false, String::new()));
    let (ssh, task) = ask("Enter passphrase for key 'id': ", false).await;
    user.asked("killed").await;
    task.abort();
    ssh.close().await.unwrap();
    user.sees_nothing().await;
}

/// The programs that really ask, against us, on the private bus: `cargo test -p shell-core real_clients -- --ignored`.
#[tokio::test]
#[ignore = "needs the Python shell's .venv and askpass.sh, and gcr's typelibs"]
async fn real_clients() {
    const GCR: &str = r#"
import sys, gi
gi.require_version("Gcr", sys.argv[1])
from gi.repository import Gcr
prompt = Gcr.SystemPrompt.open(10, None)
prompt.set_message("Unlock"); prompt.set_description("from gcr"); prompt.set_choice_label("_Remember")
print(prompt.password(None)); prompt.set_warning("Wrong"); print(prompt.password(None), prompt.get_choice_chosen())
prompt.set_message("Sure?"); print(int(prompt.confirm(None))); prompt.close(None)
"#;
    let shell = format!("{}/.config/fabric", std::env::var("HOME").unwrap());
    let bus = Bus::new();
    let (mut user, desk) = user();
    let _keyring = tokio::spawn(keyring::follow(bus.builder(), desk.clone()));
    let _askpass = tokio::spawn(askpass::follow(bus.builder(), desk));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let run = |program: String, args: &[&str]| {
        let mut command = tokio::process::Command::new(program);
        let child = command.args(args).env("DBUS_SESSION_BUS_ADDRESS", &bus.1).kill_on_drop(true).output();
        tokio::spawn(child)
    };
    for version in ["3", "4"] {
        let client = run(format!("{shell}/.venv/bin/python"), &["-c", GCR, version]);
        let first = user.asked("gcr").await;
        assert_eq!((first.title.as_str(), first.message.as_str(), first.choice.as_ref().unwrap().0.as_str()), ("Unlock", "from gcr", "Remember"));
        user.answer(first.id, "one ключ", false);
        let second = user.sees("gcr again", |now| now.id != first.id && !now.busy).await;
        assert_eq!(second.error.as_deref(), Some("Wrong"));
        user.answer(second.id, "two", true);
        let third = user.sees("gcr confirm", |now| !now.password && !now.busy).await;
        user.answer(third.id, "", true);
        let output = done(client).await.unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), "one ключ\ntwo True\n1\n", "{}", String::from_utf8_lossy(&output.stderr));
        user.sees_nothing().await;
    }
    let script = run(format!("{shell}/askpass.sh"), &["Enter passphrase for key 'id': "]);
    let prompt = user.asked("askpass.sh").await;
    user.answer(prompt.id, "сезам", false);
    let output = done(script).await.unwrap();
    assert_eq!((output.status.success(), String::from_utf8_lossy(&output.stdout).as_ref()), (true, "сезам\n"));
}
