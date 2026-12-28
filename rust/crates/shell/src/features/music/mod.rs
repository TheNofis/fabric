//! What plays, with its controls (Super+M).

use crate::feature::{Cx, Effect, Feature, Page};
use iced::{
    Alignment::Center, Element, Length::Fill, Padding, Rectangle, Subscription, Task, advanced::widget::{Id, Operation, operate, operation::{Focusable, Outcome}},
    font::Weight, keyboard::{Key, Modifiers, key::Named}, widget::{column, container, row, stack},
};
use shell_core::{Update, services::player::{Command, Track}};
use shell_ui::{Cover, digits, glyph, hint, label, line, panel, picture, pressable, pressable::Look, slider, theme::size};
use std::{path::PathBuf, time::{Duration, Instant}};

const WIDTH: f32 = 440.0;
const PADDING: f32 = 12.0;
const RADIUS: f32 = shell_ui::theme::PANEL;
const COVER: f32 = 104.0;
/// An arrow key moves this far.
const STEP: Duration = Duration::from_secs(5);
/// Containers of the controls that take the same keys as the page.
const BUTTONS: [&str; 2] = ["music-source", "music-buttons"];
const TIMELINE: [&str; 1] = ["music-timeline"];

#[derive(Default)]
pub struct Music {
    /// The file `cover` was made from, or will be.
    art: Option<PathBuf>,
    cover: Option<Cover>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Command(Command),
    /// To this share of the track.
    Seek(f32),
    /// Draws the position again.
    Tick,
    Cover(PathBuf, Option<Cover>),
}

impl Feature for Music {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        match message {
            Message::Command(command) => cx.services.player.send(command),
            Message::Seek(share) => {
                if let Some(length) = track(cx).and_then(|track| track.length) {
                    cx.services.player.send(Command::Seek(length.mul_f32(share.clamp(0.0, 1.0))));
                }
            }
            Message::Tick => {}
            Message::Cover(path, cover) => if self.art.as_ref() == Some(&path) { self.cover = cover },
        }
        Effect::none()
    }

    /// Unseen too: the panel opens with its cover.
    fn changed(&mut self, update: &Update, cx: Cx<'_>) -> Effect<Message> {
        let art = track(cx).and_then(|track| track.art.clone());
        if !matches!(update, Update::Player(_)) || art == self.art {
            return Effect::none();
        }
        self.art.clone_from(&art);
        let Some(path) = art else {
            self.cover = None;
            return Effect::none();
        };
        // the old one stays until the new one is ready
        let file = path.clone();
        let load = async move { tokio::task::spawn_blocking(move || Cover::load(&file, COVER)).await.ok().flatten() };
        Effect::task(Task::perform(load, move |cover| Message::Cover(path.clone(), cover)))
    }

    fn key(&mut self, key: &Key, _modifiers: Modifiers, cx: Cx<'_>) -> Option<Effect<Message>> {
        let backwards = match key {
            Key::Named(Named::Space) => return Some(unless_focused(&BUTTONS, Message::Command(Command::PlayPause))),
            Key::Character(space) if space == " " => return Some(unless_focused(&BUTTONS, Message::Command(Command::PlayPause))),
            Key::Named(Named::ArrowLeft) => true,
            Key::Named(Named::ArrowRight) => false,
            _ => return None,
        };
        let track = track(cx).filter(|track| track.length.is_some())?;
        let now = track.position(Instant::now());
        let to = if backwards { now.saturating_sub(STEP) } else { now + STEP };
        Some(unless_focused(&TIMELINE, Message::Command(Command::Seek(to))))
    }

    fn subscription(&self, cx: Cx<'_>) -> Subscription<Message> {
        if cx.open.is(&Page::Music) && track(cx).is_some_and(|track| track.playing && track.length.is_some()) {
            iced::time::every(Duration::from_millis(500)).map(|_| Message::Tick)
        } else {
            Subscription::none()
        }
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let players = cx.world.player.as_ref().map_or(0, |player| player.players);
        let Some(track) = track(cx) else {
            let (title, text) = match (&cx.world.player, players) {
                (None, _) => ("…", ""),
                (_, 0) => ("Nothing is playing", "Start a track in any player and it shows up here"),
                _ => ("Nothing is playing", "Press play to go on where the player stopped"),
            };
            let words = column![line(title, size::TITLE, Weight::Semibold, t.fg, t), line(text, size::BODY, Weight::Normal, t.muted, t)].spacing(4);
            let mut content = column![row![cover(None, cx), words].spacing(16).align_y(Center)].spacing(PADDING);
            if players > 0 {
                content = content.push(buttons(false, cx));
            }
            return panel(content.width(WIDTH - 2.0 * PADDING), RADIUS, PADDING, t);
        };

        let mut words = column![line(&track.title, size::TITLE, Weight::Semibold, t.fg, t)].spacing(4);
        if !track.artist.is_empty() {
            words = words.push(line(&track.artist, size::BODY, Weight::Normal, t.muted, t));
        }
        words = words.push(container(source(track, players, cx)).padding(Padding::ZERO.top(4)));
        let mut content = column![row![cover(self.cover.as_ref(), cx), words].spacing(16).align_y(Center)].spacing(PADDING);
        if let Some(length) = track.length {
            let position = track.position(Instant::now());
            let share = |time: Duration| time.as_secs_f32() / length.as_secs_f32();
            let time = |time, side| container(digits(clock(time), size::SMALL, Weight::Medium, t.muted, t)).width(if length < Duration::from_secs(3600) { 34 } else { 50 }).align_x(side);
            let bar = container(slider(share(position), Message::Seek, t).step(share(STEP))).id(TIMELINE[0]).width(Fill);
            content = content.push(row![time(position, iced::Alignment::Start), bar, time(length, iced::Alignment::End)].spacing(8).align_y(Center));
        }
        let content = content.push(buttons(track.playing, cx)).width(WIDTH - 2.0 * PADDING);
        panel(content, RADIUS, PADDING, t)
    }
}

