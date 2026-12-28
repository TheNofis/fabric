//! A feature on a bench: the mock world, its commands, and its picture without a window.

use crate::{feature::Cx, surfaces::Open};
use iced::{Color, Element, Length, Size, widget::container};
use shell_core::{Services, World, services::outputs::Output};
use shell_ui::Tokens;

pub struct Bench {
    pub world: World,
    pub services: Services,
    pub tokens: Tokens,
    pub open: Open,
    pub output: Output,
}

/// The mock world on a 1920x1080 output, in the shell's own colours.
pub fn bench() -> Bench {
    let glass = Color { r: 0.114, g: 0.118, b: 0.129, a: 1.0 };
    let tokens = Tokens::new(iced::Font::with_name("Inter"), glass, 1.0, 1.0);
    Bench {
        world: World::mock(), services: Services::mock(), tokens,
        open: Open::default(), output: Output { name: "DP-1".into(), width: 1920, height: 1080 },
    }
}

impl Bench {
    pub fn cx(&self) -> Cx<'_> {
        Cx { world: &self.world, services: &self.services, tokens: &self.tokens, open: &self.open, output: &self.output }
    }
}

/// Draws a view to `$SHOTS/<name>.png` at twice its size, over a dark wallpaper; does nothing without `SHOTS`.
/// For looking at, not for comparing: call it from a test named `shots`.
pub fn shot<'a, M: Clone + 'a>(name: &str, size: (f32, f32), view: impl Into<Element<'a, M>>) {
    let Some(directory) = std::env::var_os("SHOTS") else { return };
    let view = container(view).padding(16).width(Length::Fill).height(Length::Fill);
    let settings = iced::Settings { default_font: iced::Font::with_name("Inter"), ..iced::Settings::default() };
    let mut ui = iced_test::Simulator::with_size(settings, Size::new(size.0, size.1), view);
    let path = std::path::Path::new(&directory).join(name);
    for old in std::fs::read_dir(&directory).into_iter().flatten().flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with(&format!("{name}-"))) {
        let _ = std::fs::remove_file(old.path()); // matches_image compares with an existing one
    }
    // nothing behind it, as on a surface
    let bare = iced::Theme::custom("bare", iced::theme::Palette { background: Color::TRANSPARENT, ..iced::theme::Palette::DARK });
    ui.snapshot(&bare).and_then(|snapshot| snapshot.matches_image(path)).expect("draw");
}

mod tests {
    use super::*;
    use crate::feature::Feature;

    /// SHOTS=/some/dir cargo test -p fabric-shell shots
    #[test]
    fn shots() {
        let bench = bench();
        shot("bar", (1920.0, 80.0), crate::features::bar::Bar.view(bench.cx()));
        shot("launcher", (560.0, 200.0), crate::features::launcher::Launcher::default().view(bench.cx()));
    }
}
