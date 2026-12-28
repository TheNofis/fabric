//! Pictures of notifications: read, checked, and shrunk to what a card shows. Slow: never on the runtime.

use crate::icon::{self, Icon};
use base64::{Engine, prelude::BASE64_STANDARD};
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbaImage};
use resvg::{tiny_skia, usvg};
use std::{env, fs, io::Cursor, path::{Path, PathBuf}, sync::Arc};

/// Twice the size on the screen.
const AVATAR: u32 = 80;
const ICON: u32 = 64;
/// As on the screen: fifty of these are kept and saved.
const IMAGE: (u32, u32) = (352, 220);
const LARGEST_SIDE: u32 = 4096;
const LARGEST_FILE: u64 = 32 << 20;
const LARGEST_SVG: u64 = 1 << 20;

/// The picture, and its PNG in base64 for the history file.
#[derive(Debug, Clone)]
pub struct Picture {
    pub icon: Icon,
    pub png: Arc<str>,
}

/// image-data as it came.
#[derive(Debug, Clone)]
pub struct Pixels {
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub bits: i32,
    pub channels: i32,
    pub data: Vec<u8>,
}

impl Pixels {
    /// `None` also for sizes too large to copy.
    pub fn new((width, height, stride, _alpha, bits, channels, data): (i32, i32, i32, bool, i32, i32, &[u8])) -> Option<Self> {
        let side = 1..=LARGEST_SIDE as i32;
        (side.contains(&width) && side.contains(&height) && data.len() <= LARGEST_SIDE.pow(2) as usize * 4)
            .then(|| Self { width, height, stride, bits, channels, data: data.to_vec() })
    }

    fn image(self) -> Option<DynamicImage> {
        let (width, height, stride) = (usize::try_from(self.width).ok()?, usize::try_from(self.height).ok()?, usize::try_from(self.stride).ok()?);
        let channels = usize::try_from(self.channels).ok().filter(|channels| self.bits == 8 && matches!(channels, 3 | 4))?;
        let row = width * channels;
        if stride < row || self.data.len() < stride.checked_mul(height - 1)?.checked_add(row)? {
            return None;
        }
        let pixels = self.data.chunks(stride).take(height).flat_map(|line| line[..row].chunks_exact(channels));
        let pixels = pixels.flat_map(|pixel| [pixel[0], pixel[1], pixel[2], pixel.get(3).copied().unwrap_or(255)]).collect();
        RgbaImage::from_raw(width as u32, height as u32, pixels).map(Into::into)
    }
}

/// What a client says about the looks of its notification.
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub app: String,
    pub desktop: String,
    pub app_icon: String,
    /// image-path: a file or an icon's name.
    pub image_path: String,
    pub pixels: Option<Pixels>,
    /// An <img> in the body.
    pub body: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Looks {
    /// As people know it.
    pub app: String,
    pub icon: Option<Picture>,
    pub avatar: Option<Picture>,
    pub image: Option<Picture>,
}

impl Source {
    pub fn read(self) -> Looks {
        let entry = desktop_entry(&self.desktop).or_else(|| desktop_entry(&self.app));
        let (name, entry_icon) = entry.unwrap_or_default();
        let named = |name: &str, size| load(name, size).or_else(|| file(icon_file(name, size)?, size));
        let avatar = self.pixels.and_then(Pixels::image).or_else(|| named(&self.image_path, AVATAR));
        // some send one picture in both places
        let app_icon = Some(self.app_icon).filter(|icon| avatar.is_none() || *icon != self.image_path).and_then(|icon| named(&icon, ICON));
        let icon = app_icon.or_else(|| named(&entry_icon, ICON)).or_else(|| named(&self.app.to_lowercase(), ICON));
        Looks {
            app: if name.is_empty() { app_name(&self.app) } else { super::text::line(&name, super::APP) },
            icon: icon.and_then(|icon| finish(icon, (ICON, ICON))),
            avatar: avatar.and_then(|avatar| finish(square(avatar), (AVATAR, AVATAR))),
            image: self.body.and_then(|source| finish(load(&source, IMAGE.0)?, IMAGE)),
        }
    }
}

