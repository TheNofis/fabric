//! The month, under the bar's clock, and what is up next. A day or a note opens in Dayline.

use crate::{feature::{Action, Cx, Effect, Feature}, month::{self, Month, PADDING, WIDTH, marks, next_row, wheel}};
use iced::{Element, Padding, Subscription, font::Weight, keyboard::{Key, Modifiers}, widget::{column, container, operation}};
use jiff::civil::{Date, DateTime};
use shell_core::services::dayline::{Note, up_next};
use shell_ui::{heading, label, panel, separator, theme::size};

/// The day picked by the arrows: it has the focus, so Enter opens it.
const PICKED: &str = "calendar-picked";

#[derive(Default)]
pub struct Calendar {
    month: Month,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Month(month::Message),
    Open(Date),
}

impl Feature for Calendar {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        match message {
            Message::Month(month::Message::Pick(day)) | Message::Open(day) => return Action::Day(day).into(),
            Message::Month(message) => if let Some(now) = month::now(cx) { self.month.update(message, now.date()) },
        }
        Effect::none()
    }

    fn closed(&mut self, _cx: Cx<'_>) {
        *self = Self::default();
    }

    fn key(&mut self, key: &Key, _modifiers: Modifiers, cx: Cx<'_>) -> Option<Effect<Message>> {
        let today = month::now(cx)?.date();
        let message = self.month.key(key, today)?;
        self.month.update(message, today);
        Some(Effect::task(operation::focus(PICKED)))
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let Some(now) = month::now(cx) else { return panel(container(label("…", size::BODY, Weight::Normal, t.fg, t)).width(WIDTH), shell_ui::theme::PANEL, PADDING, t) };
        let notes: &[Note] = cx.world.dayline.as_ref().map_or(&[], |dayline| &dayline.notes);
        let month = self.month.view(now.date(), &marks(notes.iter(), now), Some(PICKED), t).map(Message::Month);
        let next: Vec<_> = up_next(notes.iter(), now, 3).into_iter().filter_map(|note| Some(next_row(note, now, Message::Open(note.day?), t))).collect();
        let next = (!next.is_empty()).then(|| {
            let summary = summary(notes, now).map(|words| label(words, size::SMALL, Weight::Normal, t.muted, t));
            let title = heading("Up next", summary, t);
            container(column![separator(t), container(title).padding(Padding::ZERO.top(8))].extend(next)).padding(Padding::ZERO.horizontal(PADDING).top(12))
        });
        let content = wheel(column![month].push(next).width(WIDTH), Message::Month, t);
        panel(container(content).padding([PADDING, 0.0]), shell_ui::theme::PANEL, 0.0, t)
    }

    fn subscription(&self, _cx: Cx<'_>) -> Subscription<Message> {
        self.month.subscription().map(Message::Month)
    }
}

