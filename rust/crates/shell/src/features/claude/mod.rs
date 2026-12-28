//! Claude plan limits, under their slot in the bar.

mod logic;

use crate::feature::{Cx, Effect, Feature};
use iced::{Alignment::Center, Element, Length::Fill, Padding, font::Weight, widget::{column, container, row}};
use jiff::{Timestamp, tz::TimeZone};
use logic::{Level, current, duration, level, pace, reset_at};
use shell_core::services::claude::{self, Limit, Problem};
use shell_ui::{block, Tokens, digits, glyph, hint, label, line, meter, note, panel, theme::size};

const WIDTH: f32 = 320.0;
const PADDING: f32 = 12.0;
const SESSION: i64 = 5 * 3600;
const WEEK: i64 = 7 * 86400;

#[derive(Default)]
pub struct Claude;

#[derive(Debug, Clone)]
pub enum Message {}

impl Feature for Claude {
    type Message = Message;

    fn update(&mut self, _message: Message, _cx: Cx<'_>) -> Effect<Message> {
        Effect::none()
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        // `World.clock` redraws this every minute; its own time is the wall's, without a zone
        view(cx.world.claude.as_ref(), Timestamp::now(), cx.tokens)
    }
}

fn view<'a>(claude: Option<&'a claude::Claude>, now: Timestamp, t: &Tokens) -> Element<'a, Message> {
    let mut content = column![].spacing(8).width(WIDTH - 2.0 * PADDING);
    let Some(claude) = claude else {
        let content = content.push(row_of("5-hour session", None, SESSION, now, t)).push(row_of("Week", None, WEEK, now, t)).push(note("Asking Anthropic…", t.muted, t));
        return panel(content, shell_ui::theme::PANEL, PADDING, t);
    };
    for (name, limit, length) in [("5-hour session", &claude.session, SESSION), ("Week", &claude.week, WEEK)] {
        content = content.push(limit.as_ref().map(|limit| row_of(name, Some(limit), length, now, t)));
    }
    if !claude.sources.is_empty() {
        let rows = claude.sources.iter().map(|(name, percent)| {
            let share = container(digits(format!("{percent}%"), size::BODY, Weight::Normal, t.fg, t)).width(44).align_x(iced::Right);
            row![line(name, size::BODY, Weight::Normal, t.fg, t), container(meter(*percent as f32 / 100.0, t.accent, None, t)).width(112), share]
                .align_y(Center).padding([4, 0]).into()
        });
        let title = label("Week by source", size::SMALL, Weight::Semibold, t.muted, t);
        content = content.push(block(column![title, column(rows)].spacing(4), t));
    }
    panel(content.push(status(claude, t)), shell_ui::theme::PANEL, PADDING, t)
}

fn row_of<'a>(name: &str, limit: Option<&Limit>, length: i64, now: Timestamp, t: &Tokens) -> Element<'a, Message> {
    let (percent, left) = limit.map_or((0, 0), |limit| current(limit, now));
    let level = limit.map_or(Level::Fine, |limit| level(limit, percent));
    let color = match level { Level::Fine => t.accent, Level::Low => t.warning, _ => t.critical };
    let trouble = if level == Level::Fine { t.fg } else { color };
    let value = limit.map_or("…".into(), |_| format!("{percent}%"));
    let words = row![line(name, size::BODY, Weight::Semibold, t.fg, t), digits(value, size::AMOUNT, Weight::Semibold, trouble, t)].align_y(Center);
    let small = |words: String, color| label(words, size::SMALL, Weight::Normal, color, t);

    let resets = match limit {
        None => "…".into(),
        Some(_) if left == 0 => "resets now".into(),
        Some(_) => format!("resets in {}", duration(left)),
    };
    let word = match level { Level::Fine => None, Level::Low => Some("running low,"), Level::Critical => Some("almost used up,"), Level::Out => Some("used up,") };
    // where the end is near, or already there, the pace says nothing new
    let (said, over) = if left > 0 && matches!(level, Level::Fine | Level::Low) { pace(percent, left, length) } else { (String::new(), false) };
    let tail = if said.is_empty() { resets } else { format!("{resets},") };
    let under = row![].push(word.map(|word| small(word.into(), trouble))).push(small(tail, t.muted))
        .push((!said.is_empty()).then(|| small(said, if over { t.fg } else { t.muted }))).spacing(4);

    let even = (left > 0).then(|| 1.0 - left as f32 / length as f32);
    let row = block(column![words, meter(percent as f32 / 100.0, color, even, t), under].spacing(8), t);
    match limit {
        Some(limit) if left > 0 => {
            let at = reset_at(limit.resets.to_zoned(TimeZone::system()).datetime(), now.to_zoned(TimeZone::system()).date());
            hint(row, format!("Resets {at}. The tick is an even pace"), t)
        }
        _ => row,
    }
}

