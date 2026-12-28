//! What the calendar and Dayline share: the month with its marks, names of days, and the rows of what is up next.

use crate::feature::Cx;
use iced::{Alignment::Center, Border, Color, Element, Length::Fill, Padding, Subscription, font::Weight, keyboard::{Key, key::Named}, time::{Duration, Instant}, widget::{column, container, row, space, stack}};
use jiff::{Span, ToSpan, civil::{Date, DateTime}};
use shell_core::services::dayline::Note;
use shell_ui::{Pressable, Tokens, button, hint, icon_button, label, line, page_header, pressable, pressable::Look, theme::{CONTROL, MOTION, size}};
use std::collections::HashMap;

pub const WIDTH: f32 = 320.0;
pub const PADDING: f32 = 12.0;
const DAY: f32 = 32.0;

/// `None` is today, or its month: they move on at midnight by themselves.
#[derive(Default)]
pub struct Month {
    shown: Option<Date>,
    pub picked: Option<Date>,
    /// The month slides in from where it lies: since when, and from which side (1 is right).
    turned: Option<(Instant, f32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// Months forward.
    Turn(i32),
    Pick(Date),
    Today,
    Frame,
}

impl Month {
    /// On a day, without sliding there.
    pub fn at(day: Date, today: Date) -> Self {
        let month = day.first_of_month();
        Self { shown: (month != today.first_of_month()).then_some(month), picked: (day != today).then_some(day), turned: None }
    }

    pub fn update(&mut self, message: Message, today: Date) {
        match message {
            Message::Turn(months) => self.show(plus(self.month(today), months.months()), today),
            Message::Pick(day) => {
                self.picked = (day != today).then_some(day);
                self.show(day, today);
            }
            Message::Today => {
                self.picked = None;
                self.show(today, today);
            }
            Message::Frame => self.turned = self.turned.filter(|(since, _)| since.elapsed() < MOTION),
        }
    }

    /// Arrows, Page Up and Down, Home.
    pub fn key(&self, key: &Key, today: Date) -> Option<Message> {
        let step = |days: i32| {
            let (month, picked) = (self.month(today), self.day(today));
            // the picked day was left behind in another month: start in this one
            Message::Pick(if picked.first_of_month() == month { plus(picked, days.days()) } else { month })
        };
        Some(match key {
            Key::Named(Named::PageUp) => Message::Turn(-1),
            Key::Named(Named::PageDown) => Message::Turn(1),
            Key::Named(Named::Home) => Message::Today,
            Key::Named(Named::ArrowLeft) => step(-1),
            Key::Named(Named::ArrowRight) => step(1),
            Key::Named(Named::ArrowUp) => step(-7),
            Key::Named(Named::ArrowDown) => step(7),
            _ => return None,
        })
    }

    pub fn subscription(&self) -> Subscription<Message> {
        if self.turned.is_some() { iced::time::every(Duration::from_millis(16)).map(|_| Message::Frame) } else { Subscription::none() }
    }

    /// `WIDTH` wide with `PADDING` at its sides, always of one height. `cell`: the id of the picked day, which then takes the focus.
    pub fn view<'a>(&self, today: Date, marks: &HashMap<Date, bool>, cell: Option<&'static str>, t: &Tokens) -> Element<'a, Message> {
        let month = self.month(today);
        let away = self.shown.is_some() || self.day(today) != today;
        let back = away.then(|| button("Today", shell_ui::Kind::Quiet, t).on_press(Message::Today));
        let arrow = |icon, words, months| hint(icon_button(icon, false, t).on_press(Message::Turn(months)), words, t);
        let arrows = row![].push(back).push(arrow("󰅁", "Previous month", -1)).push(arrow("󰅂", "Next month", 1)).align_y(Center);
        let header = container(page_header(month.strftime("%B %Y"), None, Some(arrows.into()), t)).padding([0.0, PADDING]);

