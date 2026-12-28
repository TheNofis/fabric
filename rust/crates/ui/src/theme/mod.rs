//! Tokens: the only place colours, radii, sizes and durations are defined (../../../../DESIGN.md).

pub mod accent;

use iced::{Color, Font, color};
use std::time::Duration;

/// The corners of a panel, and of the blocks inside its padding.
pub const PANEL: f32 = 18.0;
pub const BLOCK: f32 = 12.0;
/// Buttons, fields, rows, slots of the bar.
pub const CONTROL: f32 = 8.0;
pub const BAR_HEIGHT: f32 = 48.0;
/// Every state change: decelerating, cubic-bezier(0.32, 0.72, 0, 1).
pub const MOTION: Duration = Duration::from_millis(220);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub font: Font,
    /// Nerd Font glyphs, each as wide as its drawing.
    pub icons: Font,
    pub mono: Font,
    /// Inter drawn for large sizes: the desktop clock.
    pub display: Font,
    /// The bar's islands.
    pub bar: Color,
    /// Panels, tooltips.
    pub surface: Color,
    /// Text on `accent_fill`, `critical_fill` and `info`, icons on `accent`.
    pub ink: Color,
    pub fg: Color,
    pub muted: Color,
    pub hint: Color,
    pub faint: Color,
    pub icon: Color,
    /// The ring, and an icon that is on.
    pub focus: Color,
    /// How much: meters, sliders, graphs. Discs under an icon.
    pub accent: Color,
    pub accent_text: Color,
    /// Fills under text in `ink`, 4.5:1 or better.
    pub accent_fill: Color,
    pub accent_fill_hover: Color,
    pub accent_fill_active: Color,
    pub critical: Color,
    pub critical_fill: Color,
    pub warning: Color,
    pub info: Color,
    pub card: Color,
    pub card_hover: Color,
    pub card_border: Color,
    pub selected: Color,
    pub hover: Color,
    pub pressed: Color,
    pub track: Color,
    /// The hairline around a panel.
    pub rim: Color,
}

/// Text sizes. Hierarchy comes from weight and colour first, from size second.
pub mod size {
    /// The amount its card is about.
    pub const AMOUNT: f32 = 32.0;
    pub const TITLE: f32 = 15.0;
    pub const BODY: f32 = 13.0;
    pub const SMALL: f32 = 12.0;
}

impl Tokens {
    pub fn new(font: Font, glass: Color, bar_opacity: f32, panel_opacity: f32) -> Self {
        let white = Color::WHITE;
        Self {
            font,
            icons: Font::with_name("JetBrainsMono Nerd Font Propo"),
            mono: Font::with_name("JetBrainsMono Nerd Font"),
            display: Font::with_name("Inter Display"),
            bar: glass.scale_alpha(bar_opacity),
            surface: glass.scale_alpha(panel_opacity),
            ink: white,
            fg: color!(0xF1F1F3),
            muted: color!(0xB9BCC3),
            hint: color!(0xA9ACB4),
            faint: color!(0xA9ACB4),
            icon: color!(0xD0D2D7),
            focus: color!(0x639EFB),
            accent: color!(0x3F86F7),
            accent_text: color!(0x84B3FC),
            accent_fill: color!(0x1B6AE8),
            accent_fill_hover: color!(0x2571E9),
            accent_fill_active: color!(0x145BCC),
            critical: color!(0xFF8A80),
            critical_fill: color!(0xD5333A),
            warning: color!(0xFFB454),
            info: color!(0x1B6AE8),
            card: white.scale_alpha(0.05),
            card_hover: white.scale_alpha(0.09),
            card_border: white.scale_alpha(0.09),
            selected: white.scale_alpha(0.09),
            hover: white.scale_alpha(0.08),
            pressed: white.scale_alpha(0.03),
            track: white.scale_alpha(0.12),
            rim: white.scale_alpha(0.10),
        }
    }
    /// For what stands on `accent_fill`.
    pub fn on_color(self) -> Self {
        let ink = |share| self.ink.scale_alpha(share);
        Self {
            fg: self.ink, muted: ink(0.94), hint: ink(0.94), faint: ink(0.94), icon: self.ink, focus: self.ink, accent_text: self.ink, critical: self.ink, warning: self.ink,
            card: ink(0.10), card_hover: ink(0.16), card_border: ink(0.20), hover: ink(0.14), pressed: ink(0.06), track: ink(0.24), ..self
        }
    }
}
