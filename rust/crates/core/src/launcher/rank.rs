//! What a query picks from the applications and sites, and in which order.

use super::{MAX_RESULTS, Usage};
use crate::icon::Icon;
use std::cmp::Reverse;

/// An application, a bookmarked site or an ssh host: they rank and start alike.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Counted under this name in the usage file.
    pub id: String,
    pub name: String,
    /// Searched too: the generic name, a site's host.
    pub generic: String,
    pub executable: String,
    pub icon: Icon,
    pub detail: Option<String>,
    pub argv: Vec<String>,
}

impl Entry {
    pub(super) fn haystack(&self) -> String {
        [&self.name, &self.generic, &self.executable].into_iter().filter(|part| !part.is_empty()).map(|part| part.to_lowercase()).collect::<Vec<_>>().join(" ")
    }
}

/// Entries matching the query: name prefix, name substring, generic name or executable, then fuzzy; the most
/// launched first within a tier.
pub fn rank<'a>(query: &str, entries: &'a [Entry], usage: &Usage) -> Vec<&'a Entry> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<_> = entries.iter().filter_map(|entry| {
        let name = entry.name.to_lowercase();
        let (tier, score) = if name.starts_with(&query) {
            (0, 0)
        } else if name.contains(&query) {
            (1, 0)
        } else if entry.haystack().contains(&query) {
            (2, 0)
        } else if query.chars().count() > 1 {
            (3, fuzzy(&query, &entry.name)?)
        } else {
            return None;
        };
        // fuzzy: initials first, then what you launch most (so "tg" learns Telegram), then the tightest match
        Some(((tier, score > 0, Reverse(usage.get(&entry.id).copied().unwrap_or(0)), score, name), entry))
    }).collect();
    hits.sort_by(|a, b| a.0.cmp(&b.0));
    hits.into_iter().take(MAX_RESULTS).map(|(_, entry)| entry).collect()
}

/// Where the words of a name start: "LibreOffice Calc" has three.
fn word_starts(name: &[char]) -> Vec<usize> {
    let small = |at: usize| name.get(at).is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let capital = |at: usize| name.get(at).is_some_and(char::is_ascii_uppercase);
    let (mut starts, mut at) = (Vec::new(), 0);
    while at < name.len() {
        let mut end = at;
        if small(at) || capital(at) && small(at + 1) {
            end += 1;
            while small(end) { end += 1 }
        } else {
            while capital(end) { end += 1 }
            if end > at && name.get(end).is_some_and(char::is_ascii_lowercase) {
                end -= 1; // the last capital starts the next word: "GTKApp"
            }
        }
        if end > at {
            starts.push(at);
        }
        at = end.max(at + 1);
    }
    starts
}

/// How well a lowercase query abbreviates a name, lower is better.
///
/// 0: initials of the words ("vsc", Visual Studio Code). Otherwise the span of its letters found in order ("chrmium",
/// Chromium), capped so that "hello" does not match "Hardware Locality lstopo"; spans starting a word win.
fn fuzzy(query: &str, name: &str) -> Option<usize> {
    let query: Vec<char> = query.chars().filter(|c| *c != ' ').collect();
    let first = *query.first()?;
    let name: Vec<char> = name.chars().collect();
    let starts = word_starts(&name);
    let mut initials = starts.iter().map(|start| name[*start].to_ascii_lowercase());
    if query.iter().all(|c| initials.any(|initial| initial == *c)) {
        return Some(0);
    }
    let lowered: Vec<char> = name.iter().flat_map(|c| c.to_lowercase()).collect();
    lowered.iter().enumerate().filter(|(_, c)| **c == first).filter_map(|(start, _)| {
        let last = query[1..].iter().try_fold(start, |last, wanted| Some(last + 1 + lowered[last + 1..].iter().position(|c| c == wanted)?))?;
        let spread = last - start + 1;
        // a run starting mid-word ("tg" in "Godot Engine") ranks below one starting a word (Telegram)
        (spread <= 3 * query.len()).then(|| spread + if starts.contains(&start) { 0 } else { 3 * query.len() })
    }).min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::tests::app;

    fn names(query: &str, entries: &[Entry], usage: &[(&str, u64)]) -> Vec<String> {
        let usage = usage.iter().map(|(name, count)| ((*name).to_owned(), *count)).collect();
        rank(query, entries, &usage).into_iter().map(|entry| entry.name.clone()).collect()
    }

    #[test]
    fn tiers_then_usage() {
        let mut apps = [app("Firefox", "Web Browser", "firefox"), app("Kitty", "Terminal", "kitty"), app("Nautilus", "Files", "nautilus")];
        assert!(names("", &apps, &[]).is_empty());
        assert_eq!(names("fi", &apps, &[]), ["Firefox", "Nautilus"]); // name prefix before generic-name match
        assert_eq!(names("TERM", &apps, &[]), ["Kitty"]);
        assert_eq!(names("fi", &apps, &[("Nautilus", 5)]), ["Firefox", "Nautilus"]); // prefix beats usage
        apps[1] = app("Files Kitty", "Terminal", "kitty");
        assert_eq!(names("fi", &apps, &[("Files Kitty", 3)]), ["Files Kitty", "Firefox", "Nautilus"]); // usage breaks prefix ties
        let (vsc, chromium) = (app("Visual Studio Code", "", ""), app("Chromium", "", ""));
        assert_eq!(names("vsc", &[chromium.clone(), vsc.clone()], &[]), ["Visual Studio Code"]);
        assert_eq!(names("chrmium", &[chromium.clone(), vsc.clone()], &[]), ["Chromium"]);
        assert_eq!(names("co", &[vsc, chromium], &[]), ["Visual Studio Code", "Chromium"]); // substring before fuzzy (c..o)
        let games = [app("Telegram", "", ""), app("Don't Starve Together", "", "")];
        assert_eq!(names("tg", &games, &[]), ["Don't Starve Together", "Telegram"]);
        assert_eq!(names("tg", &games, &[("Telegram", 1)]), ["Telegram", "Don't Starve Together"]);
    }

    #[test]
    fn abbreviations() {
        assert_eq!(fuzzy("   ", "Chromium"), None);
        assert_eq!((fuzzy("vsc", "Visual Studio Code"), fuzzy("loc", "LibreOffice Calc")), (Some(0), Some(0)));
        assert_eq!((fuzzy("chrmium", "Chromium"), fuzzy("hello", "Hardware Locality lstopo"), fuzzy("xyz", "Chromium")), (Some(8), None, None));
        assert!(fuzzy("tg", "Telegram").unwrap() < fuzzy("tg", "Godot Engine").unwrap()); // word start beats a tighter mid-word run
        assert_eq!(word_starts(&"GTKApp MP3 x".chars().collect::<Vec<_>>()), [0, 3, 7, 9, 11]);
    }
}
