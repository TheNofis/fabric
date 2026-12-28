//! The details behind the bar's numbers, measured only while someone looks. The numbers themselves: `system`.

use super::{fixed, system::{self, kib}};
use crate::{process::Lines, service::{Publisher, Service, channel}};
use std::{collections::HashMap, fs, path::{Path, PathBuf}, time::{Duration, Instant}};
use tokio::{sync::mpsc::UnboundedReceiver, task::spawn_blocking};

#[derive(Debug, Clone, PartialEq)]
pub struct Gpu {
    pub name: String,
    /// Percent.
    pub load: Option<u32>,
    pub temperature: Option<u32>,
    pub watts: Option<u32>,
    /// Bytes: used, total.
    pub memory: Option<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Metrics {
    pub cpu_name: String,
    /// Percent, per logical core.
    pub cores: Vec<u32>,
    /// Percent, oldest first, one a second, at most `HISTORY`. Kept while nobody looks.
    pub cpu_history: Vec<u32>,
    pub ghz: Option<f32>,
    pub load: f32,
    /// Bytes: used, total.
    pub memory: (u64, u64),
    pub swap: (u64, u64),
    pub disk: (u64, u64),
    pub disk_temperature: Option<u32>,
    pub gpu: Option<Gpu>,
    /// The three heaviest programs: name, percent of one core, bytes. Empty until they were watched for a moment.
    pub processes: Vec<(String, u32, u64)>,
}

pub const HISTORY: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Watch(bool),
}

/// Processes are compared over at least this long: the kernel counts their time in steps of 10 ms.
const MOMENT: Duration = Duration::from_millis(300);

pub fn live() -> Service<Metrics, Command> {
    let (service, publisher, commands) = channel();
    tokio::spawn(run(commands, publisher));
    service
}

/// Asleep until someone looks. Leaving `measure` drops all it holds, `nvidia-smi` too.
async fn run(mut commands: UnboundedReceiver<Command>, publisher: Publisher<Metrics>) {
    while let Some(command) = commands.recv().await {
        if command == Command::Watch(true) {
            tokio::select! {
                () = async { while commands.recv().await.is_some_and(|command| command != Command::Watch(false)) {} } => {}
                () = measure(&publisher) => {}
            }
        }
    }
}

async fn measure(publisher: &Publisher<Metrics>) {
    let mut recent = system::recent();
    let mut nvidia = Path::new("/proc/driver/nvidia/version").exists().then(nvidia_smi).flatten();
    let (mut card, mut meter) = (None, None);
    loop {
        let first = meter.is_none();
        let read = spawn_blocking(move || {
            let mut meter = meter.unwrap_or_else(Meter::new);
            let metrics = meter.read();
            (meter, metrics)
        });
        let Ok((kept, mut metrics)) = read.await else { return };
        meter = Some(kept);
        {
            let recent = recent.borrow_and_update();
            (metrics.cpu_history, metrics.cores) = (recent.cpu.iter().copied().collect(), recent.cores.clone());
        }
        if card.is_some() {
            metrics.gpu = card.clone();
        }
        publisher.set(metrics);

        // in step with `system`, but the programs should not keep the user waiting for a whole second
        let next = async {
            if first { tokio::time::sleep(MOMENT).await } else { let _ = recent.changed().await; }
        };
        tokio::pin!(next);
        loop {
            tokio::select! {
                () = &mut next => break,
                line = next_line(&mut nvidia) => match line {
                    Some(line) => card = parse_nvidia(&line),
                    None => (card, nvidia) = (None, None),
                }
            }
        }
    }
}

fn nvidia_smi() -> Option<Lines> {
    const QUERY: &str = "--query-gpu=name,utilization.gpu,temperature.gpu,memory.used,memory.total,power.draw";
    Lines::start("nvidia-smi", &["--id=0", QUERY, "--format=csv,noheader,nounits", "-lms", "2000"]).ok()
}

