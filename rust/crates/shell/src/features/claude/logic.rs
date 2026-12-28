//! What the numbers mean.

use jiff::{Timestamp, civil::{Date, DateTime}};
use shell_core::services::claude::{Limit, Severity};

/// (percent, seconds to the reset). A window whose reset has passed is empty until the next answer.
pub fn current(limit: &Limit, now: Timestamp) -> (u32, i64) {
    let left = limit.resets.as_second() - now.as_second();
    if left > 0 { (limit.percent, left) } else { (0, 0) }
}

/// The two largest units: "1 d 6 h", "2 h 14 m", "45 m". A part of a minute is a minute.
pub fn duration(seconds: i64) -> String {
    let minutes = (seconds + 59) / 60;
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, minutes) => format!("{minutes} m"),
        (0, hours, minutes) => format!("{hours} h {minutes} m"),
        (days, hours, _) => format!("{days} d {hours} h"),
    }
}

/// "today 13:20", "Wed 19:00"
pub fn reset_at(moment: DateTime, today: Date) -> String {
    moment.strftime(if moment.date() == today { "today %H:%M" } else { "%a %H:%M" }).to_string()
}

/// Against even spending over the window, and whether it will not last: "9% over pace". Within 3 is "on pace".
pub fn pace(percent: u32, left: i64, length: i64) -> (String, bool) {
    let gap = (f64::from(percent) - 100.0 + 100.0 * left as f64 / length as f64).round() as i64;
    let words = match gap {
        -3..=3 => "on pace".into(),
        4.. => format!("{gap}% over pace"),
        _ => format!("{}% under pace", -gap),
    };
    (words, gap > 3)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level { Fine, Low, Critical, Out }

pub fn level(limit: &Limit, percent: u32) -> Level {
    match limit.severity {
        _ if percent >= 100 => Level::Out,
        Severity::Critical => Level::Critical,
        Severity::Warning if percent > 0 => Level::Low,
        _ => Level::Fine,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_as_the_python_shell() {
        let at = |second| Timestamp::from_second(second).unwrap();
        let limit = |percent, severity| Limit { percent, resets: at(1000), severity };
        assert_eq!(current(&limit(40, Severity::Normal), at(400)), (40, 600));
        assert_eq!(current(&limit(40, Severity::Normal), at(1000)), (0, 0));
        assert_eq!([1, 2700, 8040, 108000].map(duration), ["1 m", "45 m", "2 h 14 m", "1 d 6 h"]);
        let paces = [(50, false, "on pace"), (52, false, "on pace"), (60, true, "10% over pace"), (38, false, "12% under pace")];
        for (percent, over, words) in paces {
            assert_eq!(pace(percent, 50, 100), (words.into(), over));
        }
        let levels = [(Severity::Normal, 36, Level::Fine), (Severity::Warning, 80, Level::Low), (Severity::Warning, 0, Level::Fine), (Severity::Normal, 100, Level::Out), (Severity::Critical, 95, Level::Critical)];
        for (severity, percent, expected) in levels {
            assert_eq!(level(&limit(percent, severity), percent), expected);
        }
        let moment = jiff::civil::date(2026, 10, 7).at(19, 0, 0, 0);
        assert_eq!([reset_at(moment, moment.date()), reset_at(moment, jiff::civil::date(2026, 10, 1))], ["today 19:00", "Wed 19:00"]);
    }
}
