//! What a query finds: applications, sites, a calculation, commands, the clipboard, emoji. No widgets.

mod apps;
mod calc;
mod emoji;
mod rank;
mod sites;

use crate::{icon::{self, Icon}, paths, process, store::JsonFile};
use calc::calc;
pub use rank::Entry;
use std::{collections::BTreeMap, env, fs::File, io::{self, Read}};

const MAX_RESULTS: usize = 7;
/// Rows on an empty query.
const FREQUENT: usize = 6;
const ICON_SIZE: u32 = 28;
pub const TERMINAL: &str = "foot";
const BROWSER: &str = "chromium";
const SITE: &str = "\u{F059F}"; // nf-md-web

/// Launches by name.
pub type Usage = BTreeMap<String, u64>;

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub icon: Icon,
    pub label: String,
    /// Second line: an ssh host's target.
    pub detail: Option<String>,
    /// Destructive: the first activation only asks.
    pub confirm: bool,
    pub action: Action,
}

/// What activating an item does; run by `Launcher::run`.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// An application, a bookmarked site or an ssh host; counted under `id`.
    Launch { id: String, argv: Vec<String> },
    Open(String),
    Terminal(String),
    Background(String),
    Copy(String),
    /// Generated only when asked for, so it is never in the interface's state.
    CopyPassword,
    /// An index of copyq's history.
    Clipboard(usize),
    Power(Power),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    Lock,
    Suspend,
    Reboot,
    Shutdown,
    Logout,
}

const POWER: [(Power, &str, &str); 5] = [
    (Power::Lock, "Lock", "\u{F033E}"),
    (Power::Suspend, "Suspend", "\u{F0904}"),
    (Power::Reboot, "Reboot", "\u{F0709}"),
    (Power::Shutdown, "Shutdown", "\u{F0425}"),
    (Power::Logout, "Logout", "\u{F0343}"),
];

impl Power {
    /// `desktop`: XDG_CURRENT_DESKTOP.
    fn command(self, desktop: &str) -> &'static [&'static str] {
        match self {
            Self::Lock => &["sh", "-c", "pidof hyprlock || exec hyprlock"],
            Self::Suspend => &["loginctl", "suspend"],
            Self::Reboot => &["loginctl", "reboot"],
            Self::Shutdown => &["loginctl", "poweroff"],
            Self::Logout if desktop.split(':').any(|name| name == "Hyprland") => &["hyprctl", "dispatch", "hl.dsp.exit()"],
            Self::Logout => &["driftwm", "msg", "action", "quit"],
        }
    }
}

/// What is read from the disk on every open: `Found::scan`, off the interface's thread.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub entries: Vec<Entry>,
    pub usage: Usage,
    /// The browser's icon.
    pub web: Option<Icon>,
}

impl Found {
    pub fn scan() -> Self {
        let mut entries = apps::scan();
        let path = paths::sites();
        match std::fs::read_to_string(&path).map_err(|error| error.to_string()).and_then(|text| sites::parse(&text).map_err(|error| error.to_string())) {
            Ok(sites) => entries.extend(sites),
            Err(error) => eprintln!("{}: {error}", path.display()),
        }
        Self { entries, usage: usage_file().load(), web: icon::find("chromium", ICON_SIZE) }
    }
}

fn usage_file() -> JsonFile {
    JsonFile::new(paths::state().join("launcher.json"))
}

/// copyq's history, asked for once per open, when "c:" is typed.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Clipboard {
    #[default]
    Unasked,
    Loading,
    Unavailable,
    Ready(Vec<String>),
}

