//! Typed times, the quarter-hour stepper and what is up next. Pure.

use super::Note;
use jiff::civil::{DateTime, Time};

/// What was typed is not a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotATime;

fn at(minutes: i32) -> Time {
    let minutes = minutes.rem_euclid(24 * 60);
    Time::constant((minutes / 60) as i8, (minutes % 60) as i8, 0, 0)
}

/// "9", "930", "9:30", "09.30"; nothing typed is no time.
pub fn parse_time(typed: &str) -> Result<Option<Time>, NotATime> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Ok(None);
    }
    let digits = |text: &str, lengths: std::ops::RangeInclusive<usize>| {
        if lengths.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit()) { text.parse::<i32>().ok() } else { None }
    };
    let (hour, minute) = match typed.split_once([':', '.', ' ']) {
        Some((hour, minute)) => (digits(hour, 1..=2), digits(minute, 2..=2)),
        None if typed.len() > 2 && typed.is_ascii() => {
            let (hour, minute) = typed.split_at(typed.len() - 2);
            (digits(hour, 1..=2), digits(minute, 2..=2))
        }
        None => (digits(typed, 1..=2), Some(0)),
    };
    match (hour, minute) {
        (Some(hour @ 0..24), Some(minute @ 0..60)) => Ok(Some(at(hour * 60 + minute))),
        _ => Err(NotATime),
    }
}

/// A time typed into the note itself: "14:30 Call", "Call 14:30", "Call at 9", "Созвон в 9:15". A bare number needs the
/// preposition, so "Buy 2 apples" keeps its 2.
pub fn split_time(typed: &str) -> (Option<Time>, &str) {
    let typed = typed.trim();
    let clock = |word: &str| if word.contains([':', '.']) { parse_time(word).ok().flatten() } else { None };
    let preposition = |word: &str| matches!(word.to_lowercase().as_str(), "в" | "at");
    if let Some((first, rest)) = typed.split_once(char::is_whitespace) && let Some(time) = clock(first) {
        return (Some(time), rest.trim_start());
    }
    if let Some((rest, last)) = typed.rsplit_once(char::is_whitespace) {
        let rest = rest.trim_end();
        let before = rest.rsplit_once(char::is_whitespace).filter(|(_, word)| preposition(word)).map(|(text, _)| text.trim_end());
        if let Some(time) = clock(last) {
            return (Some(time), before.unwrap_or(rest));
        }
        if let Some(text) = before && last.len() <= 2 && let Ok(Some(time)) = parse_time(last) {
            return (Some(time), text);
        }
    }
    (None, typed)
}

/// The arrows and the wheel: no time, or one between the quarters, first goes to the next quarter (no time starts from
/// now); wraps at midnight.
pub fn step_time(time: Option<Time>, minutes: i32, now: Time) -> Time {
    let from = time.unwrap_or(now);
    let total = i32::from(from.hour()) * 60 + i32::from(from.minute());
    at(match time {
        Some(_) if total % 15 == 0 => total + minutes,
        _ if minutes > 0 => (total + 14) / 15 * 15,
        _ => total / 15 * 15,
    })
}

/// Missed notes first, two at most so they never hide what is coming, then the next open dated ones. `notes` in their order.
pub fn up_next<'a>(notes: impl Iterator<Item = &'a Note> + Clone, now: DateTime, limit: usize) -> Vec<&'a Note> {
    let mut next: Vec<_> = notes.clone().filter(|note| note.overdue(now)).take(2).collect();
    let room = limit.saturating_sub(next.len()).max(1);
    next.extend(notes.filter(|note| note.day.is_some() && note.done.is_none() && !note.overdue(now)).take(room));
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};

    #[test]
    fn typed_times() {
        let hm = |hour, minute| Ok(Some(time(hour, minute, 0, 0)));
        assert_eq!(["", "9", "930", "9:30", "09.30", "23 59", "1405"].map(parse_time), [Ok(None), hm(9, 0), hm(9, 30), hm(9, 30), hm(9, 30), hm(23, 59), hm(14, 5)]);
        assert_eq!(["24", "9:60", "abc", "12345", "9:3", "-9", "é9", "+1:30"].map(parse_time), [Err(NotATime); 8]);
        let split = |typed| { let (time, text) = split_time(typed); (time.map(|time| time.strftime("%H:%M").to_string()).unwrap_or_default(), text) };
        for (typed, time, text) in [
            ("14:30 Call mom", "14:30", "Call mom"), ("Call mom 9.15", "09:15", "Call mom"), ("Созвон в 9", "09:00", "Созвон"), ("Meet At 18:45", "18:45", "Meet"),
            ("Buy 2 apples", "", "Buy 2 apples"), ("Buy 2", "", "Buy 2"), ("Room 25:00", "", "Room 25:00"), ("14:30", "", "14:30"), ("в 9", "", "в 9"),
        ] {
            assert_eq!(split(typed), (time.to_owned(), text), "{typed}");
        }
    }

    #[test]
    fn steps() {
        let step = |from: Option<(i8, i8)>, minutes, now: (i8, i8)| {
            let to = step_time(from.map(|(h, m)| time(h, m, 0, 0)), minutes, time(now.0, now.1, 0, 0));
            (to.hour(), to.minute())
        };
        assert_eq!([step(None, 15, (14, 7)), step(None, -15, (14, 7)), step(None, 15, (14, 0))], [(14, 15), (14, 0), (14, 0)]);
        assert_eq!([step(Some((9, 0)), 15, (0, 0)), step(Some((23, 45)), 15, (0, 0)), step(Some((0, 0)), -15, (0, 0))], [(9, 15), (0, 0), (23, 45)]);
        assert_eq!([step(Some((9, 7)), 15, (0, 0)), step(Some((9, 7)), -15, (0, 0))], [(9, 15), (9, 0)]);
    }

    #[test]
    fn missed_ones_lead() {
        let note = |id, day: Option<i8>, hour: Option<i8>| Note { id, day: day.map(|day| date(2026, 9, day)), time: hour.map(|hour| time(hour, 0, 0, 0)), ..Note::default() };
        let done = Note { done: Some(date(2026, 9, 28)), ..note(4, Some(28), Some(9)) };
        let notes = [note(5, None, None), note(1, Some(20), None), done, note(2, Some(28), Some(15)), note(3, Some(29), None)];
        let next = up_next(notes.iter(), date(2026, 9, 28).at(12, 0, 0, 0), 3);
        assert_eq!(next.iter().map(|note| note.id).collect::<Vec<_>>(), [1, 2, 3]);
    }
}
