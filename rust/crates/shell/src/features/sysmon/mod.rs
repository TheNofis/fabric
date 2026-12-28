//! What the machine is doing, under the bar's numbers.

use crate::feature::{Cx, Effect, Feature};
use iced::{Alignment::{Center, End}, Element, Length::{Fill, FillPortion}, font::Weight, widget::{column, container, row, space}};
use shell_core::services::metrics::{Command, HISTORY, Metrics};
use shell_ui::{Tokens, block, columns, digits, graph, hint, label, line, meter, panel, separator, theme::size};

const WIDTH: f32 = 400.0;
const PADDING: f32 = 12.0;
const GIB: f64 = (1u64 << 30) as f64;
/// Past this a temperature is an alert.
const HOT: u32 = 80;
/// Past this share what fills up is one.
const FULL: f32 = 0.9;

#[derive(Default)]
pub struct Sysmon;

#[derive(Debug, Clone)]
pub enum Message {}

impl Feature for Sysmon {
    type Message = Message;

    fn update(&mut self, _message: Message, _cx: Cx<'_>) -> Effect<Message> {
        Effect::none()
    }

    fn opened(&mut self, cx: Cx<'_>) -> Effect<Message> {
        cx.services.metrics.send(Command::Watch(true));
        Effect::none()
    }

    fn closed(&mut self, cx: Cx<'_>) {
        cx.services.metrics.send(Command::Watch(false));
    }

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Message> {
        let (t, metrics) = (cx.tokens, cx.world.metrics.as_ref());
        let content = column![cpu(cx), shares(metrics, t), programs(metrics, t)].spacing(8);
        panel(content.width(WIDTH - 2.0 * PADDING), shell_ui::theme::PANEL, PADDING, t)
    }
}

/// `None` is "…", never a zero.
fn known<T>(value: Option<T>, write: impl FnOnce(T) -> String) -> String {
    value.map_or("…".into(), write)
}

fn cpu<'a>(cx: Cx<'a>) -> Element<'a, Message> {
    let (t, system, metrics) = (cx.tokens, cx.world.system, cx.world.metrics.as_ref());
    let name = metrics.map_or("", |metrics| &metrics.cpu_name);
    let words = column![label("Processor", size::BODY, Weight::Semibold, t.fg, t), line(name, size::SMALL, Weight::Normal, t.muted, t)].spacing(2).width(Fill);
    let amount = digits(known(system, |system| format!("{}%", system.cpu)), size::AMOUNT, Weight::Semibold, t.fg, t);

    let mut facts = Facts::default();
    if let Some(degrees) = system.and_then(|system| system.temperature) {
        facts.temperature(degrees);
    }
    let small = |words: String| label(words, size::SMALL, Weight::Normal, t.muted, t);
    let ghz = metrics.and_then(|metrics| metrics.ghz).map(|ghz| small(format!("{ghz:.1} GHz")));
    let load = small(known(metrics, |metrics| format!("load {:.2}", metrics.load)));
    let under = row![container(facts.view(t)).width(FillPortion(1)), container(ghz).center_x(FillPortion(1)), container(load).align_right(FillPortion(1))];

    let share = |values: &[u32]| values.iter().map(|value| *value as f32 / 100.0).collect::<Vec<_>>();
    let (history, cores) = metrics.map_or((&[][..], &[][..]), |metrics| (&metrics.cpu_history, &metrics.cores));
    let every = cores.iter().map(|core| format!("{core}%")).collect::<Vec<_>>().join("  ");
    block(column![
        row![words, amount].align_y(Center),
        container(graph(share(history), HISTORY, 64.0, t.focus, t)).height(64),
        hint(container(columns(share(cores), 20.0, t.accent, t)).height(20), format!("Cores: {every}"), t),
        under,
    ].spacing(8), t)
}

/// What is said about a share in small letters; trouble comes first, in words and in red.
#[derive(Default)]
struct Facts {
    trouble: Vec<String>,
    more: Vec<String>,
}

