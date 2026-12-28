//! The wallpaper picture of one output: published again whenever the file is rewritten.

use super::fixed;
use crate::{paths, service::{Publisher, Service, channel}};
use std::{fs, path::PathBuf, time::{Duration, SystemTime}};
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wallpaper {
    pub path: PathBuf,
    pub modified: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Which output's picture to follow. Nothing is watched before the first one.
    Follow(String),
}

pub fn live() -> Service<Wallpaper, Command> {
    let (service, publisher, commands) = channel();
    tokio::spawn(follow(commands, publisher, paths::wallpaper));
    service
}

async fn follow(mut commands: UnboundedReceiver<Command>, publisher: Publisher<Wallpaper>, picture: impl Fn(&str) -> PathBuf) {
    let mut path = None;
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Follow(output)) => path = Some(picture(&output)),
                None => return,
            },
            _ = tokio::time::sleep(Duration::from_secs(2)), if path.is_some() => {}
        }
        let Some(path) = path.clone() else { continue };
        let file = path.clone();
        match tokio::task::spawn_blocking(move || fs::metadata(file)?.modified()).await {
            // the script writes the picture in place: leave a half-written one for the next round
            Ok(Ok(modified)) if modified.elapsed().is_ok_and(|age| age < Duration::from_secs(1)) => {}
            Ok(Ok(modified)) => publisher.set(Wallpaper { path, modified }),
            _ => publisher.clear(),
        }
    }
}

pub fn mock() -> (Service<Wallpaper, Command>, UnboundedReceiver<Command>) {
    fixed(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn follows_the_file() {
        let root = std::env::temp_dir().join(format!("shell-core-wallpaper-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let write = |age| {
            let modified = SystemTime::now() - Duration::from_secs(age);
            fs::File::create(root.join("DP-1")).unwrap().set_modified(modified).unwrap();
            Some(Wallpaper { path: root.join("DP-1"), modified })
        };
        let (service, publisher, commands) = channel();
        let folder = root.clone();
        tokio::spawn(follow(commands, publisher, move |output| folder.join(output)));
        let mut seen = service.watch();

        let first = write(100);
        service.send(Command::Follow("DP-1".into()));
        seen.changed().await.unwrap();
        assert_eq!(*seen.borrow_and_update(), first);
        let second = write(50);
        seen.changed().await.unwrap();
        assert_eq!(*seen.borrow_and_update(), second);
        service.send(Command::Follow("DP-2".into()));
        seen.changed().await.unwrap();
        assert_eq!(*seen.borrow_and_update(), None);
        fs::remove_dir_all(&root).unwrap();
    }
}
