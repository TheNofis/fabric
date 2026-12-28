//! The laptop battery. The value stays `None` on a desktop.

use super::fixed;
use crate::service::{Never, Publisher, Service, channel, supervise};
use rustix::net::{AddressFamily, SocketFlags, SocketType, bind, netlink, socket_with};
use std::{fs, io, path::{Path, PathBuf}, time::Duration};
use tokio::{net::UnixDatagram, sync::mpsc::UnboundedReceiver, time::MissedTickBehavior};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status { Charging, Discharging, Full, NotCharging, Unknown }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: u32,
    pub status: Status,
    /// Minutes to empty or to full, when the rate is known.
    pub left: Option<u32>,
}

pub fn live() -> Service<Battery> {
    let (service, publisher, _) = channel();
    // shortcut: the battery is looked up once, look again if one ever appears after the start
    if let Some(device) = find(Path::new("/sys/class/power_supply")) {
        tokio::spawn(supervise("battery", move || follow(device.clone(), publisher.clone())));
    }
    service
}

/// `scope` is "Device" for the battery of a mouse or a headset.
fn find(supplies: &Path) -> Option<PathBuf> {
    let is = |path: &Path, name: &str, value: &str| fs::read_to_string(path.join(name)).is_ok_and(|text| text.trim() == value);
    let mut paths: Vec<_> = fs::read_dir(supplies).ok()?.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    paths.into_iter().find(|path| is(path, "type", "Battery") && !is(path, "scope", "Device"))
}

/// The kernel announces plugging and status changes as uevents. Not every battery announces each percent, so
/// a slow read catches the level in between: a fast one would keep a laptop's embedded controller busy.
async fn follow(device: PathBuf, publisher: Publisher<Battery>) -> io::Result<()> {
    let socket = uevents(); // before the first read, so no change is lost; without it the restarts still poll
    let mut poll = tokio::time::interval(Duration::from_secs(30));
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
    poll.tick().await;
    publisher.set(read(&device));
    let socket = socket?;
    loop {
        tokio::select! {
            _ = poll.tick() => {}
            changed = changed(&socket, "power_supply") => changed?,
        }
        publisher.set(read(&device));
    }
}

pub(super) fn uevents() -> io::Result<UnixDatagram> {
    let flags = SocketFlags::NONBLOCK | SocketFlags::CLOEXEC;
    let socket = socket_with(AddressFamily::NETLINK, SocketType::DGRAM, flags, Some(netlink::KOBJECT_UEVENT))?;
    bind(&socket, &netlink::SocketAddrNetlink::new(0, 1))?; // group 1: the kernel's own messages, not udev's
    // only recv() is called on it, which is the same for every datagram socket; AsyncFd would need unsafe
    UnixDatagram::from_std(socket.into())
}

/// Waits until the kernel announces something of a subsystem.
pub(super) async fn changed(socket: &UnixDatagram, subsystem: &str) -> io::Result<()> {
    let mut message = [0; 8192];
    loop {
        let length = socket.recv(&mut message).await?;
        if concerns(&message[..length], subsystem) {
            return Ok(());
        }
    }
}

/// "change@/devices/…\0ACTION=change\0SUBSYSTEM=power_supply\0…"
fn concerns(message: &[u8], subsystem: &str) -> bool {
    message.split(|&byte| byte == 0).any(|field| field.strip_prefix(b"SUBSYSTEM=") == Some(subsystem.as_bytes()))
}

fn read(device: &Path) -> Battery {
    battery(|name| fs::read_to_string(device.join(name)).ok())
}

/// Drivers report charge_*/current_now (µAh, µA) or energy_*/power_now (µWh, µW).
fn battery(file: impl Fn(&str) -> Option<String>) -> Battery {
    // some drivers sign the rate by its direction
    let number = |name: &str| file(name).and_then(|text| text.trim().parse::<i64>().ok()).map(i64::unsigned_abs);
    let (now, full, rate) = match number("charge_now") {
        Some(now) => (now, number("charge_full"), number("current_now")),
        None => (number("energy_now").unwrap_or(0), number("energy_full"), number("power_now")),
    };
    let status = match file("status").as_deref().map(str::trim) {
        Some("Charging") => Status::Charging,
        Some("Discharging") => Status::Discharging,
        Some("Full") => Status::Full,
        Some("Not charging") => Status::NotCharging,
        _ => Status::Unknown,
    };
    let amount = match status {
        Status::Charging => Some(full.unwrap_or(0).saturating_sub(now)),
        Status::Discharging => Some(now),
        _ => None,
    };
    let left = amount.zip(rate.filter(|&rate| rate > 0))
        .and_then(|(amount, rate)| u32::try_from((amount as f64 * 60.0 / rate as f64).round() as u64).ok());
    Battery { percent: number("capacity").unwrap_or(0) as u32, status, left }
}

pub fn mock() -> (Service<Battery>, UnboundedReceiver<Never>) {
    fixed(Some(Battery { percent: 72, status: Status::Discharging, left: Some(201) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(files: &[(&str, &str)]) -> Battery {
        battery(|name| files.iter().find(|(file, _)| *file == name).map(|(_, text)| format!("{text}\n")))
    }

    #[test]
    fn sysfs_files() {
        let charge = of(&[("capacity", "40"), ("status", "Discharging"), ("charge_now", "1000000"), ("charge_full", "2000000"), ("current_now", "500000")]);
        assert_eq!(charge, Battery { percent: 40, status: Status::Discharging, left: Some(120) });
        let energy = of(&[("capacity", "90"), ("status", "Charging"), ("energy_now", "45"), ("energy_full", "50"), ("power_now", "-10")]);
        assert_eq!(energy, Battery { percent: 90, status: Status::Charging, left: Some(30) });
        let full = of(&[("capacity", "100"), ("status", "Full"), ("charge_now", "1"), ("charge_full", "1"), ("current_now", "0")]);
        assert_eq!(full, Battery { percent: 100, status: Status::Full, left: None });
        assert_eq!(of(&[("status", "Discharging"), ("energy_now", "45"), ("power_now", "0")]).left, None);
        assert_eq!(of(&[("status", "Not charging")]).status, Status::NotCharging);
    }

    #[test]
    fn uevent_filter() {
        assert!(concerns(b"change@/devices/BAT0\0ACTION=change\0SUBSYSTEM=power_supply\0SEQNUM=1\0", "power_supply"));
        assert!(!concerns(b"add@/devices/usb1\0ACTION=add\0SUBSYSTEM=usb\0", "power_supply"));
    }

    #[tokio::test]
    async fn the_uevent_socket_opens_without_root() {
        uevents().unwrap();
    }
}
