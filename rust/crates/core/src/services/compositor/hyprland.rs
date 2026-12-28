//! Hyprland's IPC: requests on .socket.sock, events on .socket2.sock.

use super::{Command, Compositor, Workspace};
use crate::service::{Publisher, supervise};
use serde::{Deserialize, de::DeserializeOwned};
use std::{collections::HashSet, path::{Path, PathBuf}, sync::Arc, time::Duration};
use tokio::{io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader}, net::UnixStream, sync::{Mutex, mpsc::UnboundedReceiver}, time::{Instant, sleep_until, timeout}};

/// One workspace switch sends workspace, workspacev2 and focusedmon at once: they cost one re-read.
const BURST: Duration = Duration::from_millis(5);

#[derive(Deserialize)]
struct Active {
    id: i32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Monitor {
    name: String,
    #[serde(default)]
    focused: bool,
    active_workspace: Active,
}

#[derive(Deserialize)]
struct Space {
    id: i32,
    name: String,
    monitor: String,
}

#[derive(Deserialize)]
struct Client {
    address: String,
    workspace: Active,
}

#[derive(Deserialize)]
struct Devices {
    keyboards: Vec<Keyboard>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Keyboard {
    main: bool,
    layout: String,
    active_layout_index: Option<usize>,
    active_keymap: String,
}

#[derive(Deserialize)]
struct Gaps {
    css: String,
}

/// Special workspaces (negative ids) are left out.
fn workspaces(mut spaces: Vec<Space>, monitors: &[Monitor], urgent: &HashSet<i32>) -> Vec<Workspace> {
    let focused = monitors.iter().find(|m| m.focused).map(|m| m.active_workspace.id);
    spaces.retain(|space| space.id > 0);
    spaces.sort_by_key(|space| space.id);
    spaces.into_iter().map(|space| Workspace {
        id: space.id,
        focused: focused == Some(space.id),
        visible: monitors.iter().any(|m| m.active_workspace.id == space.id),
        urgent: urgent.contains(&space.id) && focused != Some(space.id),
        name: space.name,
        output: space.monitor,
    }).collect()
}

/// Short name of a keyboard's active layout: "us,ru" indexed by the active one.
fn layout(keyboard: &Keyboard) -> String {
    let mut names: Vec<_> = keyboard.layout.split(',').map(str::trim).filter(|name| !name.is_empty()).collect();
    if names.is_empty() {
        names = vec!["us", "ru"];
    }
    // older Hyprland tells only the XKB description
    let index = keyboard.active_layout_index.unwrap_or_else(|| {
        let keymap = keyboard.active_keymap.to_lowercase();
        let start = |name| match name { "us" => "english", "ru" => "russian", other => other };
        names.iter().position(|name| keymap.starts_with(start(name))).unwrap_or(0)
    });
    names.get(index).map_or_else(|| (index + 1).to_string(), |name| (*name).to_owned())
}

/// (top, side) of general:gaps_out, "top right bottom left".
fn gaps(css: &str) -> Option<(u32, u32)> {
    let values: Vec<f32> = css.split_whitespace().map(|value| value.parse().ok()).collect::<Option<_>>()?;
    let [top, right, _, _] = values[..] else { return None };
    Some((top.round() as u32, right.round() as u32))
}

fn dispatcher(command: &Command) -> String {
    let target = match command {
        Command::Focus(id) => id.to_string(),
        Command::Cycle(true) => "\"m+1\"".into(),
        Command::Cycle(false) => "\"m-1\"".into(),
    };
    format!("dispatch hl.dsp.focus({{ workspace = {target} }})")
}

/// What an event makes out of date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Stale {
    spaces: bool,
    layout: bool,
    gaps: bool,
}

impl Stale {
    const ALL: Self = Self { spaces: true, layout: true, gaps: true };

    fn mark(&mut self, event: &str) {
        self.spaces |= event.contains("workspace") || event.contains("mon") || matches!(event, "activespecial" | "urgent");
        self.layout |= matches!(event, "activelayout" | "configreloaded");
        self.gaps |= event == "configreloaded";
    }
}

struct Ipc<'a>(&'a Path);

