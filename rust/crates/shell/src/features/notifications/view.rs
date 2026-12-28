use super::{Message, Notifications, Sender, WIDTH, corner::corner};
use crate::{feature::Cx, icon};
use iced::{
    Alignment::Center, ContentFit, Element, Font, Length::Fill, Padding, Vector, font::Weight,
    widget::{column, container, image, mouse_area, rich_text, row, sensor, space, span, text, text::Wrapping},
};
use jiff::{civil::Date, tz::TimeZone};
use shell_core::{icon::Icon, services::notifications::Record};
use shell_ui::{Kind, Tokens, button, digits, glyph, heading, hint, icon_button, label, line, note, page_header, panel, picture, pressable, pressable::Look, scroll, theme::{self, BAR_HEIGHT, BLOCK, size}};
use std::sync::Arc;

const PADDING: f32 = 12.0;
/// Of the sender's picture.
const PICTURE: f32 = 40.0;
const GAP: f32 = 12.0;
/// The time or the delete button.
const CORNER: f32 = 36.0;

impl Notifications {
    pub(super) fn center<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let state = cx.world.notifications.as_ref();
        let history: &[Arc<Record>] = state.map_or(&[], |state| &state.history);
        let controls = state.map(|state| {
            let clear = if self.armed { button(format!("Clear {}?", history.len()), Kind::Danger, t) } else { button("Clear", Kind::Quiet, t) };
            let clear = (!history.is_empty()).then(|| clear.on_press(Message::Clear));
            let (icon, words) = if state.focus { ("󰂛", "Focus is on: only urgent ones pop up") } else { ("󰂚", "Focus: let only urgent ones pop up") };
            // Clear grows to the left when it asks
            row![].push(clear).push(hint(icon_button(icon, state.focus, t).on_press(Message::Focus(!state.focus)), words, t)).spacing(8).align_y(Center).into()
        });
        let content = match state {
            None => note("…", t.muted, t),
            Some(_) if history.is_empty() => container(column![
                label("No notifications", size::BODY, Weight::Semibold, t.fg, t),
                label("What you miss will wait here", size::SMALL, Weight::Normal, t.muted, t),
            ].spacing(4).align_x(Center)).center_x(Fill).padding([32, 10]).into(),
            Some(_) => scroll(self.days(history, cx), (cx.output.height as f32 - BAR_HEIGHT - 200.0).clamp(200.0, 680.0), t),
        };
        panel(column![page_header("Notifications", None, controls, t), content].spacing(8).width(WIDTH as f32 - 2.0 * PADDING), theme::PANEL, PADDING, t)
    }

    fn days<'a>(&'a self, history: &'a [Arc<Record>], cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let zone = TimeZone::system();
        let today = cx.world.clock.as_ref().map(|clock| clock.0.date());
        column(days(history, &zone).into_iter().map(|(day, stacks)| {
            let stacks = stacks.into_iter().map(|stack| self.stack(&stack, &zone, t));
            column![heading(day_label(day, today.unwrap_or(day)), None, t), column(stacks).spacing(8)].spacing(4).into()
        })).spacing(16).width(Fill).into()
    }

    fn stack<'a>(&self, stack: &[&'a Record], zone: &TimeZone, t: &Tokens) -> Element<'a, Message> {
        let sender = sender(stack[0]);
        let unfolded = self.unfolded.contains(&sender);
        let shown = if unfolded { stack } else { &stack[..1] };
        let cards = shown.iter().map(|record| {
            let press = record.default_action.then_some(Message::Press(record.id));
            card(record, &record.body, Look::card(t, BLOCK), press, zone, false, t)
        });
        let more = if unfolded { "Show less".to_owned() } else { format!("{} more", stack.len() - 1) };
        let more = (stack.len() > 1).then(|| button(more, Kind::Quiet, t).on_press(Message::Unfold(sender)));
        // its words start where those of the card do
        let more = more.map(|more| container(more).padding(Padding::ZERO.left(PADDING + PICTURE + GAP - 14.0)));
        column(cards).spacing(4).push(more).into()
    }

    pub(super) fn popups<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let (t, zone) = (cx.tokens, TimeZone::system());
        let popups = cx.world.notifications.iter().flat_map(|state| &state.popups).map(|record| {
            let card = card(record, &excerpt(&record.body), Look::quiet(t, theme::PANEL), Some(Message::Press(record.id)), &zone, true, t);
            mouse_area(panel(card, theme::PANEL, 0.0, t)).on_enter(Message::Hold(record.id, true)).on_exit(Message::Hold(record.id, false)).into()
        });
        sensor(column(popups).spacing(8).width(WIDTH as f32)).on_resize(Message::Resized).into()
    }
}

