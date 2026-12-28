use super::{DESC, Dayline, Drawer, Message, TEXT, TIME, lists};
use crate::{feature::Cx, month::{PADDING, WIDTH, capital, day_name, days_between, marks, next_row, still, wheel}};
use iced::{
    Alignment::Center, Border, Color, Element, Font, Length::{Fill, Shrink}, Padding, font::Weight,
    widget::{column, container, hover, rich_text, row, space, span, text, text::Wrapping},
};
use jiff::civil::{Date, DateTime};
use shell_core::services::{clock::Clock, dayline::{List, Note, Priority, up_next}};
use shell_ui::{
    Kind, Tokens, button, digits, glyph, heading, hint, icon_button, label, line, note, page_header, panel, pressable, pressable::Look,
    scroll, segmented, text_field, theme::{BLOCK, CONTROL, size},
};

const PANEL: f32 = 800.0;
/// The same on every day, so nothing jumps; less only where the output has no room.
const HEIGHT: f32 = 620.0;
/// Of the times before the notes.
const WHEN: f32 = 52.0;
const PRIORITIES: [Priority; 4] = [Priority::None, Priority::Low, Priority::Medium, Priority::High];

/// A row of the day.
struct Entry<'a> {
    note: &'a Note,
    /// What stands before it, `None` for an undated one.
    when: Option<String>,
    /// It is under "Missed" already.
    carried: bool,
}

