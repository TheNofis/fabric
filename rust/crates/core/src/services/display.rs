//! Backlight, colour warmth and their named presets.

use super::{battery::{changed, uevents}, fixed};
use crate::{paths, process::output, service::{Publisher, Service, channel, supervise}, store::JsonFile};
use serde::{Deserialize, Serialize};
use std::{fs, io, path::{Path, PathBuf}, time::Duration};
use tokio::{sync::{mpsc::{self, UnboundedReceiver, UnboundedSender}, watch}, task::spawn_blocking, time::{Instant, sleep, sleep_until}};

/// Kelvin; the top one is no correction.
pub const WARMTH: std::ops::RangeInclusive<u32> = 2500..=6500;

/// Longer names are cut.
pub const NAME: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    pub brightness: u32,
    pub warmth: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Display {
    /// Percent; `None` on a desktop without a backlight.
    pub brightness: Option<u32>,
    /// `None` where nothing can change it (hyprsunset works under Hyprland only).
    pub warmth: Option<u32>,
    pub presets: Vec<Preset>,
    /// The preset picked last, and whether the values have moved away from it.
    pub active: Option<(String, bool)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    SetBrightness(u32),
    /// One step of a brightness key: true is up.
    Step(bool),
    SetWarmth(u32),
    Apply(String),
    /// The current values under a name; an existing one is replaced.
    Save(String),
    Delete(String),
}

impl Default for Preset {
    fn default() -> Self {
        Self { name: String::new(), brightness: 100, warmth: *WARMTH.end() }
    }
}

/// display.json, as the Python shell wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    settings: Settings,
    active: String,
    presets: Vec<Preset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    warmth: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { warmth: *WARMTH.end() }
    }
}

impl Default for Stored {
    fn default() -> Self {
        let preset = |name: &str, brightness, warmth| Preset { name: name.into(), brightness, warmth };
        Self { settings: Settings::default(), active: String::new(), presets: vec![preset("Day", 72, 6500), preset("Evening", 55, 4500), preset("Night", 25, 3400)] }
    }
}

fn warm(kelvin: u32) -> u32 {
    kelvin.clamp(*WARMTH.start(), *WARMTH.end())
}

fn name(text: &str) -> String {
    text.trim().chars().take(NAME).collect()
}

/// The next 2% mark up or down, never below 1: a black screen is hard to undo.
fn step(value: u32, up: bool) -> u32 {
    if up { (value / 2 + 1) * 2 } else { value.saturating_sub(1) / 2 * 2 }.clamp(1, 100)
}

#[derive(Debug, Default)]
struct State {
    stored: Stored,
    brightness: Option<u32>,
    /// The colour can be changed here.
    warms: bool,
}

impl State {
    fn new(mut stored: Stored, brightness: Option<u32>) -> Self {
        stored.settings.warmth = warm(stored.settings.warmth);
        for preset in &mut stored.presets {
            *preset = Preset { name: name(&preset.name), brightness: preset.brightness.clamp(1, 100), warmth: warm(preset.warmth) };
        }
        stored.presets.retain(|preset| !preset.name.is_empty());
        Self { stored, brightness, warms: false }
    }

    fn shown(&self) -> Display {
        let Stored { settings, active, presets } = &self.stored;
        let active = presets.iter().find(|preset| preset.name == *active).map(|preset| {
            // sysfs rounds
            let dimmed = self.brightness.is_some_and(|brightness| brightness.abs_diff(preset.brightness) > 1);
            (preset.name.clone(), dimmed || preset.warmth != settings.warmth)
        });
        Display { brightness: self.brightness, warmth: self.warms.then_some(settings.warmth), presets: presets.clone(), active }
    }

