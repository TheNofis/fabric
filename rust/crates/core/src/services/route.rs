//! The default route: which link carries the traffic.

use super::fixed;
use crate::service::{Never, Service, channel};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { Offline, Wifi, Bluetooth, Ethernet }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub interface: String,
    pub kind: Kind,
    /// Through an iPhone's Personal Hotspot, however it is carried.
    pub hotspot: bool,
}

pub fn live() -> Service<Route> {
    let (service, publisher, _) = channel();
    tokio::spawn(async move {
        loop {
            publisher.set(default_route(&std::fs::read_to_string("/proc/net/route").unwrap_or_default()));
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
    service
}

/// The default route with the lowest metric in /proc/net/route format.
pub(super) fn default_route(table: &str) -> Route {
    let best = table.lines().skip(1).filter_map(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        let [interface, "00000000", gateway, flags, _, _, metric, ..] = fields[..] else { return None };
        let up = u32::from_str_radix(flags, 16).ok()? & 1 != 0;
        // the kernel prints the metric signed
        up.then_some((metric.parse::<i32>().ok()? as u32, interface, u32::from_str_radix(gateway, 16).ok()?))
    }).min();
    let Some((_, interface, gateway)) = best else {
        return Route { interface: String::new(), kind: Kind::Offline, hotspot: false };
    };
    // every iPhone hotspot is 172.20.10.0/28 over Wi-Fi, Bluetooth or USB: its gateway tells as much as our address
    Route { interface: interface.into(), kind: kind(interface), hotspot: gateway.to_ne_bytes().starts_with(&[172, 20, 10]) }
}

/// By interface name; a USB tether is Ethernet too.
fn kind(interface: &str) -> Kind {
    match interface {
        name if name.starts_with('w') => Kind::Wifi,
        name if name.starts_with("bnep") => Kind::Bluetooth,
        _ => Kind::Ethernet,
    }
}

pub fn mock() -> (Service<Route>, UnboundedReceiver<Never>) {
    fixed(Some(Route { interface: "wlan0".into(), kind: Kind::Wifi, hotspot: false }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n";

    #[test]
    fn lowest_metric_wins() {
        let table = format!("{HEAD}\
            wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\n\
            eth0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\n\
            docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\n");
        assert_eq!(default_route(&table), Route { interface: "eth0".into(), kind: Kind::Ethernet, hotspot: false });
        assert_eq!(default_route(HEAD), Route { interface: String::new(), kind: Kind::Offline, hotspot: false });
        assert_eq!(default_route("").kind, Kind::Offline);
    }

    #[test]
    fn kinds() {
        assert_eq!(["wlan0", "bnep0", "enp0s20f0u1"].map(kind), [Kind::Wifi, Kind::Bluetooth, Kind::Ethernet]);
    }

    #[test]
    fn iphone_hotspot() {
        let gateway = u32::from_ne_bytes([172, 20, 10, 1]);
        let table = format!("{HEAD}bnep0\t00000000\t{gateway:08X}\t0003\t0\t0\t750\t00000000\n");
        assert_eq!(default_route(&table), Route { interface: "bnep0".into(), kind: Kind::Bluetooth, hotspot: true });
    }
}
