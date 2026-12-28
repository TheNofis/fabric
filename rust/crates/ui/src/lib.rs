//! The UI kit and the theme. Takes plain values and messages, knows nothing about services.

pub mod focus;
pub mod kit;
mod motion;
pub mod pressable;
pub mod theme;

pub use kit::*;
pub use pressable::{Pressable, pressable};
pub use theme::Tokens;

pub type Element<'a, Message> = iced::Element<'a, Message>;