/// How old the numbers are, or why there are none and what to do.
fn status<'a>(claude: &claude::Claude, t: &Tokens) -> Element<'a, Message> {
    let at = claude.updated.map(|at| at.to_zoned(TimeZone::system()).strftime("%H:%M").to_string());
    let plan = match claude.plan.as_str() { "pro" => "Pro", "max" => "Max", "team" => "Team", "enterprise" => "Enterprise", _ => "Claude" };
    let (words, trouble) = match (claude.problem, at) {
        (Some(Problem::Login), None) => ("Signed out. Run claude in a terminal and sign in, the limits appear here within a minute.".into(), true),
        (Some(Problem::Login), Some(at)) => (format!("Sign-in expired. Run claude in a terminal to renew it. Numbers from {at}."), true),
        (Some(Problem::Offline), None) => ("Can't reach Anthropic. Trying again every minute.".into(), true),
        (Some(Problem::Offline), Some(at)) => (format!("Can't reach Anthropic. Numbers from {at}."), true),
        (None, Some(at)) if claude.session.is_none() && claude.week.is_none() => (format!("{plan} plan, no limits reported. Updated {at}"), false),
        (None, Some(at)) => (format!("{plan} plan, updated {at}"), false),
        (None, None) => ("Asking Anthropic…".into(), false),
    };
    if !trouble {
        return note(words, t.muted, t);
    }
    let icon = container(glyph("󰀦", 17.0, 20.0, t.warning, t)).padding(Padding::ZERO.left(10));
    row![icon, container(note(words, t.fg, t)).width(Fill)].into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{bench, shot};
    use jiff::SignedDuration;
    use shell_core::services::claude::Severity;

    #[test]
    fn says_what_is_wrong() {
        let bench = bench();
        let (now, fresh) = (Timestamp::now(), bench.world.claude.clone().unwrap());
        let find = |claude: &claude::Claude, words: &str| iced_test::simulator(view(Some(claude), now, &bench.tokens)).find(words).is_ok();
        assert!(find(&fresh, "resets in 2 h 18 m,") && find(&fresh, "9% over pace") && find(&fresh, "63%"));
        let nothing = claude::Claude { problem: Some(Problem::Login), ..Default::default() };
        assert!(!find(&nothing, "Week") && find(&nothing, "Signed out. Run claude in a terminal and sign in, the limits appear here within a minute."));
        let old = claude::Claude { problem: Some(Problem::Offline), updated: Some(now), ..fresh };
        assert!(find(&old, "63%"), "the last good numbers stay");
    }

    #[test]
    fn shots() {
        let bench = bench();
        let (t, size, now, fresh) = (&bench.tokens, (372.0, 480.0), Timestamp::now(), bench.world.claude.clone().unwrap());
        shot("claude", size, view(Some(&fresh), now, t));
        shot("claude-loading", size, view(None, now, t));
        let old = claude::Claude { problem: Some(Problem::Offline), ..fresh.clone() };
        shot("claude-offline", size, view(Some(&old), now, t));
        let out = claude::Claude { problem: Some(Problem::Login), ..Default::default() };
        shot("claude-signed-out", size, view(Some(&out), now, t));
        let limit = |percent, hours, severity| Some(Limit { percent, resets: now + SignedDuration::from_hours(hours), severity });
        let low = claude::Claude { session: limit(100, 1, Severity::Critical), week: limit(82, 101, Severity::Warning), problem: Some(Problem::Login), ..fresh };
        shot("claude-low", size, view(Some(&low), now, t));
    }
}
