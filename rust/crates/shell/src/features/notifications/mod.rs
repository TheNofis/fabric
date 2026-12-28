//! The notification center (its page) and the popped up cards (the `Toasts` surface).

mod corner;
mod view;

use crate::feature::{Action, Cx, Effect, Feature, Page};
use iced::{Element, Size, Task};
use shell_core::{process, services::notifications::{Command, Record}};
use std::{collections::HashSet, time::Duration};

/// Width of the `Toasts` surface.
pub const WIDTH: u32 = 400;
/// How long Clear waits for the second press.
const CONFIRM: Duration = Duration::from_secs(3);

/// Application and title: a chat's title is the person.
type Sender = (String, String);

#[derive(Default)]
pub struct Notifications {
    /// Stacks opened with "2 more".
    unfolded: HashSet<Sender>,
    /// Clear was pressed once.
    armed: bool,
    /// A timer of an earlier press is ignored.
    arming: u64,
    popups: Size,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// The stack of popups took this size: only there the surface takes clicks.
    Resized(Size),
    /// A click on a card.
    Press(i64),
    Act(i64, String),
    Delete(i64),
    /// The pointer came to a popup, or left it.
    Hold(i64, bool),
    Unfold(Sender),
    Focus(bool),
    Clear,
    Expired(u64),
    Link(String),
}

impl Feature for Notifications {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        let send = |command| cx.services.notifications.send(command);
        // what the click opens gets the keyboard, not the center
        let leave = || if cx.open.is(&Page::Notifications) { Action::Close.into() } else { Effect::none() };
        match message {
            Message::Resized(size) => self.popups = size,
            Message::Press(id) => {
                if !find(cx, id).is_some_and(|record| record.default_action) {
                    send(Command::Hide(id));
                    return Effect::none();
                }
                send(Command::Invoke { id, action: "default".into() });
                return leave();
            }
            Message::Act(id, action) => {
                // the phone's own Reply; other applications know better what theirs does
                let text = find(cx, id).filter(|record| action == "reply" && ["tether", "iphone"].iter().any(|app| record.app.eq_ignore_ascii_case(app)));
                if let Some(text) = text {
                    send(Command::Delete(id));
                    return Action::Conversation(text.title.clone()).into();
                }
                let copied = action == "copy-code";
                send(Command::Invoke { id, action });
                return if copied { Effect::none() } else { leave() };
            }
            Message::Delete(id) => send(Command::Delete(id)),
            Message::Hold(id, on) => send(Command::Hold(id, on)),
            Message::Unfold(sender) => if !self.unfolded.remove(&sender) { self.unfolded.insert(sender); },
            Message::Focus(on) => send(Command::SetFocus(on)),
            Message::Clear if self.armed => {
                self.armed = false;
                send(Command::Clear);
            }
            Message::Clear => {
                (self.armed, self.arming) = (true, self.arming + 1);
                let arming = self.arming;
                return Effect::task(Task::perform(async { tokio::time::sleep(CONFIRM).await }, move |()| Message::Expired(arming)));
            }
            Message::Expired(arming) => self.armed &= arming != self.arming,
            Message::Link(address) => {
                process::launch("xdg-open", &[&address]);
                return leave();
            }
        }
        Effect::none()
    }

    fn closed(&mut self, _cx: Cx<'_>) {
        self.armed = false;
        self.unfolded.clear();
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        self.center(cx)
    }
}

fn find<'a>(cx: Cx<'a>, id: i64) -> Option<&'a Record> {
    let state = cx.world.notifications.as_ref()?;
    state.popups.iter().chain(&state.history).find(|record| record.id == id).map(|record| &**record)
}

impl Notifications {
    /// The popups are on the screen. Not over the open center: it stands in the same place and has them all.
    pub fn visible(&self, cx: Cx<'_>) -> bool {
        !cx.open.is(&Page::Notifications) && cx.world.notifications.as_ref().is_some_and(|n| !n.popups.is_empty())
    }

    /// The part of the `Toasts` surface that takes clicks, from its top left corner.
    pub fn region(&self) -> Size {
        self.popups
    }