fn track(cx: Cx<'_>) -> Option<&Track> {
    cx.world.player.as_ref()?.track.as_ref()
}

/// The note stays under the picture: a cover may be transparent.
fn cover<'a>(cover: Option<&Cover>, cx: Cx<'a>) -> Element<'a, Message> {
    let t = cx.tokens;
    let radius = RADIUS - PADDING;
    let fill = t.hover;
    let note = container(glyph("󰝚", 40.0, 40.0, t.faint, t)).center(COVER)
        .style(move |_| container::Style { background: Some(fill.into()), border: iced::border::rounded(radius), ..container::Style::default() });
    stack![note].push(cover.map(|cover| picture(cover.picture.clone(), COVER, radius))).into()
}

/// Which player it is; with several, a button to the next one.
fn source<'a>(track: &'a Track, players: usize, cx: Cx<'a>) -> Element<'a, Message> {
    let t = cx.tokens;
    let name = row![glyph(if track.phone { "󰄜" } else { "󰍹" }, 14.0, 16.0, t.muted, t), container(label(&track.source, size::SMALL, Weight::Medium, t.muted, t)).max_width(200).clip(true)]
        .spacing(6).align_y(Center);
    if players < 2 {
        return container(name).center_y(32).into();
    }
    let content = container(name.push(glyph("󰓡", 14.0, 16.0, t.muted, t))).center_y(32).padding([0, 12]);
    let button = pressable(content, Look { rest: t.card_hover, hover: t.hover, pressed: t.pressed, radius: 8.0 }, t).on_press(Message::Command(Command::Source));
    container(hint(button, "Hand over to the next player", t)).id(BUTTONS[0]).into()
}