        let names = row(["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].map(|name| container(label(name, size::SMALL, Weight::Normal, t.muted, t)).center_x(Fill).into()));

        let (offset, shown) = self.turned.map_or((0.0, 1.0), |(since, side)| {
            let left = (1.0 - since.elapsed().as_secs_f32() / MOTION.as_secs_f32()).clamp(0.0, 1.0).powi(3);
            (side * left * PADDING, 1.0 - left)
        });
        let first = grid_start(month);
        let weeks = column((0..6).map(|week| {
            row((0..7).map(|weekday| {
                let date = plus(first, (week * 7 + weekday).days());
                container(self.cell(date, month, today, marks.get(&date).copied(), cell, shown, t)).center_x(Fill).into()
            })).into()
        })).spacing(2);
        // sliding takes from one side padding what it gives to the other: the days keep their width
        let weeks = container(weeks).padding(Padding::ZERO.left(PADDING + offset).right(PADDING - offset));
        column![header, container(names).padding(Padding::ZERO.horizontal(PADDING).top(8).bottom(4)), weeks].width(WIDTH).into()
    }

    /// The picked day, today unless another was.
    pub fn day(&self, today: Date) -> Date {
        self.picked.unwrap_or(today)
    }

    fn month(&self, today: Date) -> Date {
        self.shown.unwrap_or(today.first_of_month())
    }

    fn show(&mut self, day: Date, today: Date) {
        let (before, month) = (self.month(today), day.first_of_month());
        if month != before {
            self.turned = Some((Instant::now(), if month > before { 1.0 } else { -1.0 }));
        }
        self.shown = (month != today.first_of_month()).then_some(month);
    }

    /// Days are left out of the Tab order, all but the picked one where there is a `cell`: the arrows walk them.
    #[allow(clippy::too_many_arguments)]
    fn cell<'a>(&self, date: Date, month: Date, today: Date, mark: Option<bool>, cell: Option<&'static str>, shown: f32, t: &Tokens) -> Element<'a, Message> {
        let quiet = Look::quiet(t, CONTROL);
        let (look, weight, color) = if date == today {
            (Look { rest: t.accent_fill.scale_alpha(shown), hover: t.accent_fill_hover, pressed: t.accent_fill_active, ..quiet }, Weight::Semibold, t.ink)
        } else {
            (quiet, Weight::Normal, if date.first_of_month() == month { t.fg } else { t.faint })
        };
        let picked = self.day(today) == date;
        // today's fill needs no ring to be found
        let ring = Border { color: t.focus.scale_alpha(if picked && date != today { shown } else { 0.0 }), width: 2.0, radius: CONTROL.into() };
        let number = container(label(date.day(), size::BODY, weight, color.scale_alpha(shown), t)).center(DAY)
            .style(move |_| container::Style { border: ring, ..container::Style::default() });
        // a missed one also has another shape: colour alone says nothing on the accent
        let mark = mark.map(|missed| {
            let fill = if date == today { t.ink } else if missed { t.critical } else { t.muted }.scale_alpha(shown);
            let dot = container(space().width(if missed { 10 } else { 4 }).height(if missed { 3 } else { 4 }))
                .style(move |_| container::Style { background: Some(fill.into()), border: Border::default().rounded(2), ..container::Style::default() });
            container(dot).center_x(DAY).align_bottom(DAY).padding(Padding::ZERO.bottom(3))
        });
        let day = pressable(stack![number].push(mark), look, t).on_press(Message::Pick(date));
        match cell.filter(|_| picked) { Some(cell) => day.id(cell), None => day.skip_focus() }.into()
    }
}

/// The wheel over the content turns the month.
pub fn wheel<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, turn: impl Fn(Message) -> M + 'a, t: &Tokens) -> Pressable<'a, M> {
    still(content, t).on_scroll(move |up| turn(Message::Turn(if up { -1 } else { 1 })))
}

/// Takes the wheel and shows nothing.
pub fn still<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, t: &Tokens) -> Pressable<'a, M> {
    pressable(content, Look { rest: Color::TRANSPARENT, hover: Color::TRANSPARENT, pressed: Color::TRANSPARENT, radius: 0.0 }, t).skip_focus()
}