async fn next_line(lines: &mut Option<Lines>) -> Option<String> {
    match lines {
        Some(lines) => lines.next().await,
        None => std::future::pending().await,
    }
}

/// "NVIDIA GeForce RTX 3060, 42, 58, 3000, 12288, 74.21"; what the card cannot tell is "[N/A]".
fn parse_nvidia(line: &str) -> Option<Gpu> {
    let mut fields = line.split(", ").map(str::trim);
    let name = fields.next().filter(|name| !name.is_empty())?;
    let [load, temperature, used, total, watts] = std::array::from_fn(|_| fields.next().and_then(|field| field.parse::<f64>().ok()));
    let round = |value: Option<f64>| value.map(|value| value.round() as u32);
    let bytes = |mib: f64| (mib * f64::from(1 << 20)) as u64;
    Some(Gpu {
        name: name.trim_start_matches("NVIDIA ").into(), load: round(load), temperature: round(temperature), watts: round(watts),
        memory: used.zip(total).map(|(used, total)| (bytes(used), bytes(total))),
    })
}

/// What was looked up once for this visit, and the last count of the processes.
struct Meter {
    cpu_name: String,
    frequencies: Vec<PathBuf>,
    disk_sensor: Option<PathBuf>,
    amd: Option<Amd>,
    processes: Processes,
}

impl Meter {
    fn new() -> Self {
        let hwmon = entries(Path::new("/sys/class/hwmon"));
        Self {
            cpu_name: cpu_name(&fs::read_to_string("/proc/cpuinfo").unwrap_or_default()),
            frequencies: entries(Path::new("/sys/devices/system/cpu")).into_iter().map(|cpu| cpu.join("cpufreq/scaling_cur_freq")).filter(|file| file.exists()).collect(),
            disk_sensor: hwmon.into_iter().find(|chip| text(&chip.join("name")).as_deref() == Some("nvme")).map(|chip| chip.join("temp1_input")),
            amd: Amd::find(Path::new("/sys/class/drm"), &fs::read_to_string("/usr/share/libdrm/amdgpu.ids").unwrap_or_default()),
            processes: Processes::default(),
        }
    }

    /// Everything but the CPU load, which `system` measures.
    fn read(&mut self) -> Metrics {
        let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let bytes = |key: &str| kib(&meminfo, key).map(|kib| kib * 1024);
        let share = |total: Option<u64>, free: Option<u64>| (total.unwrap_or(0).saturating_sub(free.unwrap_or(0)), total.unwrap_or(0));
        let kilohertz: Vec<u64> = self.frequencies.iter().filter_map(|file| number(file)).collect();
        self.processes.scan();
        Metrics {
            cpu_name: self.cpu_name.clone(),
            ghz: (!kilohertz.is_empty()).then(|| kilohertz.iter().sum::<u64>() as f32 / kilohertz.len() as f32 / 1e6),
            load: text(Path::new("/proc/loadavg")).and_then(|load| load.split_whitespace().next()?.parse().ok()).unwrap_or(0.0),
            memory: share(bytes("MemTotal"), bytes("MemAvailable").or_else(|| bytes("MemFree"))),
            swap: share(bytes("SwapTotal"), bytes("SwapFree")),
            disk: rustix::fs::statvfs("/").map_or((0, 0), |disk| ((disk.f_blocks - disk.f_bfree) * disk.f_frsize, disk.f_blocks * disk.f_frsize)),
            disk_temperature: self.disk_sensor.as_deref().and_then(degrees),
            gpu: self.amd.as_ref().map(Amd::read),
            processes: self.processes.heaviest.clone(),
            ..Metrics::default()
        }
    }
}

fn entries(directory: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(directory).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    paths.sort();
    paths
}

fn text(file: &Path) -> Option<String> {
    fs::read_to_string(file).ok().map(|text| text.trim().to_owned())
}

fn number(file: &Path) -> Option<u64> {
    text(file)?.parse().ok()
}

