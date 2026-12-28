//! `fabric-shell msg <action>`: the hotkeys' way into the running shell, over D-Bus. The name on the bus also
//! keeps the shell single.

use crate::feature::Page;
use shell_core::services::auth::Secret;
use tokio::sync::mpsc;

pub const NAME: &str = "org.fabric.Shell";
const PATH: &str = "/org/fabric/Shell";

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Toggle(Page),
    /// Voice input.
    Voice,
    /// The volume key was pressed: the script changed the volume, we show it.
    ShowVolume,
    /// true: up.
    Brightness(bool),
}

/// What `msg` accepts.
pub const ACTIONS: [(&str, Request); 12] = [
    ("toggle-launcher", Request::Toggle(Page::Launcher)),
    ("toggle-control", Request::Toggle(Page::Control)),
    ("toggle-notifications", Request::Toggle(Page::Notifications)),
    ("toggle-calendar", Request::Toggle(Page::Calendar)),
    ("toggle-dayline", Request::Toggle(Page::Dayline)),
    ("toggle-messages", Request::Toggle(Page::Messages)),
    ("toggle-voice", Request::Voice),
    ("toggle-music", Request::Toggle(Page::Music)),
    ("toggle-sysmon", Request::Toggle(Page::Sysmon)),
    ("show-volume-osd", Request::ShowVolume),
    ("brightness-up", Request::Brightness(true)),
    ("brightness-down", Request::Brightness(false)),
];

struct Ipc(mpsc::UnboundedSender<Request>);

#[zbus::interface(name = "org.fabric.Shell")]
impl Ipc {
    fn invoke(&self, action: &str) -> zbus::fdo::Result<()> {
        let request = ACTIONS.iter().find(|(name, _)| *name == action).map(|(_, request)| request.clone());
        let _ = self.0.send(request.ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("unknown action: {action}")))?);
        Ok(())
    }
}

/// Fails with `NameTaken` when a shell is already running. The connection must be kept.
pub async fn serve(requests: mpsc::UnboundedSender<Request>) -> zbus::Result<zbus::Connection> {
    let connection = zbus::connection::Builder::session()?.serve_at(PATH, Ipc(requests))?.build().await?;
    // no queue: the second shell must learn that it is the second
    connection.request_name_with_flags(NAME, zbus::fdo::RequestNameFlags::DoNotQueue.into()).await?;
    Ok(connection)
}

pub async fn send(action: &str) -> zbus::Result<()> {
    let connection = zbus::Connection::session().await?;
    connection.call_method(Some(NAME), PATH, Some(NAME), "Invoke", &(action,)).await?;
    Ok(())
}

/// For SSH_ASKPASS: a question of ssh, ssh-add or git in the shell's dialog. `None`: cancelled.
pub async fn ask(question: &str) -> zbus::Result<Option<Secret>> {
    let kind = std::env::var("SSH_ASKPASS_PROMPT").unwrap_or_default();
    if kind == "none" {
        return Ok(Some(Secret::default())); // a notice ("touch your key"): nothing to answer
    }
    // waits as long as the user does
    let connection = zbus::Connection::session().await?;
    let reply = connection.call_method(Some("org.fabric.Askpass"), "/org/fabric/Askpass", Some("org.fabric.Askpass"), "Ask", &(question, kind == "confirm")).await?;
    let (answered, answer): (bool, String) = reply.body().deserialize()?;
    Ok(answered.then(|| Secret::new(answer)))
}
