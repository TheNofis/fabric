use super::{LIST, Message, Messages, Open, REPLY, SEARCH, SHOWN, TEXTS, format::{addresses, day, initials, phone, short_time}, person, texts, world};
use crate::feature::Cx;
use iced::{
    Alignment::{Center, End}, Border, Color, Element, Font, Length::{Fill, Shrink}, Padding, border::Radius, font::Weight,
    widget::{column, container, hover, mouse_area, rich_text, row, scrollable, space, span, text, text::Wrapping},
};
use jiff::{SignedDuration, Timestamp, civil::{Date, DateTime}, tz::TimeZone};
use shell_core::services::messages::{Outgoing, Reach, Text, Thread, code_in};
use shell_ui::{Kind, Tokens, button, digits, glide, glyph, heading, hint, icon_button, label, line, note, page_header, panel, pill, pressable, pressable::Look, separator, text_field, theme::{BLOCK, size}};

const WIDTH: f32 = 480.0;
const HEIGHT: f32 = 680.0;
const PADDING: f32 = 12.0;
/// Rows of the list, all of one height, and the heading between them.
const ROW: f32 = 58.0;
const GAP: f32 = 2.0;
const HEADING: f32 = 28.0;
/// A bubble stops at three quarters of the panel, so the sides read apart.
const BUBBLE: f32 = 340.0;
/// Beside a bubble, for its copy button.
const COPY: f32 = 32.0;
/// Texts of one side closer than this stand under one time.
const RUN: SignedDuration = SignedDuration::from_mins(5);
/// The list offers a code only while it can still be used.
const FRESH: SignedDuration = SignedDuration::from_hours(1);
/// Hues of the avatars, clear of the orange and red of trouble.
const HUES: [f32; 6] = [0.27, 0.42, 0.52, 0.61, 0.73, 0.86];

/// Where a row of the list starts and ends; `threads` rows stand before the heading.
pub(super) fn extent(index: usize, threads: usize) -> (f32, f32) {
    let top = index as f32 * (ROW + GAP) + if index >= threads { HEADING + GAP } else { 0.0 };
    (if index == threads { top - HEADING - GAP } else { top }, top + ROW)
}

/// Fill and letters of the avatars.
type Tints = [(Color, Color); HUES.len()];

fn tints(t: &Tokens) -> Tints {
    HUES.map(|hue| {
        let t = t.with_hue(hue);
        (t.accent_fill, t.ink)
    })
}

struct Now {
    zone: TimeZone,
    time: Timestamp,
    today: Date,
}

impl Now {
    fn new(cx: Cx<'_>) -> Self {
        let zone = TimeZone::system();
        let now = cx.world.clock.as_ref().and_then(|clock| clock.0.to_zoned(zone.clone()).ok()).unwrap_or_else(jiff::Zoned::now);
        Self { zone, time: now.timestamp(), today: now.date() }
    }

    fn local(&self, time: Timestamp) -> DateTime {
        self.zone.to_datetime(time)
    }
}

