//! ssh, ssh-add and git run $SSH_ASKPASS for a passphrase or a yes/no, and that script asks us:
//! Ask(prompt, confirm) -> (ok, answer).
//!
//! ssh runs it again after a wrong passphrase ("Bad passphrase, try again for …"), so every call is a question of its own.

use super::{Desk, Prompt, gone, serve};
use zbus::{Connection, connection::Builder, fdo, message::Header};

const NAME: &str = "org.fabric.Askpass";
const PATH: &str = "/org/fabric/Askpass";

pub(super) async fn follow(builder: zbus::Result<Builder<'static>>, desk: Desk) -> zbus::Result<()> {
    serve(builder, PATH, Askpass(desk), NAME, &[]).await
}

struct Askpass(Desk);

#[zbus::interface(name = "org.fabric.Askpass")]
impl Askpass {
    /// The script wants the answer in the clear: zbus's own copy of the reply is freed, not wiped.
    async fn ask(&self, prompt: &str, confirm: bool, #[zbus(header)] header: Header<'_>, #[zbus(connection)] bus: &Connection) -> fdo::Result<(bool, String)> {
        let caller = header.sender().ok_or_else(|| fdo::Error::Failed("no sender".into()))?;
        let question = question(prompt, confirm);
        let yes = !question.password;
        let answer = tokio::select! {
            () = gone(bus, caller) => None,
            answer = async { self.0.turn().await.ask(question).await } => answer,
        };
        Ok(match answer {
            Some(_) if yes => (true, "yes".into()),
            Some((secret, _)) => (true, secret.expose().to_owned()),
            None => (false, String::new()),
        })
    }
}

fn question(text: &str, confirm: bool) -> Prompt {
    let text = text.trim();
    // ssh-add -c says so by the environment, for an unknown host ssh only wants the word typed
    let yes = confirm || text.contains("(yes/no");
    let (accept, cancel) = if yes { ("Allow", "Deny") } else { ("Unlock", "Cancel") };
    let error = text.starts_with("Bad passphrase").then(|| "Wrong passphrase".to_owned());
    Prompt { title: "SSH".into(), message: text.trim_end_matches(':').into(), password: !yes, accept: accept.into(), cancel: cancel.into(), error, ..Prompt::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions() {
        let key = question("Enter passphrase for key '/home/anna/.ssh/id': ", false);
        assert_eq!((key.message.as_str(), key.password, key.error), ("Enter passphrase for key '/home/anna/.ssh/id'", true, None));
        assert_eq!(question("Bad passphrase, try again for id: ", false).error.as_deref(), Some("Wrong passphrase"));
        let host = question("Fingerprint SHA256:abc\nContinue connecting (yes/no/[fingerprint])? ", false);
        assert!(!host.password && host.accept == "Allow" && host.message.contains("SHA256:abc"));
        assert!(!question("Allow use of key id?", true).password);
    }
}
