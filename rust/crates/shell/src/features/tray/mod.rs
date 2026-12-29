//! The menu of a tray icon, under the icon.

use crate::feature::{Action, Cx, Effect, Feature, Page};
use iced::{Element, Length, Padding, font::Weight, widget::{column, container, row, rule, scrollable}};
use shell_core::services::tray::{Command, Entry};
use shell_ui::{glyph, label, panel, pressable, pressable::Look};

#[derive(Default)]
pub struct TrayMenu;

#[derive(Debug, Clone)]
pub enum Message {
    Click { key: String, id: i32 },
}

impl Feature for TrayMenu {
    type Message = Message;

    fn update(&mut self, Message::Click { key, id }: Message, cx: Cx<'_>) -> Effect<Message> {
        cx.services.tray.send(Command::Click { key, id });
        Action::Close.into()
    }

    fn opened(&mut self, cx: Cx<'_>) -> Effect<Message> {
        if let Some(Page::TrayMenu(key)) = &cx.open.page {
            cx.services.tray.send(Command::OpenMenu(key.clone()));
        }
        Effect::none()
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let item = match (&cx.open.page, &cx.world.tray) {
            (Some(Page::TrayMenu(key)), Some(tray)) => tray.0.iter().find(|item| item.key == *key),
            _ => None,
        };
        let mut rows = Vec::new();
        match item {
            Some(item) if !item.menu.is_empty() => entries(&item.key, &item.menu, 0, cx, &mut rows),
            Some(item) => rows.push(container(label(format!("{}: no menu", item.title), 13.0, Weight::Normal, cx.tokens.muted, cx.tokens)).padding(8).into()),
            None => rows.push(container(label("This app has quit", 13.0, Weight::Normal, cx.tokens.muted, cx.tokens)).padding(8).into()),
        }
        panel(scrollable(column(rows).width(260)), shell_ui::theme::BLOCK, 6.0, cx.tokens)
    }
}

/// Submenus are unfolded in place: their title, then their entries one step to the right.
fn entries<'a>(key: &'a str, menu: &'a [Entry], depth: u16, cx: Cx<'a>, rows: &mut Vec<Element<'a, Message>>) {
    let t = cx.tokens;
    let indent = Padding { top: 6.0, right: 10.0, bottom: 6.0, left: 10.0 + 14.0 * f32::from(depth) };
    for entry in menu {
        match entry {
            Entry::Separator => {
                let line = t.card_border;
                rows.push(container(rule::horizontal(1).style(move |_| rule::Style { color: line, radius: 0.0.into(), fill_mode: rule::FillMode::Full, snap: true })).padding([5, 10]).into());
            }
            Entry::Submenu { label: title, entries: children } => {
                rows.push(container(label(title, 12.0, Weight::Semibold, t.faint, t)).padding(indent).into());
                entries(key, children, depth + 1, cx, rows);
            }
            Entry::Action { id, label: title, enabled, checked } => {
                let color = if *enabled { t.fg } else { t.faint };
                let mark = checked.map(|on| glyph(if on { "󰄬" } else { "" }, 14.0, 16.0, t.accent_text, t));
                let content = row![label(title, 13.0, Weight::Normal, color, t)].push(iced::widget::space::horizontal()).push(mark).width(Length::Fill);
                let mut button = pressable(content, Look::quiet(t, 8.0), t).padding(indent);
                if *enabled {
                    button = button.on_press(Message::Click { key: key.to_owned(), id: *id });
                }
                rows.push(button.into());
            }
        }
    }
}