fn buttons<'a>(playing: bool, cx: Cx<'a>) -> Element<'a, Message> {
    let t = cx.tokens;
    let button = |icon, words, command, slot: f32, look, color| {
        hint(pressable(container(glyph(icon, 24.0, 24.0, color, t)).center(slot), look, t).on_press(Message::Command(command)), words, t)
    };
    let main = Look { rest: t.accent_fill, hover: t.accent_fill_hover, pressed: t.accent_fill_active, radius: 999.0 };
    let (icon, words) = if playing { ("󰏤", "Pause") } else { ("󰐊", "Play") };
    let row = row![
        button("󰒮", "Previous", Command::Previous, 40.0, Look::quiet(t, 999.0), t.icon),
        button(icon, words, Command::PlayPause, 44.0, main, t.ink),
        button("󰒭", "Next", Command::Next, 40.0, Look::quiet(t, 999.0), t.icon),
    ].spacing(12).align_y(Center);
    container(container(row).id(BUTTONS[1])).center_x(Fill).into()
}

/// 1:01, 1:00:00
fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// A focused control answers the key itself: the page must not do it once more.
fn unless_focused(scopes: &'static [&'static str], message: Message) -> Effect<Message> {
    let task = operate(FocusIn { scopes, entered: false, inside: false, found: false });
    Effect::task(task.then(move |focused: bool| if focused { Task::none() } else { Task::done(message.clone()) }))
}

struct FocusIn {
    scopes: &'static [&'static str],
    entered: bool,
    inside: bool,
    found: bool,
}

impl Operation<bool> for FocusIn {
    fn container(&mut self, id: Option<&Id>, _bounds: Rectangle) {
        self.entered = id.is_some_and(|id| self.scopes.iter().any(|scope| *id == Id::new(scope)));
    }

    fn traverse(&mut self, walk: &mut dyn FnMut(&mut dyn Operation<bool>)) {
        let outer = self.inside;
        self.inside |= std::mem::take(&mut self.entered);
        walk(self);
        self.inside = outer;
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        self.found |= self.inside && state.is_focused();
    }