impl Facts {
    fn temperature(&mut self, degrees: u32) {
        if degrees >= HOT { self.trouble.push(format!("{degrees}° hot")) } else { self.more.push(format!("{degrees}°")) }
    }

    fn view<'a>(self, t: &Tokens) -> Element<'a, Message> {
        let trouble = (!self.trouble.is_empty()).then(|| label(self.trouble.join(", "), size::SMALL, Weight::Semibold, t.critical, t));
        row![].push(trouble).push(line(self.more.join(", "), size::SMALL, Weight::Normal, t.muted, t)).spacing(6).align_y(Center).into()
    }
}

fn shares<'a>(metrics: Option<&'a Metrics>, t: &Tokens) -> Element<'a, Message> {
    let part = |(used, total): (u64, u64)| if total == 0 { 0.0 } else { used as f32 / total as f32 };
    let gib = |bytes: u64| bytes as f64 / GIB;
    // the value in full, what it is out of beside it
    let share = |name, facts: Facts, value: String, total: String, fraction: f32, color| -> Element<'a, Message> {
        let value = row![digits(value, size::BODY, Weight::Semibold, t.fg, t), digits(total, size::BODY, Weight::Normal, t.muted, t)];
        let words = row![label(name, size::BODY, Weight::Semibold, t.fg, t), facts.view(t), value].spacing(8).align_y(Center);
        column![words, meter(fraction, color, None, t)].spacing(8).into()
    };
    // what fills up is trouble when it is full; a busy GPU only works
    let fill = |name, mut facts: Facts, amount: Option<(u64, u64)>, precision: usize| {
        let fraction = amount.map_or(0.0, part);
        let full = fraction >= FULL;
        if full { facts.trouble.insert(0, "Almost full".into()) }
        let (value, total) = amount.map_or(("…".into(), String::new()), |(used, total)| (format!("{:.precision$}", gib(used)), format!(" of {:.precision$} GB", gib(total))));
        share(name, facts, value, total, fraction, if full { t.critical } else { t.accent })
    };

    let mut facts = Facts::default();
    if let Some(swap) = metrics.map(|metrics| metrics.swap) {
        match part(swap) {
            _ if swap.1 == 0 => facts.more.push("No swap".into()),
            full if full >= FULL => facts.trouble.push("Swap almost full".into()),
            _ => facts.more.push(format!("Swap {:.1} GB", gib(swap.0))),
        }
    }
    let memory = fill("Memory", facts, metrics.map(|metrics| metrics.memory), 1);

    let gpu = metrics.and_then(|metrics| metrics.gpu.as_ref()).map(|gpu| {
        let mut facts = Facts::default();
        gpu.temperature.into_iter().for_each(|degrees| facts.temperature(degrees));
        facts.more.extend(gpu.watts.map(|watts| format!("{watts} W")));
        if let Some((used, total)) = gpu.memory {
            let words = format!("VRAM {:.1} of {:.0} GB", gib(used), gib(total));
            if part((used, total)) >= FULL { facts.trouble.push("VRAM almost full".into()) } else { facts.more.push(words) }
        }
        let load = gpu.load.map_or(0.0, |load| load as f32 / 100.0);
        hint(share("Graphics", facts, known(gpu.load, |load| format!("{load}%")), String::new(), load, t.accent), &gpu.name, t)
    });

    let mut facts = Facts::default();
    metrics.and_then(|metrics| metrics.disk_temperature).into_iter().for_each(|degrees| facts.temperature(degrees));
    let disk = fill("Disk", facts, metrics.map(|metrics| metrics.disk), 0);

    let mut shares = column![memory].spacing(12);
    for next in [gpu, Some(disk)].into_iter().flatten() {
        shares = shares.push(separator(t)).push(next);
    }
    block(shares, t)
}

