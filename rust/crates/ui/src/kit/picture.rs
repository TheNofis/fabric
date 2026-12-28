//! Covers and avatars.

use crate::Element;
use ::image::{DynamicImage, ImageReader, RgbaImage, imageops::FilterType, load_from_memory};
use iced::advanced::image::{Handle, Id, Image, Renderer as _};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Layout, Widget, layout, mouse, renderer};
use iced::{Length, Rectangle, Renderer, Size, Theme};
use std::path::Path;

/// A cover read once: small pixels.
#[derive(Debug, Clone)]
pub struct Cover {
    pub picture: Handle,
}

impl Cover {
    /// Square, for a picture of this size on dense screens too. Reads and decodes the file: not for the interface's thread.
    pub fn load(path: &Path, size: f32) -> Option<Self> {
        let side = (size * 2.0) as u32;
        let small = ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?.resize_to_fill(side, side, FilterType::Triangle).into_rgba8();
        Some(Self { picture: Handle::from_rgba(small.width(), small.height(), small.into_raw()) })
    }
}

/// Cropped to a square with round corners.
pub fn picture<'a, M: 'a>(handle: impl Into<Handle>, size: f32, radius: f32) -> Element<'a, M> {
    Element::new(Picture { handle: handle.into(), size, radius })
}

/// iced's own image has a `border_radius`, but tiny-skia ignores it: the corners are cut out of the pixels here.
struct Picture {
    handle: Handle,
    size: f32,
    radius: f32,
}

/// The cut picture (`None`: it cannot be read), made once for each handle.
#[derive(Default)]
struct Cut(Option<(Id, f32, f32, Option<Handle>)>);

impl Picture {
    fn cut(&self) -> Option<Handle> {
        let full = match &self.handle {
            Handle::Rgba { width, height, pixels, .. } => RgbaImage::from_raw(*width, *height, pixels.to_vec())?.into(),
            Handle::Bytes(_, bytes) => load_from_memory(bytes).ok()?,
            Handle::Path(_, path) => ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?,
        };
        Some(rounded(&full, self.size, self.radius))
    }
}

/// Twice the size: sharp on a dense screen, and an exact half on a plain one.
fn rounded(full: &DynamicImage, size: f32, radius: f32) -> Handle {
    let (side, radius) = ((size * 2.0).round().max(1.0), (radius * 2.0).min(size).max(0.5));
    let mut small = full.resize_to_fill(side as u32, side as u32, FilterType::Triangle).into_rgba8();
    for (x, y, pixel) in small.enumerate_pixels_mut() {
        // from the middle of the corner's circle, 0 along the straight edges
        let beyond = |at: u32| ((at as f32 + 0.5 - side / 2.0).abs() - (side / 2.0 - radius)).max(0.0);
        let covered = (radius + 0.5 - beyond(x).hypot(beyond(y))).clamp(0.0, 1.0);
        pixel.0[3] = (f32::from(pixel.0[3]) * covered) as u8;
    }
    Handle::from_rgba(small.width(), small.height(), small.into_raw())
}

impl<M> Widget<M, Theme, Renderer> for Picture {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Cut>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Cut::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.size.into(), self.size.into())
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, _limits: &layout::Limits) -> layout::Node {
        let Cut(cut) = tree.state.downcast_mut();
        if !cut.as_ref().is_some_and(|(id, size, radius, _)| *id == self.handle.id() && (*size, *radius) == (self.size, self.radius)) {
            *cut = Some((self.handle.id(), self.size, self.radius, self.cut()));
        }
        layout::Node::new(Size::new(self.size, self.size))
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Cut(Some((.., Some(cut)))) = tree.state.downcast_ref() {
            renderer.draw_image(Image::new(cut.clone()), layout.bounds(), *viewport);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_cut_and_the_middle_is_whole() {
        let full = RgbaImage::from_pixel(300, 200, ::image::Rgba([200, 100, 50, 255])).into();
        let alpha = |radius: f32| {
            let Handle::Rgba { width: 80, height: 80, pixels, .. } = rounded(&full, 40.0, radius) else { panic!("not twice the size") };
            move |x: usize, y: usize| pixels[(y * 80 + x) * 4 + 3]
        };
        let card = alpha(8.0);
        assert_eq!([card(0, 0), card(79, 0), card(0, 79), card(79, 79)], [0; 4]);
        assert_eq!([card(40, 40), card(40, 0), card(0, 40), card(79, 40), card(16, 0)], [255; 5]);
        assert_eq!(alpha(0.0)(0, 0), 255);
        let avatar = alpha(999.0);
        assert_eq!([avatar(5, 5), avatar(40, 40)], [0, 255]);
    }
}
