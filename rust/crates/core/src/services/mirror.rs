//! Screen mirroring from an iPhone, iPad or Mac: uxplay, an AirPlay receiver. It shows the screen in its own window.

use super::fixed;
use crate::{process::Lines, service::{Publisher, Service, channel}};
use std::collections::HashSet;
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Mirror {
    #[default]
    Off,
    /// Visible to the devices under this name.
    Waiting(String),
    /// The device whose screen is shown.
    Connected(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Starts it, stops it, or dismisses the failure.
    Toggle,
}

const MISSING: &str = "uxplay is not installed";
/// $0: uxplay, $1: our name. `exec` all the way, so killing the child kills uxplay. stdbuf: uxplay buffers what it
/// prints into a pipe.
const START: &str = r#"command -v "$0" >/dev/null || { echo "uxplay is not installed"; exit; }; exec stdbuf -oL "$0" -n "$1" -nh 2>&1"#;

pub fn live() -> Service<Mirror, Command> {
    let (service, publisher, commands) = channel();
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_owned();
    tokio::spawn(async move { run("uxplay", &name, &publisher, commands).await });
    service
}

async fn run(program: &str, name: &str, publisher: &Publisher<Mirror>, mut commands: UnboundedReceiver<Command>) {
    loop {
        publisher.set(Mirror::Off);
        let Some(Command::Toggle) = commands.recv().await else { return };
        let why = tokio::select! {
            why = receive(program, name, publisher) => why,
            command = commands.recv() => match command {
                Some(Command::Toggle) => continue, // `receive` is dropped, and uxplay with it
                None => return,
            },
        };
        publisher.set(Mirror::Failed(why));
        if commands.recv().await.is_none() {
            return;
        }
    }
}

/// Until uxplay ends by itself: why it did.
async fn receive(program: &str, name: &str, publisher: &Publisher<Mirror>) -> String {
    let mut lines = match Lines::start("sh", &["-c", START, program, name]) {
        Ok(lines) => lines,
        Err(error) => return error,
    };
    let mut log = Log::default();
    publisher.set(Mirror::Waiting(name.into()));
    while let Some(line) = lines.next().await {
        log.read(&line);
        // before the first word a missing uxplay looks like a waiting one
        publisher.set(log.device.clone().map_or_else(|| Mirror::Waiting(name.into()), Mirror::Connected));
    }
    log.why()
}

/// What uxplay says while it runs. A session is the device's "connection request" until every socket it opened is
/// closed; sockets opened without one are devices looking for receivers.
#[derive(Default)]
struct Log {
    device: Option<String>,
    sockets: HashSet<String>,
    last: String,
    fault: Option<String>,
}

impl Log {
    fn read(&mut self, line: &str) {
        if let Some((_, request)) = line.split_once("connection request from ") {
            // "Name (model) with deviceID = …"
            self.device = Some(request.rsplit_once(" (").map_or(request, |(name, _)| name).to_owned());
        } else if let Some((_, socket)) = line.split_once("Accepted ").and_then(|(_, rest)| rest.split_once(" on socket ")) {
            self.sockets.insert(socket.split(',').next().unwrap_or_default().to_owned());
        } else if let Some((_, socket)) = line.split_once("Connection closed on socket ") {
            self.sockets.remove(socket.trim());
            if self.sockets.is_empty() {
                self.device = None;
            }
        } else if ["ERROR", "DNS-SD", "dnssd", "shared libraries"].iter().any(|word| line.contains(word)) {
            self.fault = Some(line.to_owned());
        }
        if !line.trim().is_empty() {
            line.trim().clone_into(&mut self.last);
        }
    }

    fn why(self) -> String {
        let line = self.fault.unwrap_or(self.last);
        if line == MISSING {
            "uxplay is not installed. Install it to mirror a screen".into()
        } else if line.contains("DNS-SD") || line.contains("dnssd") {
            "Avahi isn't running, so no device can find this computer".into()
        } else if line.contains("shared libraries") {
            "uxplay needs a rebuild: a library it uses has changed".into()
        } else if line.is_empty() {
            "uxplay stopped".into()
        } else {
            format!("uxplay stopped: {}", line.trim_start_matches(['*', ' ']).trim_start_matches("ERROR").trim_start_matches([':', ' ']))
        }
    }
}

pub fn mock() -> (Service<Mirror, Command>, UnboundedReceiver<Command>) {
    fixed(Some(Mirror::Off))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};
    use tokio::time::timeout;

    #[test]
    fn a_session() {
        let mut log = Log::default();
        let mut after = |line: &str| {
            log.read(line);
            log.device.clone()
        };
        let device = Some("Ann's iPhone (2)".to_owned());
        assert_eq!(after("Accepted IPv4 client on socket 9, port 7000"), None);
        assert_eq!(after("Connection closed on socket 9"), None); // it only looked around
        assert_eq!(after("Accepted IPv6 client on socket 10, port 7000"), None);
        assert_eq!(after("connection request from Ann's iPhone (2) (iPhone14,5) with deviceID = AA:BB"), device);
        assert_eq!(after("Accepted IPv6 client on socket 11, port 7001"), device);
        assert_eq!(after("Connection closed on socket 10"), device);
        assert_eq!(after("Connection closed on socket 11"), None);
    }

    #[test]
    fn reasons() {
        let why = |lines: &[&str]| {
            let mut log = Log::default();
            lines.iter().for_each(|line| log.read(line));
            log.why()
        };
        assert_eq!(why(&["*** ERROR: port 7000 is taken", ""]), "uxplay stopped: port 7000 is taken");
        assert!(why(&["No DNS-SD Server found (DNSServiceRegister call returned)", "Stopping RAOP Server..."]).starts_with("Avahi"));
        assert_eq!(why(&[]), "uxplay stopped");
    }

    #[tokio::test]
    async fn starts_stops_and_fails() {
        let directory = std::env::temp_dir().join(format!("fabric-mirror-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let fake = |name: &str, script: &str| {
            let path = directory.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path.to_str().unwrap().to_owned()
        };
        // its own pid as the name of the device
        let works = fake("works", r#"echo "connection request from $$ (iPhone14,5) with deviceID = 1"; exec sleep 60"#);
        let fails = fake("fails", "echo 'No DNS-SD Server found' >&2; exit 1");
        let start = |program: String| {
            let (service, publisher, commands) = channel();
            tokio::spawn(async move { run(&program, "desk", &publisher, commands).await });
            service
        };
        let seen = async |service: &Service<Mirror, Command>, ready: &dyn Fn(&Mirror) -> bool| {
            let mut state = service.watch();
            timeout(Duration::from_secs(5), state.wait_for(|state| state.as_ref().is_some_and(ready))).await.unwrap().unwrap().clone().unwrap()
        };
        let gone = async |pid: &str| {
            // a dead one that is not reaped yet has no command line
            let alive = || std::fs::read(Path::new("/proc").join(pid).join("cmdline")).is_ok_and(|line| !line.is_empty());
            timeout(Duration::from_secs(5), async { while alive() { tokio::time::sleep(Duration::from_millis(10)).await; } }).await.unwrap();
        };

        let service = start(works.clone());
        seen(&service, &|state| *state == Mirror::Off).await;
        for _ in 0..2 {
            service.send(Command::Toggle);
            let Mirror::Connected(pid) = seen(&service, &|state| matches!(state, Mirror::Connected(_))).await else { unreachable!() };
            assert!(Path::new("/proc").join(&pid).exists());
            service.send(Command::Toggle);
            seen(&service, &|state| *state == Mirror::Off).await;
            gone(&pid).await;
        }
        service.send(Command::Toggle);
        let Mirror::Connected(pid) = seen(&service, &|state| matches!(state, Mirror::Connected(_))).await else { unreachable!() };
        drop(service); // the shell quits
        gone(&pid).await;

        for (program, reason) in [(fails, "Avahi isn't running"), ("/no/such/uxplay".into(), "uxplay is not installed")] {
            let service = start(program);
            service.send(Command::Toggle);
            let Mirror::Failed(why) = seen(&service, &|state| matches!(state, Mirror::Failed(_))).await else { unreachable!() };
            assert!(why.starts_with(reason), "{why}");
            service.send(Command::Toggle);
            seen(&service, &|state| *state == Mirror::Off).await;
        }
        let _ = std::fs::remove_dir_all(directory);
    }
}
