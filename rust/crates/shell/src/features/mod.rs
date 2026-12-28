pub mod auth;
pub mod bar;
pub mod calendar;
pub mod claude;
pub mod control;
pub mod dayline;
pub mod desktop_clock;
pub mod launcher;
pub mod messages;
pub mod music;
pub mod notifications;
pub mod osd;
pub mod sysmon;
pub mod tray;

use crate::feature::{Cx, Effect, Feature, Page};
use auth::Auth;
use bar::Bar;
use calendar::Calendar;
use claude::Claude;
use control::Control;
use dayline::Dayline;
use desktop_clock::DesktopClock;
use launcher::Launcher;
use messages::Messages;
use music::Music;
use notifications::Notifications;
use osd::Osd;
use sysmon::Sysmon;
use tray::TrayMenu;

crate::features! {
    bar: Bar,
    launcher: Launcher,
    tray: TrayMenu,
    auth: Auth,
    calendar: Calendar,
    claude: Claude,
    control: Control,
    dayline: Dayline,
    desktop_clock: DesktopClock,
    messages: Messages,
    music: Music,
    notifications: Notifications,
    osd: Osd,
    sysmon: Sysmon,
}

/// One arm per page: `$feature` is the feature behind it, `$wrap` turns its messages into the application's.
macro_rules! of_page {
    (@shared $value:expr) => { &$value };
    (@exclusive $value:expr) => { &mut $value };
    ($page:expr, $features:expr, $take:ident, |$feature:ident, $wrap:ident| $call:expr) => {
    match $page {
        Page::Launcher => { let ($feature, $wrap) = (of_page!(@$take $features.launcher), FeatureMessage::Launcher); $call }
        Page::TrayMenu(_) => { let ($feature, $wrap) = (of_page!(@$take $features.tray), FeatureMessage::TrayMenu); $call }
        Page::Control => { let ($feature, $wrap) = (of_page!(@$take $features.control), FeatureMessage::Control); $call }
        Page::Notifications => { let ($feature, $wrap) = (of_page!(@$take $features.notifications), FeatureMessage::Notifications); $call }
        Page::Calendar => { let ($feature, $wrap) = (of_page!(@$take $features.calendar), FeatureMessage::Calendar); $call }
        Page::Dayline => { let ($feature, $wrap) = (of_page!(@$take $features.dayline), FeatureMessage::Dayline); $call }
        Page::Messages => { let ($feature, $wrap) = (of_page!(@$take $features.messages), FeatureMessage::Messages); $call }
        Page::Sysmon => { let ($feature, $wrap) = (of_page!(@$take $features.sysmon), FeatureMessage::Sysmon); $call }
        Page::Claude => { let ($feature, $wrap) = (of_page!(@$take $features.claude), FeatureMessage::Claude); $call }
        Page::Music => { let ($feature, $wrap) = (of_page!(@$take $features.music), FeatureMessage::Music); $call }
        Page::Auth => { let ($feature, $wrap) = (of_page!(@$take $features.auth), FeatureMessage::Auth); $call }
    }
} }

impl Features {
    pub fn page<'a>(&'a self, page: &Page, cx: Cx<'a>) -> iced::Element<'a, FeatureMessage> {
        of_page!(page, self, shared, |feature, wrap| feature.view(cx).map(wrap))
    }

    pub fn opened(&mut self, page: &Page, cx: Cx<'_>) -> Effect<FeatureMessage> {
        of_page!(page, self, exclusive, |feature, wrap| feature.opened(cx).map(wrap))
    }

    pub fn closed(&mut self, page: &Page, cx: Cx<'_>) {
        of_page!(page, self, exclusive, |feature, _wrap| feature.closed(cx));
    }

    pub fn key(&mut self, page: &Page, key: &iced::keyboard::Key, modifiers: iced::keyboard::Modifiers, cx: Cx<'_>) -> Option<Effect<FeatureMessage>> {
        Some(of_page!(page, self, exclusive, |feature, wrap| feature.key(key, modifiers, cx)?.map(wrap)))
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    /// Crates keep the layers apart; inside this one nothing else would stop a feature from using another.
    #[test]
    fn features_do_not_import_each_other() {
        fn check(directory: &Path) {
            for entry in fs::read_dir(directory).unwrap().map(Result::unwrap) {
                let path = entry.path();
                if path.is_dir() {
                    check(&path);
                } else {
                    assert!(!fs::read_to_string(&path).unwrap().contains("features::"), "{} imports a feature: use an Action", path.display());
                }
            }
        }
        let features = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/features");
        for entry in fs::read_dir(features).unwrap().map(Result::unwrap).filter(|e| e.path().is_dir()) {
            check(&entry.path());
        }
    }
}
