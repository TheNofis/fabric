//! Which layer surfaces exist. They are computed from the outputs and what is shown, never opened by hand:
//! the application opens and closes the difference.

use crate::feature::Page;
use shell_core::services::outputs::Output;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Surface {
    Bar(String),
    /// Under every window; clicks go through.
    Clock(String),
    /// Transparent, everything below the bar. On every output, so a click on any of them is a click outside.
    Overlay(String),
    /// The popped up notifications, in the top right corner.
    Toasts(String),
    /// Volume, brightness, layout: at the bottom, clicks go through.
    Osd(String),
}

impl Surface {
    pub fn output(&self) -> &str {
        match self { Self::Bar(output) | Self::Clock(output) | Self::Overlay(output) | Self::Toasts(output) | Self::Osd(output) => output }
    }
}

/// Where a page stands inside the Overlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// Under the bar slot it was opened from.
    UnderSlot,
    /// Under the bar's right end.
    Right,
    /// Centred, this share of the output's height below its top.
    Top(f32),
    /// In the middle of the output, over a dimmed desktop.
    Middle,
}

pub fn place(page: &Page) -> Place {
    match page {
        Page::Launcher => Place::Top(0.25),
        Page::Music => Place::Top(0.09),
        Page::Dayline | Page::Messages => Place::Top(0.16),
        Page::TrayMenu(_) | Page::Calendar | Page::Sysmon | Page::Claude => Place::UnderSlot,
        Page::Control | Page::Notifications => Place::Right,
        Page::Auth => Place::Middle,
    }
}

/// The open page and where. One at a time: opening a page replaces the previous one. Only the password dialog
/// stands over it.
#[derive(Debug, Default)]
pub struct Open {
    pub page: Option<Page>,
    pub dialog: bool,
    pub output: String,
    /// Left edge of the slot, in the output's coordinates.
    pub at: f32,
}

impl Open {
    pub fn is(&self, page: &Page) -> bool {
        self.page.as_ref() == Some(page)
    }

    /// The page that has the keyboard.
    pub fn top(&self) -> Option<Page> {
        if self.dialog { Some(Page::Auth) } else { self.page.clone() }
    }
}

/// Where the short-lived surfaces are, if shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub toasts: Option<String>,
    pub osd: Option<String>,
}

pub fn desired(outputs: &[Output], open: &Open, shown: &Shown) -> BTreeSet<Surface> {
    let overlay = open.top().is_some();
    outputs.iter().flat_map(|output| {
        let name = &output.name;
        let on = |place: &Option<String>| place.as_ref() == Some(name);
        [
            Some(Surface::Bar(name.clone())),
            Some(Surface::Clock(name.clone())),
            overlay.then(|| Surface::Overlay(name.clone())),
            on(&shown.toasts).then(|| Surface::Toasts(name.clone())),
            on(&shown.osd).then(|| Surface::Osd(name.clone())),
        ]
    }).flatten().collect()
}

/// The main output: the configured one if it is connected, otherwise the first.
pub fn primary<'a>(outputs: &'a [Output], configured: Option<&str>) -> Option<&'a Output> {
    outputs.iter().find(|output| Some(output.name.as_str()) == configured).or(outputs.first())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(name: &str) -> Output {
        Output { name: name.into(), width: 1920, height: 1080 }
    }

    #[test]
    fn surfaces_are_a_difference_of_sets() {
        let (one, two) = ([output("DP-1")], [output("DP-1"), output("HDMI-A-1")]);
        let (mut open, mut shown) = (Open::default(), Shown::default());
        let idle = desired(&one, &open, &shown);
        assert_eq!(idle.len(), 2);
        assert_eq!(desired(&two, &open, &shown).len(), 4);
        open.dialog = true;
        assert_eq!((open.top(), desired(&two, &open, &shown).len()), (Some(Page::Auth), 6));
        open = Open { page: Some(Page::Launcher), output: "DP-1".into(), ..Open::default() };
        assert_eq!((open.top(), desired(&two, &open, &shown).len()), (Some(Page::Launcher), 6));
        open.page = None;
        shown.toasts = Some("HDMI-A-1".into());
        assert_eq!(desired(&two, &open, &shown).difference(&idle).filter(|s| matches!(s, Surface::Toasts(_))).count(), 1);
        assert_eq!(desired(&one, &open, &shown), idle, "its output is gone");
        assert!(desired(&[], &open, &shown).is_empty());
    }

    #[test]
    fn primary_falls_back_when_unplugged() {
        let outputs = [output("HDMI-A-1"), output("DP-1")];
        assert_eq!(primary(&outputs, Some("DP-1")), Some(&outputs[1]));
        assert_eq!(primary(&outputs, Some("DP-9")), Some(&outputs[0]));
        assert_eq!(primary(&[], None), None);
    }
}