    /// The brightness to set, if any.
    fn handle(&mut self, command: Command) -> Option<u32> {
        let stored = &mut self.stored;
        let wanted = match command {
            Command::SetBrightness(percent) => percent,
            Command::Step(up) => {
                let now = self.brightness?;
                Some(step(now, up)).filter(|next| *next != now)? // a key held at the end
            }
            Command::SetWarmth(kelvin) => {
                stored.settings.warmth = warm(kelvin);
                return None;
            }
            Command::Apply(name) => {
                let preset = stored.presets.iter().find(|preset| preset.name == name)?;
                (stored.settings.warmth, stored.active) = (preset.warmth, name);
                preset.brightness
            }
            Command::Save(text) => {
                let preset = Preset { name: name(&text), brightness: self.brightness.unwrap_or(100), warmth: stored.settings.warmth };
                if !preset.name.is_empty() {
                    stored.active.clone_from(&preset.name);
                    match stored.presets.iter_mut().find(|old| old.name == preset.name) {
                        Some(old) => *old = preset,
                        None => stored.presets.push(preset),
                    }
                }
                return None;
            }
            Command::Delete(name) => {
                stored.presets.retain(|preset| preset.name != name);
                if stored.active == name {
                    stored.active.clear();
                }
                return None;
            }
        };
        self.brightness.as_mut().map(|brightness| {
            *brightness = wanted.clamp(1, 100);
            *brightness
        })
    }
}

enum Report {
    Brightness(u32),
    /// Whether the colour could be set.
    Warms(bool),
}

pub fn live() -> Service<Display, Command> {
    let (service, publisher, commands) = channel();
    tokio::spawn(run(commands, publisher, JsonFile::new(paths::data().join("display.json"))));
    service
}

async fn run(mut commands: UnboundedReceiver<Command>, publisher: Publisher<Display>, file: JsonFile) {
    let source = file.clone();
    let stored = spawn_blocking(move || source.load()).await.unwrap_or_default();
    let (reporter, mut reports) = mpsc::unbounded_channel();
    // each device has one writer; a watch keeps only the latest value for it
    let (light, _) = watch::channel(0);
    let mut state = State::new(stored, start_light(&light, &reporter).await);
    let (sun, _) = watch::channel(state.stored.settings.warmth);
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|signature| !signature.is_empty()) {
        tokio::spawn(sunset(sun.subscribe(), reporter.clone()));
    }

    let mut save = None;
    loop {
        publisher.set(state.shown());
        let command = tokio::select! {
            command = commands.recv() => match command {
                Some(command) => command,
                None => return,
            },
            Some(report) = reports.recv() => {
                match report {
                    Report::Brightness(percent) => state.brightness = Some(percent),
                    Report::Warms(warms) => state.warms = warms,
                }
                continue;
            }
            () = until(save) => {
                save = None;
                let (file, stored) = (file.clone(), state.stored.clone());
                match spawn_blocking(move || file.save(&stored)).await {
                    Ok(Err(error)) => eprintln!("display: {error}"),
                    Err(error) => eprintln!("display: {error}"),
                    Ok(Ok(())) => {}
                }
                continue;
            }
        };
        let before = state.stored.clone();
        if let Some(percent) = state.handle(command) {
            light.send_replace(percent);
        }
        if state.stored.settings != before.settings {
            sun.send_replace(state.stored.settings.warmth);
        }
        if state.stored != before {
            // a drag is one write once it rests
            save.get_or_insert(Instant::now() + Duration::from_millis(500));
        }
    }
}

async fn until(time: Option<Instant>) {
    match time {
        Some(time) => sleep_until(time).await,
        None => std::future::pending().await,
    }
}

/// The brightness now, and a task that sets and follows it. `None`: nothing can dim this screen.
async fn start_light(wanted: &watch::Sender<u32>, reporter: &UnboundedSender<Report>) -> Option<u32> {
    if let Some(panel) = Panel::find(Path::new("/sys/class/backlight")) {
        let (percent, wanted, reporter) = (panel.read(), wanted.clone(), reporter.clone());
        tokio::spawn(supervise("backlight", move || backlight(panel.clone(), wanted.subscribe(), reporter.clone())));
        return percent;
    }
    // a desktop monitor, over DDC/CI (needs i2c-dev, and DDC/CI on in its menu)
    // shortcut: read once, a read takes 0.4 s; what the monitor's own buttons change shows after a restart
    let (percent, max) = ddc(&output("ddcutil", &["getvcp", "10", "--brief"]).await.ok()?)?;
    let mut wanted = wanted.subscribe();
    tokio::spawn(async move {
        while wanted.changed().await.is_ok() {
            let raw = (*wanted.borrow_and_update() * max + 50) / 100;
            if let Err(error) = output("ddcutil", &["setvcp", "10", &raw.to_string(), "--noverify"]).await {
                eprintln!("display: {error}");
            }
        }
    });
    Some(percent)
}

