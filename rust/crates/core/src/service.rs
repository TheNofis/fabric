//! Service: one external source as its latest value and a queue of commands.

use std::{fmt::Display, time::Duration};
use tokio::sync::{mpsc, watch};

/// Commands of a read-only source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Never {}

/// `None` until the source answered for the first time.
#[derive(Debug)]
pub struct Service<T, C = Never> {
    state: watch::Receiver<Option<T>>,
    commands: mpsc::UnboundedSender<C>,
}

impl<T, C> Clone for Service<T, C> {
    fn clone(&self) -> Self {
        Self { state: self.state.clone(), commands: self.commands.clone() }
    }
}

impl<T, C> Service<T, C> {
    pub fn watch(&self) -> watch::Receiver<Option<T>> {
        self.state.clone()
    }

    /// Never blocks. The result, or the error, comes back as a new value.
    pub fn send(&self, command: C) {
        let _ = self.commands.send(command);
    }
}

/// The service's own end. Clone it freely between its tasks.
#[derive(Debug)]
pub struct Publisher<T>(watch::Sender<Option<T>>);

impl<T> Clone for Publisher<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Clone + PartialEq> Publisher<T> {
    /// Subscribers wake only if the value changed.
    pub fn set(&self, value: T) {
        self.0.send_if_modified(|old| {
            let changed = old.as_ref() != Some(&value);
            if changed {
                *old = Some(value);
            }
            changed
        });
    }

    pub fn get(&self) -> Option<T> {
        self.0.borrow().clone()
    }

    /// The source is gone: views show "unknown" again.
    pub fn clear(&self) {
        self.0.send_if_modified(|old| old.take().is_some());
    }
}

pub fn channel<T, C>() -> (Service<T, C>, Publisher<T>, mpsc::UnboundedReceiver<C>) {
    let (sender, state) = watch::channel(None);
    let (commands, receiver) = mpsc::unbounded_channel();
    (Service { state, commands }, Publisher(sender), receiver)
}

/// Runs a source until it ends well; after an error starts it again, waiting longer each time (1 s to 30 s).
pub async fn supervise<E: Display>(name: &str, mut run: impl AsyncFnMut() -> Result<(), E>) {
    let mut pause = 1;
    loop {
        let started = tokio::time::Instant::now();
        match run().await {
            Ok(()) => return,
            Err(error) => eprintln!("{name}: {error}"),
        }
        if started.elapsed() > Duration::from_secs(60) {
            pause = 1;
        }
        tokio::time::sleep(Duration::from_secs(pause)).await;
        pause = (pause * 2).min(30);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_changes_wake_subscribers() {
        let (service, publisher, _commands) = channel::<_, Never>();
        let mut seen = service.watch();
        publisher.set(1);
        seen.changed().await.unwrap();
        assert_eq!(*seen.borrow_and_update(), Some(1));
        publisher.set(1);
        assert!(!seen.has_changed().unwrap());
        publisher.clear();
        assert!(seen.has_changed().unwrap());
    }
}