/// Days with open notes, and whether one of them was missed.
pub fn marks<'a>(notes: impl Iterator<Item = &'a Note>, now: DateTime) -> HashMap<Date, bool> {
    let mut marks = HashMap::new();
    for (note, day) in notes.filter(|note| note.done.is_none()).filter_map(|note| Some((note, note.day?))) {
        *marks.entry(day).or_default() |= note.overdue(now);
    }
    marks
}

/// A note of what is up next, after its day; today's after its time. The hint has both.
pub fn next_row<'a, M: Clone + 'a>(note: &Note, now: DateTime, press: M, t: &Tokens) -> Element<'a, M> {
    let day = note.day.map_or(String::new(), |day| day_name(day, now.date()));
    let time = note.time.map(|time| time.strftime("%H:%M").to_string());
    let full = [Some(day.clone()), time.clone()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let (when, full, color) = if note.overdue(now) {
        ("Missed".into(), format!("Missed {full}"), t.critical)
    } else {
        (time.filter(|_| note.day == Some(now.date())).unwrap_or_else(|| capital(&day)), capital(&full), t.muted)
    };
    let words = row![container(line(when, size::BODY, Weight::Normal, color, t)).width(80), line(&note.text, size::BODY, Weight::Normal, t.fg, t)].spacing(4);
    hint(pressable(words, Look::quiet(t, CONTROL), t).padding([6, 10]).on_press(press), full, t)
}

/// "today", "Friday" for the days ahead that need no date, "29 Sep", with the year when it is another.
pub fn day_name(day: Date, today: Date) -> String {
    match days_between(today, day) {
        -1 => "yesterday".into(),
        0 => "today".into(),
        1 => "tomorrow".into(),
        2..=6 => day.strftime("%A").to_string(),
        _ if day.year() == today.year() => day.strftime("%-d %b").to_string(),
        _ => day.strftime("%-d %b %Y").to_string(),
    }
}

pub fn days_between(from: Date, to: Date) -> i32 {
    from.until(to).map_or(0, |span| span.get_days())
}

pub fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

pub fn now(cx: Cx<'_>) -> Option<DateTime> {
    cx.world.clock.map(|clock| clock.0)
}

/// Stays where it is at the end of time.
fn plus(date: Date, span: Span) -> Date {
    date.checked_add(span).unwrap_or(date)
}

/// The Monday from which six weeks cover any month, so the panel never changes its height.
fn grid_start(month: Date) -> Date {
    plus(month, -i32::from(month.weekday().to_monday_zero_offset()).days())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};

    #[test]
    fn six_weeks_from_monday() {
        assert_eq!(grid_start(date(2026, 9, 1)), date(2026, 8, 31));
        assert_eq!(grid_start(date(2027, 2, 1)), date(2027, 2, 1));
        for month in 1..=12 {
            let first = date(2026, month, 1);
            assert!((grid_start(first)..plus(grid_start(first), 42.days())).contains(&first.last_of_month()));
        }
    }

    #[test]
    fn names_of_days() {
        let name = |day| day_name(day, date(2026, 12, 28));
        assert_eq!([date(2026, 12, 27), date(2026, 12, 28), date(2026, 12, 29), date(2027, 1, 1), date(2026, 9, 29), date(2027, 1, 4)].map(name),
            ["yesterday", "today", "tomorrow", "Friday", "29 Sep", "4 Jan 2027"]);
        assert_eq!((capital("today 14:00"), capital("")), ("Today 14:00".into(), String::new()));
    }

    #[test]
    fn a_day_with_a_missed_note_says_so() {
        let note = |day, hour: Option<i8>, done| Note { day, time: hour.map(|hour| time(hour, 0, 0, 0)), done, ..Note::default() };
        let (first, second) = (date(2026, 10, 1), date(2026, 10, 2));
        let notes = [note(None, None, None), note(Some(first), Some(9), None), note(Some(first), Some(15), None), note(Some(second), None, None), note(Some(date(2026, 9, 1)), None, Some(first))];
        assert_eq!(marks(notes.iter(), first.at(12, 0, 0, 0)), HashMap::from([(first, true), (second, false)]));
    }
}