/// "VCP 10 C 70 100": percent and the monitor's own maximum.
fn ddc(text: &str) -> Option<(u32, u32)> {
    let ["VCP", "10", "C", now, max] = text.split_whitespace().collect::<Vec<_>>()[..] else { return None };
    let (now, max): (u32, u32) = (now.parse().ok()?, max.parse().ok().filter(|max| (1..=65535).contains(max))?);
    Some((share(now, max), max))
}

fn share(now: u32, max: u32) -> u32 {
    ((f64::from(now) * 100.0 / f64::from(max)).round() as u32).min(100)
}

/// A laptop's panel.
#[derive(Debug, Clone)]
struct Panel {
    path: PathBuf,
    max: u32,
}

fn number(path: PathBuf) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

impl Panel {
    fn find(root: &Path) -> Option<Self> {
        let mut paths: Vec<_> = fs::read_dir(root).ok()?.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        paths.into_iter().find_map(|path| Some(Self { max: number(path.join("max_brightness")).filter(|max| *max > 0)?, path }))
    }

    fn read(&self) -> Option<u32> {
        Some(share(number(self.path.join("brightness"))?, self.max))
    }

    /// Through logind: no root and no video group.
    async fn set(&self, percent: u32) {
        let raw = ((f64::from(percent) * f64::from(self.max) / 100.0).round() as u32).max(1).to_string();
        let device = self.path.file_name().unwrap_or_default().to_string_lossy();
        let result = output("busctl", &[
            "call", "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session", "SetBrightness", "ssu", "backlight", &device, &raw,
        ]).await;
        if let Err(error) = result {
            eprintln!("display: {error}");
        }
    }
}

/// The kernel announces every change of the backlight, ours too.
async fn backlight(panel: Panel, mut wanted: watch::Receiver<u32>, reporter: UnboundedSender<Report>) -> io::Result<()> {
    let socket = uevents()?;
    // echoes of a drag must not pull the slider back: look again once it rests
    let mut rest = Some(Instant::now());
    loop {
        tokio::select! {
            changed = wanted.changed() => {
                if changed.is_err() {
                    return Ok(());
                }
                let percent = *wanted.borrow_and_update();
                panel.set(percent).await;
                rest = Some(Instant::now() + Duration::from_secs(1));
                continue;
            }
            changed = changed(&socket, "backlight") => {
                changed?;
                if rest.is_some() {
                    continue;
                }
            }
            () = until(rest) => rest = None,
        }
        if let Some(percent) = panel.read() {
            let _ = reporter.send(Report::Brightness(percent));
        }
    }
}

/// hyprctl hands `hyprsunset …` over to hyprsunset, which forgets its colour when it restarts.
async fn sunset(mut wanted: watch::Receiver<u32>, reporter: UnboundedSender<Report>) {
    // at login it may start after the shell; after a minute only the next change tries again
    let mut pause = 1;
    loop {
        let warmth = *wanted.borrow_and_update();
        let result = output("hyprctl", &correction(warmth, &warmth.to_string())).await;
        let _ = reporter.send(Report::Warms(result.is_ok()));
        let again = result.is_err() && pause <= 32;
        tokio::select! {
            changed = wanted.changed() => if changed.is_err() { return },
            () = sleep(Duration::from_secs(pause)), if again => pause *= 2,
        }
    }
}

fn correction(warmth: u32, kelvin: &str) -> Vec<&str> {
    if warmth >= *WARMTH.end() { vec!["hyprsunset", "identity"] } else { vec!["hyprsunset", "temperature", kelvin] }
}

