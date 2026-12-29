//! One accent hue from the wallpaper, every tone placed by relative luminance (port of shared/accent.py from the `python` branch).

use super::Tokens;
use iced::Color;
use image::RgbImage;
use std::path::Path;

const BINS: usize = 36;
/// Red to amber mean trouble (`critical`, `warning`): a warm picture gives the nearest hue that can't be taken for them.
const ROSE: f32 = 326.0 / 360.0;
const OLIVE: f32 = 82.0 / 360.0;

/// Saturation and relative luminance.
type Tone = (f32, f32);
const ACCENT: Tone = (0.92, 0.25);
const ACCENT_TEXT: Tone = (0.95, 0.44);
const FOCUS: Tone = (0.95, 0.34);
/// White on them keeps 4.5:1.
const FILL: Tone = (0.82, 0.165);
const FILL_HOVER: Tone = (0.82, 0.18);
const FILL_ACTIVE: Tone = (0.82, 0.12);

/// The picture's most present hue (0 to 1), kept clear of the warning colours. `None`: grey, or not a picture.
/// Reads and decodes the whole file: not for the UI thread.
pub fn hue_of(picture: &Path) -> Option<f32> {
    main_hue(thumbnail(picture, 64, 36)?.pixels().map(|pixel| pixel.0.map(|c| f32::from(c) / 255.0)))
}

/// The hue of a configured colour, with the same guard. `None`: grey.
pub fn hue(color: Color) -> Option<f32> {
    let (hue, chroma) = hue_and_chroma([color.r, color.g, color.b]);
    (chroma > 0.01).then(|| clear_of_warnings(hue))
}

impl Tokens {
    pub fn with_hue(self, hue: f32) -> Self {
        let tone = |(saturation, luminance)| tone(hue, saturation, luminance);
        let focus = tone(FOCUS);
        Self {
            ink: Color::WHITE,
            accent: tone(ACCENT),
            accent_text: tone(ACCENT_TEXT),
            focus,
            accent_fill: tone(FILL),
            accent_fill_hover: tone(FILL_HOVER),
            accent_fill_active: tone(FILL_ACTIVE),
            ..self
        }
    }
}

/// By content: the wallpaper script names everything .png. The full picture is freed here.
fn thumbnail(picture: &Path, width: u32, height: u32) -> Option<RgbImage> {
    let reader = image::ImageReader::open(picture).ok()?.with_guessed_format().ok()?;
    Some(reader.decode().ok()?.thumbnail_exact(width, height).into_rgb8())
}

fn main_hue(pixels: impl Iterator<Item = [f32; 3]>) -> Option<f32> {
    let (mut weights, mut count) = ([0.0; BINS], 0);
    for pixel in pixels {
        let (hue, chroma) = hue_and_chroma(pixel);
        weights[(hue * BINS as f32) as usize % BINS] += chroma;
        count += 1;
    }
    let (best, weight) = weights.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    (*weight > 0.01 * count as f32).then(|| clear_of_warnings((best as f32 + 0.5) / BINS as f32))
}

fn clear_of_warnings(hue: f32) -> f32 {
    if !(22.0 / 360.0..=ROSE).contains(&hue) { ROSE } else { hue.max(OLIVE) }
}

fn hue_and_chroma([r, g, b]: [f32; 3]) -> (f32, f32) {
    let max = r.max(g).max(b);
    let chroma = max - r.min(g).min(b);
    let sixth = match max {
        _ if chroma == 0.0 => 0.0,
        _ if max == r => (g - b) / chroma,
        _ if max == g => 2.0 + (b - r) / chroma,
        _ => 4.0 + (r - g) / chroma,
    };
    ((sixth / 6.0).rem_euclid(1.0), chroma)
}

/// The colour of this hue with the given relative luminance.
fn tone(hue: f32, saturation: f32, luminance: f32) -> Color {
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..12 {
        let middle = (low + high) / 2.0;
        if hsl(hue, saturation, middle).relative_luminance() < luminance { low = middle } else { high = middle }
    }
    hsl(hue, saturation, low)
}

fn hsl(hue: f32, saturation: f32, lightness: f32) -> Color {
    let reach = saturation * lightness.min(1.0 - lightness);
    let channel = |shift: f32| {
        let k = (shift + hue * 12.0) % 12.0;
        lightness - reach * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    Color::from_rgb(channel(0.0), channel(8.0), channel(4.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colour of a hue at 0.8 saturation and 0.8 value.
    fn vivid(degrees: usize) -> Color {
        hsl(degrees as f32 / 360.0, 2.0 / 3.0, 0.48)
    }

    #[test]
    fn ink_reads_on_every_fill() {
        let base = Tokens::new(iced::Font::DEFAULT, Color::BLACK, 0.5, 0.7);
        for step in 0..=360 {
            let t = base.with_hue(step as f32 / 360.0);
            for fill in [t.accent_fill, t.accent_fill_hover, t.accent_fill_active, t.critical_fill] {
                assert!(t.ink.relative_contrast(fill) >= 4.5, "{step} degrees");
            }
            assert!(t.ink.relative_contrast(t.accent) >= 3.0, "an icon on a disc, {step} degrees");
        }
        assert!(base.ink.relative_contrast(base.accent_fill) >= 4.5);
    }

    #[test]
    fn grey_has_no_hue() {
        assert_eq!(main_hue([[0.5; 3]; 10].into_iter()), None);
        assert_eq!(hue(Color::from_rgb(0.5, 0.5, 0.5)), None);
    }

    #[test]
    fn no_picture_turns_the_accent_into_a_warning() {
        for degrees in 0..360 {
            let color = vivid(degrees);
            for hue in [main_hue([[color.r, color.g, color.b]].into_iter()), hue(color)] {
                assert!((OLIVE..=ROSE).contains(&hue.unwrap()), "{degrees}");
            }
        }
    }

    #[test]
    fn a_blue_picture_stays_blue() {
        assert!((0.55..0.65).contains(&main_hue([[0.1, 0.3, 0.6]].into_iter()).unwrap()));
        assert!((0.55..0.65).contains(&hue(Color::from_rgb(0.1, 0.3, 0.6)).unwrap()));
    }

    #[test]
    fn pictures_are_known_by_content_not_by_name() {
        let path = std::env::temp_dir().join(format!("shell-ui-accent-{}.png", std::process::id()));
        for format in [image::ImageFormat::Png, image::ImageFormat::Jpeg] {
            image::RgbImage::from_pixel(200, 100, image::Rgb([26, 77, 153])).save_with_format(&path, format).unwrap();
            assert!((0.55..0.65).contains(&hue_of(&path).unwrap()), "{format:?}");
        }
        std::fs::write(&path, "not a picture").unwrap();
        assert_eq!(hue_of(&path), None);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(hue_of(&path), None);
    }
}
