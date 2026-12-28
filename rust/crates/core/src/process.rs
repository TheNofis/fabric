//! The one place that starts programs.

use std::{pin::pin, process::Stdio, sync::atomic::{AtomicBool, Ordering}, time::Duration};
use tokio::{io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader}, process::{Child, Command}, time::timeout};

static DISABLED: AtomicBool = AtomicBool::new(false);

/// For `run --mock`: from now on nothing is started, copied or written on the user's behalf.
pub fn disable() {
    DISABLED.store(true, Ordering::Relaxed);
}

pub fn disabled() -> bool {
    DISABLED.load(Ordering::Relaxed)
}

/// Opens a program that outlives the shell (an application, a terminal). Errors go to the log.
pub fn launch(program: &str, args: &[&str]) {
    if disabled() {
        return;
    }
    // setsid: the program is in a session of its own, so nothing that stops the shell reaches it
    let mut command = Command::new("setsid");
    command.arg("-f").arg(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let program = program.to_owned();
    tokio::spawn(async move {
        match command.status().await {
            Ok(status) if status.success() => {}
            Ok(status) => eprintln!("{program}: {status}"),
            Err(error) => eprintln!("{program}: {error}"),
        }
    });
}

/// Runs a command to the end: its stdout, or what it said on failure.
pub async fn output(program: &str, args: &[&str]) -> Result<String, String> {
    output_with(program, args, "").await
}

/// The same with `input` on its stdin: a secret among the arguments would be readable by every process.
pub async fn output_with(program: &str, args: &[&str], input: &str) -> Result<String, String> {
    if disabled() {
        return Err(format!("{program}: not run in mock mode"));
    }
    let run = async {
        let mut child = Command::new(program).args(args).stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() })
            .stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(input.as_bytes()).await; // it ended without reading: its status tells why
        }
        child.wait_with_output().await
    };
    let result = run.await.map_err(|error| format!("{program}: {error}"))?;
    if result.status.success() {
        return Ok(String::from_utf8_lossy(&result.stdout).into_owned());
    }
    let error = String::from_utf8_lossy(&result.stderr);
    Err(if error.trim().is_empty() { format!("{program}: {}", result.status) } else { format!("{program}: {}", error.trim()) })
}

/// A program in a group of its own. Dropping it kills the program, and so does the shell's own death; what the program
/// started itself goes only with the first.
struct Group(Child);

impl Group {
    fn start(program: &str, args: &[&str], stdin: Stdio, stderr: Stdio) -> Result<Self, String> {
        // setpriv: the kernel ends the program if the shell dies without cleaning up
        Command::new("setpriv").args(["--pdeathsig", "TERM", "--", program]).args(args)
            .stdin(stdin).stdout(Stdio::piped()).stderr(stderr).kill_on_drop(true).process_group(0)
            .spawn().map(Self).map_err(|error| format!("{program}: {error}"))
    }

    fn signal(&self, signal: rustix::process::Signal) {
        // `None` once it has ended: the number may be someone else's by now
        if let Some(group) = self.0.id().and_then(|id| rustix::process::Pid::from_raw(id as i32)) {
            let _ = rustix::process::kill_process_group(group, signal);
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.signal(rustix::process::Signal::TERM);
    }
}

/// Lines of a program that keeps running (`pactl subscribe`), until dropped.
pub struct Lines {
    _program: Group,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
}

impl Lines {
    pub fn start(program: &str, args: &[&str]) -> Result<Self, String> {
        let mut group = Group::start(program, args, Stdio::null(), Stdio::null())?;
        let stdout = group.0.stdout.take().ok_or("no stdout")?;
        Ok(Self { _program: group, lines: BufReader::new(stdout).lines() })
    }

    /// `None` when the program ended.
    pub async fn next(&mut self) -> Option<String> {
        self.lines.next_line().await.ok().flatten()
    }
}

/// The answer of a script that may hang on the network; what it says on stderr goes to the log. At the limit it gets a
/// SIGTERM and has `grace` to tell how far it came.
pub async fn ask(program: &str, args: &[&str], input: &str, limit: Duration, grace: Duration) -> Result<String, String> {
    if disabled() {
        return Err(format!("{program}: not run in mock mode"));
    }
    let mut group = Group::start(program, args, Stdio::piped(), Stdio::inherit())?;
    let (stdin, stdout) = (group.0.stdin.take(), group.0.stdout.take());
    let mut talk = pin!(async {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(input.as_bytes()).await; // it ended without reading: its answer tells why
        }
        let mut answer = String::new();
        stdout.ok_or(std::io::ErrorKind::BrokenPipe)?.read_to_string(&mut answer).await?;
        std::io::Result::Ok(answer)
    });
    let answer = match timeout(limit, &mut talk).await {
        Ok(answer) => answer,
        Err(_) => {
            group.signal(rustix::process::Signal::TERM);
            timeout(grace, talk).await.map_err(|_| {
                group.signal(rustix::process::Signal::KILL);
                format!("{program}: no answer in {} s", limit.as_secs())
            })?
        }
    };
    match answer {
        Ok(answer) if !answer.is_empty() => Ok(answer),
        Ok(_) => Err(format!("{program}: ended without an answer")),
        Err(error) => Err(format!("{program}: {error}")),
    }
}

/// A program we talk to over its stdin and stdout (polkit's helper). Dropping the child ends it.
pub fn converse(program: &str, args: &[&str]) -> Result<Child, String> {
    if disabled() {
        return Err(format!("{program}: not run in mock mode"));
    }
    Command::new(program).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true)
        .spawn().map_err(|error| format!("{program}: {error}"))
}

/// Puts text on the clipboard. `sensitive` keeps it out of the clipboard managers' history.
pub fn copy(text: String, sensitive: bool) {
    if disabled() {
        return;
    }
    tokio::spawn(async move {
        let mut command = Command::new("wl-copy");
        if sensitive {
            command.arg("--sensitive");
        }
        let result = async {
            let mut child = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(text.as_bytes()).await?;
            }
            child.wait().await
        };
        if let Err(error) = result.await {
            eprintln!("wl-copy: {error}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn output_and_lines() {
        assert_eq!(output("printf", &["a b"]).await.unwrap(), "a b");
        assert_eq!(output_with("cat", &[], "on stdin").await.unwrap(), "on stdin");
        assert!(output("sh", &["-c", "echo no >&2; exit 3"]).await.unwrap_err().ends_with("no"));
        assert!(output("no-such-program", &[]).await.is_err());
        let mut lines = Lines::start("printf", &["one\ntwo\n"]).unwrap();
        assert_eq!((lines.next().await, lines.next().await, lines.next().await), (Some("one".into()), Some("two".into()), None));
    }

    #[tokio::test]
    async fn a_script_has_its_time() {
        let run = async |script: &'static str| ask("sh", &["-c", script], "hello", Duration::from_millis(300), Duration::from_millis(300)).await;
        assert_eq!(run("cat").await.unwrap(), "hello");
        assert!(run("exit 3").await.is_err());
        assert_eq!(run("trap 'echo half; exit' TERM; sleep 60 & wait").await.unwrap(), "half\n");
        assert!(run("trap '' TERM; echo $$; sleep 60").await.unwrap_err().contains("no answer"));
    }
}