/// "3 notes today · 1 missed".
fn summary(notes: &[Note], now: DateTime) -> Option<String> {
    let today = notes.iter().filter(|note| note.day == Some(now.date()) && note.done.is_none()).count();
    let missed = notes.iter().filter(|note| note.overdue(now)).count();
    let today = (today > 0).then(|| format!("{today} note{} today", if today == 1 { "" } else { "s" }));
    let missed = (missed > 0).then(|| format!("{missed} missed"));
    match (today, missed) {
        (Some(today), Some(missed)) => Some(format!("{today} · {missed}")),
        (today, missed) => today.or(missed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Bench, bench, shot};
    use iced::keyboard::key::Named;
    use jiff::civil::date;
    use shell_core::services::clock::Clock;

    fn at(day: Date) -> Bench {
        let mut bench = bench();
        bench.world.clock = Some(Clock(day.at(10, 30, 0, 0)));
        bench
    }

    #[test]
    fn keys_wheel_and_clicks() {
        let bench = at(date(2026, 12, 31));
        let mut calendar = Calendar::default();
        let key = |calendar: &mut Calendar, key| calendar.key(&Key::Named(key), Modifiers::empty(), bench.cx()).is_some();
        let title = |calendar: &Calendar, title: &str| { iced_test::simulator(calendar.view(bench.cx())).find(title).unwrap(); };
        assert!(key(&mut calendar, Named::ArrowRight));
        assert_eq!(calendar.month.picked, Some(date(2027, 1, 1)), "over the end of the year");
        title(&calendar, "January 2027");
        assert!(key(&mut calendar, Named::ArrowUp));
        assert_eq!(calendar.month.picked, Some(date(2026, 12, 25)));
        assert!(key(&mut calendar, Named::PageUp) && key(&mut calendar, Named::PageUp));
        title(&calendar, "October 2026");
        assert_eq!(calendar.month.picked, Some(date(2026, 12, 25)), "looking around picks nothing");
        assert!(key(&mut calendar, Named::ArrowDown));
        assert_eq!(calendar.month.picked, Some(date(2026, 10, 1)));
        assert!(key(&mut calendar, Named::Home));
        assert_eq!(calendar.month.picked, None);
        assert!(!key(&mut calendar, Named::Escape) && !key(&mut calendar, Named::Tab));

        let messages: Vec<_> = {
            let mut ui = iced_test::simulator(calendar.view(bench.cx()));
            ui.find("December 2026").unwrap();
            ui.click("24").unwrap();
            ui.tap_key(Named::Enter);
            let wheel = iced::mouse::Event::WheelScrolled { delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 } };
            let _ = ui.simulate([iced::Event::Mouse(wheel)]);
            ui.into_messages().collect()
        };
        assert_eq!(messages, [Message::Month(month::Message::Pick(date(2026, 12, 24))), Message::Month(month::Message::Turn(1))]);
        assert_eq!(calendar.update(messages[0].clone(), bench.cx()).actions, [Action::Day(date(2026, 12, 24))]);
    }

    #[test]
    fn enter_opens_the_day_the_arrows_picked() {
        let bench = at(date(2026, 12, 10));
        let mut calendar = Calendar::default();
        let _ = calendar.key(&Key::Named(Named::ArrowRight), Modifiers::empty(), bench.cx());
        let mut ui = iced_test::simulator(calendar.view(bench.cx()));
        // a click gives the focus as the operation would
        ui.click(iced_test::selector::id(PICKED)).unwrap();
        ui.tap_key(Named::Enter);
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), vec![Message::Month(month::Message::Pick(date(2026, 12, 11))); 2]);
    }

    #[test]
    fn the_month_follows_midnight_unless_another_is_shown() {
        let (before, after) = (at(date(2026, 10, 31)), at(date(2026, 11, 1)));
        let mut calendar = Calendar::default();
        let turn = |months| Message::Month(month::Message::Turn(months));
        for months in [1, -1] { let _ = calendar.update(turn(months), before.cx()); }
        iced_test::simulator(calendar.view(after.cx())).find("November 2026").unwrap();
        let _ = calendar.update(turn(-1), before.cx());
        iced_test::simulator(calendar.view(after.cx())).find("September 2026").unwrap();
    }

    #[test]
    fn notes_open_their_day() {
        let mut bench = bench();
        let calendar = Calendar::default();
        let mut ui = iced_test::simulator(calendar.view(bench.cx()));
        ui.find("3 notes today · 2 missed").unwrap();
        ui.find("Missed").unwrap();
        ui.find("14:00").unwrap();
        ui.click("Renew the domain").unwrap();
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), [Message::Open(date(2026, 9, 29))]);

        let notes = |change: fn(&mut Vec<Note>), bench: &mut Bench| {
            let dayline = bench.world.dayline.as_mut().unwrap();
            let mut notes = dayline.notes.to_vec();
            change(&mut notes);
            dayline.notes = notes.into();
        };
        notes(|notes| notes.retain(|note| note.id == 3), &mut bench);
        iced_test::simulator(calendar.view(bench.cx())).find("Up next").unwrap();
        notes(|notes| notes.clear(), &mut bench);
        assert!(iced_test::simulator(calendar.view(bench.cx())).find("Up next").is_err(), "nothing to say");
    }

    #[test]
    fn shots() {
        let mut bench = bench();
        let mut calendar = Calendar::default();
        shot("calendar", (352.0, 660.0), calendar.view(bench.cx()));
        calendar.month.picked = Some(date(2026, 10, 14));
        shot("calendar-picked", (352.0, 660.0), calendar.view(bench.cx()));
        calendar.month = Month::at(date(2027, 2, 1), date(2026, 10, 1));
        bench.world.dayline = None;
        shot("calendar-away", (352.0, 470.0), calendar.view(bench.cx()));
    }
}
