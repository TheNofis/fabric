//! config.toml: written only by the user, read once at startup. Every key has a default.

use serde::Deserialize;
use std::{io, path::Path};

#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Connector of the main output ("DP-1"): single windows open there. Without it, the leftmost.
    pub primary: Option<String>,
    pub theme: Theme,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub accent: Accent,
    pub glass: Rgb,
    pub bar_opacity: Opacity,
    pub panel_opacity: Opacity,
    pub font: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            accent: Accent::Fixed(Rgb(0xFF, 0xFF, 0xFF)),
            glass: Rgb(0x12, 0x12, 0x15),
            bar_opacity: Opacity(0.42),
            panel_opacity: Opacity(0.42),
            font: "Inter".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub enum Accent {
    /// The hue of the main output's wallpaper.
    Wallpaper,
    Fixed(Rgb),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "f32")]
pub struct Opacity(pub f32);

impl TryFrom<String> for Rgb {
    type Error = String;
    fn try_from(value: String) -> Result<Self, String> {
        value
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .map(|n| Self((n >> 16) as u8, (n >> 8) as u8, n as u8))
            .ok_or_else(|| format!("expected a colour like \"#0A84FF\", got \"{value}\""))
    }
}

impl TryFrom<String> for Accent {
    type Error = String;
    fn try_from(value: String) -> Result<Self, String> {
        if value == "wallpaper" { Ok(Self::Wallpaper) } else { Rgb::try_from(value).map(Self::Fixed) }
    }
}

impl TryFrom<f32> for Opacity {
    type Error = String;
    fn try_from(value: f32) -> Result<Self, String> {
        if (0.0..=1.0).contains(&value) { Ok(Self(value)) } else { Err(format!("expected an opacity from 0 to 1, got {value}")) }
    }
}

/// No file is fine. An error names the line; the caller goes on with the defaults.
pub fn load(path: &Path) -> Result<Config, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_spells_out_the_defaults() {
        let example: Config = toml::from_str(include_str!("../../../config.example.toml")).unwrap();
        assert_eq!(example, Config { primary: Some("DP-1".into()), ..Config::default() });
    }

    #[test]
    fn mistakes_are_named() {
        let error = |text| toml::from_str::<Config>(text).unwrap_err().to_string();
        assert!(error("[theme]\nglas = \"#000000\"").contains("glas"));
        assert!(error("[theme]\naccent = \"blue\"").contains("#0A84FF"));
        assert!(error("[theme]\nglass = \"#12345é\"").contains("expected a colour"));
        assert!(error("[theme]\nbar_opacity = 48").contains("0 to 1"));
    }
}
