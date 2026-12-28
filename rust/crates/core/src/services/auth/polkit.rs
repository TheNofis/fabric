//! The authentication agent of this login session: answers pkexec, systemctl, GParted…
//!
//! polkitd calls BeginAuthentication and waits. The password goes to polkit's setuid helper alone, which runs PAM and
//! tells polkitd the result itself: our reply only ends the request.

use super::{Desk, Prompt, Turn, closed, gone};
use crate::process::{converse, output};
use futures_util::StreamExt;
use std::{collections::HashMap, sync::Mutex};
use tokio::{io::{AsyncBufReadExt, AsyncWriteExt, BufReader}, sync::oneshot};
use zbus::{Connection, Proxy, connection::Builder, message::Header, zvariant::{OwnedValue, Value}};
use zeroize::Zeroizing;

// shortcut: polkit 128 prefers the socket /run/polkit/agent-helper.socket where systemd offers one, and falls back to
// this program; talk to the socket too when a system without the setuid bit comes up
pub(super) const HELPER: &str = "/usr/lib/polkit-1/polkit-agent-helper-1";
const PATH: &str = "/org/fabric/PolicyKit1/AuthenticationAgent";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1";

pub(super) async fn follow(builder: zbus::Result<Builder<'static>>, desk: Desk, helper: &'static str) -> zbus::Result<()> {
    let bus = builder?.serve_at(PATH, Agent { desk, helper, running: Mutex::default() })?.build().await?;
    // "auto": the session we are in, or the user's one on the screen when a service manager started us. polkitd looks the same way
    let session = Proxy::new(&bus, "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session").await?;
    let session: String = session.get_property("Id").await?;
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().filter_map(|name| std::env::var(name).ok()).find(|value| !value.is_empty());
    let locale = locale.as_deref().unwrap_or("C");

    let authority = Proxy::new(&bus, AUTHORITY, "/org/freedesktop/PolicyKit1/Authority", "org.freedesktop.PolicyKit1.Authority").await?;
    let mut changes = authority.receive_signal("Changed").await?;
    let mut owners = authority.receive_owner_changed().await?;
    loop {
        let subject = ("unix-session", HashMap::from([("session-id", Value::from(session.as_str()))]));
        let registered = match authority.call_method("RegisterAuthenticationAgent", &(subject, locale, PATH)).await {
            Ok(_) => true,
            Err(zbus::Error::MethodError(_, Some(text), _)) if text.contains("already exists") => false,
            Err(error) => return Err(error),
        };
        // again when polkitd starts anew, or when the other agent may have left
        loop {
            tokio::select! {
                owner = owners.next() => if owner.ok_or_else(closed)?.is_some() { break },
                change = changes.next() => { change.ok_or_else(closed)?; if !registered { break } }
            }
        }
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum Error {
    #[zbus(error)]
    ZBus(zbus::Error),
    Failed(String),
    Cancelled(String),
}

struct Agent {
    desk: Desk,
    helper: &'static str,
    /// By cookie. Dropping the sender ends the authentication.
    running: Mutex<HashMap<String, oneshot::Sender<()>>>,
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Agent {
    #[allow(clippy::too_many_arguments)]
    async fn begin_authentication(
        &self, _action_id: &str, message: &str, _icon_name: &str, _details: HashMap<String, String>, cookie: &str,
        identities: Vec<(String, HashMap<String, OwnedValue>)>, #[zbus(header)] header: Header<'_>, #[zbus(connection)] bus: &Connection,
    ) -> Result<(), Error> {
        let caller = header.sender().ok_or_else(|| Error::Failed("no sender".into()))?;
        let uid = pick(&identities, rustix::process::getuid().as_raw()).ok_or_else(|| Error::Failed("No user to authenticate as".into()))?;
        let (running, cancelled) = oneshot::channel();
        self.running.lock().unwrap_or_else(|broken| broken.into_inner()).insert(cookie.to_owned(), running);
        let gained = tokio::select! {
            _ = cancelled => return Err(dismissed()),
            () = gone(bus, caller) => Err(dismissed()),
            gained = authenticate(&self.desk, self.helper, uid, message, cookie) => gained,
        };
        self.running.lock().unwrap_or_else(|broken| broken.into_inner()).remove(cookie);
        gained
    }

    /// The requester went away.
    fn cancel_authentication(&self, cookie: &str) {
        self.running.lock().unwrap_or_else(|broken| broken.into_inner()).remove(cookie);
    }
}

fn dismissed() -> Error {
    Error::Cancelled("Authentication dismissed".into())
}

/// Our own user when polkit accepts it (an administrator), otherwise the first one offered (root).
/// polkitd names the members of a group one by one, and the helper takes only users.
fn pick(identities: &[(String, HashMap<String, OwnedValue>)], own: u32) -> Option<u32> {
    let mut users = identities.iter().filter(|(kind, _)| kind == "unix-user").filter_map(|(_, details)| u32::try_from(details.get("uid")?).ok());
    let first = users.next()?;
    Some(if users.any(|uid| uid == own) { own } else { first })
}

enum Outcome {
    Gained,
    Dismissed,
    /// `asked`: the user was asked for something, so another try makes sense at once.
    Failed { asked: bool, why: String },
}

/// Until the user gets it right or gives up.
async fn authenticate(desk: &Desk, helper: &str, uid: u32, message: &str, cookie: &str) -> Result<(), Error> {
    let name = output("id", &["-nu", "--", &uid.to_string()]).await.map_err(Error::Failed)?;
    let name = name.trim();
    let mut turn = desk.turn().await;
    let mut prompt = Prompt { title: "Authentication required".into(), message: message.into(), accept: "Authenticate".into(), cancel: "Cancel".into(), ..Prompt::default() };
    loop {
        match attempt(&mut turn, helper, name, cookie, &prompt).await {
            Outcome::Gained => return Ok(()),
            Outcome::Dismissed => return Err(dismissed()),
            Outcome::Failed { asked, why } => {
                prompt.error = Some(why);
                // a locked account, a broken helper: it would fail again and again without a word
                if !asked && turn.ask(Prompt { accept: "Try again".into(), ..prompt.clone() }).await.is_none() {
                    return Err(dismissed());
                }
            }
        }
    }
}

/// One run of the helper. It gets the cookie on stdin (its arguments are visible to everyone), then a line for every PAM question.
async fn attempt(turn: &mut Turn, helper: &str, name: &str, cookie: &str, prompt: &Prompt) -> Outcome {
    let mut asked = false;
    let mut said = None;
    let failed = |asked, why: Option<String>, otherwise: &str| Outcome::Failed { asked, why: why.unwrap_or_else(|| otherwise.into()) };
    let mut child = match converse(helper, &[name]) {
        Ok(child) => child,
        Err(error) => return failed(false, Some(error), ""),
    };
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { return failed(false, None, "No way to talk to polkit's helper") };
    let mut lines = BufReader::new(stdout).lines();
    // a failed write shows as the end of the output
    let _ = stdin.write_all(format!("{cookie}\n").as_bytes()).await;
    loop {
        let line = tokio::select! {
            line = lines.next_line() => line,
            () = turn.cancelled() => return Outcome::Dismissed,
        };
        let Ok(Some(line)) = line else { return failed(asked, said, "Authentication failed") };
        let line = unescape(&line);
        let (kind, text) = line.split_once(' ').unwrap_or((&line, ""));
        match kind {
            "PAM_PROMPT_ECHO_OFF" | "PAM_PROMPT_ECHO_ON" => {
                let text = text.trim();
                let label = text.strip_suffix(':').map_or_else(|| text.to_owned(), |what| format!("{what} for {name}"));
                let error = said.take().or_else(|| prompt.error.clone().filter(|_| !asked));
                asked = true;
                let Some((secret, _)) = turn.ask(Prompt { label, password: true, echo: kind.ends_with("ON"), error, ..prompt.clone() }).await else {
                    return Outcome::Dismissed;
                };
                let answer = Zeroizing::new([secret.expose().as_bytes(), b"\n"].concat());
                let _ = stdin.write_all(&answer).await;
            }
            "PAM_ERROR_MSG" | "PAM_TEXT_INFO" => {
                said = Some(text.trim().to_owned());
                turn.tell(Prompt { error: said.clone(), ..prompt.clone() });
            }
            "SUCCESS" => return Outcome::Gained,
            "FAILURE" => return failed(asked, said, if asked { "Wrong password" } else { "Authentication failed" }),
            _ => return failed(asked, said, "Authentication failed"),
        }
    }
}

/// g_strcompress: the helper sends everything but printable ASCII as "\n" or "\303".
fn unescape(line: &str) -> String {
    let (mut bytes, mut out) = (line.bytes().peekable(), Vec::with_capacity(line.len()));
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        out.push(match bytes.next() {
            Some(first @ b'0'..=b'7') => {
                let mut code = u32::from(first - b'0');
                for _ in 0..2 {
                    let Some(digit) = bytes.next_if(|byte| (b'0'..=b'7').contains(byte)) else { break };
                    code = code * 8 + u32::from(digit - b'0');
                }
                code as u8
            }
            Some(b'b') => 8,
            Some(b'f') => 12,
            Some(b'n') => b'\n',
            Some(b'r') => b'\r',
            Some(b't') => b'\t',
            Some(b'v') => 11,
            Some(other) => other,
            None => break,
        });
    }
    String::from_utf8_lossy(&out).into_owned()
}