pub fn mock() -> (Service<Display, Command>, UnboundedReceiver<Command>) {
    let preset = |name: &str, brightness, warmth| Preset { name: name.into(), brightness, warmth };
    fixed(Some(Display {
        brightness: Some(72), warmth: Some(6500), active: Some(("Day".into(), false)),
        presets: vec![preset("Day", 72, 6500), preset("Evening", 55, 4500), preset("Night", 25, 3400)],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(text: &str, brightness: Option<u32>) -> State {
        State::new(serde_json::from_str(text).unwrap(), brightness)
    }

    #[test]
    fn a_file_of_the_python_shell() {
        let text = r#"{"settings": {"warmth": 5000}, "active": "Мой", "presets": [{"name": "Мой", "brightness": 100, "warmth": 5000}, {"name": " "}, {"name": " Dim ", "brightness": 0, "warmth": 999}]}"#;
        let state = state(text, Some(100));
        let preset = |name: &str, brightness, warmth| Preset { name: name.into(), brightness, warmth };
        assert_eq!(state.shown().presets, [preset("Мой", 100, 5000), preset("Dim", 1, 2500)]);
        assert_eq!(state.shown().active, Some(("Мой".into(), false)));
        assert_eq!(state.shown().warmth, None, "hyprsunset did not answer");
        // and back: the same keys
        let written = serde_json::to_value(&state.stored).unwrap();
        assert_eq!(written["settings"]["warmth"], 5000);
        assert_eq!(written["presets"][0], serde_json::json!({"name": "Мой", "brightness": 100, "warmth": 5000}));
    }

    #[test]
    fn missing_and_broken_values() {
        assert_eq!(serde_json::from_str::<Stored>("{}").unwrap(), Stored::default());
        let directory = std::env::temp_dir().join(format!("shell-display-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("display.json"), r#"{"settings":{"warmth":null}}"#).unwrap();
        assert_eq!(JsonFile::new(directory.join("display.json")).load::<Stored>(), Stored::default());
        assert!(directory.join("display.broken.json").exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn presets() {
        use Command::*;
        let mut state = state(r#"{"presets": []}"#, Some(60));
        assert_eq!((state.handle(SetWarmth(4000)), state.handle(SetWarmth(999))), (None, None));
        assert_eq!(state.stored.settings.warmth, 2500);
        state.handle(Save(" Mine ".into()));
        assert_eq!(state.shown().active, Some(("Mine".into(), false)));
        assert_eq!(state.handle(SetBrightness(0)), Some(1), "never black");
        assert_eq!(state.shown().active, Some(("Mine".into(), true)));
        assert_eq!(state.handle(Apply("Mine".into())), Some(60));
        assert_eq!(state.shown().active, Some(("Mine".into(), false)));
        state.brightness = Some(61);
        assert_eq!(state.shown().active, Some(("Mine".into(), false)), "sysfs rounds");
        state.handle(SetWarmth(6500));
        state.handle(Save("Mine".into()));
        assert_eq!(state.shown().presets, [Preset { name: "Mine".into(), brightness: 61, warmth: 6500 }], "replaced in place");
        state.handle(Save("  ".into()));
        assert_eq!(state.shown().presets.len(), 1);
        state.handle(Delete("Mine".into()));
        assert_eq!((state.shown().active, state.shown().presets.len()), (None, 0));
        assert_eq!(state.handle(Apply("Mine".into())), None);

        state.brightness = None;
        assert_eq!((state.handle(SetBrightness(50)), state.handle(Step(true)), state.shown().brightness), (None, None, None), "nothing to dim");
    }

    #[test]
    fn steps() {
        assert_eq!([1, 5, 7, 100].map(|value| step(value, true)), [2, 6, 8, 100]);
        assert_eq!([1, 5, 7, 100].map(|value| step(value, false)), [1, 4, 6, 98]);
        assert_eq!(state("{}", Some(100)).handle(Command::Step(true)), None);
    }

    #[test]
    fn devices() {
        assert_eq!(ddc("VCP 10 C 35 50\n"), Some((70, 50)));
        assert_eq!((ddc("VCP 10 ERR"), ddc("VCP 10 C 1 0"), ddc("")), (None, None, None));
        assert_eq!((correction(6500, "6500"), correction(3400, "3400")), (vec!["hyprsunset", "identity"], vec!["hyprsunset", "temperature", "3400"]));
        let root = std::env::temp_dir().join(format!("shell-backlight-{}", std::process::id()));
        for (name, max) in [("a", "0"), ("b", "400")] {
            fs::create_dir_all(root.join(name)).unwrap();
            fs::write(root.join(name).join("max_brightness"), max).unwrap();
            fs::write(root.join(name).join("brightness"), "102\n").unwrap();
        }
        let panel = Panel::find(&root).unwrap();
        assert!(panel.path.ends_with("b") && panel.read() == Some(26));
        fs::remove_dir_all(root).unwrap();
        assert!(Panel::find(Path::new("/no/such/directory")).is_none());
    }

    #[tokio::test]
    #[ignore = "reads the real screen, sets nothing"]
    async fn live() {
        let mut seen = super::live().watch();
        seen.changed().await.unwrap();
        println!("{:#?}", *seen.borrow());
    }
}
