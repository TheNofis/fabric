//! Caps Lock. The layout comes from the compositor.

use super::fixed;
use crate::service::{Never, Service, channel};
use std::{fs, path::{Path, PathBuf}, time::Duration};
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keyboard {
    pub caps: bool,
}

pub fn live() -> Service<Keyboard> {
    let (service, publisher, _) = channel();
    tokio::spawn(async move {
        let mut leds = Vec::new();
        loop {
            // no compositor announces Caps Lock, but they all mirror it onto every keyboard's LED
            match caps(&leds) {
                Some(caps) => publisher.set(Keyboard { caps }),
                None => {
                    leds = find(Path::new("/sys/class/leds"));
                    match caps(&leds) {
                        Some(caps) => publisher.set(Keyboard { caps }),
                        None => publisher.clear(),
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(if leds.is_empty() { 1000 } else { 250 })).await;
        }
    });
    service
}

fn find(leds: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(leds).into_iter().flatten().flatten();
    entries.filter(|led| led.file_name().to_string_lossy().ends_with("::capslock")).map(|led| led.path().join("brightness")).collect()
}

/// `None`: no LEDs, or one is gone with its keyboard.
fn caps(leds: &[PathBuf]) -> Option<bool> {
    let lit: Option<Vec<bool>> = leds.iter().map(|led| Some(fs::read_to_string(led).ok()?.trim() != "0")).collect();
    lit.filter(|lit| !lit.is_empty()).map(|lit| lit.contains(&true))
}

pub fn mock() -> (Service<Keyboard>, UnboundedReceiver<Never>) {
    fixed(Some(Keyboard { caps: false }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leds() {
        let root = std::env::temp_dir().join(format!("shell-core-leds-{}", std::process::id()));
        for (led, brightness) in [("input2::capslock", "0\n"), ("input5::capslock", "1\n"), ("input5::numlock", "1\n")] {
            fs::create_dir_all(root.join(led)).unwrap();
            fs::write(root.join(led).join("brightness"), brightness).unwrap();
        }
        let all = find(&root);
        assert_eq!((all.len(), caps(&all)), (2, Some(true)));
        fs::remove_dir_all(root.join("input5::capslock")).unwrap();
        assert_eq!(caps(&all), None);
        assert_eq!(caps(&find(&root)), Some(false));
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(caps(&find(&root)), None);
    }
}
