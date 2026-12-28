//! The compositor behind one contract: Hyprland or driftwm, chosen by the environment.
//! What a compositor cannot do is absent from the value, and so from the bar.

mod drift;
mod hyprland;

use super::fixed;
use crate::{paths, service::{Service, channel}};
use std::env;
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub id: i32,
    pub name: String,
    pub output: String,
    pub focused: bool,
    /// Shown on its output, focused or not.
    pub visible: bool,
    pub urgent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Compositor {
    /// Sorted by id, special ones left out. Empty when the compositor has none.
    pub workspaces: Vec<Workspace>,
    pub focused_output: Option<String>,
    /// Short name of the active layout: "us", "ru".
    pub layout: Option<String>,
    /// Outer gaps of tiled windows (top, side), when there are any.
    pub gaps: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Focus(i32),
    /// The next (true) or previous workspace on the focused output.
    Cycle(bool),
}

#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Hyprland,
    Drift,
}

/// The desktop's name first: a nested or stale session may leave the other one's variables behind.
fn kind(desktop: &str, signature: &str) -> Option<Kind> {
    if desktop.split(':').any(|name| name.eq_ignore_ascii_case("driftwm")) {
        return Some(Kind::Drift);
    }
    (!signature.is_empty()).then_some(Kind::Hyprland)
}

pub fn live() -> Service<Compositor, Command> {
    let (service, publisher, commands) = channel();
    let var = |name| env::var(name).unwrap_or_default();
    let signature = var("HYPRLAND_INSTANCE_SIGNATURE");
    match kind(&var("XDG_CURRENT_DESKTOP"), &signature) {
        Some(Kind::Hyprland) => {
            hyprland::start(paths::runtime().join("hypr").join(signature), publisher, commands);
        }
        Some(Kind::Drift) => {
            let socket = env::var_os("DRIFTWM_SOCKET").map(Into::into)
                .unwrap_or_else(|| paths::runtime().join(format!("driftwm/ipc-{}.sock", var("WAYLAND_DISPLAY"))));
            drift::start(socket, publisher);
        }
        None => publisher.set(Compositor::default()),
    }
    service
}

pub fn mock() -> (Service<Compositor, Command>, UnboundedReceiver<Command>) {
    let workspaces = (1..=7).map(|id| Workspace {
        id, name: id.to_string(), output: super::outputs::MOCK.into(), focused: id == 4, visible: id == 4, urgent: false,
    });
    fixed(Some(Compositor {
        workspaces: workspaces.collect(), focused_output: Some(super::outputs::MOCK.into()), layout: Some("us".into()), gaps: Some((20, 30)),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_by_the_environment() {
        assert_eq!(kind("driftwm", ""), Some(Kind::Drift));
        assert_eq!(kind("wlroots:driftwm", "abc"), Some(Kind::Drift));
        assert_eq!(kind("Hyprland", "abc"), Some(Kind::Hyprland));
        assert_eq!(kind("GNOME", ""), None);
    }

    #[tokio::test]
    #[ignore = "reads the running compositor"]
    async fn live() {
        let mut state = super::live().watch();
        let value = tokio::time::timeout(std::time::Duration::from_secs(5), state.wait_for(Option::is_some)).await;
        println!("{:#?}", *value.unwrap().unwrap());
    }
}
