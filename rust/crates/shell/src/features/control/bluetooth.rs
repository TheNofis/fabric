//! The radio and its devices. Nearby ones are looked for only while the section is open.

use crate::feature::{Cx, Effect, Feature};
use iced::{Alignment::Center, Element, Task, font::Weight, keyboard::{Key, Modifiers, key::Named}, widget::{column, container, row}};
use shell_core::services::bluetooth::{Command, Device};
use shell_ui::{block, Kind, Tokens, button, digits, glyph, heading, hint, icon_button, label, list_row, note, scroll, switch, theme::size};
use std::time::Duration;

/// How long "Forget?" waits for the second press.
const CONFIRM: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Bluetooth {
    /// The device whose "Forget?" is shown.
    armed: Option<String>,
    /// A counter: the timer of an earlier arming is ignored.
    arming: u64,
    /// What the last command does to its device.
    doing: &'static str,
}

#[derive(Debug, Clone)]
pub enum Message {
    Power(bool),
    /// A press on a row: connects, or disconnects.
    Toggle(Device),
    Forget(String),
    Expired(u64),
}

impl Feature for Bluetooth {
    type Message = Message;

    fn update(&mut self, message: Message, cx: Cx<'_>) -> Effect<Message> {
        let bluetooth = &cx.services.bluetooth;
        match message {
            Message::Power(on) => bluetooth.send(Command::SetPower(on)),
            Message::Toggle(device) => {
                let (doing, command) = match device {
                    Device { connected: true, address, .. } => ("Disconnecting…", Command::Disconnect(address)),
                    Device { paired, address, .. } => (if paired { "Connecting…" } else { "Pairing…" }, Command::Connect(address)),
                };
                self.doing = doing;
                bluetooth.send(command);
            }
            Message::Forget(address) if self.armed.as_ref() == Some(&address) => {
                self.doing = "Forgetting…";
                bluetooth.send(Command::Forget(address));
            }
            Message::Forget(address) => {
                self.armed = Some(address);
                self.arming += 1;
                let arming = self.arming;
                return Effect::task(Task::perform(async { tokio::time::sleep(CONFIRM).await }, move |()| Message::Expired(arming)));
            }
            Message::Expired(arming) if arming != self.arming => return Effect::none(),
            Message::Expired(_) => {}
        }
        self.armed = None;
        Effect::none()
    }

    fn opened(&mut self, cx: Cx<'_>) -> Effect<Message> {
        cx.services.bluetooth.send(Command::Scan(true));
        Effect::none()
    }

    fn closed(&mut self, cx: Cx<'_>) {
        cx.services.bluetooth.send(Command::Scan(false));
        self.armed = None;
    }

    fn key(&mut self, key: &Key, _modifiers: Modifiers, _cx: Cx<'_>) -> Option<Effect<Message>> {
        (*key == Key::Named(Named::Escape) && self.armed.take().is_some()).then(Effect::none)
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let t = cx.tokens;
        let radio = |icon: &str, color, trailing| list_row(glyph(icon, 18.0, 24.0, color, t), "Bluetooth", None, Some(trailing), false, t);
        let Some(state) = &cx.world.bluetooth else {
            return radio("󰂯", t.icon, label("…", size::BODY, Weight::Normal, t.muted, t)).into();
        };
        if !state.present {
            return column![radio("󰂲", t.icon, switch(false, None, t)), note("No Bluetooth adapter. If it is a USB one, plug it in", t.muted, t)].spacing(4).into();
        }
        let power = Message::Power(!state.powered);
        // Tab stops at the switch only
        let (icon, color) = if state.powered { ("󰂯", t.focus) } else { ("󰂲", t.icon) };
        let radio = radio(icon, color, switch(state.powered, Some(power.clone()), t)).on_press(power).skip_focus();
        let failed = |about: &str| state.error.as_ref().filter(|(address, _)| address == about).map(|(_, why)| note(why, t.critical, t));
        let below = failed("").or_else(|| (!state.powered).then(|| note("Turn it on to use your devices", t.muted, t)));
        let head = column![radio].push(below).spacing(4);
        if !state.powered {
            return head.into();
        }

        let rows = |devices: &'a [Device]| column(devices.iter().map(|device| column![self.row(device, state.busy.as_deref(), t)].push(failed(&device.address)).spacing(2).into())).spacing(2);
        let (mine, nearby) = state.devices.split_at(state.devices.partition_point(|device| device.paired));
        let mut groups = column![].spacing(8);
        if !mine.is_empty() {
            groups = groups.push(block(column![heading("My devices", None, t), rows(mine)].spacing(2), t));
        }
        let searching = state.scanning.then(|| label("Searching…", size::SMALL, Weight::Normal, t.muted, t));
        let nearby = if nearby.is_empty() { note("No devices nearby. Put yours in pairing mode", t.muted, t) } else { rows(nearby).into() };
        groups = groups.push(block(column![heading("Nearby", searching, t), nearby].spacing(2), t));
        column![head, scroll(groups, cx.output.height as f32 / 2.0, t)].spacing(8).into()
    }
}

