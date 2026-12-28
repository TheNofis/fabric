//! Volumes and devices.

use super::volume_icon;
use crate::feature::{Action, Cx, Effect, Feature};
use iced::{Alignment::{Center, End}, Element, Length::Fill, Padding, font::Weight, widget::{column, container, row}};
use shell_core::{process, services::{audio, sound}};
use shell_ui::{block, Slider, Tokens, digits, glyph, heading, hint, icon_button, list_row, note, slider, theme::size};

/// Percent at the end of the output's slider; past 100 is boost. The keys go further, to 200.
pub const MAX: f32 = 150.0;
/// Of the output's slider: five points, like the volume keys.
pub const STEP: f32 = 5.0 / MAX;

pub fn percent(share: f32) -> u32 {
    (share * MAX).round() as u32
}

#[derive(Default)]
pub struct Sound;

#[derive(Debug, Clone)]
pub enum Message {
    Audio(audio::Command),
    Sound(sound::Command),
    Mixer,
}

impl Feature for Sound {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        match message {
            Message::Audio(command) => cx.services.audio.send(command),
            Message::Sound(command) => cx.services.sound.send(command),
            Message::Mixer => {
                process::launch("pavucontrol", &[]);
                return Action::Close.into();
            }
        }
        Effect::none()
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let output = cx.world.audio.map(|audio| {
            let fill = if audio.muted { t.faint } else if audio.volume > 100 { t.warning } else { t.accent };
            let slider = slider(audio.volume as f32 / MAX, |share| Message::Audio(audio::Command::SetVolume(percent(share))), t).step(STEP).mark(100.0 / MAX).fill(fill);
            amount(volume_icon(audio.volume, audio.muted), audio.volume, audio.muted, Message::Audio(audio::Command::ToggleMute), slider, t)
        });
        let input = cx.world.sound.as_ref().and_then(|sound| sound.input).map(|(volume, muted)| {
            let slider = slider(volume as f32 / 100.0, |share| Message::Sound(sound::Command::SetInput((share * 100.0).round() as u32)), t).fill(if muted { t.faint } else { t.accent });
            amount(if muted { "󰍭" } else { "󰍬" }, volume, muted, Message::Sound(sound::Command::ToggleInputMute), slider, t)
        });
        let (outputs, inputs) = cx.world.sound.as_ref().map_or((None, None), |sound| (Some(&sound.outputs[..]), Some(&sound.inputs[..])));
        column![
            group("Output", output, outputs, "No sound output. Plug in speakers or connect a headset", sound::Command::UseOutput, t),
            group("Input", input, inputs, "No microphone. Plug one in or connect a headset", sound::Command::UseInput, t),
            list_row(glyph("󰒓", 17.0, 20.0, t.icon, t), "Open mixer", None, None, false, t).on_press(Message::Mixer),
        ].spacing(8).into()
    }
}

/// `devices`: `None` while they are not known.
fn group<'a>(title: &str, amount: Option<Element<'a, Message>>, devices: Option<&'a [sound::Device]>, empty: &str, pick: fn(String) -> sound::Command, t: &Tokens) -> Element<'a, Message> {
    let rows: Vec<_> = match devices {
        None => vec![note("…", t.muted, t)],
        Some([]) => vec![note(empty, t.muted, t)],
        Some(devices) => devices.iter().map(|device| {
            let check = device.active.then(|| glyph("󰄬", 16.0, 18.0, t.accent_text, t));
            let row = list_row(glyph(icon(device.kind), 17.0, 20.0, t.icon, t), &device.name, None, check, device.active, t);
            if device.active { row } else { row.on_press(Message::Sound(pick(device.id.clone()))) }.into()
        }).collect(),
    };
    block(column![heading(title, None, t)].push(amount).push(column(rows).spacing(2)).spacing(4), t)
}

/// Mute, slider, value: in the columns of the rows under them.
fn amount<'a>(icon: &'a str, volume: u32, muted: bool, mute: Message, slider: Slider<'a, Message>, t: &Tokens) -> Element<'a, Message> {
    let value = digits(if muted { "Muted".into() } else { format!("{volume}%") }, size::BODY, Weight::Medium, if muted { t.muted } else { t.fg }, t);
    let mute = hint(icon_button(icon, false, t).on_press(mute), if muted { "Unmute" } else { "Mute" }, t);
    row![mute, container(Element::from(slider)).width(Fill), container(value).width(48).align_x(End)]
        .spacing(4).align_y(Center).padding(Padding::ZERO.left(4).right(10)).into()
}

fn icon(kind: &str) -> &'static str {
    match kind {
        "headset" => "󰋋",
        "hdmi" => "󰍹",
        "microphone" => "󰍬",
        _ => "󰓃",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::bench;
    use iced_test::simulator;

    #[test]
    fn devices_and_the_microphone() {
        let (mut page, mut bench) = (Sound, bench());
        let (service, mut commands) = sound::mock();
        bench.services.sound = service;
        for text in ["Desk Speakers", "Studio Headset", "󰍬"] {
            let mut ui = simulator(page.view(bench.cx()));
            ui.click(text).unwrap();
            let messages: Vec<_> = ui.into_messages().collect();
            for message in messages {
                let _ = page.update(message, bench.cx());
            }
        }
        assert_eq!(commands.try_recv(), Ok(sound::Command::UseOutput("b".into())));
        assert_eq!(commands.try_recv(), Ok(sound::Command::ToggleInputMute), "the device in use is not picked again");
        assert_eq!([0.0, 2.0 / 3.0, 1.0].map(percent), [0, 100, 150]);
    }
}