impl Clipboard {
    pub async fn read() -> Self {
        let script = r#"var r = []; for (var i = 0; i < size(); i++) r.push(str(read(i)).slice(0, 300)); print(r.join("\x1e"))"#;
        match process::output("copyq", &["eval", "--", script]).await {
            Ok(text) if text.is_empty() => Self::Ready(Vec::new()),
            Ok(text) => Self::Ready(text.split('\x1e').map(str::to_owned).collect()),
            Err(error) => {
                eprintln!("{error}");
                Self::Unavailable
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct Launcher {
    pub found: Found,
    pub clipboard: Clipboard,
}

impl Launcher {
    /// Routes a query to its source: ">" commands, "c:" clipboard, ":" emoji, else calculator, power, apps and the web.
    pub fn search(&self, query: &str) -> Vec<Item> {
        let query = query.trim();
        let lower = query.to_lowercase();
        let usage = &self.found.usage;
        if query.is_empty() {
            // nothing typed yet: what is opened most, one Enter away
            let count = |entry: &Entry| usage.get(&entry.id).copied().unwrap_or(0);
            let mut frequent: Vec<_> = self.found.entries.iter().filter(|entry| count(entry) > 0).collect();
            frequent.sort_by_key(|entry| std::cmp::Reverse(count(entry)));
            return frequent.into_iter().take(FREQUENT).map(launch).collect();
        }
        if let Some(command) = query.strip_prefix('>') {
            return commands(command);
        }
        if let Some(text) = lower.strip_prefix("c:") {
            return match &self.clipboard { Clipboard::Ready(history) => clipboard(text, history), _ => Vec::new() };
        }
        if let Some(name) = query.strip_prefix(':') {
            return emoji::emoji(name).into_iter().map(|(char, name)| item(Icon::glyph(char), name, Action::Copy(char.to_owned()))).collect();
        }

        let web = || self.found.web.clone().unwrap_or_else(|| Icon::glyph(SITE));
        let mut items = Vec::new();
        if ["pw", "password", "пароль"].contains(&&*lower) {
            items.push(item(Icon::glyph("\u{F0306}"), "Generate and copy a 32-character password", Action::CopyPassword));
        }
        if let Some(url) = sites::as_url(query) {
            items.push(item(web(), format!("Open {url}"), Action::Open(url)));
        }
        if let Some(result) = calc(query) {
            items.push(item(Icon::glyph("\u{F00EC}"), format!("= {result}"), Action::Copy(result)));
        }
        let apps = rank::rank(query, &self.found.entries, usage);
        let mut power = power(&lower);
        // apps beat a power action typed in part ("lo" is LibreOffice before Lock)
        let whole = power.iter().any(|item| item.label.to_lowercase() == lower);
        let exact = !items.is_empty() || !power.is_empty() || apps.iter().any(|app| app.haystack().contains(&lower));
        if whole {
            items.append(&mut power);
        }
        items.extend(apps.into_iter().map(launch));
        items.append(&mut power);
        if !exact {
            // only fuzzy guesses, or nothing: the query is probably meant for the web
            items.truncate(MAX_RESULTS - 1);
            items.push(item(web(), format!("Search “{query}” in Chromium"), Action::Open(sites::search_url(query))));
        }
        items
    }

    /// Why a query found nothing.
    pub fn hint(&self, query: &str) -> &'static str {
        match (query.trim(), &self.clipboard) {
            (query, clipboard) if query.to_lowercase().starts_with("c:") => match clipboard {
                Clipboard::Unasked | Clipboard::Loading => "Loading clipboard history…",
                Clipboard::Unavailable => "Start CopyQ, then reopen the launcher",
                Clipboard::Ready(history) if history.is_empty() => "Clipboard history is empty",
                Clipboard::Ready(_) => "No matching clipboard items",
            },
            (query, _) if query.starts_with('>') => "Type a command after >",
            (":", _) => "Type an emoji name after :",
            _ => "No matching emoji",
        }
    }

    /// The query needs the clipboard, and nobody has asked for it since the launcher opened.
    pub fn wants_clipboard(&self, query: &str) -> bool {
        self.clipboard == Clipboard::Unasked && query.trim().to_lowercase().starts_with("c:")
    }

    /// Needs a running tokio runtime.
    pub fn run(&mut self, action: Action) {
        if process::disabled() {
            return;
        }
        match action {
            Action::Launch { id, argv } => {
                self.found.usage = count(&usage_file(), id);
                start(&argv.iter().map(String::as_str).collect::<Vec<_>>());
            }
            Action::Open(url) => start(&[BROWSER, &url]),
            // exec $SHELL keeps the terminal open after the command exits
            Action::Terminal(command) => start(&[TERMINAL, "-e", "sh", "-c", &format!("{command}; exec \"${{SHELL:-sh}}\"")]),
            Action::Background(command) => start(&["sh", "-c", &command]),
            Action::Copy(text) => process::copy(text, false),
            Action::CopyPassword => match password() {
                Ok(password) => process::copy(password, true),
                Err(error) => eprintln!("password: {error}"),
            },
            Action::Clipboard(index) => start(&["copyq", "select", &index.to_string()]),
            Action::Power(power) => start(power.command(&env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())),
        }
    }
}

fn start(argv: &[&str]) {
    if let [program, arguments @ ..] = argv {
        process::launch(program, arguments);
    }
}

/// Counts on top of the file, not of what was read when the launcher opened.
fn count(file: &JsonFile, id: String) -> Usage {
    let mut usage: Usage = file.load();
    *usage.entry(id).or_default() += 1;
    if let Err(error) = file.save(&usage) {
        eprintln!("launcher usage: {error}");
    }
    usage
}

fn item(icon: Icon, label: impl Into<String>, action: Action) -> Item {
    Item { icon, label: label.into(), detail: None, confirm: false, action }
}

fn launch(entry: &Entry) -> Item {
    Item { detail: entry.detail.clone(), ..item(entry.icon.clone(), &*entry.name, Action::Launch { id: entry.id.clone(), argv: entry.argv.clone() }) }
}

fn power(query: &str) -> Vec<Item> {
    if query.chars().count() < 2 {
        return Vec::new();
    }
    POWER.into_iter().filter(|(_, name, _)| name.to_lowercase().starts_with(query))
        .map(|(power, name, icon)| Item { confirm: power != Power::Lock, ..item(Icon::glyph(icon), name, Action::Power(power)) }).collect()
}

fn commands(command: &str) -> Vec<Item> {
    let command = command.trim();
    if command.is_empty() {
        return Vec::new();
    }
    vec![
        item(Icon::glyph("\u{F018D}"), format!("Run in terminal: {command}"), Action::Terminal(command.to_owned())),
        item(Icon::glyph("\u{F070E}"), format!("Run in background: {command}"), Action::Background(command.to_owned())),
    ]
}

fn clipboard(query: &str, history: &[String]) -> Vec<Item> {
    let query = query.trim().to_lowercase();
    history.iter().enumerate().filter_map(|(index, text)| {
        let label = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let label = if label.is_empty() { "[image]".to_owned() } else { label };
        label.to_lowercase().contains(&query).then(|| item(Icon::glyph("\u{F0192}"), label, Action::Clipboard(index)))
    }).take(MAX_RESULTS).collect()
}

/// 24 random bytes as 32 characters of URL-safe base64.
fn password() -> io::Result<String> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bytes = [0u8; 24];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.chunks(3).flat_map(|chunk| {
        let bits = chunk.iter().fold(0usize, |bits, byte| bits << 8 | usize::from(*byte));
        [18, 12, 6, 0].map(|shift| ALPHABET[bits >> shift & 63] as char)
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn app(name: &str, generic: &str, executable: &str) -> Entry {
        Entry { id: name.into(), name: name.into(), generic: generic.into(), executable: executable.into(), icon: Icon::glyph("x"), detail: None, argv: vec![executable.into()] }
    }

    fn labels(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| &*item.label).collect()
    }

    fn launcher() -> Launcher {
        let entries = vec![app("LibreOffice", "Office", "soffice"), app("Chromium", "Web Browser", "chromium"), app("Files", "File Manager", "nautilus")];
        Launcher { found: Found { entries, usage: Usage::from([("Chromium".into(), 5), ("Files".into(), 9), ("Gone".into(), 99)]), web: None }, ..Launcher::default() }
    }

    #[test]
    fn order_of_the_sources() {
        let launcher = launcher();
        let found = |query: &str| launcher.search(query).into_iter().map(|item| item.label).collect::<Vec<_>>();
        assert_eq!(found("  "), ["Files", "Chromium"]);
        assert_eq!(found("lo"), ["LibreOffice", "Lock", "Logout"]); // initials, then power typed in part
        assert_eq!(found("Lock"), ["Lock"]);
        assert_eq!(found("chr"), ["Chromium"]);
        assert_eq!(found("chrmium"), ["Chromium", "Search “chrmium” in Chromium"]);
        assert_eq!(found("hello world"), ["Search “hello world” in Chromium"]);
        assert_eq!(found("2+2"), ["= 4"]);
        assert_eq!(found("ya.ru"), ["Open https://ya.ru"]);
        assert_eq!(found("ПАРОЛЬ"), ["Generate and copy a 32-character password"]);
        assert_eq!(found(":fire")[0], "fire");
        assert_eq!(launcher.search(":fire")[0].action, Action::Copy("🔥".into()));
        assert_eq!(launcher.search("chr")[0].action, Action::Launch { id: "Chromium".into(), argv: vec!["chromium".into()] });
    }

    #[test]
    fn power_and_commands() {
        assert_eq!(labels(&power("lo")), ["Lock", "Logout"]);
        assert!(!power("lo")[0].confirm && power("lo")[1].confirm);
        assert_eq!(labels(&power("re")), ["Reboot"]);
        assert!(power("re")[0].confirm && power("r").is_empty());
        assert_eq!(Power::Logout.command("driftwm"), ["driftwm", "msg", "action", "quit"]);
        assert_eq!(Power::Logout.command("Hyprland")[0], "hyprctl");
        assert_eq!(labels(&commands(" htop ")), ["Run in terminal: htop", "Run in background: htop"]);
        assert!(commands(" ").is_empty());
    }

    #[test]
    fn clipboard_history_and_its_hints() {
        let history = |entries: &[&str]| entries.iter().map(|entry| (*entry).to_owned()).collect::<Vec<_>>();
        assert_eq!(labels(&clipboard("FO", &history(&["foo\nbar", "baz", ""]))), ["foo bar"]);
        assert_eq!(clipboard("", &history(&["", "x"]))[0].label, "[image]");
        let mut launcher = launcher();
        assert!(launcher.wants_clipboard(" C: a") && !launcher.wants_clipboard("chr"));
        for (state, hint) in [
            (Clipboard::Loading, "Loading clipboard history…"), (Clipboard::Unavailable, "Start CopyQ, then reopen the launcher"),
            (Clipboard::Ready(Vec::new()), "Clipboard history is empty"), (Clipboard::Ready(history(&["x"])), "No matching clipboard items"),
        ] {
            launcher.clipboard = state;
            assert!(launcher.search("c:foo").is_empty() && !launcher.wants_clipboard("c:foo"));
            assert_eq!(launcher.hint("c:foo"), hint);
        }
        launcher.clipboard = Clipboard::Ready(history(&["a", "foo"]));
        assert_eq!(launcher.search("C: Foo")[0].action, Action::Clipboard(1));
        assert_eq!((launcher.hint(">"), launcher.hint(" : "), launcher.hint(":zzz")), ("Type a command after >", "Type an emoji name after :", "No matching emoji"));
    }

    #[test]
    fn passwords_and_usage() {
        let (one, two) = (password().unwrap(), password().unwrap());
        assert!(one.len() == 32 && one != two && one.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        let path = env::temp_dir().join(format!("shell-usage-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"st": 1, "Files": 20}"#).unwrap();
        assert_eq!(count(&JsonFile::new(&path), "st".into()), Usage::from([("st".into(), 2), ("Files".into(), 20)]));
        assert_eq!(JsonFile::new(&path).load::<Usage>()["st"], 2);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    #[ignore = "reads this machine"]
    fn everything_here() {
        let started = std::time::Instant::now();
        let launcher = Launcher { found: Found::scan(), ..Launcher::default() };
        println!("{} entries in {:?}", launcher.found.entries.len(), started.elapsed());
        for query in ["", "tg", "ssh", "co", "fi", "sj24"] {
            println!("{query:?}: {:?}", labels(&launcher.search(query)));
        }
    }
}