impl Messages {
    pub(super) fn panel<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let page = match &self.open {
            Some(open) => self.conversation(open, cx),
            None => self.list(cx),
        };
        // fixed: opening a conversation never resizes it. It starts 16% down, and leaves the gap of the tiled windows
        let height = HEIGHT.min(cx.output.height as f32 * 0.84 - 48.0);
        let page = container(page).width(WIDTH - 2.0 * PADDING).height(height - 2.0 * PADDING);
        mouse_area(panel(page, shell_ui::theme::PANEL, PADDING, cx.tokens)).on_press(Message::Focus).into()
    }

    fn list<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let state = world(cx);
        let status = match state.map(|state| state.reach) {
            Some(Reach::Offline) => Some(hint(label("iPhone offline", size::SMALL, Weight::Normal, t.muted, t), "Saved messages only. New ones come when it is back", t)),
            Some(Reach::Away) if state.is_some_and(|state| state.threads.is_some()) => Some(hint(label("tetherd isn't running", size::SMALL, Weight::Normal, t.muted, t), "Saved messages only. Start tetherd to get new ones", t)),
            _ => None,
        };
        let compose = hint(icon_button("󰏫", false, t).on_press(Message::Compose), "New message · Ctrl+N", t);
        let header = page_header("Messages", None, Some(row![].push(status).push(compose).spacing(8).align_y(Center).into()), t);
        let field = text_field("Search, or type a name or a number", &self.search, SEARCH, Message::Search, t).on_submit(Message::OpenSelected);

        let found = self.found(cx);
        let (now, tints) = (Now::new(cx), tints(t));
        let selected = self.index(cx);
        let mut rows: Vec<Element<'a, Message>> = Vec::new();
        for thread in &found.threads {
            rows.push(self.thread(thread, &now, &tints, t));
        }
        let first_new = rows.len();
        for contact in &found.contacts {
            let number = phone(contact.id.trim_start_matches("tel:"));
            let (name, detail) = if contact.name.is_empty() { (number, "New message".into()) } else { (contact.name.clone(), number) };
            rows.push(someone(&contact.id, name, detail, &tints, t));
        }
        if let Some(id) = &found.number {
            rows.push(someone(id, phone(id.trim_start_matches("tel:")), "New message".into(), &tints, t));
        }
        let content = if rows.is_empty() {
            let (title, words) = match state {
                _ if !self.search.trim().is_empty() && state.is_some_and(|state| state.threads.is_some()) => ("No matches", "Type a full number to write to someone new"),
                Some(state) if state.threads.is_none() && state.reach == Reach::Away => ("tetherd isn't running", "Start it to see the iPhone's messages here"),
                Some(state) if state.threads.is_some() => ("No messages", "Texts from the iPhone will be here"),
                _ => ("Loading…", ""),
            };
            empty(title, words, t)
        } else {
            let mut selected = selected;
            if first_new < rows.len() {
                rows.insert(first_new, container(heading("New conversation", None, t)).center_y(HEADING).into());
                selected += usize::from(selected >= first_new);
            }
            let rows = glide(rows, Some(selected), t.selected, BLOCK).vertical().spacing(GAP).version(self.list);
            scrolling(rows, LIST, scrollable::Anchor::Start, |viewport| Message::RowsScrolled(viewport.into()), t)
        };
        column![header, container(field).padding(Padding::ZERO.top(4).bottom(8)), content].into()
    }

    fn thread<'a>(&'a self, thread: &'a Thread, now: &Now, tints: &Tints, t: &Tokens) -> Element<'a, Message> {
        let unread = thread.unread > 0;
        let name = if thread.name == thread.address { phone(&thread.address) } else { thread.name.clone() };
        let words = column![
            line(name, size::BODY, if unread { Weight::Semibold } else { Weight::Normal }, t.fg, t),
            line(&thread.preview, size::SMALL, Weight::Normal, t.muted, t),
        ].spacing(4).width(Fill);
        let code = (now.time.duration_since(thread.time) < FRESH).then(|| code_in(&thread.preview)).flatten().map(|code| self.code(code, t));
        let count = if thread.unread > 99 { "99+".into() } else { thread.unread.to_string() };
        let count: Element<'a, Message> = if unread { pill(label(count, size::SMALL, Weight::Semibold, t.ink, t), t.accent_fill) } else { space().height(19).into() };
        let end = column![digits(short_time(now.local(thread.time), now.today), size::SMALL, Weight::Normal, t.faint, t), count].spacing(2).align_x(End);
        entry(&thread.id, row![avatar(&thread.id, &thread.name, 38.0, tints, t), words].push(code).push(end).spacing(12), t)
    }

    /// A one-time code: a press copies it.
    fn code<'a>(&self, code: String, t: &Tokens) -> Element<'a, Message> {
        let copied = self.copied.as_ref() == Some(&code);
        let (icon, words) = if copied { ("󰄬", "Copied".to_owned()) } else { ("󰆏", code.clone()) };
        let content = row![glyph(icon, 14.0, 14.0, t.icon, t), label(words, size::SMALL, Weight::Semibold, t.fg, t)].spacing(6).align_y(Center);
        let look = Look { rest: t.hover, hover: t.track, pressed: t.pressed, radius: 999.0 };
        pressable(container(content).center_y(28), look, t).padding([0, 10]).on_press(Message::Copy { text: code, code: true }).into()
    }

    fn conversation<'a>(&'a self, open: &'a Open, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let person = person(&open.id, cx);
        let mut words = column![line(&person.name, size::TITLE, Weight::Semibold, t.fg, t)].spacing(2).width(Fill);
        if let Some(detail) = &person.detail {
            words = words.push(line(detail, size::SMALL, Weight::Normal, t.muted, t));
        }
        let back = hint(icon_button("󰅁", false, t).on_press(Message::Back), "All messages · Esc", t);
        let header = row![back, avatar(&open.id, &person.name, 34.0, &tints(t), t), words].spacing(10).height(44).align_y(Center);

        // whose texts the world has: right after a switch still the previous ones
        let state = world(cx).filter(|state| state.open.as_ref().is_some_and(|shown| shown.id == open.id));
        let loaded = state.and_then(|_| texts(cx));
        let outgoing: Vec<_> = world(cx).iter().flat_map(|state| &state.outgoing).filter(|reply| reply.thread == open.id).collect();
        let reach = world(cx).map(|state| state.reach);
        let content = if loaded.unwrap_or_default().is_empty() && outgoing.is_empty() {
            match (loaded, reach) {
                (Some(_), _) => empty("No messages yet", if person.repliable { "Write the first one" } else { "" }, t),
                (None, Some(Reach::Away)) => empty("tetherd isn't running", "Start it to see this conversation", t),
                (None, _) => empty("Loading…", "", t),
            }
        } else {
            let texts = self.texts(open, loaded.unwrap_or_default(), &outgoing, reach == Some(Reach::Online), cx);
            // a short one stands at the bottom, over the field
            container(scrolling(texts, TEXTS, scrollable::Anchor::End, |viewport| Message::TextsScrolled(viewport.into()), t)).align_bottom(Fill).into()
        };
        column![header, container(separator(t)).padding(Padding::ZERO.top(8)), content, self.composer(open, &person, reach, cx)].into()
    }

    fn texts<'a>(&'a self, open: &Open, all: &'a [Text], outgoing: &[&'a Outgoing], online: bool, cx: Cx<'a>) -> Element<'a, Message> {
        let (t, now) = (cx.tokens, Now::new(cx));
        let hidden = open.first.map_or(all.len().saturating_sub(SHOWN), |first| all.partition_point(|text| text.time < first));
        let shown = &all[hidden..];
        let mut content = column![].width(Fill);
        if hidden > 0 {
            let earlier = button(format!("Earlier messages · {hidden}"), Kind::Quiet, t).on_press(Message::Earlier);
            content = content.push(container(earlier).center_x(Fill));
        }
        for (index, text) in shown.iter().enumerate() {
            let moment = now.local(text.time);
            let before = index.checked_sub(1).map(|index| &shown[index]);
            let new_day = before.is_none_or(|before| now.local(before.time).date() != moment.date());
            if new_day {
                let day = label(day(moment.date(), now.today), size::SMALL, Weight::Semibold, t.muted, t);
                content = content.push(container(day).center_x(Fill).padding(Padding::ZERO.top(16)));
            }
            let joins = |a: &Text, b: &Text| a.outgoing == b.outgoing && b.time.duration_since(a.time) <= RUN;
            if new_day || before.is_none_or(|before| !joins(before, text)) {
                let time = digits(moment.strftime("%H:%M"), size::SMALL, Weight::Normal, t.faint, t);
                content = content.push(side(time, text.outgoing, Padding::ZERO.top(12).bottom(4).horizontal(12)));
            }
            let last = shown.get(index + 1).is_none_or(|next| !joins(text, next));
            content = content.push(side(self.bubble(&text.body, text.outgoing, last, false, t), text.outgoing, Padding::ZERO.top(2)));
        }
        for (index, reply) in outgoing.iter().enumerate() {
            content = content.push(side(self.bubble(&reply.body, true, true, true, t), true, Padding::ZERO.top(if index == 0 { 12 } else { 2 })));
            if reply.failed {
                let retry = button("Retry", Kind::Plain, t);
                let retry = if online { retry.on_press(Message::Retry(reply.id)) } else { retry };
                let words = row![glyph("󰀦", 14.0, 14.0, t.critical, t), label("Not sent", size::SMALL, Weight::Normal, t.critical, t), space().width(4), retry].spacing(6).align_y(Center);
                content = content.push(side(words, true, Padding::ZERO.top(6).bottom(8)));
            } else if outgoing[index + 1..].iter().all(|later| later.failed) {
                content = content.push(side(label("Sending…", size::SMALL, Weight::Normal, t.faint, t), true, Padding::ZERO.top(4).horizontal(12)));
            }
        }
        content.push(space().height(12)).into()
    }

    /// `last`: of its run, with the corner that points to its side. `pending`: not sent yet.
    fn bubble<'a>(&self, body: &'a str, mine: bool, last: bool, pending: bool, t: &Tokens) -> Element<'a, Message> {
        let on = &if mine { t.on_color() } else { *t };
        let words: Element<'a, Message> = if body.is_empty() { label("Nothing to read here. See the iPhone", size::BODY, Weight::Normal, on.muted, t) } else { linked(body, on) };
        let code = code_in(body).filter(|_| !mine).map(|code| self.code(code, t));
        let fill = if mine { t.accent_fill.scale_alpha(if pending { 0.6 } else { 1.0 }) } else { t.card_hover };
        let tail = if last { 5.0 } else { 16.0 };
        let radius = if mine { Radius::new(16.0).bottom_right(tail) } else { Radius::new(16.0).bottom_left(tail) };
        let style = container::Style { background: Some(fill.into()), border: Border { radius, ..Border::default() }, ..container::Style::default() };
        let bubble = container(column![words].push(code).spacing(8)).padding([7, 12]).max_width(BUBBLE).style(move |_| style);
        let slot = space().width(COPY + 4.0);
        let base = if mine { row![slot, bubble] } else { row![bubble, slot] };
        if body.is_empty() {
            return base.into();
        }
        let copied = self.copied.as_deref() == Some(body);
        let copy = hint(icon_button(if copied { "󰄬" } else { "󰆏" }, false, t).on_press(Message::Copy { text: body.to_owned(), code: false }), if copied { "Copied" } else { "Copy" }, t);
        hover(base, container(copy).width(Fill).center_y(Fill).align_x(if mine { iced::Alignment::Start } else { End }))
    }

    fn composer<'a>(&'a self, open: &Open, person: &super::Person, reach: Option<Reach>, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        if !person.repliable {
            let words = if open.id.starts_with("group:") { "Groups can be read here, but not answered".into() } else { format!("{} doesn't take replies", person.name) };
            return container(note(words, t.muted, t)).padding(Padding::ZERO.top(8)).center_x(Fill).into();
        }
        let why = match reach {
            Some(Reach::Offline) => Some("iPhone offline. You can write now and send when it is back"),
            Some(Reach::Away) => Some("tetherd isn't running. Start it to send"),
            _ => None,
        };
        let known = person.detail.is_some();
        let name = if known { person.name.split_whitespace().next().unwrap_or_default() } else { "this number" };
        let field = text_field(&format!("Message {name}"), self.draft(), REPLY, Message::Draft, t).on_submit(Message::Send);
        let ready = self.ready(cx).is_some();
        let send = icon_button("󰁝", ready, t);
        let send = hint(if ready { send.on_press(Message::Send) } else { send }, "Send · Enter", t);
        column![].push(why.map(|why| note(why, t.muted, t))).push(row![field, send].spacing(8).align_y(Center)).spacing(6).padding(Padding::ZERO.top(8)).into()
    }
}

