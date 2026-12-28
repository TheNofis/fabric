//! Ready-made pieces. Build views from these, not from raw iced widgets with styles of their own.

mod controls;
mod field;
mod gauges;
mod glide;
mod layout;
mod picture;
mod slider;
mod surface;
mod switch;
mod text;

pub use controls::{Kind, TextField, button, icon_button, segmented, text_field};
pub use field::search_field;
pub use gauges::{columns, graph, meter};
pub use glide::{Glide, glide};
pub use layout::{heading, hint, list_row, note, page_header, scroll, separator};
pub use picture::{Cover, picture};
pub use slider::{Slider, slider};
pub use surface::{anchored, shadowed, block, island, keycap, panel, pill};
pub use switch::switch;
pub use text::{digits, glyph, label, line, line_end};
