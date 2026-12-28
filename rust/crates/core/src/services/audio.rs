//! The default output: volume and mute.

use super::fixed;
use crate::{process::{Lines, output}, service::{Publisher, Service, channel, supervise}};
use std::time::Duration;
use tokio::{sync::mpsc::UnboundedReceiver, time::{Instant, timeout_at}};

const SINK: &str = "@DEFAULT_AUDIO_SINK@";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Audio {
    /// Percent; above 100 is boost.
    pub volume: u32,
    pub muted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Percent points, negative is quieter.
    Step(i32),
    SetVolume(u32),
    ToggleMute,
}

pub fn live() -> Service<Audio, Command> {
    let (service, publisher, commands) = channel();
    tokio::spawn(supervise("audio", move || follow(publisher.clone())));
    tokio::spawn(run(commands));
    service
}

async fn follow(publisher: Publisher<Audio>) -> Result<(), String> {
    // C: the event texts are translated, the volume may get a decimal comma
    let mut events = Lines::start("env", &["LC_ALL=C", "pactl", "subscribe"])?;
    loop {
        match output("env", &["LC_ALL=C", "wpctl", "get-volume", SINK]).await.ok().as_deref().and_then(parse) {
            Some(audio) => publisher.set(audio),
            None => publisher.clear(),
        }
        while !concerns_output(&events.next().await.ok_or("pactl ended")?) {}
        // one key press is several events; the window is fixed, so a long drag still shows its way
        let end = Instant::now() + Duration::from_millis(30);
        while let Ok(line) = timeout_at(end, events.next()).await {
            line.ok_or("pactl ended")?;
        }
    }
}

/// The volume of a sink, or another default sink ('server').
fn concerns_output(event: &str) -> bool {
    event.contains("'change' on sink #") || event.contains("'change' on server")
}

/// "Volume: 0.45 [MUTED]"
fn parse(text: &str) -> Option<Audio> {
    let volume: f64 = text.strip_prefix("Volume: ")?.split_whitespace().next()?.parse().ok()?;
    Some(Audio { volume: (volume * 100.0).round() as u32, muted: text.contains("[MUTED]") })
}

/// One wpctl at a time; what arrives meanwhile becomes at most one volume change and one mute.
async fn run(mut commands: UnboundedReceiver<Command>) {
    while let Some(first) = commands.recv().await {
        let (volume, toggle) = collapse(std::iter::once(first).chain(std::iter::from_fn(|| commands.try_recv().ok())));
        if let Some(volume) = volume {
            wpctl(&["set-volume", "-l", "2", SINK, &volume]).await;
        }
        if toggle {
            wpctl(&["set-mute", SINK, "toggle"]).await;
        }
    }
}

async fn wpctl(args: &[&str]) {
    if let Err(error) = output("wpctl", args).await {
        eprintln!("audio: {error}");
    }
}

/// wpctl's volume argument ("40%", "5%+") and whether to toggle mute.
fn collapse(commands: impl Iterator<Item = Command>) -> (Option<String>, bool) {
    let (mut volume, mut step, mut toggle) = (None, 0i32, false);
    for command in commands {
        match command {
            Command::Step(points) => step = step.saturating_add(points),
            Command::SetVolume(percent) => (volume, step) = (Some(percent), 0),
            Command::ToggleMute => toggle = !toggle,
        }
    }
    let volume = match volume {
        Some(percent) => Some(format!("{}%", percent.saturating_add_signed(step))),
        None if step == 0 => None,
        None => Some(format!("{}%{}", step.unsigned_abs(), if step < 0 { '-' } else { '+' })),
    };
    (volume, toggle)
}

pub fn mock() -> (Service<Audio, Command>, UnboundedReceiver<Command>) {
    fixed(Some(Audio { volume: 68, muted: false }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wpctl_output() {
        assert_eq!(parse("Volume: 0.45 [MUTED]\n"), Some(Audio { volume: 45, muted: true }));
        assert_eq!(parse("Volume: 1.29\n"), Some(Audio { volume: 129, muted: false }));
        assert_eq!(parse("Translate ID error"), None);
    }

    #[test]
    fn events() {
        assert!(concerns_output("Event 'change' on sink #52"));
        assert!(concerns_output("Event 'change' on server #0"));
        assert!(!concerns_output("Event 'change' on sink-input #52"));
        assert!(!concerns_output("Event 'new' on client #90"));
    }

    #[test]
    fn a_burst_is_one_command() {
        use Command::*;
        let run = |commands: &[Command]| collapse(commands.iter().copied());
        assert_eq!(run(&[Step(5), Step(5), Step(-15)]), (Some("5%-".into()), false));
        assert_eq!(run(&[Step(5), ToggleMute, SetVolume(40), Step(2)]), (Some("42%".into()), true));
        assert_eq!(run(&[SetVolume(3), Step(-5)]), (Some("0%".into()), false));
        assert_eq!(run(&[Step(5), Step(-5), ToggleMute, ToggleMute]), (None, false));
    }
}