    /// The `Toasts` surface.
    pub fn toasts<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        self.popups(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Bench, bench, shot};
    use iced_test::{Simulator, simulator};
    use shell_core::{icon::Icon, services::notifications::mock};
    use std::sync::Arc;
    use tokio::sync::mpsc::UnboundedReceiver;

    struct Harness {
        feature: Notifications,
        bench: Bench,
        commands: UnboundedReceiver<Command>,
    }

    fn harness() -> Harness {
        let mut bench = bench();
        let (service, commands) = mock();
        bench.services.notifications = service;
        bench.open.page = Some(Page::Notifications);
        Harness { feature: Notifications::default(), bench, commands }
    }

    impl Harness {
        /// Acts on the center or the popups, then handles the messages like the application would.
        fn act(&mut self, popups: bool, act: impl FnOnce(&mut Simulator<'_, Message>)) -> (Vec<Command>, Vec<Action>) {
            let cx = self.bench.cx();
            let mut ui = simulator(if popups { self.feature.toasts(cx) } else { self.feature.view(cx) });
            act(&mut ui);
            let messages: Vec<_> = ui.into_messages().collect();
            let actions = messages.into_iter().flat_map(|message| self.feature.update(message, cx).actions).collect();
            (std::iter::from_fn(|| self.commands.try_recv().ok()).collect(), actions)
        }

        fn click(&mut self, popups: bool, words: &str) -> (Vec<Command>, Vec<Action>) {
            self.act(popups, |ui| { ui.click(words).unwrap(); })
        }

        fn edit(&mut self, id: i64, change: impl Fn(&mut Record)) {
            let state = self.bench.world.notifications.as_mut().unwrap();
            for record in state.history.iter_mut().chain(&mut state.popups).filter(|record| record.id == id) {
                change(Arc::make_mut(record));
            }
        }
    }

    fn invoke(id: i64, action: &str) -> Command {
        Command::Invoke { id, action: action.into() }
    }

