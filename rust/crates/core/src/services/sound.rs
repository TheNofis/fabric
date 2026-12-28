//! Sound devices and the microphone. The volume of the output itself: `audio`.

use super::fixed;
use crate::{process::{Lines, output}, service::{Publisher, Service, channel, supervise}};
use serde::Deserialize;
use std::{collections::HashMap, time::Duration};
use tokio::{sync::mpsc::UnboundedReceiver, time::{Instant, timeout_at}};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// PipeWire's name, for `Command::Use*`.
    pub id: String,
    pub name: String,
    /// "headset", "speaker", "hdmi", "microphone": picks the glyph.
    pub kind: &'static str,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sound {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    /// Percent and muted; `None` without a microphone.
    pub input: Option<(u32, bool)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    UseOutput(String),
    UseInput(String),
    SetInput(u32),
    ToggleInputMute,
}

pub fn live() -> Service<Sound, Command> {
    let (service, publisher, commands) = channel();
    tokio::spawn(supervise("sound", move || follow(publisher.clone())));
    tokio::spawn(run(commands));
    service
}

async fn follow(publisher: Publisher<Sound>) -> Result<(), String> {
    let mut events = Lines::start("env", &["LC_ALL=C", "pactl", "subscribe"])?;
    loop {
        match read().await {
            Ok(sound) => publisher.set(sound),
            Err(error) => {
                publisher.clear();
                return Err(error);
            }
        }
        while !concerns_devices(&events.next().await.ok_or("pactl ended")?) {}
        // a headset that connects is a dozen events
        let end = Instant::now() + Duration::from_millis(50);
        while let Ok(line) = timeout_at(end, events.next()).await {
            line.ok_or("pactl ended")?;
        }
    }
}

/// A volume step of a sink changes nothing here; one of a source is the microphone's.
fn concerns_devices(event: &str) -> bool {
    event.contains(" on source #") || event.contains(" on server") || (event.contains(" on sink #") && !event.contains("'change'"))
}

async fn read() -> Result<Sound, String> {
    // C: some locales write a decimal comma into the JSON
    let pactl = async |what: &[&str]| output("env", &[&["LC_ALL=C", "pactl", "-f", "json"], what].concat()).await;
    let (info, sinks, sources) = tokio::try_join!(pactl(&["info"]), pactl(&["list", "sinks"]), pactl(&["list", "sources"]))?;
    sound(&info, &sinks, &sources).map_err(|error| format!("pactl: {error}"))
}

#[derive(Deserialize)]
struct Server {
    default_sink_name: String,
    default_source_name: String,
}

#[derive(Deserialize)]
struct Node {
    name: String,
    description: String,
    mute: bool,
    volume: HashMap<String, Level>,
    #[serde(default)]
    properties: HashMap<String, serde_json::Value>,
}

#[derive(Deserialize)]
struct Level {
    value_percent: String,
}

impl Node {
    fn property(&self, name: &str) -> &str {
        self.properties.get(name).and_then(|value| value.as_str()).unwrap_or_default()
    }

    fn device(&self, default: &str, other: &'static str) -> Device {
        let kind = match self.property("device.form_factor") {
            "headset" | "headphone" | "hands-free" => "headset",
            _ if self.name.contains("hdmi") => "hdmi",
            _ => other,
        };
        Device { id: self.name.clone(), name: short(&self.description).into(), kind, active: self.name == default }
    }

    fn percent(&self) -> u32 {
        self.volume.values().filter_map(|level| level.value_percent.trim().trim_end_matches('%').parse().ok()).max().unwrap_or(0)
    }
}

fn sound(info: &str, sinks: &str, sources: &str) -> serde_json::Result<Sound> {
    let server: Server = serde_json::from_str(info)?;
    let sinks: Vec<Node> = serde_json::from_str(sinks)?;
    let mut sources: Vec<Node> = serde_json::from_str(sources)?;
    sources.retain(|source| source.property("device.class") != "monitor"); // what an output plays is not a microphone
    Ok(Sound {
        outputs: sinks.iter().map(|sink| sink.device(&server.default_sink_name, "speaker")).collect(),
        input: sources.iter().find(|source| source.name == server.default_source_name).map(|source| (source.percent(), source.mute)),
        inputs: sources.iter().map(|source| source.device(&server.default_source_name, "microphone")).collect(),
    })
}

/// Without the profile: "G435 Headset Digital Stereo (IEC958)" is "G435 Headset".
fn short(description: &str) -> &str {
    let name = description.strip_suffix(')').and_then(|text| text.rsplit_once(" (")).map_or(description, |(name, _)| name);
    let surround = name.rsplit_once(" Surround ").filter(|(_, channels)| channels.chars().all(|c| c.is_ascii_digit() || c == '.')).map(|(name, _)| name);
    let Some(name) = surround.or_else(|| [" Stereo", " Mono"].iter().find_map(|layout| name.strip_suffix(layout))) else { return description };
    [" Analog", " Digital"].iter().find_map(|kind| name.strip_suffix(kind)).unwrap_or(name)
}