impl Dayline {
    pub(super) fn panel<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let (width, height) = (cx.output.width as f32, cx.output.height as f32);
        // what `Place::Top(0.16)` leaves above the margin at the bottom
        let room = (height * 0.84 - 40.0 - 2.0 * PADDING).clamp(200.0, HEIGHT);
        let content: Element<'_, Message> = match cx.world.clock {
            None => container(label("…", size::BODY, Weight::Normal, t.fg, t)).padding([0.0, 2.0 * PADDING]).into(),
            Some(Clock(now)) => {
                let day = column![self.day_header(now.date(), t), self.list(now, cx), self.composer(now, cx)].spacing(8);
                let columns = row![self.left(now, cx), container(day).padding(Padding::ZERO.horizontal(PADDING))].height(Fill);
                column![self.top(cx), columns].into()
            }
        };
        panel(container(content).padding([PADDING, 0.0]).width(PANEL.min(width - 80.0)).height(room + 2.0 * PADDING), shell_ui::theme::PANEL, 0.0, t)
    }

    /// The lists, and iCloud's question. Always there, so what is below keeps its state.
    fn top<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let (t, lists) = (cx.tokens, lists(cx));
        let sign_in = cx.world.dayline.as_ref().is_some_and(|dayline| dayline.sign_in);
        if lists.len() < 2 && !sign_in {
            return container(space()).into();
        }
        let left: Element<'_, Message> = if lists.len() > 1 {
            let picked = self.tab(cx);
            let tab = |id: Option<&'a str>, content| {
                let quiet = Look::quiet(t, CONTROL);
                let look = if id == picked { Look { rest: t.selected, ..quiet } } else { quiet };
                pressable(container(content).center_y(32), look, t).padding([0, 12]).on_press(Message::Tab(id.map(str::to_owned))).into()
            };
            let all = tab(None, label("All", size::BODY, Weight::Medium, t.fg, t));
            row(std::iter::once(all).chain(lists.iter().map(|list| tab(Some(&list.id), named(list, 20, t))))).spacing(4).wrap().vertical_spacing(4).into()
        } else {
            note("iCloud is signed out. Notes stay on this computer until you sign in.", t.muted, t)
        };
        let sign_in = sign_in.then(|| row![glyph("󰀦", 16.0, 18.0, t.warning, t), button("Sign in to iCloud", Kind::Plain, t).on_press(Message::SignIn)].spacing(6).align_y(Center));
        container(row![container(left).width(Fill)].push(sign_in).spacing(PADDING).align_y(Center)).padding(Padding::ZERO.horizontal(PADDING).bottom(10)).into()
    }

    /// The month and what is up next.
    fn left<'a>(&'a self, now: DateTime, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let month = self.month.view(now.date(), &marks(self.notes(cx), now), None, t).map(Message::Month);
        let next: Vec<_> = up_next(self.notes(cx), now, 3).into_iter().map(|note| next_row(note, now, Message::Edit(note.id), t)).collect();
        let next = if next.is_empty() { note("Nothing scheduled", t.faint, t) } else { column(next).into() };
        let next = column![heading("Up next", None, t), container(scroll(next, f32::INFINITY, t)).height(Fill)].padding(Padding::ZERO.horizontal(PADDING).top(12));
        let fill = t.card;
        let card = container(column![month, next].width(WIDTH).height(Fill)).padding(Padding::ZERO.vertical(PADDING))
            .style(move |_| container::Style { background: Some(fill.into()), border: iced::Border::default().rounded(BLOCK), ..container::Style::default() });
        container(wheel(card, Message::Month, t)).padding(Padding::ZERO.left(PADDING)).into()
    }

    fn day_header<'a>(&self, today: Date, t: &Tokens) -> Element<'a, Message> {
        let day = self.month.day(today);
        let title = day.strftime(if day.year() == today.year() { "%A, %-d %B" } else { "%A, %-d %B %Y" });
        let distance = match days_between(today, day) {
            -1..=1 => capital(&day_name(day, today)),
            days if days > 0 => format!("in {days} days"),
            days => format!("{} days ago", -days),
        };
        let distance = container(label(distance, size::BODY, Weight::Normal, t.muted, t)).center_y(32);
        page_header(title, None, Some(distance.into()), t)
    }

    /// Missed notes of earlier days, the day's own, the undated ones.
    fn list<'a>(&'a self, now: DateTime, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let day = self.month.day(now.date());
        let title = |words, at: f32| container(heading(words, None, t)).padding(Padding::ZERO.top(at)).into();
        let mut rows: Vec<Element<'_, Message>> = Vec::new();
        if cx.world.dayline.is_none() {
            rows.push(note("…", t.muted, t));
        } else {
            let carried = self.notes(cx).filter(|note| note.overdue(now)).filter_map(|note| Some((note, note.day.filter(|earlier| *earlier < day)?)));
            let carried: Vec<_> = carried.map(|(note, day)| Entry { note, when: Some(day.strftime("%-d %b").to_string()), carried: true }).collect();
            let own = self.notes(cx).filter(|note| note.day == Some(day));
            let own: Vec<_> = own.map(|note| Entry { note, when: Some(note.time.map_or("All day".into(), |time| time.strftime("%H:%M").to_string())), carried: false }).collect();
            let undated = self.notes(cx).filter(|note| note.day.is_none()).map(|note| Entry { note, when: None, carried: false });
            if !carried.is_empty() {
                rows.push(title("Missed", 0.0));
                rows.extend(carried.into_iter().map(|entry| self.row(entry, now, cx)));
                rows.push(title(&capital(&day_name(day, now.date())), 12.0));
            }
            if own.is_empty() {
                rows.push(note("No notes for this day", t.faint, t));
            }
            rows.extend(own.into_iter().map(|entry| self.row(entry, now, cx)));
            rows.push(container(self.no_date(t)).padding(Padding::ZERO.top(12)).into());
            rows.extend(undated.map(|entry| self.row(entry, now, cx)));
        }
        container(scroll(column(rows).spacing(2), f32::INFINITY, t)).height(Fill).into()
    }

    /// A heading that is a target like a day of the month.
    fn no_date<'a>(&self, t: &Tokens) -> Element<'a, Message> {
        let action = match (self.editing.as_ref().map(|note| note.day.is_some()), self.undated) {
            (None, true) => "New notes go here",
            (None, false) => "Add here",
            (Some(true), false) => "Move here",
            _ => "",
        };
        let words = row![label("No date", size::SMALL, Weight::Semibold, t.muted, t), space::horizontal(), label(action, size::SMALL, Weight::Normal, if self.undated { t.fg } else { t.accent_text }, t)];
        let quiet = Look::quiet(t, CONTROL);
        let look = if self.undated { Look { rest: t.selected, ..quiet } } else { quiet };
        pressable(container(words.align_y(Center)).center_y(32), look, t).padding([0, 10]).on_press(Message::Undated).into()
    }

    fn row<'a>(&'a self, entry: Entry<'a>, now: DateTime, cx: Cx<'a>) -> Element<'a, Message> {
        let (t, note) = (cx.tokens, entry.note);
        let (done, overdue) = (note.done.is_some(), note.overdue(now));
        let editing = self.editing.as_ref().is_some_and(|edited| edited.id == note.id);
        let color = if done { t.faint } else { t.fg };

        let (icon, words) = if done { ("󰗠", "Not done") } else if note.repeats && note.day.is_some() { ("󰄰", "Done, until its next date") } else { ("󰄰", "Done") };
        let circle = pressable(container(glyph(icon, 18.0, 18.0, if done { t.accent_text } else { t.icon }, t)).center(32), Look::quiet(t, 999.0), t);
        let circle = hint(circle.on_press(Message::Done(note.id)), words, t);

        let words: Element<'_, Message> = if done {
            // plain text has no strike
            rich_text![span::<(), Font>(note.text.as_str()).strikethrough(true)].size(size::BODY).font(t.font).color(color).line_height(1.35).wrapping(Wrapping::WordOrGlyph).width(Fill).into()
        } else {
            text(&note.text).size(size::BODY).font(t.font).color(color).line_height(1.35).wrapping(Wrapping::WordOrGlyph).width(Fill).into()
        };
        let details = (!note.desc.is_empty()).then(|| {
            let color = if done { t.faint } else { t.muted };
            // all of it while the note is open for editing
            if editing { text(&note.desc).size(size::SMALL).font(t.font).color(color).line_height(1.35).wrapping(Wrapping::WordOrGlyph).width(Fill).into() } else { line(&note.desc, size::SMALL, Weight::Normal, color, t) }
        });

        let small = |icon| glyph(icon, 14.0, 16.0, if done { t.faint } else { t.icon }, t);
        let mut marks = row![].spacing(6).align_y(Center);
        if overdue && !entry.carried {
            marks = marks.push(label("Missed", size::SMALL, Weight::Normal, t.critical, t));
        }
        if note.priority != Priority::None {
            marks = marks.push(label(signs(note.priority), size::BODY, Weight::Bold, color, t));
        }
        marks = marks.push(note.flagged.then(|| small("󰈻"))).push(note.repeats.then(|| small("󰑖")));
        if lists(cx).len() > 1 && self.tab(cx).is_none() && let Some(list) = lists(cx).iter().find(|list| list.id == note.list) {
            marks = marks.push(dot(list, t));
        }

        // the first line of the text, the time and the marks stand in the middle of the circle
        let when = entry.when.map(|when| {
            let color = if overdue { t.critical } else if done { t.faint } else { t.muted };
            container(digits(when, size::SMALL, Weight::Normal, color, t)).width(WHEN).padding(Padding::ZERO.top(8))
        });
        let words = row![container(words).padding(Padding::ZERO.top(7)), container(marks).height(27).padding(Padding::ZERO.top(5)).align_y(Center)].spacing(8);
        let words = column![words].push(details.map(|details| container(details).padding(Padding::ZERO.top(1).bottom(5)))).width(Fill);
        let content = row![circle].push(when).push(words).push(space().width(30)).spacing(2);
        let quiet = Look::quiet(t, CONTROL);
        let look = if editing { Look { rest: t.selected, ..quiet } } else { quiet };
        let row = pressable(content, look, t).padding([3, 4]).on_press(Message::Edit(note.id));
        let delete = hint(icon_button("󰅖", false, t).on_press(Message::Delete(note.id)), "Delete", t);
        hover(row, container(delete).align_right(Fill).padding([3, 4]))
    }

    fn composer<'a>(&'a self, now: DateTime, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        // the slots are always there, so the text field stays the same widget and keeps its focus
        let drawer: Element<'_, Message> = match self.drawer {
            None => space().into(),
            Some(Drawer::Time) => bed(self.time_drawer(now, t), t),
            Some(Drawer::Priority) => segmented(&["None", "Low", "Medium", "High"], PRIORITIES.iter().position(|p| *p == self.priority).unwrap_or(0), |at| Message::Priority(PRIORITIES[at]), t),
            Some(Drawer::List) => {
                let target = self.list_id(cx);
                bed(row(lists(cx).iter().map(|list| {
                    let look = Look { rest: if list.id == target { t.selected } else { Color::TRANSPARENT }, ..Look::quiet(t, 999.0) };
                    pressable(container(named(list, 24, t)).center_y(32), look, t).padding([0, 12]).on_press(Message::List(list.id.clone())).into()
                })).spacing(4).wrap().vertical_spacing(4), t)
            }
        };
        let field = text_field(if self.editing.is_some() { "Note" } else { "New note" }, &self.text, TEXT, Message::Text, t).on_submit(Message::Submit);
        let details: Element<'_, Message> = if self.details {
            container(text_field("Details", &self.desc, DESC, Message::Desc, t).on_submit(Message::Submit)).padding(Padding::ZERO.top(6)).into()
        } else {
            space().into()
        };

        let (words, color) = match self.composed() {
            _ if self.undated => ("No time".into(), t.faint),
            Ok((None, _)) => ("All day".into(), t.muted),
            Ok((Some(time), _)) => (time.strftime("%H:%M").to_string(), t.fg),
            Err(_) => (self.time.clone(), if self.invalid { t.critical } else { t.fg }),
        };
        let clock = self.option("󰥔", digits(words, size::BODY, Weight::Medium, color, t), Drawer::Time, !self.undated, t);
        let clock = still(clock, t).on_scroll(|up| Message::Step(if up { 15 } else { -15 }));
        let level = match self.priority { Priority::None => "Priority", Priority::Low => "Low", Priority::Medium => "Medium", Priority::High => "High" };
        let priority = self.option("󰈅", label(level, size::BODY, Weight::Medium, if self.priority == Priority::None { t.muted } else { t.fg }, t), Drawer::Priority, true, t);
        let list = lists(cx).iter().find(|list| lists(cx).len() > 1 && list.id == self.list_id(cx));
        let list = list.map(|list| choice(named(list, 14, t), self.drawer == Some(Drawer::List), Some(Message::Drawer(Drawer::List)), t));
        let details_words = row![glyph("󰦨", 15.0, 16.0, t.icon, t), label("Details", size::BODY, Weight::Medium, if self.details { t.fg } else { t.muted }, t)].spacing(6).align_y(Center);
        let options = row![clock, priority].push(list).push(choice(details_words, self.details, Some(Message::Details), t)).spacing(6);

        let (words, wrong) = self.caption(cx, now.date());
        let undo = self.deleted.is_some().then(|| hint(button("Undo", Kind::Quiet, t).on_press(Message::Undo), "Ctrl+Z", t));
        let caption = row![line(words, size::SMALL, Weight::Normal, if wrong { t.critical } else { t.muted }, t)].push(undo).spacing(8).align_y(Center);
        column![
            container(drawer).padding(Padding::ZERO.bottom(if self.drawer.is_some() { 6.0 } else { 0.0 })), field, details,
            container(options).padding(Padding::ZERO.top(8)), container(caption).center_y(32).padding(Padding::ZERO.left(10)),
        ].width(Fill).into()
    }

    fn option<'a>(&self, icon: &str, words: Element<'a, Message>, drawer: Drawer, enabled: bool, t: &Tokens) -> Element<'a, Message> {
        let color = if enabled { t.icon } else { t.faint };
        choice(row![glyph(icon, 15.0, 16.0, color, t), words].spacing(6).align_y(Center), self.drawer == Some(drawer), enabled.then_some(Message::Drawer(drawer)), t)
    }

    /// Type it, or press an hour and a quarter.
    fn time_drawer<'a>(&'a self, now: DateTime, t: &Tokens) -> Element<'a, Message> {
        let time = self.typed();
        let today = self.month.day(now.date()) == now.date();
        let slot = |words: String, picked: bool, over: bool, message| {
            let look = if picked { Look { rest: t.accent_fill, hover: t.accent_fill_hover, pressed: t.accent_fill_active, radius: CONTROL } } else { Look::quiet(t, CONTROL) };
            let color = if picked { t.ink } else if over { t.faint } else { t.fg };
            let weight = if picked { Weight::Semibold } else { Weight::Normal };
            // out of the Tab order: the field and the arrows do the same
            Element::from(pressable(container(digits(words, size::BODY, weight, color, t)).center_x(Fill).center_y(32), look, t).on_press(message).skip_focus())
        };
        let hours = |from: i8| row((from..from + 12).map(|hour| slot(format!("{hour:02}"), time.is_some_and(|time| time.hour() == hour), today && hour < now.hour(), Message::Hour(hour))));
        let quarters = [0, 15, 30, 45].map(|minute| container(slot(format!(":{minute:02}"), time.is_some_and(|time| time.minute() == minute), false, Message::Minute(minute))).width(44).into());
        let field = text_field("14:30", &self.time, TIME, Message::Time, t).invalid(self.invalid).on_submit(Message::Submit);
        let first = row![container(field).width(76), row(quarters), space::horizontal(), button("All day", Kind::Quiet, t).on_press(Message::NoTime)].spacing(8).align_y(Center);
        still(column![first, column![hours(0), hours(12)]].spacing(6), t).on_scroll(|up| Message::Step(if up { 15 } else { -15 })).into()
    }
}