impl Ipc<'_> {
    /// One request per connection: Hyprland serves the socket synchronously and stalls on open ones.
    async fn request(&self, command: &str) -> Result<String, String> {
        let exchange = async {
            let mut stream = UnixStream::connect(self.0.join(".socket.sock")).await?;
            stream.write_all(command.as_bytes()).await?;
            let mut reply = Vec::new();
            stream.read_to_end(&mut reply).await?;
            Ok::<_, std::io::Error>(String::from_utf8_lossy(&reply).into_owned())
        };
        match timeout(Duration::from_secs(1), exchange).await {
            Ok(reply) => reply.map_err(|error| format!("{command}: {error}")),
            Err(_) => Err(format!("{command}: no answer")),
        }
    }

    async fn query<T: DeserializeOwned>(&self, what: &str) -> Result<T, String> {
        serde_json::from_str(&self.request(&format!("j/{what}")).await?).map_err(|error| format!("{what}: {error}"))
    }

    async fn refresh(&self, stale: Stale, state: &mut Compositor, urgent: &mut HashSet<i32>) -> Result<(), String> {
        if stale.spaces {
            let (spaces, monitors): (_, Vec<Monitor>) = (self.query("workspaces").await?, self.query("monitors").await?);
            let focused = monitors.iter().find(|m| m.focused);
            if let Some(monitor) = focused {
                urgent.remove(&monitor.active_workspace.id); // seen
            }
            state.workspaces = workspaces(spaces, &monitors, urgent);
            state.focused_output = focused.map(|m| m.name.clone());
        }
        if stale.layout && let Ok(Devices { keyboards }) = self.query("devices").await {
            state.layout = keyboards.iter().find(|k| k.main).or(keyboards.first()).map(layout);
        }
        if stale.gaps {
            state.gaps = self.query::<Gaps>("getoption general:gaps_out").await.ok().and_then(|option| gaps(&option.css));
        }
        Ok(())
    }

    /// The workspace of a window that asks for attention.
    async fn workspace_of(&self, address: &str) -> Option<i32> {
        let clients: Vec<Client> = self.query("clients").await.ok()?;
        let plain = |address: &str| address.trim_start_matches("0x").to_owned();
        clients.iter().find(|client| plain(&client.address) == plain(address)).map(|client| client.workspace.id)
    }
}

async fn session(dir: PathBuf, publisher: Publisher<Compositor>, commands: Arc<Mutex<UnboundedReceiver<Command>>>) -> Result<(), String> {
    let mut commands = commands.lock().await;
    let ipc = Ipc(&dir);
    // connected before the first read, so no change falls between the two
    let events = UnixStream::connect(dir.join(".socket2.sock")).await.map_err(|error| error.to_string())?;
    let mut events = BufReader::new(events).split(b'\n');
    while commands.try_recv().is_ok() {} // clicks made while there was no connection

    let (mut state, mut urgent) = (Compositor::default(), HashSet::new());
    let (mut stale, mut due) = (Stale::ALL, Instant::now());
    loop {
        tokio::select! {
            line = events.next_segment() => {
                let line = line.map_err(|error| error.to_string())?.ok_or("the connection closed")?;
                let line = String::from_utf8_lossy(&line);
                let (event, data) = line.split_once(">>").unwrap_or((&line, ""));
                if event == "urgent" && let Some(id) = ipc.workspace_of(data).await {
                    urgent.insert(id);
                }
                if stale == Stale::default() {
                    due = Instant::now() + BURST;
                }
                stale.mark(event);
            }
            () = sleep_until(due), if stale != Stale::default() => {
                ipc.refresh(std::mem::take(&mut stale), &mut state, &mut urgent).await?;
                publisher.set(state.clone());
            }
            Some(command) = commands.recv() => {
                match ipc.request(&dispatcher(&command)).await {
                    Ok(reply) if reply.trim() == "ok" => {}
                    Ok(reply) => eprintln!("hyprland: {}", reply.trim()),
                    Err(error) => eprintln!("hyprland: {error}"),
                }
            }
        }
    }
}

