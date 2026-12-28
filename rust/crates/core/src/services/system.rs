//! CPU, memory and temperature, once a second.

use super::{fixed, metrics::HISTORY};
use crate::service::{Never, Service, channel};
use std::{collections::VecDeque, fs, path::{Path, PathBuf}, sync::LazyLock, time::Duration};
use tokio::sync::{mpsc::UnboundedReceiver, watch};

/// Rounded to what the bar shows, so an unnoticeable change redraws nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct System {
    /// Percent.
    pub cpu: u32,
    /// Degrees Celsius; `None` without a sensor.
    pub temperature: Option<u32>,
    /// Tenths of a GiB.
    pub memory_used: u32,
    pub memory_total: u32,
}

/// The load by second and by core, for `metrics`. The loop below reads /proc/stat for the bar anyway: remembering
/// it here gives the monitor its last minute, and nothing else has to wake for that.
#[derive(Debug, Default)]
pub(super) struct Recent {
    /// Percent, oldest first, at most `HISTORY`.
    pub cpu: VecDeque<u32>,
    pub cores: Vec<u32>,
}

static RECENT: LazyLock<watch::Sender<Recent>> = LazyLock::new(|| watch::channel(Recent::default()).0);

/// Changes with every sample of `live()`, once a second.
pub(super) fn recent() -> watch::Receiver<Recent> {
    RECENT.subscribe()
}

impl Recent {
    fn push(&mut self, cpu: u32, cores: &[u32]) {
        if self.cpu.len() == HISTORY {
            self.cpu.pop_front();
        }
        self.cpu.push_back(cpu);
        self.cores = cores.to_vec();
    }
}

