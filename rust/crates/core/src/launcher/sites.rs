//! Bookmarked sites and ssh hosts (sites.toml), and queries that are links.

use super::{BROWSER, SITE, TERMINAL, rank::Entry};
use crate::icon::Icon;

const SERVER: &str = "\u{F048B}"; // nf-md-server

/// In the order of the file.
pub(super) fn parse(text: &str) -> Result<Vec<Entry>, toml::de::Error> {
    let sites: toml::Table = toml::from_str(text)?;
    Ok(sites.iter().filter_map(|(name, site)| {
        let field = |key| site.get(key).and_then(|value| value.as_str()).filter(|value| !value.is_empty());
        let icon = |default| Icon::glyph(field("icon").unwrap_or(default));
        let entry = |icon, generic, argv: &[&str]| Entry {
            id: name.clone(), name: name.clone(), generic, executable: String::new(), icon, detail: None, argv: argv.iter().map(|arg| (*arg).to_owned()).collect(),
        };
        if let Some(ssh) = field("ssh") {
            // key auth only; the terminal stays on ssh's error if the host is down
            let argv = [TERMINAL, "-T", &format!("ssh {name}"), "-e", "sh", "-c", &format!("ssh {ssh} || read -r _")];
            // "ssh" lists every host
            return Some(Entry { detail: Some(ssh.to_owned()), ..entry(icon(SERVER), format!("ssh {ssh}"), &argv) });
        }
        field("url").map(|url| entry(icon(SITE), host(url).to_owned(), &[BROWSER, url]))
    }).collect())
}

fn host(url: &str) -> &str {
    url.split_once("//").map_or("", |(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(rest))
}

/// A query as an openable link ("youtube.com" is "https://youtube.com").
pub(super) fn as_url(query: &str) -> Option<String> {
    let query = query.trim();
    if query.contains(char::is_whitespace) {
        return None;
    }
    let lower = query.to_lowercase();
    if ["http://", "https://"].iter().any(|scheme| lower.strip_prefix(scheme).is_some_and(|rest| !rest.is_empty())) {
        return Some(query.to_owned());
    }
    let address = lower.split('/').next()?;
    let (host, port) = address.split_once(':').unwrap_or((address, "0"));
    let (labels, zone) = host.rsplit_once('.').unwrap_or(("", ""));
    let domain = labels.split('.').all(|label| !label.is_empty() && label.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-'))
        && zone.len() >= 2 && zone.bytes().all(|c| c.is_ascii_lowercase());
    let port = !port.is_empty() && port.bytes().all(|c| c.is_ascii_digit());
    ((domain || host == "localhost") && port).then(|| format!("https://{query}"))
}

pub(super) fn search_url(query: &str) -> String {
    let mut url = "https://www.google.com/search?q=".to_owned();
    for byte in query.bytes() {
        match byte {
            b' ' => url.push('+'),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => url.push(byte as char),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::{Usage, rank::rank};

    #[test]
    fn links() {
        for (query, url) in [
            ("https://youtube.com/watch?v=1", "https://youtube.com/watch?v=1"), ("youtube.com", "https://youtube.com"),
            ("grafana.sj24.ru/dashboards", "https://grafana.sj24.ru/dashboards"), ("localhost:3000", "https://localhost:3000"), ("HTTP://A", "HTTP://A"),
        ] {
            assert_eq!(as_url(query).as_deref(), Some(url));
        }
        for query in ["", "2.5", "hello world", "chromium", "a.b c", "https://", ".com", "a..com", "a.com:", "a.com:x"] {
            assert_eq!(as_url(query), None, "{query}");
        }
        assert_eq!(search_url("a+b ё~"), "https://www.google.com/search?q=a%2Bb+%D1%91~");
    }

    #[test]
    fn sites_and_hosts() {
        let sites = parse("[GitHub]\nurl = \"https://github.com\"\n[Grafana]\nurl = \"https://grafana.sj24.ru/dashboards\"\nicon = \"G\"\n[Broken]\nicon = \"x\"\n[box]\nssh = \"u@h -p 22\"\n").unwrap();
        assert_eq!(sites.iter().map(|site| (&*site.name, site.icon.clone())).collect::<Vec<_>>(), [("GitHub", Icon::glyph(SITE)), ("Grafana", Icon::glyph("G")), ("box", Icon::glyph(SERVER))]);
        let found = |query| rank(query, &sites, &Usage::new()).into_iter().map(|site| site.name.clone()).collect::<Vec<_>>();
        assert_eq!((found("sj24"), found("gh"), found("ssh")), (vec!["Grafana".to_owned()], vec!["GitHub".to_owned()], vec!["box".to_owned()]));
        assert_eq!((sites[2].detail.as_deref(), &*sites[2].generic), (Some("u@h -p 22"), "ssh u@h -p 22"));
        assert_eq!(sites[2].argv, ["foot", "-T", "ssh box", "-e", "sh", "-c", "ssh u@h -p 22 || read -r _"]);
        assert_eq!(sites[0].argv, ["chromium", "https://github.com"]);
        assert!(parse("[oops").is_err());
    }
}
