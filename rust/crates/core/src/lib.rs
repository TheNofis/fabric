//! The system and the data: services, config, stored files. Knows nothing about iced.

pub mod config;
pub mod icon;
pub mod launcher;
pub mod paths;
pub mod process;
pub mod service;
pub mod services;
pub mod store;

pub use services::{Services, Update, World};
