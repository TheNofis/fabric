//! Where the shell reads and writes. Config is the user's, state is the shell's.

use std::{env, path::PathBuf};

fn home() -> PathBuf {
    env::home_dir().unwrap_or_default()
}

fn xdg(name: &str, fallback: &str) -> PathBuf {
    env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(fallback))
}

pub fn config() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("fabric-shell/config.toml")
}

/// Shared with the Python shell until it is gone.
pub fn sites() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("fabric/sites.toml")
}

/// History and usage; the directory may not exist yet.
pub fn state() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("fabric-shell")
}

/// What the user made: notes, presets. Shared with the Python shell.
pub fn data() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("fabric-shell")
}

/// The notes, and iCloud's session beside them. Shared with the Python shell.
pub fn dayline() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("dayline")
}

/// Python with the libraries our scripts need.
pub fn python() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("fabric/.venv/bin/python")
}

/// The Python shell's scripts, run as they are. Not beside the binary: it is installed elsewhere.
pub fn script(name: &str) -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("fabric/scripts").join(name)
}

pub fn runtime() -> PathBuf {
    xdg("XDG_RUNTIME_DIR", ".cache")
}

/// Pictures written by the wallpaper script, one per output.
pub fn wallpaper(output: &str) -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache").join("wallpaper").join(format!("{output}.png"))
}