impl Bluetooth {
    fn row<'a>(&self, device: &Device, busy: Option<&str>, t: &Tokens) -> Element<'a, Message> {
        let low = device.battery.is_some_and(|percent| percent <= 20);
        let detail = device.connected.then(|| if low { "Connected, battery low" } else { "Connected" }.to_owned());
        let trailing: Option<Element<'a, Message>> = if busy == Some(&*device.address) {
            Some(label(self.doing, size::SMALL, Weight::Normal, t.muted, t))
        } else if device.paired {
            let battery = device.battery.map(|percent| {
                let color = match percent { 0..=10 => t.critical, 11..=20 => t.warning, _ => t.muted };
                digits(format!("{percent}%"), size::SMALL, Weight::Normal, color, t)
            });
            let forget = Message::Forget(device.address.clone());
            let mut control = if self.armed.as_ref() == Some(&device.address) { button("Forget?", Kind::Danger, t) } else { icon_button("\u{F09E7}", false, t) };
            if busy.is_none() {
                control = control.on_press(forget);
            }
            Some(row![].push(battery).push(hint(control, "Forget this device", t)).spacing(8).align_y(Center).into())
        } else {
            None
        };
        let icon = glyph(icon(&device.kind), 18.0, 24.0, if device.connected { t.focus } else { t.icon }, t);
        // as high as the button, so a row keeps its height when it is replaced by words
        let trailing = trailing.map(|trailing| container(trailing).center_y(if device.paired { 32 } else { 20 }).into());
        let row = list_row(icon, &device.name, detail, trailing, device.connected, t);
        // one at a time: the others wait for it
        if busy.is_none() { row.on_press(Message::Toggle(device.clone())) } else { row }.into()
    }
}