fn card<'a>(record: &'a Record, body: &str, look: Look, press: Option<Message>, zone: &TimeZone, popup: bool, t: &Tokens) -> Element<'a, Message> {
    let id = record.id;
    let title = (!record.title.is_empty()).then(|| text(&record.title).size(size::BODY).font(Font { weight: Weight::Semibold, ..t.font }).color(t.fg).wrapping(Wrapping::WordOrGlyph).width(Fill));
    let corner_space = space().width(CORNER);
    let mut words = if record.app.is_empty() {
        column![row![].push(title).push(corner_space)]
    } else {
        column![row![line(&record.app, size::SMALL, Weight::Normal, t.muted, t), corner_space].height(16)].push(title)
    }.spacing(2).width(Fill);
    if !body.is_empty() {
        words = words.push(linked(body, t));
    }
    if let Some(Icon::Rgba { width, height, pixels }) = &record.image {
        // a popup is a glance: at most this much of the picture
        let (shown, fit) = if popup { ((*height as f32).min(120.0), ContentFit::Cover) } else { (*height as f32, ContentFit::ScaleDown) };
        let image = image(icon::handle(*width, *height, pixels)).content_fit(fit);
        let image: Element<'_, Message> = if popup { image.width(Fill).height(shown).into() } else { image.into() };
        words = words.push(container(image).max_height(shown).padding(Padding::ZERO.top(6)));
    }
    if !record.actions.is_empty() {
        let buttons = record.actions.iter().map(|(action, title)| button(title, Kind::Plain, t).on_press(Message::Act(id, action.clone())).into());
        words = words.push(container(row(buttons).spacing(6).wrap().vertical_spacing(6)).padding(Padding::ZERO.top(8)));
    }
    let content = pressable(row![portrait(record, t), words].spacing(GAP), look, t).padding(PADDING);
    let content = match press {
        Some(message) => content.on_press(message),
        None => content,
    };
    let time = record.time.to_zoned(zone.clone()).strftime("%H:%M").to_string();
    let delete = hint(icon_button("󰅖", false, t).on_press(Message::Delete(id)), "Delete", t);
    corner(content, container(digits(time, size::SMALL, Weight::Normal, t.faint, t)).padding(Padding::ZERO.right(6)), delete, Vector::new(6.0, PADDING + 8.0))
}

/// The person or the cover; else the application's icon, a red sign for trouble, or a letter.
fn portrait<'a>(record: &Record, t: &Tokens) -> Element<'a, Message> {
    if let Some(Icon::Rgba { width, height, pixels }) = &record.avatar {
        return picture(icon::handle(*width, *height, pixels), PICTURE, 10.0);
    }
    if record.critical {
        return container(glyph("󰀦", 24.0, PICTURE, t.critical, t)).center(PICTURE).into();
    }
    if let Some(found @ Icon::Rgba { width, .. }) = &record.icon {
        // the ones an older shell saved are small: never stretched
        return container(icon::view(found, 32.0, (*width as f32).min(32.0), t.icon, t)).center(PICTURE).into();
    }
    let letter = record.app.chars().next();
    let mark = match letter {
        Some(letter) => label(letter, size::TITLE, Weight::Semibold, t.icon, t),
        None => glyph("󰂚", 18.0, 20.0, t.icon, t),
    };
    let fill = t.card_hover;
    container(mark).center(PICTURE).style(move |_| container::Style { background: Some(fill.into()), border: iced::Border { radius: 10.0.into(), ..Default::default() }, ..Default::default() }).into()
}

/// Text whose addresses can be pressed.
fn linked<'a>(body: &str, t: &Tokens) -> Element<'a, Message> {
    let pieces = addresses(body);
    if let [(words, false)] = pieces[..] {
        return text(words.to_owned()).size(size::BODY).font(t.font).color(t.muted).line_height(1.35).wrapping(Wrapping::WordOrGlyph).into();
    }
    let spans: Vec<_> = pieces.into_iter().map(|(words, link)| {
        span(words.to_owned()).color(if link { t.accent_text } else { t.muted }).underline(link).link_maybe(link.then(|| words.to_owned()))
    }).collect();
    rich_text(spans).size(size::BODY).font(t.font).line_height(1.35).wrapping(Wrapping::WordOrGlyph).on_link_click(Message::Link).into()
}