/// "vesktop" is "Vesktop"; notify-send names nothing anyone would recognise.
pub fn app_name(app: &str) -> String {
    let mut rest = app.chars();
    match rest.next() {
        Some(first) if !app.eq_ignore_ascii_case("notify-send") => first.to_uppercase().chain(rest).collect(),
        _ => String::new(),
    }
}

/// Name and Icon of an application by its desktop file id.
fn desktop_entry(id: &str) -> Option<(String, String)> {
    let id = id.strip_suffix(".desktop").unwrap_or(id);
    if id.is_empty() || id.contains('/') {
        return None;
    }
    let home = env::var_os("XDG_DATA_HOME").map_or_else(|| env::home_dir().unwrap_or_default().join(".local/share"), PathBuf::from);
    let system = env::var_os("XDG_DATA_DIRS").filter(|list| !list.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let text = std::iter::once(home).chain(env::split_paths(&system)).find_map(|directory| {
        [id, &id.to_lowercase()].iter().find_map(|id| fs::read_to_string(directory.join(format!("applications/{id}.desktop"))).ok())
    })?;
    let section = text.split("\n[").find_map(|section| section.trim_start_matches('[').strip_prefix("Desktop Entry]"))?;
    let value = |key| section.lines().filter_map(|line| line.split_once('=')).find(|(name, _)| name.trim() == key).map(|(_, value)| value.trim().to_owned());
    Some((value("Name")?, value("Icon").unwrap_or_default()))
}

fn icon_file(name: &str, size: u32) -> Option<PathBuf> {
    match icon::find(name, size)? {
        Icon::Svg(path) | Icon::Raster(path) => Some(path),
        _ => None,
    }
}

/// A path or a file:// address. The rest of the addresses are not ours to fetch.
fn load(source: &str, size: u32) -> Option<DynamicImage> {
    let path = match source.strip_prefix("file://") {
        Some(address) => unescape(&address[address.find('/')?..]),
        None => source.to_owned(),
    };
    path.starts_with('/').then(|| file(path.into(), size))?
}

/// %20 of an address.
fn unescape(address: &str) -> String {
    let (mut bytes, mut rest) = (Vec::new(), address.as_bytes());
    while let [first, tail @ ..] = rest {
        let code = tail.get(..2).filter(|_| *first == b'%').and_then(|hex| u8::from_str_radix(str::from_utf8(hex).ok()?, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn file(path: PathBuf, size: u32) -> Option<DynamicImage> {
    // a pipe would never end
    let length = fs::metadata(&path).ok().filter(fs::Metadata::is_file)?.len();
    if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("svg")) {
        return (length <= LARGEST_SVG).then(|| drawing(&path, size))?;
    }
    (length <= LARGEST_FILE).then(|| decode(ImageReader::open(&path).ok()?))?
}

fn decode<R: std::io::BufRead + std::io::Seek>(reader: ImageReader<R>) -> Option<DynamicImage> {
    let mut reader = reader.with_guessed_format().ok()?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(2 * LARGEST_SIDE), Some(2 * LARGEST_SIDE));
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    reader.decode().ok()
}

/// An SVG whose longer side is `size`.
fn drawing(path: &Path, size: u32) -> Option<DynamicImage> {
    let tree = usvg::Tree::from_data(&fs::read(path).ok()?, &usvg::Options::default()).ok()?;
    let scale = size as f32 / tree.size().width().max(tree.size().height());
    let (width, height) = ((tree.size().width() * scale).round().max(1.0) as u32, (tree.size().height() * scale).round().max(1.0) as u32);
    let mut canvas = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut canvas.as_mut());
    let pixels = canvas.pixels().iter().map(|pixel| pixel.demultiply()).flat_map(|pixel| [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]);
    RgbaImage::from_raw(width, height, pixels.collect()).map(Into::into)
}

fn square(image: DynamicImage) -> DynamicImage {
    let side = image.width().min(image.height());
    image.crop_imm((image.width() - side) / 2, (image.height() - side) / 2, side, side)
}

/// Shrinks, never stretches.
fn finish(image: DynamicImage, (width, height): (u32, u32)) -> Option<Picture> {
    let image = if image.width() > width || image.height() > height { image.thumbnail(width, height) } else { image };
    let image = DynamicImage::from(image.into_rgba8());
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).ok()?;
    Some(Picture { png: BASE64_STANDARD.encode(png.into_inner()).into(), icon: rgba(image) })
}

/// A picture of the history file.
pub fn restore(png: Arc<str>) -> Option<Picture> {
    let image = decode(ImageReader::new(Cursor::new(BASE64_STANDARD.decode(&*png).ok()?)))?;
    Some(Picture { icon: rgba(image), png })
}

fn rgba(image: DynamicImage) -> Icon {
    let image = image.into_rgba8();
    Icon::Rgba { width: image.width(), height: image.height(), pixels: image.into_raw().into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(picture: &Option<Picture>) -> (u32, u32) {
        match picture.as_ref().map(|picture| &picture.icon) {
            Some(Icon::Rgba { width, height, pixels }) => {
                assert_eq!(pixels.len(), (width * height * 4) as usize);
                (*width, *height)
            }
            _ => (0, 0),
        }
    }

    #[test]
    fn raw_pixels() {
        // two rows of 1x RGB with a padded stride, the last one without padding
        let image = Pixels::new((1, 2, 4, false, 8, 3, &[1, 2, 3, 0, 4, 5, 6])).unwrap().image().unwrap().into_rgba8();
        assert_eq!(image.into_raw(), [1, 2, 3, 255, 4, 5, 6, 255]);
        let bad = [(0, 1, 4, 8, 4), (-1, 1, 4, 8, 4), (2, 2, 4, 8, 4), (1, 1, 4, 16, 4), (1, 1, 4, 8, 5), (i32::MAX, i32::MAX, i32::MAX, 8, 4), (1, 4000, i32::MAX, 8, 4)];
        for (width, height, stride, bits, channels) in bad {
            assert!(Pixels::new((width, height, stride, true, bits, channels, &[0; 12])).and_then(Pixels::image).is_none(), "{width}x{height}");
        }
    }

    #[test]
    fn files_and_limits() {
        let directory = env::temp_dir().join(format!("shell-pictures-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = |name: &str| directory.join(name).to_str().unwrap().to_owned();
        RgbaImage::new(1000, 500).save_with_format(path("a b"), ImageFormat::Png).unwrap(); // no extension
        fs::write(path("i.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="5"><rect width="10" height="5" fill="#ff000080"/></svg>"##).unwrap();
        fs::write(path("broken.png"), "no").unwrap();
        let address = format!("file://{}", path("a b").replace(' ', "%20"));
        let looks = Source { app: "no-such-app".into(), app_icon: path("i.svg"), image_path: path("a b"), body: Some(address), ..Source::default() }.read();
        assert_eq!((looks.app.as_str(), size(&looks.icon), size(&looks.avatar), size(&looks.image)), ("No-such-app", (64, 32), (80, 80), (352, 176)));
        let Some(Icon::Rgba { pixels, .. }) = looks.icon.as_ref().map(|icon| &icon.icon) else { panic!() };
        assert_eq!(pixels[..4], [255, 0, 0, 128]);
        assert_eq!(restore(looks.icon.clone().unwrap().png).unwrap().icon, looks.icon.unwrap().icon);

        for source in [path("broken.png"), path("gone.png"), path(""), "/dev/zero".into(), "https://a.b/c.png".into(), "file://".into(), "../x".into()] {
            let looks = Source { image_path: source.clone(), body: Some(source.clone()), ..Source::default() }.read();
            assert!(looks.avatar.is_none() && looks.image.is_none(), "{source}");
        }
        assert!(restore("not base64".into()).is_none());
        assert_eq!((app_name("notify-send"), app_name("")), Default::default());
        assert!(desktop_entry("../applications/x").is_none());
        fs::remove_dir_all(directory).unwrap();
    }
}
