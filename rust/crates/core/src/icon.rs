//! An icon as data: the shell turns it into a widget.

use std::{cmp::Reverse, collections::VecDeque, env, fs, path::{Path, PathBuf}, process::Command, sync::{Arc, OnceLock}};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Icon {
    /// A Nerd Font glyph or an emoji.
    Glyph(String),
    Svg(PathBuf),
    /// PNG or JPEG.
    Raster(PathBuf),
    Rgba { width: u32, height: u32, pixels: Arc<[u8]> },
}

impl Icon {
    pub fn glyph(value: impl Into<String>) -> Self {
        Self::Glyph(value.into())
    }

    fn file(path: PathBuf) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_lowercase();
        match extension.as_str() {
            "svg" if path.is_file() => Some(Self::Svg(path)),
            "png" | "jpg" | "jpeg" if path.is_file() => Some(Self::Raster(path)),
            _ => None,
        }
    }
}

/// The icon of an application or a tray item, by its theme name or its absolute path; `size` in pixels.
/// Reads the disk (the first call lists the themes): not for a view.
pub fn find(name: &str, size: u32) -> Option<Icon> {
    // shortcut: a theme changed or installed later shows after a restart, watch the setting if that annoys
    static INSTALLED: OnceLock<Installed> = OnceLock::new();
    if Path::new(name).is_absolute() {
        return Icon::file(name.into());
    }
    INSTALLED.get_or_init(|| Installed::new(bases(), &user_theme())).find(name, size)
}

/// `name` directly in a directory: png, then svg, as the specification orders them.
pub(crate) fn in_directory(directory: &Path, name: &str) -> Option<Icon> {
    ["png", "svg"].iter().find_map(|extension| Icon::file(directory.join(format!("{name}.{extension}"))))
}

/// A directory of a theme and the pixel sizes it is made for.
struct Directory {
    path: PathBuf,
    smallest: u32,
    largest: u32,
}

impl Directory {
    fn distance(&self, size: u32) -> u32 {
        self.smallest.saturating_sub(size) + size.saturating_sub(self.largest)
    }
}

struct Installed {
    /// The user's theme, the ones it inherits, hicolor.
    themes: Vec<Vec<Directory>>,
    /// Where icons outside of any theme lie.
    loose: Vec<PathBuf>,
}

impl Installed {
    fn new(bases: Vec<PathBuf>, theme: &str) -> Self {
        let mut themes = Vec::new();
        let mut queue = VecDeque::from([theme.to_owned()]);
        let mut seen = vec!["hicolor".to_owned()]; // the last resort, whoever inherits it
        while let Some(name) = queue.pop_front() {
            if !seen.contains(&name) {
                let (directories, parents) = load(&bases, &name);
                themes.push(directories);
                queue.extend(parents);
                seen.push(name);
            }
        }
        themes.push(load(&bases, "hicolor").0);
        let mut loose = bases;
        loose.push("/usr/share/pixmaps".into());
        Self { themes, loose }
    }

    fn find(&self, name: &str, size: u32) -> Option<Icon> {
        // desktop files write "app.png" now and then
        let name = [".png", ".svg", ".xpm"].iter().find_map(|extension| name.strip_suffix(extension)).unwrap_or(name);
        if name.is_empty() || name.contains('/') {
            return None;
        }
        let themed = self.themes.iter().find_map(|theme| {
            let mut directories: Vec<_> = theme.iter().collect();
            // of two sizes equally far the larger one: shrinking looks better than stretching
            directories.sort_by_key(|directory| (directory.distance(size), Reverse(directory.largest)));
            directories.iter().find_map(|directory| in_directory(&directory.path, name))
        });
        themed.or_else(|| self.loose.iter().find_map(|directory| in_directory(directory, name)))
    }
}

/// The directories of a theme in every base (the user's part of hicolor has no index of its own), and its parents.
fn load(bases: &[PathBuf], theme: &str) -> (Vec<Directory>, Vec<String>) {
    let index = bases.iter().find_map(|base| fs::read_to_string(base.join(theme).join("index.theme")).ok()).unwrap_or_default();
    let (mut directories, mut parents) = (Vec::new(), Vec::new());
    for section in index.split("\n[") {
        let Some((name, body)) = section.trim_start_matches('[').split_once(']') else { continue };
        let value = |key| body.lines().filter_map(|line| line.split_once('=')).find(|(name, _)| name.trim() == key).map(|(_, value)| value.trim());
        if name == "Icon Theme" {
            parents = value("Inherits").unwrap_or_default().split(',').map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()).collect();
            continue;
        }
        let number = |key| value(key).and_then(|value| value.parse::<u32>().ok());
        let Some(size) = number("Size") else { continue };
        let (smallest, largest) = match value("Type") {
            Some("Fixed") => (size, size),
            Some("Scalable") => (number("MinSize").unwrap_or(size), number("MaxSize").unwrap_or(size)),
            _ => {
                let threshold = number("Threshold").unwrap_or(2);
                (size.saturating_sub(threshold), size.saturating_add(threshold))
            }
        };
        let scale = number("Scale").unwrap_or(1);
        for path in bases.iter().map(|base| base.join(theme).join(name)).filter(|path| path.is_dir()) {
            directories.push(Directory { path, smallest: smallest.saturating_mul(scale), largest: largest.saturating_mul(scale) });
        }
    }
    (directories, parents)
}

