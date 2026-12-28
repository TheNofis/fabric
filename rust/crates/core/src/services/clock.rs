//! Local time, published on every minute.

use super::fixed;
use crate::service::{Never, Service, channel};
use jiff::civil::DateTime;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock(pub DateTime);

pub fn live() -> Service<Clock> {
    let (service, publisher, _) = channel();
    tokio::spawn(async move {
        loop {
            // jiff would remember the old zone for 5 minutes; reading it again is one readlink
            jiff::tz::reset_system_time_zone_cache();
            let now = jiff::Zoned::now().datetime();
            publisher.set(Clock(minute(now)));
            tokio::time::sleep(pause(now)).await;
        }
    });
    service
}

fn minute(now: DateTime) -> DateTime {
    now.date().at(now.hour(), now.minute(), 0, 0)
}

/// To the next minute, but 5 s at most: a sleep stands still in suspend and knows nothing of a changed clock or zone.
fn pause(now: DateTime) -> Duration {
    let passed = Duration::new(now.second() as u64, now.subsec_nanosecond() as u32);
    Duration::from_secs(60).saturating_sub(passed).min(Duration::from_secs(5))
}

pub fn mock() -> (Service<Clock>, UnboundedReceiver<Never>) {
    fixed(Some(Clock(jiff::civil::date(2026, 10, 1).at(10, 30, 0, 0))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wakes_on_the_minute() {
        let at = |second, nano| jiff::civil::date(2026, 10, 1).at(10, 30, second, nano);
        assert_eq!(minute(at(59, 7)), at(0, 0));
        assert_eq!(pause(at(0, 0)), Duration::from_secs(5));
        assert_eq!(pause(at(58, 500_000_000)), Duration::from_millis(1500));
    }
}