    fn finish(&self) -> Outcome<bool> {
        Outcome::Some(self.found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{bench, shot};
    use iced_test::simulator;
    use shell_core::services::player::{self, Player};
    use tokio::sync::mpsc::UnboundedReceiver;

    fn sent(commands: &mut UnboundedReceiver<Command>) -> Vec<Command> {
        std::iter::from_fn(|| commands.try_recv().ok()).collect()
    }

    #[test]
    fn times() {
        assert_eq!([0, 61, 3600, 8133].map(|seconds| clock(Duration::from_secs(seconds))), ["0:00", "1:01", "1:00:00", "2:15:33"]);
    }

    #[test]
    fn the_controls_command_the_player() {
        let mut bench = bench();
        let mut commands;
        (bench.services.player, commands) = player::mock();
        let mut music = Music::default();
        let mut click = |bench: &crate::testing::Bench, what: &str| {
            let mut ui = simulator(music.view(bench.cx()));
            ui.click(what).unwrap();
            let messages: Vec<_> = ui.into_messages().collect();
            for message in messages {
                let _ = music.update(message, bench.cx());
            }
            sent(&mut commands)
        };
        assert_eq!(click(&bench, "󰐊"), [Command::PlayPause]);
        assert_eq!(click(&bench, "󰒮"), [Command::Previous]);
        assert_eq!(click(&bench, "󰒭"), [Command::Next]);
        assert_eq!(click(&bench, "iPhone Spotify"), [Command::Source]);
        let world = bench.world.player.as_mut().unwrap();
        world.players = 1;
        assert!(click(&bench, "iPhone Spotify").is_empty(), "nowhere to switch to");
        bench.world.player = Some(Player { track: None, players: 1 });
        assert_eq!(click(&bench, "󰐊"), [Command::PlayPause], "a stopped player can be started");
        let _ = music.update(Message::Seek(0.5), bench.cx());
        assert!(sent(&mut commands).is_empty(), "nothing to seek in");
        bench.world = shell_core::World::mock();
        let _ = music.update(Message::Seek(0.5), bench.cx());
        assert_eq!(sent(&mut commands), [Command::Seek(Duration::from_secs(134))]);
    }

    #[test]
    fn ticks_only_while_it_is_seen_and_moves() {
        let mut bench = bench();
        let music = Music::default();
        let ticks = |bench: &crate::testing::Bench| iced::advanced::subscription::into_recipes(music.subscription(bench.cx())).len();
        let playing = |bench: &mut crate::testing::Bench, playing| bench.world.player.as_mut().unwrap().track.as_mut().unwrap().playing = playing;
        playing(&mut bench, true);
        assert_eq!(ticks(&bench), 0);
        bench.open.page = Some(Page::Music);
        assert_eq!(ticks(&bench), 1);
        playing(&mut bench, false);
        assert_eq!(ticks(&bench), 0);
    }

    #[test]
    fn a_late_cover_of_another_track_is_dropped() {
        let mut bench = bench();
        let mut music = Music::default();
        let cover = || Some(Cover { picture: iced::widget::image::Handle::from_rgba(1, 1, vec![0; 4]) });
        for name in ["/one", "/two"] {
            bench.world.player.as_mut().unwrap().track.as_mut().unwrap().art = Some(name.into());
            let _ = music.changed(&Update::Player(None), bench.cx());
        }
        let _ = music.update(Message::Cover("/one".into(), cover()), bench.cx());
        assert!(music.cover.is_none());
        let _ = music.update(Message::Cover("/two".into(), cover()), bench.cx());
        assert!(music.cover.is_some());
        bench.world.player = None;
        let _ = music.changed(&Update::Player(None), bench.cx());
        assert!(music.cover.is_none());
    }

    /// Space on a focused button presses it; the page must not play or pause as well.
    #[test]
    fn a_focused_control_keeps_its_key() {
        use iced::advanced::widget::operation::focusable::focus;
        use iced_test::runtime::{UserInterface, user_interface::Cache};
        let bench = bench();
        let mut renderer = iced::Renderer::new(iced::Font::DEFAULT, 16.into());
        let quiet = |id: &'static str| pressable("x", Look::quiet(&bench.tokens, 4.0), &bench.tokens).on_press(Message::Tick).id(id);
        let page = iced::widget::column![quiet("outside"), container(row![quiet("inside")]).id(BUTTONS[1])];
        let mut ui: UserInterface<'_, Message, iced::Theme, iced::Renderer> = UserInterface::build(page, iced::Size::new(200.0, 200.0), Cache::default(), &mut renderer);
        for (id, expected) in [("outside", false), ("inside", true)] {
            ui.operate(&renderer, &mut focus::<()>(id.into()));
            let mut found = FocusIn { scopes: &BUTTONS, entered: false, inside: false, found: false };
            ui.operate(&renderer, &mut iced::advanced::widget::operation::black_box(&mut found));
            assert_eq!(found.found, expected, "{id}");
        }
    }

    /// SHOTS=/some/dir cargo test -p fabric-shell music::tests::shots; a cover.jpg there is used as the cover.
    #[test]
    fn shots() {
        let mut bench = bench();
        let size = (WIDTH + 32.0, 260.0);
        let art = std::env::var_os("SHOTS").map(|directory| PathBuf::from(directory).join("cover.jpg")).filter(|path| path.exists());
        let mut music = Music::default();
        shot("music-no-cover", size, music.view(bench.cx()));
        {
            let player = bench.world.player.as_mut().unwrap();
            let track = player.track.as_mut().unwrap();
            track.playing = true;
        }
        music.cover = art.and_then(|art| Cover::load(&art, COVER));
        shot("music-cover", size, music.view(bench.cx()));
        {
            let player = bench.world.player.as_mut().unwrap();
            player.players = 1;
            let track = player.track.as_mut().unwrap();
            track.title = "A Very Long Title of a Lecture That Nobody Will Read to the End (Remastered)".into();
            track.artist = "Someone, Someone Else, and the Philharmonic Orchestra of a Large City".into();
            (track.source, track.phone, track.length, track.at.0) = ("Chromium".into(), false, Some(Duration::from_secs(8133)), Duration::from_secs(4000));
        }
        shot("music-long", size, music.view(bench.cx()));
        bench.world.player = Some(Player::default());
        shot("music-empty", size, Music::default().view(bench.cx()));
        bench.world.player = Some(Player { track: None, players: 1 });
        shot("music-stopped", size, Music::default().view(bench.cx()));
    }
}
