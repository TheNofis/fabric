//! Emoji by their Unicode names.

use super::MAX_RESULTS;
use std::sync::LazyLock;

/// "🔥 fire" per line: `unicodedata.name` over the emoji blocks, Unicode 16.
static NAMES: LazyLock<Vec<(&str, &str)>> = LazyLock::new(|| include_str!("emoji.txt").lines().filter_map(|line| line.split_once(' ')).collect());

pub fn emoji(query: &str) -> Vec<(&'static str, &'static str)> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<_> = NAMES.iter().filter(|(_, name)| name.contains(&query)).collect();
    hits.sort_by_key(|(char, name)| (!name.starts_with(&query), name.len(), *char));
    hits.into_iter().take(MAX_RESULTS).copied().collect()
}

#[test]
fn by_name() {
    assert_eq!(emoji("fire")[0], ("🔥", "fire"));
    assert_eq!(emoji("FACE").len(), MAX_RESULTS);
    assert!(emoji(" ").is_empty());
}