pub fn start(dir: PathBuf, publisher: Publisher<Compositor>, commands: UnboundedReceiver<Command>) {
    // a lock, not a &mut: a closure that lends its captures makes a future that cannot be spawned
    let commands = Arc::new(Mutex::new(commands));
    tokio::spawn(supervise("hyprland", move || session(dir.clone(), publisher.clone(), commands.clone())));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::channel;
    use std::sync::Mutex;
    use tokio::net::UnixListener;

    const MONITORS: &str = r#"[{"id":0,"name":"DP-1","focused":true,"activeWorkspace":{"id":2,"name":"2"}},
        {"id":1,"name":"HDMI-A-1","focused":false,"activeWorkspace":{"id":5,"name":"5"}}]"#;
    const SPACES: &str = r#"[{"id":5,"name":"5","monitor":"HDMI-A-1","windows":1},{"id":2,"name":"2","monitor":"DP-1"},
        {"id":1,"name":"1","monitor":"DP-1"},{"id":-98,"name":"special:magic","monitor":"DP-1"}]"#;
    const DEVICES: &str = r#"{"mice":[],"keyboards":[{"main":false,"layout":"de"},{"main":true,"layout":"us,ru","active_layout_index":1}]}"#;

    fn space(id: i32, output: &str, focused: bool, visible: bool, urgent: bool) -> Workspace {
        Workspace { id, name: id.to_string(), output: output.into(), focused, visible, urgent }
    }

    #[test]
    fn reads_workspaces() {
        let (spaces, monitors): (_, Vec<Monitor>) = (serde_json::from_str(SPACES).unwrap(), serde_json::from_str(MONITORS).unwrap());
        assert_eq!(workspaces(spaces, &monitors, &HashSet::from([1, 2])), [
            space(1, "DP-1", false, false, true), space(2, "DP-1", true, true, false), space(5, "HDMI-A-1", false, true, false),
        ]);
    }

    #[test]
    fn reads_layout_and_gaps() {
        let short = |json| layout(&serde_json::from_str(json).unwrap());
        assert_eq!(short(r#"{"layout":"us,ru","active_layout_index":1}"#), "ru");
        assert_eq!(short(r#"{"layout":"us,ru","active_keymap":"Russian"}"#), "ru");
        assert_eq!(short(r#"{"layout":"us,ru","active_keymap":"English (US)"}"#), "us");
        assert_eq!(short(r#"{"layout":"us","active_layout_index":2}"#), "3");
        assert_eq!(short(r#"{"active_layout_index":1}"#), "ru");
        assert_eq!(gaps("20 30 30 30"), Some((20, 30)));
        assert_eq!(gaps("5"), None);
        assert_eq!(gaps("a b c d"), None);
    }

    #[test]
    fn events_and_dispatchers() {
        let spaces = |event| { let mut stale = Stale::default(); stale.mark(event); stale.spaces };
        assert_eq!(["workspacev2", "focusedmon", "activewindow", "windowtitle"].map(spaces), [true, true, false, false]);
        assert_eq!(dispatcher(&Command::Focus(2)), "dispatch hl.dsp.focus({ workspace = 2 })");
        assert_eq!(dispatcher(&Command::Cycle(true)), "dispatch hl.dsp.focus({ workspace = \"m+1\" })");
        assert_eq!(dispatcher(&Command::Cycle(false)), "dispatch hl.dsp.focus({ workspace = \"m-1\" })");
    }

    /// Bursts cost one re-read, commands reach the socket, and a lost connection ends in a full re-read.
    #[tokio::test]
    async fn against_a_fake_server() {
        let dir = std::env::temp_dir().join(format!("fabric-shell-hypr-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let requests = UnixListener::bind(dir.join(".socket.sock")).unwrap();
        let events = UnixListener::bind(dir.join(".socket2.sock")).unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = requests.accept().await {
                let mut buffer = [0; 256];
                let size = stream.read(&mut buffer).await.unwrap();
                let request = String::from_utf8_lossy(&buffer[..size]).into_owned();
                let reply = match request.as_str() {
                    "j/workspaces" => SPACES,
                    "j/monitors" => MONITORS,
                    "j/devices" => DEVICES,
                    "j/getoption general:gaps_out" => r#"{"option":"general:gaps_out","css":"8 12 12 12","set":true}"#,
                    "j/clients" => r#"[{"address":"0xabc","workspace":{"id":5,"name":"5"}}]"#,
                    _ => "ok",
                };
                seen.lock().unwrap().push(request);
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let count = |what: &str| log.lock().unwrap().iter().filter(|request| *request == what).count();

        let (service, publisher, commands) = channel();
        let mut state = service.watch();
        start(dir.clone(), publisher, commands);
        let (mut stream, _) = events.accept().await.unwrap();
        let first = state.wait_for(Option::is_some).await.unwrap().clone().unwrap();
        assert_eq!((first.focused_output.as_deref(), first.layout.as_deref(), first.gaps), (Some("DP-1"), Some("ru"), Some((8, 12))));
        assert_eq!(first.workspaces.len(), 3);

        stream.write_all(b"workspace>>5\nworkspacev2>>5,5\nfocusedmon>>HDMI-A-1,5\nwindowtitle>>\xff\n").await.unwrap();
        tokio::time::sleep(BURST * 20).await;
        assert_eq!((count("j/monitors"), count("j/devices")), (2, 1));
        stream.write_all(b"urgent>>abc\n").await.unwrap();
        state.wait_for(|state| state.as_ref().is_some_and(|state| state.workspaces[2].urgent)).await.unwrap();

        service.send(Command::Focus(5));
        while count("dispatch hl.dsp.focus({ workspace = 5 })") == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        drop(stream);
        let _again = timeout(Duration::from_secs(5), events.accept()).await.unwrap().unwrap();
        state.wait_for(|state| state.as_ref().is_some_and(|state| !state.workspaces[2].urgent)).await.unwrap();
        assert_eq!((count("j/monitors"), count("j/devices")), (4, 2));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
