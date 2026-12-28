use super::{FIELD, LIST, Launcher, Message};
use crate::{feature::Cx, icon};
use iced::{Alignment::Center, Color, Element, Length::Fill, Padding, font::Weight, widget::{column, container, mouse_area, row, rule, scrollable}};
use shell_core::launcher::Item;
use shell_ui::{Tokens, glide, glyph, keycap, label, line, panel, pressable, pressable::Look, search_field, theme::BLOCK};

const WIDTH: f32 = 560.0;
const PADDING: f32 = 8.0;
const ICON: f32 = 28.0;
const SHORTCUTS: [(&str, &str); 5] = [(">", "Command"), ("c:", "Clipboard"), (":", "Emoji"), ("ssh", "Servers"), ("pw", "Password")];

impl Launcher {
    pub(super) fn panel<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let field = search_field("Search apps, sites, or calculate…", &self.query, FIELD.into(), Message::Input, Message::Activate(self.selected), t);
        let mut content = column![row![glyph("\u{F0349}", 22.0, ICON, t.muted, t), field].spacing(10).padding(10).align_y(Center)].width(WIDTH - 2.0 * PADDING);
        if self.query.trim().is_empty() {
            content = content.push(shortcuts(t));
        } else if self.items.is_empty() {
            content = content.push(container(label(self.sources.hint(&self.query), 13.0, Weight::Normal, t.muted, t)).padding(Padding { top: 0.0, right: 12.0, bottom: 10.0, left: 48.0 }));
        }
        if !self.items.is_empty() {
            let rows = self.items.iter().enumerate().map(|(index, item)| self.row(index, item, t)).collect();
            let rows = glide(rows, Some(self.selected), t.accent_fill, BLOCK).vertical().spacing(2.0).version(self.list);
            let border = t.card_border;
            let list = column![
                rule::horizontal(1).style(move |_| rule::Style { color: border, radius: 0.0.into(), fill_mode: rule::FillMode::Full, snap: true }),
                container(rows).padding(Padding::ZERO.top(6)),
            ];
            let list = container(scrollable(list).id(LIST).width(Fill)).max_height(cx.output.height as f32 / 2.0);
            content = content.push(mouse_area(list).on_exit(Message::Left));
        }
        mouse_area(panel(content, shell_ui::theme::PANEL, PADDING, t)).on_press(Message::Focus).into()
    }

    fn row<'a>(&self, index: usize, item: &'a Item, t: &Tokens) -> Element<'a, Message> {
        let selected = index == self.selected;
        let armed = selected && self.armed;
        let t = &if selected && !armed { t.on_color() } else { *t };
        let color = |color| if armed { Color::WHITE } else { color };
        let title = if armed { format!("{} · Click again or press Enter to confirm", item.label) } else { item.label.clone() };
        let mut text = column![line(title, 14.0, if selected { Weight::Semibold } else { Weight::Normal }, color(t.fg), t)].spacing(3).width(Fill);
        if let Some(detail) = &item.detail {
            text = text.push(line(detail, 12.0, Weight::Normal, color(t.muted), &mono(t)));
        }
        let mark = glyph(if selected { "↵" } else { "" }, 17.0, 24.0, color(t.muted), t);
        let content = row![icon::view(&item.icon, 20.0, ICON, color(t.icon), t), text, mark].spacing(10).align_y(Center);
        let content = if item.detail.is_some() { content } else { content.height(30) };
        let rest = if armed { t.critical_fill } else { Color::TRANSPARENT };
        pressable(content, Look { rest, hover: rest, pressed: t.pressed, radius: BLOCK }, t)
            .padding([7, 10]).on_press(Message::Activate(index)).on_hover(Message::Hover(index)).skip_focus().into()
    }
}

fn shortcuts<'a>(t: &Tokens) -> Element<'a, Message> {
    let buttons = SHORTCUTS.map(|(prefix, title)| {
        let key = keycap(label(prefix, 12.0, Weight::Semibold, t.fg, &mono(t)), t);
        let content = row![key, label(title, 12.0, Weight::Normal, t.muted, t)].spacing(5).align_y(Center);
        let look = Look { rest: Color::TRANSPARENT, hover: t.card, pressed: t.pressed, radius: 8.0 };
        pressable(container(content).center_x(Fill).center_y(28), look, t).on_press(Message::Prefix(prefix)).into()
    });
    row(buttons).spacing(2).padding(Padding { top: 0.0, right: 6.0, bottom: 6.0, left: 6.0 }).into()
}

/// The kit draws text in `t.font`.
fn mono(t: &Tokens) -> Tokens {
    Tokens { font: t.mono, ..*t }
}