/// BlueZ's freedesktop icon names.
fn icon(kind: &str) -> &'static str {
    match kind {
        "audio-headset" | "audio-headphones" => "󰋋",
        "audio-card" => "󰓃",
        "input-mouse" => "󰍽",
        "input-keyboard" => "󰌌",
        "input-gaming" => "󰊴",
        "input-tablet" => "󰓶",
        "phone" => "󰏲",
        "computer" => "󰟀",
        "video-display" => "󰍹",
        _ => "󰂯",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Bench, bench, shot};
    use iced_test::simulator;
    use shell_core::services::bluetooth;
    use tokio::sync::mpsc::UnboundedReceiver;

    fn harness() -> (Bench, UnboundedReceiver<Command>) {
        let mut bench = bench();
        let (service, commands) = bluetooth::mock();
        bench.services.bluetooth = service;
        (bench, commands)
    }

    fn click(section: &mut Bluetooth, bench: &Bench, what: &str) {
        let mut ui = simulator(section.view(bench.cx()));
        ui.click(what).unwrap_or_else(|_| panic!("{what}"));
        for message in ui.into_messages().collect::<Vec<_>>() {
            let _ = section.update(message, bench.cx());
        }
    }

    #[test]
    fn rows_connect_and_disconnect() {
        let (mut bench, mut commands) = harness();
        let mut section = Bluetooth::default();
        let _ = section.opened(bench.cx());
        for name in ["AirPods Pro", "MX Master 3S", "Living Room TV"] { click(&mut section, &bench, name); }
        let expected = [Command::Scan(true), Command::Disconnect("1".into()), Command::Connect("2".into()), Command::Connect("3".into())];
        assert_eq!(expected.map(Some), std::array::from_fn(|_| commands.try_recv().ok()));

        bench.world.bluetooth.as_mut().unwrap().busy = Some("3".into());
        simulator(section.view(bench.cx())).find("Pairing…").unwrap();
        click(&mut section, &bench, "MX Master 3S"); // one at a time
        click(&mut section, &bench, "Bluetooth"); // the radio always answers
        assert_eq!(commands.try_recv().ok(), Some(Command::SetPower(false)));
        section.closed(bench.cx());
        assert_eq!(commands.try_recv().ok(), Some(Command::Scan(false)));
    }

    #[test]
    fn forgetting_asks_first() {
        let (bench, mut commands) = harness();
        let mut section = Bluetooth::default();
        let forget = |section: &mut Bluetooth| { let _ = section.update(Message::Forget("2".into()), bench.cx()); };
        forget(&mut section);
        assert!(section.key(&Key::Named(Named::Escape), Modifiers::empty(), bench.cx()).is_some());
        assert!(section.key(&Key::Named(Named::Escape), Modifiers::empty(), bench.cx()).is_none()); // the second goes back
        forget(&mut section);
        let _ = section.update(Message::Expired(1), bench.cx()); // the timer of the first
        assert!(section.armed.is_some());
        let _ = section.update(Message::Expired(2), bench.cx());
        assert!(section.armed.is_none() && commands.try_recv().is_err());
        forget(&mut section);
        click(&mut section, &bench, "Forget?");
        assert_eq!(commands.try_recv().ok(), Some(Command::Forget("2".into())));
    }

    #[test]
    fn shots() {
        let size = (400.0, 420.0);
        let mut bench = bench();
        let section = Bluetooth { armed: Some("2".into()), arming: 1, doing: "Pairing…" };
        let draw = |name: &str, section: &Bluetooth, bench: &Bench| shot(name, size, shell_ui::panel(section.view(bench.cx()), shell_ui::theme::PANEL, 12.0, &bench.tokens));
        draw("bluetooth", &Bluetooth::default(), &bench);
        let state = bench.world.bluetooth.as_mut().unwrap();
        (state.scanning, state.devices[0].battery) = (true, Some(9));
        state.devices[1].name = "A keyboard with a name that is far too long for its row".into();
        state.error = Some(("3".into(), "Couldn't pair. Put it in pairing mode again. If it asks for a PIN, pair it with bluetoothctl".into()));
        draw("bluetooth-asks", &section, &bench);
        let state = bench.world.bluetooth.as_mut().unwrap();
        (state.busy, state.error) = (Some("3".into()), None);
        draw("bluetooth-busy", &section, &bench);
        bench.world.bluetooth.as_mut().unwrap().devices.clear();
        draw("bluetooth-empty", &section, &bench);
        let state = bench.world.bluetooth.as_mut().unwrap();
        (state.powered, state.error) = (false, Some((String::new(), "Couldn't turn it on. Airplane mode or a switch on the computer blocks it".into())));
        draw("bluetooth-off", &section, &bench);
        bench.world.bluetooth = Some(bluetooth::Bluetooth::default());
        draw("bluetooth-absent", &section, &bench);
        bench.world.bluetooth = None;
        draw("bluetooth-unknown", &section, &bench);
    }
}
