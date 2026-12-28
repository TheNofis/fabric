//! The clock on the wallpaper: the view of the `Clock` surface.

use crate::feature::{Cx, Effect, Feature};
use iced::{Alignment::Center, Color, Element, Font, Length::Fill, font::Weight, widget::{column, container, row, space, text, text::{Shaping, Wrapping}}};

/// It changes with `World.clock` alone, once a minute: no seconds, nothing of its own that ticks.
#[derive(Default)]
pub struct DesktopClock;

#[derive(Debug, Clone)]
pub enum Message {}

/// Of its surface.
pub const SIZE: (u32, u32) = (720, 260);

impl Feature for DesktopClock {
    type Message = Message;

    fn update(&mut self, _message: Message, _cx: Cx<'_>) -> Effect<Message> {
        Effect::none()
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let Some(clock) = cx.world.clock else { return space().into() };
        let scale = if cx.output.width < 1100 { 0.75 } else { 1.0 };
        let write = |format: &str, size: f32, weight: Weight, share: f32| {
            // advanced shaping lifts the colon to the middle of the digits
            text(clock.0.strftime(format).to_string()).size(size * scale).line_height(1.35).shaping(Shaping::Advanced)
                .font(Font { weight, ..cx.tokens.display }).color(Color::WHITE.scale_alpha(share)).wrapping(Wrapping::None)
        };
        container(row![
            write("%H:%M", 156.0, Weight::Light, 1.0),
            container(space()).width(1).height(105.0 * scale).style(|_| container::background(Color::WHITE.scale_alpha(0.5))),
            column![write("%A", 34.0, Weight::Medium, 1.0), write("%-d %B", 34.0, Weight::Normal, 0.88)],
        ].spacing(38.0 * scale).align_y(Center)).center(Fill).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{bench, shot};

    #[test]
    fn shots() {
        let mut bench = bench();
        let size = (SIZE.0 as f32 + 32.0, SIZE.1 as f32 + 32.0);
        let clock = DesktopClock;
        iced_test::simulator(clock.view(bench.cx())).find("1 October").unwrap();
        shot("clock", size, clock.view(bench.cx()));
        bench.world.clock = Some(shell_core::services::clock::Clock(jiff::civil::date(2026, 9, 30).at(20, 48, 0, 0)));
        shot("clock-widest", size, DesktopClock.view(bench.cx()));
        bench.output.width = 1080;
        shot("clock-compact", size, clock.view(bench.cx()));
    }
}