pub fn live() -> Service<System> {
    let (service, publisher, _) = channel();
    tokio::spawn(async move {
        let mut before = Vec::new();
        let mut sensors = Sensors::find(Path::new("/sys/class/hwmon"));
        for second in 1..=u64::MAX {
            let now = fs::read_to_string("/proc/stat").as_deref().map(jiffies).unwrap_or_default();
            let memory = fs::read_to_string("/proc/meminfo").ok().as_deref().and_then(memory);
            let mut temperature = sensors.read();
            // a driver loaded late, or loaded again under another number
            if temperature.is_none() && second.is_multiple_of(60) {
                sensors = Sensors::find(Path::new("/sys/class/hwmon"));
                temperature = sensors.read();
            }
            // the load needs two samples, so the first value comes after a second
            let loads: Vec<u32> = now.iter().zip(&before).map(|(now, before)| busy(*now, *before)).collect();
            if let Some((&cpu, cores)) = loads.split_first() {
                RECENT.send_modify(|recent| recent.push(cpu, cores));
                if let Some((memory_used, memory_total)) = memory {
                    publisher.set(System { cpu, temperature, memory_used, memory_total });
                }
            }
            before = now;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
    service
}

/// (total, idle) of the whole machine, then of every core.
fn jiffies(stat: &str) -> Vec<(u64, u64)> {
    stat.lines().take_while(|line| line.starts_with("cpu")).filter_map(|line| {
        let values: Vec<u64> = line.split_whitespace().skip(1).filter_map(|value| value.parse().ok()).collect();
        Some((values.iter().sum(), values.get(3)? + values.get(4).unwrap_or(&0)))
    }).collect()
}

/// Percent between two samples. Waiting for a disk counts as idle, and that counter may go back.
fn busy(now: (u64, u64), before: (u64, u64)) -> u32 {
    let total = now.0.saturating_sub(before.0);
    let work = total.saturating_sub(now.1.saturating_sub(before.1));
    (100 * work + total / 2).checked_div(total).unwrap_or(0) as u32
}

/// (used, total) in tenths of a GiB.
fn memory(meminfo: &str) -> Option<(u32, u32)> {
    let tenths = |kib: u64| ((kib * 10 + (1 << 19)) >> 20) as u32;
    let total = kib(meminfo, "MemTotal")?;
    let free = kib(meminfo, "MemAvailable").or_else(|| kib(meminfo, "MemFree"))?;
    Some((tenths(total.saturating_sub(free)), tenths(total)))
}

/// A field of /proc/meminfo or /proc/<pid>/status.
pub(super) fn kib(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(':')?.split_whitespace().next()?.parse().ok())
}

/// The CPU's die sensors, averaged, if the driver labels them; else every sensor, and the hottest wins.
struct Sensors {
    files: Vec<PathBuf>,
    average: bool,
}

impl Sensors {
    fn find(hwmon: &Path) -> Self {
        let entries = |path: &Path| fs::read_dir(path).into_iter().flatten().flatten().map(|entry| entry.path());
        let (mut dies, mut others) = (Vec::new(), Vec::new());
        for file in entries(hwmon).flat_map(|chip| entries(&chip)) {
            let Some(sensor) = file.file_name().and_then(|name| name.to_str()?.strip_suffix("_input")).filter(|name| name.starts_with("temp")) else {
                continue;
            };
            let label = fs::read_to_string(file.with_file_name(format!("{sensor}_label"))).unwrap_or_default().to_lowercase();
            // coretemp: "Package id 0"; k10temp: "Tccd1" for each die (Tctl is a fan-control value, about 8° hotter)
            if label.contains("package") || label.starts_with("tccd") { dies.push(file) } else { others.push(file) }
        }
        let average = !dies.is_empty();
        Self { files: if average { dies } else { others }, average }
    }

    fn read(&self) -> Option<u32> {
        let values: Vec<f64> = self.files.iter().filter_map(|file| fs::read_to_string(file).ok()?.trim().parse().ok()).collect();
        let hottest = values.iter().copied().reduce(f64::max)?;
        let value = if self.average { values.iter().sum::<f64>() / values.len() as f64 } else { hottest };
        Some((value / 1000.0).round() as u32)
    }
}

pub fn mock() -> (Service<System>, UnboundedReceiver<Never>) {
    fixed(Some(System { cpu: 37, temperature: Some(57), memory_used: 102, memory_total: 312 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load() {
        assert_eq!(busy((200, 50), (100, 25)), 75);
        assert_eq!(busy((100, 25), (100, 25)), 0);
        assert_eq!(jiffies("cpu  10 0 5 80 5 0 0 0 0 0\ncpu0 1 2 3 4 5\nintr 7 7 7 7 7\n"), [(100, 85), (15, 9)]);
        assert_eq!(jiffies(""), []);
    }

    #[test]
    fn the_last_minute_is_remembered() {
        let mut recent = Recent::default();
        (0..HISTORY as u32 + 5).for_each(|second| recent.push(second, &[second, 1]));
        assert_eq!((recent.cpu.len(), recent.cpu.front(), recent.cpu.back()), (HISTORY, Some(&5), Some(&64)));
        assert_eq!(recent.cores, [64, 1]);
    }

    #[test]
    fn memory_in_tenths() {
        assert_eq!(memory("MemTotal: 32768000 kB\nMemFree: 1 kB\nMemAvailable: 22282240 kB\n"), Some((100, 313)));
        assert_eq!(memory("MemTotal: 2097152 kB\nMemFree: 1048576 kB\n"), Some((10, 20)));
        assert_eq!(memory("MemFree: 1 kB\n"), None);
    }

    #[test]
    fn dies_before_everything_else() {
        let root = std::env::temp_dir().join(format!("shell-core-hwmon-{}", std::process::id()));
        let write = |file: &str, text: &str| {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), text).unwrap();
        };
        assert_eq!(Sensors::find(&root).read(), None);
        write("hwmon0/temp1_input", "53850\n");
        write("hwmon1/temp1_input", "43250\n");
        write("hwmon1/temp1_label", "Tctl\n");
        assert_eq!(Sensors::find(&root).read(), Some(54));
        write("hwmon1/temp3_input", "38000\n");
        write("hwmon1/temp3_label", "Tccd1\n");
        write("hwmon1/temp4_input", "36000\n");
        write("hwmon1/temp4_label", "Tccd2\n");
        assert_eq!(Sensors::find(&root).read(), Some(37));
        fs::remove_dir_all(&root).unwrap();
    }

    /// Reads this machine and changes nothing: `cargo test -p shell-core live -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "needs a desktop session"]
    async fn live() {
        use crate::services::{audio, battery, clock, keyboard, route, wallpaper};
        async fn first<T: std::fmt::Debug, C>(name: &str, service: Service<T, C>) {
            let mut state = service.watch();
            let value = tokio::time::timeout(Duration::from_secs(3), state.wait_for(Option::is_some)).await;
            println!("{name}: {:?}", value.map(|value| format!("{:?}", value.as_deref())));
        }
        let picture = wallpaper::live();
        let name = fs::read_dir(crate::paths::wallpaper("").with_file_name("")).unwrap().flatten().next().unwrap().path();
        picture.send(wallpaper::Command::Follow(name.file_stem().unwrap().to_string_lossy().into()));
        first("wallpaper", picture).await;
        first("audio", audio::live()).await;
        first("clock", clock::live()).await;
        first("keyboard", keyboard::live()).await;
        first("route", route::live()).await;
        first("system", super::live()).await;
        first("battery (none on a desktop)", battery::live()).await;
    }
}