/// The pieces of a text, and whether each is an address.
fn addresses(text: &str) -> Vec<(&str, bool)> {
    let (mut pieces, mut rest) = (Vec::new(), text);
    while let Some(start) = ["https://", "http://"].iter().filter_map(|scheme| rest.find(scheme)).min() {
        let (before, tail) = rest.split_at(start);
        let end = tail.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')).unwrap_or(tail.len());
        // the sentence's, not the address's
        let (address, after) = tail.split_at(tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']).len());
        pieces.extend([(before, false), (address, !address.ends_with("://"))]);
        rest = after;
    }
    pieces.push((rest, false));
    pieces.retain(|(piece, _)| !piece.is_empty());
    pieces
}

/// A popup is read at a glance; the center has the rest.
fn excerpt(body: &str) -> String {
    const LINES: usize = 4;
    const CHARS: usize = 180;
    let lines: Vec<_> = body.lines().filter(|line| !line.trim().is_empty()).collect();
    let text = lines[..lines.len().min(LINES)].join("\n");
    match text.char_indices().nth(CHARS) {
        Some((end, _)) => {
            let kept = &text[..end];
            // whole words, unless there is one endless one
            let end = kept.rfind(char::is_whitespace).filter(|at| *at > end / 2).unwrap_or(end);
            format!("{}…", kept[..end].trim_end())
        }
        None if lines.len() > LINES => format!("{text}…"),
        None => text,
    }
}

fn sender(record: &Record) -> Sender {
    (record.app.clone(), record.title.clone())
}

/// Newest first: per day, a stack per sender where its newest card falls.
fn days<'a>(history: &'a [Arc<Record>], zone: &TimeZone) -> Vec<(Date, Vec<Vec<&'a Record>>)> {
    let mut days: Vec<(Date, Vec<Vec<&Record>>)> = Vec::new();
    for record in history {
        let day = record.time.to_zoned(zone.clone()).date();
        if days.last().is_none_or(|(last, _)| *last != day) {
            days.push((day, Vec::new()));
        }
        let Some((_, stacks)) = days.last_mut() else { continue };
        match stacks.iter_mut().find(|stack| (&stack[0].app, &stack[0].title) == (&record.app, &record.title)) {
            Some(stack) => stack.push(record),
            None => stacks.push(vec![record]),
        }
    }
    days
}

/// Today, Yesterday, Monday, "Tuesday, 8 September", with the year when it is another.
fn day_label(day: Date, today: Date) -> String {
    match today.since(day).map_or(0, |span| span.get_days()) {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        2..7 => day.strftime("%A").to_string(),
        _ if day.year() == today.year() => day.strftime("%A, %-d %B").to_string(),
        _ => day.strftime("%A, %-d %B %Y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_core::services::notifications;

    #[test]
    fn stacks_per_day_and_sender() {
        let template = notifications::mock().0.watch().borrow().as_ref().unwrap().history[0].clone();
        let at = |day: i8| jiff::civil::date(2026, 10, day).at(12, 0, 0, 0).in_tz("UTC").unwrap().timestamp();
        let history: Vec<_> = [(1, "A", 11), (2, "B", 11), (3, "A", 11), (4, "A", 10)].map(|(id, title, day)| {
            Arc::new(Record { id, title: title.into(), time: at(day), ..(*template).clone() })
        }).into();
        let days: Vec<_> = days(&history, &TimeZone::UTC).into_iter().map(|(day, stacks)| {
            (day.day(), stacks.into_iter().map(|stack| stack.into_iter().map(|record| record.id).collect::<Vec<_>>()).collect::<Vec<_>>())
        }).collect();
        assert_eq!(days, [(11, vec![vec![1, 3], vec![2]]), (10, vec![vec![4]])]);
    }

    #[test]
    fn day_names() {
        let date = jiff::civil::date;
        let label = |day| day_label(day, date(2026, 10, 14));
        assert_eq!([date(2026, 10, 15), date(2026, 10, 14), date(2026, 10, 13), date(2026, 10, 8), date(2026, 9, 8), date(2025, 9, 8)].map(label),
            ["Today", "Today", "Yesterday", "Thursday", "Tuesday, 8 September", "Monday, 8 September 2025"]);
    }

    #[test]
    fn addresses_and_excerpts() {
        assert_eq!(addresses("see https://a.b/c?d=1, (http://e.f/) or https://"), [
            ("see ", false), ("https://a.b/c?d=1", true), (", (", false), ("http://e.f/", true), (") or ", false), ("https://", false),
        ]);
        assert_eq!(addresses("no links"), [("no links", false)]);
        assert_eq!(excerpt("a\n\nb"), "a\nb");
        assert_eq!(excerpt("1\n2\n3\n4\n5"), "1\n2\n3\n4…");
        assert_eq!(excerpt(&"word ".repeat(60)), format!("{}word…", "word ".repeat(35)));
        assert_eq!(excerpt(&"я".repeat(500)).chars().count(), 181);
    }
}