/// Why it is loud. Three rows from the start, so the panel does not grow when the names come.
fn programs<'a>(metrics: Option<&'a Metrics>, t: &Tokens) -> Element<'a, Message> {
    let programs = metrics.map_or(&[][..], |metrics| &metrics.processes);
    let number = |value: String, width: f32, color| container(digits(value, size::BODY, Weight::Normal, color, t)).width(width).align_x(End);
    let rows = (0..3).map(|index| {
        let program = programs.get(index);
        let name = line(program.map_or("…", |(name, ..)| name), size::BODY, Weight::Normal, t.fg, t);
        let busy = number(program.map_or(String::new(), |(_, percent, _)| format!("{percent}%")), 52.0, t.fg);
        let memory = number(program.map_or(String::new(), |(.., bytes)| amount(*bytes)), 68.0, t.muted);
        row![name, busy, memory].padding([4, 0]).into()
    });
    let unit = container(label("of one core", size::SMALL, Weight::Normal, t.faint, t)).padding(iced::Padding::ZERO.right(68)); // over its column
    let title = row![label("Heaviest programs", size::SMALL, Weight::Semibold, t.muted, t), space::horizontal(), unit];
    block(column![title, column(rows)].spacing(4), t)
}

fn amount(bytes: u64) -> String {
    let gib = bytes as f64 / GIB;
    if gib < 1.0 { format!("{:.0} MB", gib * 1024.0) } else { format!("{gib:.1} GB") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{bench, shot};
    use shell_core::services::metrics;

    #[test]
    fn measures_only_while_open() {
        let mut bench = bench();
        let (service, mut commands) = metrics::mock();
        bench.services.metrics = service;
        let _ = Sysmon.opened(bench.cx());
        Sysmon.closed(bench.cx());
        assert_eq!(std::iter::from_fn(|| commands.try_recv().ok()).collect::<Vec<_>>(), [Command::Watch(true), Command::Watch(false)]);
    }

    #[test]
    fn trouble_is_said_in_words() {
        let mut bench = bench();
        let find = |bench: &crate::testing::Bench, words: &str| iced_test::simulator(Sysmon.view(bench.cx())).find(words).is_ok();
        assert!(find(&bench, "Swap 0.4 GB") && find(&bench, "58°, 74 W, VRAM 3.0 of 12 GB") && find(&bench, "10.2") && find(&bench, " of 32.0 GB"));
        let metrics = bench.world.metrics.as_mut().unwrap();
        (metrics.swap, metrics.disk_temperature) = ((0, 0), Some(80));
        assert!(find(&bench, "No swap") && find(&bench, "80° hot") && !find(&bench, "Almost full"));
        bench.world.metrics.as_mut().unwrap().disk = (90, 100);
        assert!(find(&bench, "Almost full, 80° hot"));
    }

    #[test]
    fn shots() {
        let mut bench = bench();
        let size = (432.0, 660.0);
        shot("sysmon", size, Sysmon.view(bench.cx()));
        let metrics = bench.world.metrics.as_mut().unwrap();
        (metrics.disk, metrics.disk_temperature) = ((474 << 30, 512 << 30), Some(83));
        metrics.swap = (15 << 30, 16 << 30);
        metrics.cpu_history.truncate(20);
        metrics.cores.extend(metrics.cores.clone());
        metrics.processes = vec![("a-program-with-a-very-long-name-that-does-not-fit".into(), 1580, 13 << 30), ("rustc".into(), 100, 400 << 20), ("x".into(), 0, 0)];
        metrics.gpu.as_mut().unwrap().load = None;
        bench.world.system.as_mut().unwrap().cpu = 100;
        bench.world.system.as_mut().unwrap().temperature = Some(94);
        shot("sysmon-trouble", size, Sysmon.view(bench.cx()));
        (bench.world.metrics, bench.world.system) = (None, None);
        shot("sysmon-empty", size, Sysmon.view(bench.cx()));
    }
}