fn degrees(sensor: &Path) -> Option<u32> {
    number(sensor).map(|thousandths| (thousandths as f64 / 1000.0).round() as u32)
}

/// "Intel(R) Core(TM) i5-7300HQ CPU @ 2.50GHz" -> "Intel Core i5-7300HQ"
fn cpu_name(cpuinfo: &str) -> String {
    let name = cpuinfo.lines().find_map(|line| line.strip_prefix("model name")?.split_once(':')).map_or("", |(_, name)| name);
    let name = name.split('@').next().unwrap_or_default();
    let name = ["(R)", "(TM)", " CPU", " Processor"].iter().fold(name.to_owned(), |name, noise| name.replace(noise, ""));
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A card of the amdgpu driver, which tells everything in sysfs.
struct Amd {
    name: String,
    device: PathBuf,
    hwmon: Option<PathBuf>,
}

impl Amd {
    /// The one with the most memory of its own, so not the graphics inside the CPU. `ids`: libdrm's list of names.
    fn find(drm: &Path, ids: &str) -> Option<Self> {
        let cards = entries(drm).into_iter().map(|card| card.join("device"));
        let device = cards.filter(|device| text(&device.join("vendor")).as_deref() == Some("0x1002"))
            .max_by_key(|device| number(&device.join("mem_info_vram_total")))?;
        let id = |file: &str| text(&device.join(file)).unwrap_or_default().trim_start_matches("0x").to_owned();
        let (chip, revision) = (id("device"), id("revision"));
        let name = ids.lines().find_map(|line| {
            let mut fields = line.splitn(3, ',').map(str::trim);
            (fields.next()?.eq_ignore_ascii_case(&chip) && fields.next()?.eq_ignore_ascii_case(&revision)).then(|| fields.next())?
        });
        Some(Self {
            name: name.unwrap_or("Radeon").trim_start_matches("AMD ").into(),
            hwmon: entries(&device.join("hwmon")).into_iter().next(), device,
        })
    }

    fn read(&self) -> Gpu {
        let own = |file: &str| number(&self.device.join(file));
        let sensor = |file: &str| self.hwmon.as_ref().map(|hwmon| hwmon.join(file));
        let watts = ["power1_average", "power1_input"].into_iter().find_map(|file| number(&sensor(file)?));
        Gpu {
            name: self.name.clone(), load: own("gpu_busy_percent").map(|percent| percent as u32),
            temperature: sensor("temp1_input").as_deref().and_then(degrees), watts: watts.map(|micro| (micro as f64 / 1e6).round() as u32),
            memory: own("mem_info_vram_used").zip(own("mem_info_vram_total")),
        }
    }
}

#[derive(Default)]
struct Processes {
    /// CPU time of every process at the last scan, in ticks.
    before: Option<(Instant, HashMap<u32, u64>)>,
    heaviest: Vec<(String, u32, u64)>,
}

impl Processes {
    fn scan(&mut self) {
        let now = Instant::now();
        let passed = self.before.as_ref().map(|(at, _)| now - *at);
        if passed.is_some_and(|passed| passed < MOMENT) {
            return;
        }
        let (mut ticks, mut programs) = (HashMap::new(), HashMap::<String, (u64, Vec<u32>)>::new());
        for process in entries(Path::new("/proc")) {
            let Some(pid) = process.file_name().and_then(|name| name.to_str()?.parse().ok()) else { continue };
            // it may be gone by now
            let Some((name, spent)) = fs::read(process.join("stat")).ok().and_then(|stat| parse_stat(&String::from_utf8_lossy(&stat))) else { continue };
            ticks.insert(pid, spent);
            if let Some((_, before)) = &self.before {
                // a process that was not there has spent all its time since
                let program = programs.entry(program(&name, fs::read_link(process.join("exe")).ok().as_deref())).or_default();
                program.0 += spent.saturating_sub(before.get(&pid).copied().unwrap_or(0));
                program.1.push(pid);
            }
        }
        self.before = Some((now, ticks));
        let Some(passed) = passed else { return };
        let mut programs: Vec<_> = programs.into_iter().collect();
        programs.sort_by(|(a, (busy_a, _)), (b, (busy_b, _))| busy_b.cmp(busy_a).then_with(|| a.cmp(b)));
        self.heaviest = programs.into_iter().take(3).map(|(name, (spent, pids))| {
            // USER_HZ is 100 on every architecture this runs on, so a tick is a percent of a second
            (name, (spent as f64 / passed.as_secs_f64()).round() as u32, pids.into_iter().filter_map(own_memory).sum())
        }).collect();
    }
}

/// (name, ticks) from /proc/<pid>/stat; `None` for kernel threads. The name is in brackets and may have some itself.
fn parse_stat(stat: &str) -> Option<(String, u64)> {
    const KERNEL_THREAD: u64 = 0x0020_0000;
    let (head, tail) = stat.rsplit_once(')')?;
    let (_, name) = head.split_once('(')?;
    let field = |index: usize| tail.split_whitespace().nth(index)?.parse::<u64>().ok();
    (field(6)? & KERNEL_THREAD == 0).then_some((name.to_owned(), field(11)? + field(12)?))
}

/// What the user calls it. A process may rename itself ("Isolated Web Co" is Firefox), so its file decides, unless
/// that only runs a script. The files of other users' processes are not ours to see.
fn program(name: &str, file: Option<&Path>) -> String {
    match file.and_then(|file| file.file_name()?.to_str()) {
        Some(file) if !["python", "bash", "perl"].iter().any(|runner| file.starts_with(runner)) => file.trim_end_matches(" (deleted)").into(),
        _ => name.into(),
    }
}

/// Without what it shares: twenty processes of a browser would count its code twenty times.
fn own_memory(pid: u32) -> Option<u64> {
    kib(&fs::read_to_string(format!("/proc/{pid}/status")).ok()?, "RssAnon").map(|kib| kib * 1024)
}

pub fn mock() -> (Service<Metrics, Command>, UnboundedReceiver<Command>) {
    const GB: u64 = 1 << 30;
    fixed(Some(Metrics {
        cpu_name: "AMD Ryzen 7 5800X".into(), cores: vec![31, 44, 28, 46, 35, 39, 33, 41, 12, 8, 64, 22, 17, 35, 91, 26], ghz: Some(3.8), load: 1.42,
        cpu_history: (0..HISTORY as u32).map(|i| 25 + (i * 7) % 23 + if i % 17 < 3 { 24 } else { 0 }).collect(),
        memory: (10 * GB + GB / 5, 32 * GB), swap: (2 * GB / 5, 16 * GB), disk: (228 * GB, 512 * GB), disk_temperature: Some(42),
        gpu: Some(Gpu { name: "GeForce RTX 3060".into(), load: Some(42), temperature: Some(58), watts: Some(74), memory: Some((3 * GB, 12 * GB)) }),
        processes: vec![("chromium".into(), 38, 3 * GB), ("rust-analyzer".into(), 21, 2 * GB), ("steam".into(), 4, GB)],
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_names() {
        assert_eq!(cpu_name("processor\t: 0\nmodel name\t: Intel(R) Core(TM) i5-7300HQ CPU @ 2.50GHz\n"), "Intel Core i5-7300HQ");
        assert_eq!(cpu_name("model name\t: AMD Ryzen 7 5800X 8-Core Processor\n"), "AMD Ryzen 7 5800X 8-Core");
        assert_eq!(cpu_name(""), "");
    }

    #[test]
    fn nvidia_lines() {
        let gpu = Gpu { name: "GeForce RTX 3060".into(), load: Some(42), temperature: Some(58), watts: Some(74), memory: Some((1 << 30, 12 << 30)) };
        assert_eq!(parse_nvidia("NVIDIA GeForce RTX 3060, 42, 58, 1024, 12288, 74.21"), Some(gpu.clone()));
        let silent = Gpu { load: None, watts: None, ..gpu };
        assert_eq!(parse_nvidia("NVIDIA GeForce RTX 3060, [N/A], 58, 1024, 12288, [N/A]"), Some(silent));
        assert_eq!(parse_nvidia(""), None);
    }

    #[test]
    fn amd_card() {
        let root = std::env::temp_dir().join(format!("shell-core-drm-{}", std::process::id()));
        for (file, text) in [
            ("card0/device/vendor", "0x1002"), ("card0/device/mem_info_vram_total", "536870912"),
            ("card1/device/vendor", "0x1002"), ("card1/device/mem_info_vram_total", "8573157376"), ("card1/device/mem_info_vram_used", "439734272"),
            ("card1/device/device", "0x731f"), ("card1/device/revision", "0xc1"), ("card1/device/gpu_busy_percent", "25"),
            ("card1/device/hwmon/hwmon2/temp1_input", "50600"), ("card1/device/hwmon/hwmon2/power1_average", "36000000"),
            ("card1-DP-1/status", "connected"),
        ] {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            fs::write(root.join(file), format!("{text}\n")).unwrap();
        }
        let ids = "1.0.0\n731F,\tC0,\tAMD Radeon RX 5700 XT 50th Anniversary\n731F,\tC1,\tAMD Radeon RX 5700 XT\n";
        let gpu = Amd::find(&root, ids).unwrap().read();
        let expected = Gpu { name: "Radeon RX 5700 XT".into(), load: Some(25), temperature: Some(51), watts: Some(36), memory: Some((439734272, 8573157376)) };
        assert_eq!(gpu, expected);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn process_lines() {
        let stat = |flags: u64| format!("42 (a) b) S 1 42 42 0 -1 {flags} 9 9 9 9 30 12 0 0 20 0");
        assert_eq!(parse_stat(&stat(0x400000)), Some(("a) b".into(), 42)));
        assert_eq!(parse_stat(&stat(0x200040)), None, "a kernel thread");
        assert_eq!(parse_stat("42 (gone"), None);
        assert_eq!(program("Isolated Web Co", Some(Path::new("/usr/lib/firefox/firefox"))), "firefox");
        assert_eq!(program("driftwm", Some(Path::new("/usr/bin/driftwm (deleted)"))), "driftwm");
        assert_eq!(program("backup.sh", Some(Path::new("/usr/bin/bash"))), "backup.sh");
        assert_eq!(program("bluetoothd", None), "bluetoothd");
    }

    /// Against this machine: asleep before, everything on the first look, silence after.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "reads this machine"]
    async fn live() {
        let (_system, service) = (system::live(), super::live());
        let mut state = service.watch();
        tokio::time::sleep(Duration::from_millis(3300)).await;
        assert!(!state.has_changed().unwrap(), "nobody looks");
        let start = Instant::now();
        service.send(Command::Watch(true));
        let first = state.wait_for(Option::is_some).await.unwrap().clone().unwrap();
        println!("first after {:?}: {:?}", start.elapsed(), Metrics { processes: vec![], ..first.clone() });
        assert!(first.cpu_history.len() >= 3 && !first.cores.is_empty());
        let programs = state.wait_for(|metrics| metrics.as_ref().is_some_and(|m| !m.processes.is_empty())).await.unwrap().clone().unwrap();
        println!("programs after {:?}: {:?}", start.elapsed(), programs.processes);
        let mut meter = Meter::new();
        meter.read();
        let start = Instant::now();
        std::hint::black_box(meter.read());
        meter.processes.before.as_mut().unwrap().0 -= MOMENT;
        meter.read();
        println!("one read, one with the processes: {:?}", start.elapsed());
        service.send(Command::Watch(false));
        tokio::time::sleep(Duration::from_millis(200)).await;
        state.mark_unchanged();
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert!(!state.has_changed().unwrap(), "nobody looks any more");
    }
}