/// A row of the list: the thumb under the picked one shows where Enter goes.
fn entry<'a>(id: &str, content: iced::widget::Row<'a, Message>, t: &Tokens) -> Element<'a, Message> {
    let look = Look { rest: Color::TRANSPARENT, hover: Color::TRANSPARENT, pressed: t.pressed, radius: BLOCK };
    pressable(container(content.align_y(Center)).center_y(ROW), look, t).padding([0, 10])
        .on_press(Message::Open(id.to_owned())).on_hover(Message::Select(id.to_owned())).skip_focus().into()
}

/// To start a conversation with.
fn someone<'a>(id: &str, name: String, detail: String, tints: &Tints, t: &Tokens) -> Element<'a, Message> {
    let words = column![line(&name, size::BODY, Weight::Normal, t.fg, t), line(detail, size::SMALL, Weight::Normal, t.muted, t)].spacing(4).width(Fill);
    entry(id, row![avatar(id, &name, 38.0, tints, t), words].spacing(12), t)
}

/// Initials on one of six tints, the same for a conversation every time; a number has no letters and no tint.
fn avatar<'a>(id: &str, name: &str, side: f32, tints: &Tints, t: &Tokens) -> Element<'a, Message> {
    let letters = initials(name);
    // FNV-1a: the standard hasher promises nothing about the next version
    let hash = id.bytes().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    let (fill, ink) = if letters.is_empty() { (t.hover, t.icon) } else { tints[hash as usize % tints.len()] };
    let mark = if letters.is_empty() { glyph("󰀄", 20.0, 20.0, ink, t) } else { label(letters, size::BODY, Weight::Semibold, ink, t) };
    container(mark).center(side).style(move |_| container::Style { background: Some(fill.into()), border: Border::default().rounded(999), ..container::Style::default() }).into()
}