/// One pactl at a time; of a drag that ran ahead only its last volume is set.
async fn run(mut commands: UnboundedReceiver<Command>) {
    let mut next = None;
    loop {
        let Some(mut command) = (match next.take() { None => commands.recv().await, waiting => waiting }) else { return };
        while let Command::SetInput(_) = command {
            match commands.try_recv() {
                Ok(later @ Command::SetInput(_)) => command = later,
                Ok(other) => { next = Some(other); break }
                Err(_) => break,
            }
        }
        // a new default takes the playing streams along
        let result = match command {
            Command::UseOutput(id) => output("pactl", &["set-default-sink", &id]).await,
            Command::UseInput(id) => output("pactl", &["set-default-source", &id]).await,
            Command::SetInput(percent) => output("pactl", &["set-source-volume", "@DEFAULT_SOURCE@", &format!("{percent}%")]).await,
            Command::ToggleInputMute => output("pactl", &["set-source-mute", "@DEFAULT_SOURCE@", "toggle"]).await,
        };
        if let Err(error) = result {
            eprintln!("sound: {error}");
        }
    }
}

pub fn mock() -> (Service<Sound, Command>, UnboundedReceiver<Command>) {
    let device = |id: &str, name: &str, kind, active| Device { id: id.into(), name: name.into(), kind, active };
    fixed(Some(Sound {
        outputs: vec![device("a", "Studio Headset", "headset", true), device("b", "Desk Speakers", "speaker", false)],
        inputs: vec![device("c", "USB Microphone", "microphone", true)],
        input: Some((74, false)),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pactl_lists() {
        let sinks = r#"[
            {"name": "hs", "description": "G435 Wireless Gaming Headset Digital Stereo (IEC958)", "mute": false,
             "volume": {"front-left": {"value_percent": "83%"}, "front-right": {"value_percent": "80%"}}, "properties": {"device.form_factor": "headset"}},
            {"name": "alsa_output.pci.hdmi-stereo", "description": "Navi 10 HDMI Audio Digital Stereo (HDMI)", "mute": false, "volume": {}},
            {"name": "pci", "description": "Built-in Audio Analog Stereo", "mute": true, "volume": {"mono": {"value_percent": "5%"}}}]"#;
        let sources = r#"[
            {"name": "hs.monitor", "description": "Monitor of G435", "mute": false, "volume": {}, "properties": {"device.class": "monitor"}},
            {"name": "mic", "description": "USB Microphone Mono", "mute": true, "volume": {"left": {"value_percent": "83%"}, "right": {"value_percent": "80%"}}, "properties": {"device.class": "sound"}}]"#;
        let device = |id: &str, name: &str, kind, active| Device { id: id.into(), name: name.into(), kind, active };
        let read = |source| sound(&format!(r#"{{"default_sink_name": "pci", "default_source_name": "{source}"}}"#), sinks, sources).unwrap();
        assert_eq!(read("mic"), Sound {
            outputs: vec![
                device("hs", "G435 Wireless Gaming Headset", "headset", false), device("alsa_output.pci.hdmi-stereo", "Navi 10 HDMI Audio", "hdmi", false),
                device("pci", "Built-in Audio", "speaker", true),
            ],
            inputs: vec![device("mic", "USB Microphone", "microphone", true)], input: Some((83, true)),
        });
        assert_eq!(read("hs.monitor").input, None, "without a microphone the default source is a monitor");
        assert!(sound("{}", sinks, sources).is_err());
    }

    #[test]
    fn names_without_the_profile() {
        assert_eq!(short("Receiver Digital Surround 5.1 (HDMI)"), "Receiver");
        assert_eq!(["AirPods Pro", "Desk (left)", "Loud Stereo", "Surround Bar"].map(short), ["AirPods Pro", "Desk (left)", "Loud", "Surround Bar"]);
    }

    #[test]
    fn events() {
        for event in ["Event 'change' on server #0", "Event 'new' on sink #5", "Event 'remove' on source #7", "Event 'change' on source #7"] {
            assert!(concerns_devices(event), "{event}");
        }
        for event in ["Event 'change' on sink #52", "Event 'new' on sink-input #5", "Event 'new' on source-output #5", "Event 'change' on client #1"] {
            assert!(!concerns_devices(event), "{event}");
        }
    }

    #[tokio::test]
    #[ignore = "reads the running sound server"]
    async fn live() {
        let mut seen = super::live().watch();
        seen.changed().await.unwrap();
        println!("{:#?}", *seen.borrow());
    }
}
