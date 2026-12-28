//! Voice input: scripts/voice.py listens and types each phrase into the focused window. It runs only while it is on:
//! the model takes a gigabyte.

use super::fixed;
use crate::{paths, process::Lines, service::{Publisher, Service, channel, supervise}};
use serde_json::Value;
use std::{path::Path, sync::Arc, time::Duration};
use tokio::{sync::{Mutex, mpsc::UnboundedReceiver}, time::sleep};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Voice {
    #[default]
    Off,
    Loading,
    /// The phrase typed last, if there was one.
    Listening(String),
    /// The phrase so far.
    Speaking(String),
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command { Toggle }

/// How long a failure is shown.
const FAILED: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 6 });

fn read(line: &str) -> Option<Voice> {
    let said: Value = serde_json::from_str(line).ok()?;
    let text = |key: &str| said[key].as_str().unwrap_or_default().to_owned();
    match said["state"].as_str()? {
        "loading" => Some(Voice::Loading),
        "listening" => Some(Voice::Listening(text("last"))),
        "speaking" => Some(Voice::Speaking(text("partial"))),
        _ => None,
    }
}

/// Until the script ends, which it never does by itself. Dropped, it takes the script with it.
async fn listen(script: &str, types: bool, publisher: &Publisher<Voice>) -> String {
    if !types {
        return "Install wtype: voice input types with it".into();
    }
    publisher.set(Voice::Loading);
    match Lines::start(script, &[]) {
        Err(error) => error,
        Ok(mut lines) => {
            while let Some(line) = lines.next().await {
                if let Some(voice) = read(&line) { publisher.set(voice) }
            }
            "Voice input stopped by itself. Run scripts/voice.py in a terminal to see why".into()
        }
    }
}

async fn follow(script: String, typist: &str, publisher: Publisher<Voice>, commands: Arc<Mutex<UnboundedReceiver<Command>>>) -> Result<(), String> {
    let mut commands = commands.lock().await;
    loop {
        publisher.set(Voice::Off);
        if commands.recv().await.is_none() {
            return Ok(());
        }
        let types = std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|directory| directory.join(typist).exists()));
        let run = async {
            publisher.set(Voice::Failed(listen(&script, types, &publisher).await));
            sleep(FAILED).await;
        };
        tokio::select! { () = run => {}, _ = commands.recv() => {} }
    }
}

pub fn live() -> Service<Voice, Command> {
    let (service, publisher, commands) = channel();
    let commands = Arc::new(Mutex::new(commands));
    let script = paths::script("voice.py");
    tokio::spawn(supervise("voice", move || follow(Path::to_string_lossy(&script).into_owned(), "wtype", publisher.clone(), commands.clone())));
    service
}

pub fn mock() -> (Service<Voice, Command>, UnboundedReceiver<Command>) {
    fixed(Some(Voice::Off))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn what_the_script_says() {
        assert_eq!(read(r#"{"state": "loading"}"#), Some(Voice::Loading));
        assert_eq!(read(r#"{"state": "listening", "device": "cuda"}"#), Some(Voice::Listening(String::new())));
        assert_eq!(read(r#"{"state": "speaking", "partial": "Привет", "last": ""}"#), Some(Voice::Speaking("Привет".into())));
        assert_eq!([read("Traceback"), read(r#"{"state": "dancing"}"#)], [None, None]);
    }

    /// Like `uv run`: the one who works is a child of the program we start.
    #[tokio::test]
    async fn off_takes_the_whole_script_with_it() {
        let directory = std::env::temp_dir().join(format!("fabric-voice-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let (script, pid) = (directory.join("voice"), directory.join("pid"));
        fs::write(&script, format!("#!/bin/sh\nsh -c 'echo $$ > {}; echo \"{{\\\"state\\\": \\\"listening\\\"}}\"; exec sleep 60'\ntrue\n", pid.display())).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let (service, publisher, commands) = channel();
        let mut state = service.watch();
        let task = tokio::spawn(async move { follow(script.to_string_lossy().into_owned(), "sh", publisher, Arc::new(Mutex::new(commands))).await });
        let mut until = async |wanted: Voice| tokio::time::timeout(Duration::from_secs(5), state.wait_for(|voice| voice.as_ref() == Some(&wanted))).await.expect("in time").map(drop).unwrap();
        until(Voice::Off).await;
        service.send(Command::Toggle);
        until(Voice::Listening(String::new())).await;
        let worker = format!("/proc/{}", fs::read_to_string(&pid).unwrap().trim());
        assert!(Path::new(&worker).exists());
        service.send(Command::Toggle);
        until(Voice::Off).await;
        let gone = || fs::read_to_string(format!("{worker}/stat")).map_or(true, |stat| stat.contains(") Z"));
        for _ in 0..100 {
            if gone() { break }
            sleep(Duration::from_millis(20)).await;
        }
        assert!(gone(), "it still listens");
        task.abort();
        let _ = fs::remove_dir_all(directory);
    }
}