    #[test]
    fn cards_and_their_buttons() {
        process::disable();
        let mut h = harness();
        assert_eq!(h.click(false, "Ship the new shell panels"), (vec![invoke(3, "default")], vec![Action::Close]));
        assert_eq!(h.click(false, "Reply"), (vec![invoke(1, "reply")], vec![Action::Close]), "not the card under it");
        h.edit(1, |record| record.app = "Tether".into());
        assert_eq!(h.click(false, "Reply"), (vec![Command::Delete(1)], vec![Action::Conversation("Anna".into())]), "answered here");
        h.edit(1, |record| (record.default_action, record.actions) = (false, vec![("copy-code".into(), "Copy 1234".into())]));
        assert_eq!(h.click(false, "Copy 1234"), (vec![invoke(1, "copy-code")], vec![]));
        assert_eq!(h.click(false, "Are we still on for lunch? I can book the place on the corner, they have a table at one.").0, [], "nothing to open");
        h.edit(1, |record| record.body = "see https://a.b".into());
        assert_eq!(h.act(false, |ui| {
            // the middle of the text: the address is its right half
            let found = ui.find("Anna").unwrap();
            ui.point_at((found.bounds().x + 50.0, found.bounds().y + 26.0));
            let _ = ui.simulate(iced_test::simulator::click());
        }), (vec![], vec![Action::Close]), "a link is not a press on the card");
        h.bench.open.page = None;
        let (commands, actions) = h.act(true, |ui| {
            let at = ui.find("Anna").unwrap().bounds().center();
            ui.point_at(at);
            let _ = ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: at })]);
            let _ = ui.simulate(iced_test::simulator::click());
        });
        assert_eq!((commands.last(), actions), (Some(&Command::Hide(1)), vec![]));
        assert_eq!(commands[0], Command::Hold(1, true), "its time stands still under the pointer");
    }

    #[test]
    fn delete_takes_the_place_of_the_time() {
        let mut h = harness();
        h.bench.world.notifications.as_mut().unwrap().history.truncate(1);
        // the corner of the only card: under the header and the day
        let deleted = h.act(false, |ui| {
            for y in (60..130).step_by(8) {
                ui.point_at((400.0 - 12.0 - 22.0, y as f32));
                let _ = ui.simulate(iced_test::simulator::click());
            }
        }).0;
        assert!(deleted.contains(&Command::Delete(1)), "{deleted:?}");
    }

    #[test]
    fn stacks_focus_and_clear() {
        let _runtime = tokio::runtime::Runtime::new().unwrap();
        let _guard = _runtime.enter();
        let mut h = harness();
        assert!(h.act(false, |ui| assert!(ui.find("Morning!").is_err())).0.is_empty());
        h.click(false, "1 more");
        h.act(false, |ui| { ui.find("Morning!").unwrap(); });
        h.click(false, "Show less");
        h.act(false, |ui| assert!(ui.find("Morning!").is_err()));

        assert_eq!(h.click(false, "Clear").0, []);
        let stale = h.feature.arming - 1;
        let _ = h.feature.update(Message::Expired(stale), h.bench.cx());
        assert_eq!(h.click(false, "Clear 5?").0, [Command::Clear]);
        h.click(false, "Clear");
        h.feature.closed(h.bench.cx());
        assert_eq!(h.click(false, "Clear").0, [], "asks again");

        assert_eq!(h.click(false, "󰂚").0, [Command::SetFocus(true)]);
        h.bench.world.notifications.as_mut().unwrap().focus = true;
        assert_eq!(h.click(false, "󰂛").0, [Command::SetFocus(false)]);
        assert!(!h.feature.visible(h.bench.cx()), "the center has them");
        h.bench.open.page = None;
        assert!(h.feature.visible(h.bench.cx()));
    }

    #[test]
    fn only_the_cards_take_clicks() {
        let mut h = harness();
        h.act(true, |ui| { let _ = ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(iced::time::Instant::now()))]); });
        assert!(h.feature.region().width == WIDTH as f32 && (60.0..200.0).contains(&h.feature.region().height), "{:?}", h.feature.region());
    }

    fn picture(width: u32, height: u32) -> Option<Icon> {
        let pixels = (0..height).flat_map(|y| (0..width).flat_map(move |x| [(x * 255 / width) as u8, (y * 255 / height) as u8, 160, 255])).collect();
        Some(Icon::Rgba { width, height, pixels })
    }

    #[test]
    fn shots() {
        let mut h = harness();
        let state = h.bench.world.notifications.as_mut().unwrap();
        state.popups = state.history[..4].iter().filter(|record| record.id != 2).cloned().collect();
        h.edit(1, |record| record.avatar = picture(80, 80));
        h.edit(3, |record| {
            record.icon = picture(20, 20);
            record.body = "The build is green, see https://ci.example.org/builds/4821/a/very/long/path/that/does/not/fit?in=one&line=of_it. Then tell the team, and close the list before the evening: there are three more after it, and nobody has looked at them yet.".into();
            record.actions = ["Open the build", "Snooze for an hour", "Done"].map(|title| (title.into(), title.into())).into();
        });
        h.edit(5, |record| (record.app, record.title, record.image) = (String::new(), "A very long title of a screenshot that somebody has just taken and saved to Pictures".into(), picture(352, 198)));
        shot("center", (432.0, 1000.0), h.feature.view(h.bench.cx()));
        shot("popups", (432.0, 640.0), h.feature.toasts(h.bench.cx()));
        h.feature.armed = true;
        h.feature.unfolded.insert(("Messages".into(), "Anna".into()));
        h.bench.world.notifications.as_mut().unwrap().focus = true;
        shot("center-asks", (432.0, 1000.0), h.feature.view(h.bench.cx()));
        h.bench.world.notifications = Some(Default::default());
        shot("center-empty", (432.0, 240.0), h.feature.view(h.bench.cx()));
        h.bench.world.notifications = None;
        shot("center-unknown", (432.0, 160.0), h.feature.view(h.bench.cx()));
    }
}