/// The user's own directories first.
fn bases() -> Vec<PathBuf> {
    let home = env::home_dir().unwrap_or_default();
    let var = |name| env::var(name).ok().filter(|value| !value.is_empty());
    let data_home = var("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from);
    let data = var("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut bases = vec![home.join(".icons"), data_home.join("icons")];
    bases.extend(env::split_paths(&data).map(|directory| directory.join("icons")));
    bases
}

/// As GTK chooses it on Wayland: gsettings, then settings.ini.
fn user_theme() -> String {
    // std and not process.rs: find() is not async, and this runs once
    let output = Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "icon-theme"]).output();
    let name = output.map(|output| String::from_utf8_lossy(&output.stdout).trim().trim_matches('\'').to_owned()).unwrap_or_default();
    if !name.is_empty() {
        return name;
    }
    let config = env::var_os("XDG_CONFIG_HOME").map_or_else(|| env::home_dir().unwrap_or_default().join(".config"), PathBuf::from);
    let settings = fs::read_to_string(config.join("gtk-3.0/settings.ini")).unwrap_or_default();
    let value = settings.lines().filter_map(|line| line.split_once('=')).find(|(key, _)| key.trim() == "gtk-icon-theme-name");
    value.map(|(_, value)| value.trim().to_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_by_the_specification() {
        let root = env::temp_dir().join(format!("fabric-shell-icons-{}", std::process::id()));
        let (user, system) = (root.join("user"), root.join("system"));
        let write = |path: &Path, text: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(&system.join("Child/index.theme"), "[Icon Theme]\nName=Child\nInherits=Parent, hicolor\nDirectories=16\n\n[16]\nSize=16\nType=Fixed\n");
        write(&system.join("Parent/index.theme"), "[Icon Theme]\nInherits=Grand\n[any]\nSize=48\nType=Scalable\nMinSize=8\nMaxSize=512\n");
        write(&system.join("Grand/index.theme"), "[Icon Theme]\nInherits=Child\n[24]\nSize=24\n");
        write(&system.join("hicolor/index.theme"), "[Icon Theme]\nName=Hicolor\n[32x32/apps]\nSize=32\n[48x48/apps]\nSize=48\n[24x24@2/apps]\nSize=24\nScale=2\nType=Fixed\n");
        for path in ["Child/16/a.svg", "Parent/any/a.svg", "Parent/any/b.svg", "Grand/24/c.png", "hicolor/32x32/apps/d.png", "hicolor/48x48/apps/d.png", "hicolor/24x24@2/apps/e.png", "old.xpm"] {
            write(&system.join(path), "");
        }
        write(&user.join("hicolor/48x48/apps/mine.png"), ""); // no index beside it
        write(&user.join("loose.png"), "");

        let icons = Installed::new(vec![user.clone(), system.clone()], "Child");
        let svg = |path| Some(Icon::Svg(system.join(path)));
        let png = |path| Some(Icon::Raster(system.join(path)));
        assert_eq!(icons.find("a", 48), svg("Child/16/a.svg")); // a theme beats the sizes of its parents
        assert_eq!(icons.find("b", 48), svg("Parent/any/b.svg"));
        assert_eq!(icons.find("c", 48), png("Grand/24/c.png"));
        assert_eq!(icons.find("d", 33), png("hicolor/32x32/apps/d.png"));
        assert_eq!(icons.find("d", 40), png("hicolor/48x48/apps/d.png"));
        assert_eq!(icons.find("d.png", 256), png("hicolor/48x48/apps/d.png"));
        assert_eq!(icons.find("e", 48), png("hicolor/24x24@2/apps/e.png"));
        assert_eq!(icons.find("mine", 48), Some(Icon::Raster(user.join("hicolor/48x48/apps/mine.png"))));
        assert_eq!(icons.find("loose", 48), Some(Icon::Raster(user.join("loose.png"))));
        assert_eq!((icons.find("old", 48), icons.find("", 48), icons.find("../Child/16/a", 48)), (None, None, None));
        assert_eq!(find(system.join("Child/16/a.svg").to_str().unwrap(), 48), svg("Child/16/a.svg"));
        assert_eq!(find(system.join("old.xpm").to_str().unwrap(), 48), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "reads the installed themes"]
    fn live() {
        println!("theme {:?}", user_theme());
        for name in ["chromium", "copyq", "foot", "folder", "application-x-executable", "no-such-icon"] {
            let start = std::time::Instant::now();
            println!("{name}: {:?} in {:?}", find(name, 48), start.elapsed());
        }
    }
}