/// What is unfolded lies on a bed of its own.
fn bed<'a>(content: impl Into<Element<'a, Message>>, t: &Tokens) -> Element<'a, Message> {
    let style = container::Style { background: Some(t.card_hover.into()), border: Border::default().rounded(12), ..container::Style::default() };
    container(content).padding(6).width(Fill).style(move |_| style).into()
}

/// A button of the composer: what it sets, and to what.
fn choice<'a>(content: impl Into<Element<'a, Message>>, open: bool, press: Option<Message>, t: &Tokens) -> Element<'a, Message> {
    let look = Look { rest: if open { t.selected } else { t.card_hover }, ..Look::quiet(t, CONTROL) };
    let choice = pressable(container(content).center_y(32).width(Shrink), look, t).padding([0, 12]);
    match press { Some(message) => choice.on_press(message), None => choice }.into()
}

fn named<'a>(list: &List, letters: usize, t: &Tokens) -> Element<'a, Message> {
    let title = if list.title.chars().count() > letters { format!("{}…", list.title.chars().take(letters - 1).collect::<String>().trim_end()) } else { list.title.clone() };
    row![dot(list, t), label(title, size::BODY, Weight::Medium, t.fg, t)].spacing(8).align_y(Center).into()
}

/// In the colour the list has on the iPhone.
#[allow(clippy::disallowed_methods, reason = "a colour from iCloud")]
fn dot<'a>(list: &List, t: &Tokens) -> Element<'a, Message> {
    let color = list.color.map_or(t.faint, |(r, g, b)| Color::from_rgb8(r, g, b));
    container(space().width(8).height(8)).style(move |_| container::Style { background: Some(color.into()), border: Border::default().rounded(4), ..container::Style::default() }).into()
}

fn signs(priority: Priority) -> &'static str {
    match priority { Priority::None => "", Priority::Low => "!", Priority::Medium => "!!", Priority::High => "!!!" }
}
