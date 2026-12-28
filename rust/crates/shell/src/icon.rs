//! An `Icon` of the core as a widget.

use iced::{Color, Element, widget::{image, svg}};
use shell_core::icon::Icon;
use shell_ui::{Tokens, glyph};
use std::{cell::RefCell, sync::{Arc, Weak}};

/// Pictures take the whole `slot`; a glyph is `size` and centred in it.
pub fn view<'a, M: 'a>(icon: &Icon, size: f32, slot: f32, color: Color, t: &Tokens) -> Element<'a, M> {
    match icon {
        Icon::Glyph(value) => glyph(value, size, slot, color, t),
        Icon::Svg(path) => svg(svg::Handle::from_path(path)).width(slot).height(slot).into(),
        Icon::Raster(path) => image(path).width(slot).height(slot).into(),
        Icon::Rgba { width, height, pixels } => image(handle(*width, *height, pixels)).width(slot).height(slot).into(),
    }
}

/// `from_rgba` makes a new picture each time: without the cache every view would copy and redraw it.
pub fn handle(width: u32, height: u32, pixels: &Arc<[u8]>) -> image::Handle {
    thread_local!(static CACHE: RefCell<Vec<(Weak<[u8]>, image::Handle)>> = const { RefCell::new(Vec::new()) });
    CACHE.with_borrow_mut(|cache| {
        cache.retain(|(pixels, _)| pixels.strong_count() > 0);
        if let Some((_, handle)) = cache.iter().find(|(known, _)| std::ptr::eq(known.as_ptr(), Arc::as_ptr(pixels))) {
            return handle.clone();
        }
        let handle = image::Handle::from_rgba(width, height, pixels.to_vec());
        cache.push((Arc::downgrade(pixels), handle.clone()));
        handle
    })
}
