//! Installed applications: the .desktop files of the XDG data directories.

use super::{ICON_SIZE, TERMINAL, rank::Entry};
use crate::icon::{self, Icon};
use std::{collections::{HashMap, HashSet}, env, fs, os::unix::fs::PermissionsExt, path::{Path, PathBuf}};

const APPLICATION: &str = "\u{F003B}"; // nf-md-apps

struct Scan {
    locales: Vec<String>,
    desktops: Vec<String>,
    /// Desktop file ids: the first directory wins, even if its file hides the application.
    seen: HashSet<String>,
    found: Vec<Entry>,
}

/// Everything a menu should show, by name.
pub(super) fn scan() -> Vec<Entry> {
    let variable = |name: &str| env::var(name).ok().filter(|value| !value.is_empty());
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(variable).unwrap_or_default();
    let desktops = variable("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let mut scan = Scan { locales: locales(&locale), desktops: desktops.split(':').map(str::to_owned).collect(), seen: HashSet::new(), found: Vec::new() };
    for directory in data_directories() {
        scan.directory(&directory.join("applications"), "");
    }
    scan.found.sort_by_cached_key(|app| app.name.to_lowercase());
    scan.found
}

fn data_directories() -> Vec<PathBuf> {
    let home = env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    let home = home.unwrap_or_else(|| env::home_dir().unwrap_or_default().join(".local/share"));
    let system = env::var_os("XDG_DATA_DIRS").filter(|list| !list.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    std::iter::once(home).chain(env::split_paths(&system)).collect()
}

impl Scan {
    fn directory(&mut self, directory: &Path, prefix: &str) {
        let Ok(files) = fs::read_dir(directory) else { return };
        for path in files.flatten().map(|file| file.path()) {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else { continue };
            let id = format!("{prefix}{name}");
            if path.is_dir() {
                self.directory(&path, &format!("{id}-"));
            } else if name.ends_with(".desktop") && self.seen.insert(id) && let Ok(text) = fs::read(&path) {
                self.found.extend(parse(&String::from_utf8_lossy(&text), &path, &self.locales, &self.desktops));
            }
        }
    }
}

/// The keys to look for, best first: "ru_RU.UTF-8" asks for Name[ru_RU], then Name[ru].
fn locales(locale: &str) -> Vec<String> {
    let (rest, modifier) = locale.split_once('@').map_or((locale, None), |(rest, modifier)| (rest, Some(modifier)));
    let country = rest.split('.').next().unwrap_or(rest);
    let language = country.split('_').next().unwrap_or(country);
    [country, language].into_iter().flat_map(|name| [modifier.map(|modifier| format!("{name}@{modifier}")), Some(name.to_owned())]).flatten().collect()
}

fn parse(text: &str, path: &Path, locales: &[String], desktops: &[String]) -> Option<Entry> {
    let mut keys = HashMap::new();
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if inside && !line.starts_with('#') && let Some((key, value)) = line.split_once('=') {
            keys.insert(key.trim_end(), value.trim_start());
        }
    }
    let get = |key: &str| keys.get(key).copied().filter(|value| !value.is_empty());
    let translated = |key: &str| locales.iter().find_map(|locale| get(&format!("{key}[{locale}]"))).or_else(|| get(key)).map(unescape);
    let yes = |key| get(key) == Some("true");
    let lists = |key, desktop: &String| get(key).is_some_and(|list| list.split(';').any(|name| name == desktop));
    // the first desktop named in either list decides
    let shown = desktops.iter().find_map(|desktop| if lists("OnlyShowIn", desktop) { Some(true) } else { lists("NotShowIn", desktop).then_some(false) });
    if get("Type") != Some("Application") || yes("NoDisplay") || yes("Hidden") || !shown.unwrap_or(get("OnlyShowIn").is_none())
        || get("TryExec").is_some_and(|program| !installed(&unescape(program))) {
        return None;
    }
    let id = translated("Name")?;
    let icon = translated("Icon");
    let command = command(&unescape(get("Exec")?), &id, icon.as_deref(), path)?;
    let executable = command.first().filter(|program| installed(program))?.clone();
    let mut argv = Vec::new();
    if let Some(directory) = get("Path") {
        argv.extend(["env".to_owned(), "-C".to_owned(), unescape(directory)]);
    }
    if yes("Terminal") {
        argv.extend([TERMINAL.to_owned(), "-e".to_owned()]);
    }
    argv.extend(command);
    Some(Entry {
        name: translated("X-GNOME-FullName").unwrap_or_else(|| id.clone()),
        id,
        generic: translated("GenericName").unwrap_or_default(),
        executable,
        icon: icon.and_then(|name| icon::find(&name, ICON_SIZE)).or_else(|| icon::find("application-x-executable", ICON_SIZE)).unwrap_or_else(|| Icon::glyph(APPLICATION)),
        detail: None,
        argv,
    })
}

/// The escapes of every string value, below the quoting of Exec.
fn unescape(value: &str) -> String {
    let mut result = String::new();
    let mut chars = value.chars();
    while let Some(char) = chars.next() {
        match (char, chars.clone().next()) {
            ('\\', Some(next @ ('s' | 'n' | 't' | 'r' | '\\'))) => {
                chars.next();
                result.push(match next { 's' => ' ', 'n' => '\n', 't' => '\t', 'r' => '\r', _ => '\\' });
            }
            _ => result.push(char),
        }
    }
    result
}

/// Exec as arguments, without the files and links a menu has none of. `None`: a quote is not closed.
fn command(exec: &str, name: &str, icon: Option<&str>, path: &Path) -> Option<Vec<String>> {
    let mut arguments = Vec::new();
    for word in split(exec)? {
        if word == "%i" {
            arguments.extend(icon.into_iter().flat_map(|icon| ["--icon".to_owned(), icon.to_owned()]));
            continue;
        }
        let mut argument = String::new();
        let mut chars = word.chars();
        while let Some(char) = chars.next() {
            match char {
                '%' => match chars.next() {
                    Some('%') => argument.push('%'),
                    Some('c') => argument.push_str(name),
                    Some('k') => argument.push_str(&path.to_string_lossy()),
                    _ => {}
                },
                char => argument.push(char),
            }
        }
        if word.is_empty() || !argument.is_empty() {
            arguments.push(argument);
        }
    }
    Some(arguments)
}

fn split(command: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut chars = command.chars();
    while let Some(char) = chars.next() {
        match (quote, char) {
            (None, ' ' | '\t' | '\n') => words.extend(word.take()),
            (None, '"' | '\'') => {
                quote = Some(char);
                word.get_or_insert_default();
            }
            (Some(open), char) if char == open => quote = None,
            (None, '\\') => word.get_or_insert_default().push(chars.next()?),
            (Some('"'), '\\') => {
                let next = chars.next()?;
                let word = word.get_or_insert_default();
                if !"\"`$\\".contains(next) {
                    word.push('\\');
                }
                word.push(next);
            }
            _ => word.get_or_insert_default().push(char),
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

fn installed(program: &str) -> bool {
    let executable = |path: &Path| fs::metadata(path).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0);
    if program.contains('/') {
        return executable(Path::new(program));
    }
    env::var_os("PATH").is_some_and(|path| env::split_paths(&path).any(|directory| executable(&directory.join(program))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str) -> Option<Entry> {
        let (locales, desktops) = (locales("ru_RU.UTF-8"), ["driftwm".to_owned(), "wlroots".to_owned()]);
        parse(&format!("# comment\n[Desktop Entry]\nType=Application\nName=Files\n{body}\n[Desktop Action new]\nName=New\nExec=false\n"), Path::new("/a/files.desktop"), &locales, &desktops)
    }

    #[test]
    fn names_and_commands() {
        let app = read("Name[ru]=Файлы\nName[ru_UA]=x\nGenericName = Manager\nExec=sh --new \"a b\\\\$\" 'c d' --url=%u %U --name %c %i 100%%\nIcon=files").unwrap();
        assert_eq!((&*app.id, &*app.name, &*app.generic, &*app.executable), ("Файлы", "Файлы", "Manager", "sh"));
        assert_eq!(app.argv, ["sh", "--new", "a b$", "c d", "--url=", "--name", "Файлы", "--icon", "files", "100%"]);
        let app = read("Exec=/bin/sh\nTerminal=true\nPath=/tmp\nX-GNOME-FullName=Files of GNOME").unwrap();
        assert_eq!((&*app.id, &*app.name), ("Files", "Files of GNOME")); // usage stays under the short name
        assert_eq!(app.argv, ["env", "-C", "/tmp", "foot", "-e", "/bin/sh"]);
        assert_eq!(locales("sr_RS.UTF-8@latin"), ["sr_RS@latin", "sr_RS", "sr@latin", "sr"]);
    }

    #[test]
    fn what_a_menu_leaves_out() {
        for hidden in ["NoDisplay=true", "Hidden=true", "OnlyShowIn=GNOME;KDE;", "NotShowIn=KDE;driftwm;", "TryExec=no-such-program", "Type=Link", "Exec=no-such-program", "Exec=sh \"", "Exec="] {
            assert_eq!(read(&format!("Exec=sh\n{hidden}")), None, "{hidden}");
        }
        for shown in ["", "NoDisplay=false", "OnlyShowIn=GNOME;wlroots;", "NotShowIn=KDE;", "TryExec=sh"] {
            assert!(read(&format!("Exec=sh\n{shown}")).is_some(), "{shown}");
        }
    }

    /// `cargo test -p shell-core -- --ignored --nocapture installed_here`
    #[test]
    #[ignore = "reads this machine"]
    fn installed_here() {
        for app in scan() {
            println!("{}\t{}\t{}\t{}", app.id, app.name, app.generic, app.executable);
        }
    }
}