fn side<'a>(content: impl Into<Element<'a, Message>>, mine: bool, padding: Padding) -> Element<'a, Message> {
    let content = container(content).width(Fill).padding(padding);
    if mine { content.align_x(End) } else { content }.into()
}

fn empty<'a>(title: &'a str, words: &'a str, t: &Tokens) -> Element<'a, Message> {
    container(column![
        label(title, size::BODY, Weight::Semibold, t.fg, t),
        label(words, size::SMALL, Weight::Normal, t.muted, t),
    ].spacing(4).align_x(Center)).center(Fill).into()
}

/// The kit's `scroll` takes only the height it needs, and cannot be scrolled from outside.
fn scrolling<'a>(content: impl Into<Element<'a, Message>>, id: &'static str, anchor: scrollable::Anchor, on_scroll: impl Fn(scrollable::Viewport) -> Message + 'a, t: &Tokens) -> Element<'a, Message> {
    let (rest, held) = (t.track, t.faint);
    let bar = scrollable::Scrollbar::new().width(4).scroller_width(4).margin(3).spacing(2).anchor(anchor);
    scrollable(content).id(id).direction(scrollable::Direction::Vertical(bar)).on_scroll(on_scroll).width(Fill).style(move |theme, status| {
        let color = match status {
            scrollable::Status::Hovered { is_vertical_scrollbar_hovered: true, .. } | scrollable::Status::Dragged { .. } => held,
            _ => rest,
        };
        let scroller = scrollable::Scroller { background: color.into(), border: Border::default().rounded(2) };
        let rail = scrollable::Rail { background: None, border: Border::default(), scroller };
        scrollable::Style { container: container::Style::default(), vertical_rail: rail, ..scrollable::default(theme, status) }
    }).into()
}

/// Text whose addresses can be pressed.
fn linked<'a>(body: &'a str, t: &Tokens) -> Element<'a, Message> {
    let pieces = addresses(body);
    let font = Font { weight: Weight::Normal, ..t.font };
    if let [(words, false)] = pieces[..] {
        return text(words).size(size::BODY).font(font).color(t.fg).line_height(1.35).wrapping(Wrapping::WordOrGlyph).width(Shrink).into();
    }
    let spans: Vec<_> = pieces.into_iter().map(|(words, link)| span(words).color(t.fg).underline(link).link_maybe(link.then(|| words.to_owned()))).collect();
    rich_text(spans).size(size::BODY).font(font).line_height(1.35).wrapping(Wrapping::WordOrGlyph).on_link_click(Message::Link).into()
}
