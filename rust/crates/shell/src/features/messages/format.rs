//! Messages without widgets: phone numbers, initials, dates, links, and what the search field finds.

use jiff::civil::{Date, DateTime};
use shell_core::services::messages::{Contact, Thread};

fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// +79220000000 → +7 922 000-00-00; anything else as it came.
pub fn phone(address: &str) -> String {
    let digits = digits(address);
    match digits.as_bytes() {
        [first @ (b'7' | b'8'), ..] if digits.len() == 11 => {
            let country = if *first == b'7' || address.starts_with('+') { "+7" } else { "8" };
            format!("{country} {} {}-{}-{}", &digits[1..4], &digits[4..7], &digits[7..9], &digits[9..])
        }
        _ => address.to_owned(),
    }
}

/// A typed number to start a conversation with: "tel:+79…".
pub fn dialable(query: &str) -> Option<String> {
    let number: String = query.chars().filter(|c| !c.is_whitespace() && !matches!(c, '(' | ')' | '-')).collect();
    let digits = number.strip_prefix('+').unwrap_or(&number);
    ((5..=15).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit())).then(|| format!("tel:{number}"))
}

/// Two letters at most; none for a number.
pub fn initials(name: &str) -> String {
    let words = name.split(|c: char| c.is_whitespace() || matches!(c, '.' | '_' | '-'));
    words.filter_map(|word| word.chars().next().filter(|c| c.is_alphabetic())).take(2).flat_map(char::to_uppercase).collect()
}

#[derive(Debug, Default, PartialEq)]
pub struct Found<'a> {
    pub threads: Vec<&'a Thread>,
    /// To start a conversation with.
    pub contacts: Vec<&'a Contact>,
    /// The typed number, as an id.
    pub number: Option<String>,
}

pub fn search<'a>(query: &str, threads: &'a [Thread], contacts: &'a [Contact]) -> Found<'a> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Found { threads: threads.iter().collect(), ..Found::default() };
    }
    let number = digits(&query);
    let hit = |values: &[&str]| values.iter().any(|value| value.to_lowercase().contains(&query) || number.len() >= 3 && digits(value).contains(&number));
    let known = |id: &str| threads.iter().any(|thread| thread.id == id || id.strip_prefix("tel:") == Some(&thread.address));
    let contacts: Vec<_> = contacts.iter().filter(|contact| hit(&[&contact.name, &contact.id]) && !known(&contact.id)).take(6).collect();
    Found {
        threads: threads.iter().filter(|thread| hit(&[&thread.name, &thread.address, &thread.preview])).collect(),
        number: dialable(&query).filter(|id| !known(id) && contacts.iter().all(|contact| contact.id != *id)),
        contacts,
    }
}

/// In the list: 14:05, Yesterday, Mon, 5 Oct, 5 Oct 2025.
pub fn short_time(moment: DateTime, today: Date) -> String {
    let format = match today.since(moment.date()).map_or(0, |span| span.get_days()) {
        ..=0 => "%H:%M",
        1 => return "Yesterday".into(),
        2..7 => "%a",
        _ if moment.year() == today.year() => "%-d %b",
        _ => "%-d %b %Y",
    };
    moment.strftime(format).to_string()
}

/// In a conversation: Today, Yesterday, Monday, "Tuesday, 8 September", with the year when it is another.
pub fn day(day: Date, today: Date) -> String {
    let format = match today.since(day).map_or(0, |span| span.get_days()) {
        ..=0 => return "Today".into(),
        1 => return "Yesterday".into(),
        2..7 => "%A",
        _ if day.year() == today.year() => "%A, %-d %B",
        _ => "%A, %-d %B %Y",
    };
    day.strftime(format).to_string()
}

/// The pieces of a text, and whether each is an address.
pub fn addresses(text: &str) -> Vec<(&str, bool)> {
    let (mut pieces, mut rest) = (Vec::new(), text);
    while let Some(start) = ["https://", "http://"].iter().filter_map(|scheme| rest.find(scheme)).min() {
        let (before, tail) = rest.split_at(start);
        let end = tail.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')).unwrap_or(tail.len());
        // the sentence's, not the address's
        let (address, after) = tail.split_at(tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']).len());
        pieces.extend([(before, false), (address, !address.ends_with("://"))]);
        rest = after;
    }
    pieces.push((rest, false));
    pieces.retain(|(piece, _)| !piece.is_empty());
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::{Timestamp, civil::date};

    #[test]
    fn numbers_and_initials() {
        assert_eq!(["+79000000001", "89264747777", "megafon", "+447700900123"].map(phone), ["+7 900 000-00-01", "8 926 474-77-77", "megafon", "+447700900123"]);
        assert_eq!(dialable("+7 (900) 000-00-01").as_deref(), Some("tel:+79000000001"));
        assert_eq!(["Глеб", "12", "+", "7 900 x", "1234567890123456"].map(dialable), [None, None, None, None, None]);
        assert_eq!(["Глеб Орлов", "MegaFon", "+7 981 865", "cloud.ru", "anna maria lee", ""].map(initials), ["ГО", "M", "", "CR", "AM", ""]);
    }

    #[test]
    fn searching() {
        let gleb = Thread {
            id: "tel:+79000000001".into(), name: "Глеб".into(), address: "+79000000001".into(), preview: "See you".into(), time: Timestamp::UNIX_EPOCH, unread: 0, repliable: true,
        };
        let threads = [gleb];
        let contact = |name: &str, id: &str| Contact { name: name.into(), id: id.into() };
        let contacts = [contact("Глеб", "tel:+79000000001"), contact("Anna", "tel:+79001112233")];
        let search = |query| search(query, &threads, &contacts);
        let only = Found { threads: vec![&threads[0]], ..Found::default() };
        assert_eq!(search(" "), only);
        assert_eq!(search("глеб"), only, "already a conversation: not offered again");
        assert_eq!(search("see Y"), only, "in the last text");
        assert_eq!(search("+7 900 000 00 01"), only);
        assert_eq!(search("900 000").threads, only.threads, "digits match a formatted number");
        assert_eq!(search("anna"), Found { contacts: vec![&contacts[1]], ..Found::default() });
        assert_eq!(search("+7 999 000 11 22"), Found { number: Some("tel:+79990001122".into()), ..Found::default() });
        assert_eq!(search("+79001112233"), Found { contacts: vec![&contacts[1]], ..Found::default() }, "not twice");
    }

    #[test]
    fn dates_and_links() {
        let today = date(2026, 10, 14);
        let days = [date(2026, 10, 15), today, date(2026, 10, 13), date(2026, 10, 8), date(2026, 9, 8), date(2025, 9, 8)];
        assert_eq!(days.map(|day| short_time(day.at(9, 5, 0, 0), today)), ["09:05", "09:05", "Yesterday", "Thu", "8 Sep", "8 Sep 2025"]);
        assert_eq!(days.map(|date| day(date, today)), ["Today", "Today", "Yesterday", "Thursday", "Tuesday, 8 September", "Monday, 8 September 2025"]);
        assert_eq!(addresses("see https://a.b/c?d=1, or https://"), [("see ", false), ("https://a.b/c?d=1", true), (", or ", false), ("https://", false)]);
    }
}
