//! The kit through its public face: messages, places and one picture of every piece.

use iced::{Color, Element, Event, Font, Length, Point, Rectangle, font::Weight, keyboard::key::Named, mouse};
use iced::widget::{column, container, mouse_area, row, space, stack, text};
use iced_test::{Simulator, simulator, simulator::click};
use iced::{Renderer, Size, Theme, advanced::widget::{Id, Operation, operation::Focusable}, time::{Duration, Instant}, window};
use iced_test::runtime::{UserInterface, user_interface::Cache};
use shell_ui::{
    Kind, Tokens, anchored, button, columns, digits, glide, glyph, graph, heading, hint, icon_button, island, keycap, label, line, list_row, meter,
    note, page_header, panel, picture as cover, pill, pressable, pressable::Look, scroll as list, search_field, segmented, separator, slider, switch,
    text_field,
};

fn tokens() -> Tokens {
    Tokens::new(Font::with_name("Inter"), Color::from_rgb8(0x19, 0x1A, 0x24), 0.48, 0.69)
}

fn messages<M>(ui: Simulator<'_, M>) -> Vec<M> {
    ui.into_messages().collect()
}

fn scroll(delta: mouse::ScrollDelta) -> [Event; 1] {
    [Event::Mouse(mouse::Event::WheelScrolled { delta })]
}

#[test]
fn enter_and_space_press_only_the_focused_one() {
    let t = tokens();
    let button = |name: &'static str, message: u8| pressable(name, Look::quiet(&t, 8.0), &t).on_press(message);
    let mut ui = simulator(column![button("a", 1), button("b", 2), button("c", 3).skip_focus()]);
    ui.tap_key(Named::Enter);
    ui.click("b").unwrap();
    ui.tap_key(Named::Enter);
    ui.tap_key(Named::Space);
    ui.tap_key(Named::ArrowDown);
    ui.click("c").unwrap();
    ui.tap_key(Named::Enter); // the click took the focus away and gave it to nobody
    assert_eq!(messages(ui), [2, 2, 2, 3]);
}

#[test]
fn the_message_gets_the_bounds() {
    let t = tokens();
    let button = pressable(space().width(30).height(20), Look::quiet(&t, 8.0), &t).padding([5, 10]).on_press_at(|bounds| bounds).on_right_at(|bounds| bounds);
    let mut ui = simulator(row![space().width(100), button]);
    ui.point_at(Point::new(101.0, 1.0));
    ui.simulate(click());
    ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))]);
    let bounds = Rectangle { x: 100.0, y: 0.0, width: 50.0, height: 30.0 };
    assert_eq!(messages(ui), [bounds, bounds]);
}

#[test]
fn the_inner_control_wins_and_a_scrolling_parent_lets_it_work() {
    let t = tokens();
    let look = Look::quiet(&t, 8.0);
    let inner = pressable("x", look, &t).on_press("inner").on_hover("inner hover");
    let middle = pressable(row![text("row"), inner], look, &t).on_press("outer").on_middle("middle");
    let mut ui = simulator(pressable(middle, look, &t).on_scroll(|up| if up { "up" } else { "down" }).skip_focus());
    ui.click("x").unwrap();
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: Point::ORIGIN })]);
    ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle))]);
    ui.simulate(scroll(mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 }));
    ui.click("row").unwrap();
    assert_eq!(messages(ui), ["inner", "middle", "down", "outer"]);

    let inner = pressable("x", look, &t).on_press("inner").on_hover("inner hover");
    let mut ui = simulator(pressable(inner, look, &t).on_scroll(|_| "scroll"));
    let place = ui.find("x").unwrap().bounds().center();
    ui.point_at(place);
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: place })]);
    assert_eq!(messages(ui), ["inner hover"]);
}

#[test]
fn touchpad_pixels_add_up_to_notches() {
    use mouse::ScrollDelta::{Lines, Pixels};
    let t = tokens();
    let mut ui = simulator(pressable(space().width(40).height(40), Look::quiet(&t, 8.0), &t).on_scroll(|up| up));
    let mut turn = |delta| ui.simulate(scroll(delta))[0];
    use iced::event::Status::{Captured, Ignored};
    assert_eq!(turn(Pixels { x: 0.0, y: 90.0 }), Ignored, "the pointer is elsewhere");
    ui.point_at(Point::new(5.0, 5.0));
    let mut turn = |delta| ui.simulate(scroll(delta))[0];
    assert_eq!(turn(Pixels { x: 0.0, y: 25.0 }), Captured);
    turn(Pixels { x: 0.0, y: 25.0 }); // 50: one up, 10 left
    turn(Pixels { x: 0.0, y: -35.0 }); // the other way starts anew
    turn(Pixels { x: 0.0, y: -10.0 }); // 45: one down
    assert_eq!(turn(Pixels { x: 30.0, y: 0.0 }), Ignored, "sideways is not ours");
    turn(Pixels { x: 0.0, y: 85.0 }); // two up
    // a wheel: a notch, then the same turn in pixels
    for _ in 0..4 {
        turn(Lines { x: 0.0, y: -1.0 });
        turn(Pixels { x: 0.0, y: -15.0 });
    }
    assert_eq!(messages(ui), [true, false, true, true, false, false, false, false]);

    let mut ui = simulator(pressable(space().width(40).height(40), Look::quiet(&t, 8.0), &t).on_press(()));
    ui.point_at(Point::new(5.0, 5.0));
    assert_eq!(ui.simulate(scroll(Lines { x: 0.0, y: 1.0 })), [Ignored], "nobody asked for it: a list below may scroll");
}

#[test]
fn anchored_stays_on_the_screen_and_lets_clicks_through() {
    // the simulator's window is 1024x768
    let place = |at: Point, height: f32| {
        let content = container(space().width(300).height(height)).id("panel");
        let outside = mouse_area(space().width(Length::Fill).height(Length::Fill)).on_press("outside");
        let mut ui = simulator(stack![outside, anchored(iced::widget::opaque(content), at, 40.0)]);
        let bounds = ui.find(iced_test::selector::id("panel")).unwrap().bounds();
        ui.point_at(bounds.center());
        ui.simulate(click());
        ui.point_at(Point::new(bounds.x - 5.0, bounds.y + 5.0));
        ui.simulate(click());
        ui.point_at(Point::new(bounds.x + 5.0, bounds.y + bounds.height + 5.0));
        ui.simulate(click());
        assert_eq!(messages(ui), ["outside", "outside"]);
        bounds
    };
    assert_eq!(place(Point::new(200.0, 30.0), 100.0), Rectangle { x: 200.0, y: 30.0, width: 300.0, height: 100.0 });
    assert_eq!(place(Point::new(900.0, 30.0), 100.0).x, 1024.0 - 40.0 - 300.0);
    assert_eq!(place(Point::new(200.0, 30.0), 5000.0).height, 768.0 - 30.0 - 40.0);
}

#[test]
fn a_line_fills_its_place_and_keeps_its_whole_text() {
    let t = tokens();
    let title = "A title much longer than the place it was given";
    let mut ui: Simulator<'_, ()> = simulator(container(row![line(title, 13.0, Weight::Normal, t.fg, &t), "end"]).width(120));
    let bounds = ui.find(title).unwrap().bounds();
    let end = ui.find("end").unwrap().bounds();
    assert_eq!((bounds.width, end.x + end.width), (end.x, 120.0));
}

#[test]
fn the_wheel_over_a_slider_does_not_scroll_its_list() {
    let t = tokens();
    let rows = column![slider(0.5, |value| (value * 100.0).round() as u8, &t), label("below", 13.0, Weight::Normal, t.fg, &t), space().height(400)];
    let mut ui = simulator(container(list(rows, 100.0, &t)).width(200));
    let shown = |ui: &mut Simulator<'_, u8>| ui.find("below").unwrap().visible_bounds().map(|bounds| bounds.y);
    let start = shown(&mut ui);
    let wheel = [mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 }, mouse::ScrollDelta::Pixels { x: 0.0, y: -15.0 }];
    ui.point_at(Point::new(50.0, 16.0));
    ui.simulate(wheel.map(|delta| Event::Mouse(mouse::Event::WheelScrolled { delta })));
    assert_eq!(shown(&mut ui), start);
    ui.point_at(Point::new(50.0, 80.0));
    ui.simulate(scroll(wheel[1]));
    assert_ne!(shown(&mut ui), start, "beside the slider the list scrolls");
    assert_eq!(messages(ui), [45]);
}

#[test]
fn a_scrollbar_takes_room_only_when_it_is_needed() {
    let t = tokens();
    let width = |height: f32| {
        let mut ui: Simulator<'_, ()> = simulator(container(list(container(space().width(Length::Fill).height(height)).id("rows"), 100.0, &t)).width(200));
        ui.find(iced_test::selector::id("rows")).unwrap().bounds().width
    };
    assert_eq!((width(100.0), width(101.0)), (200.0, 188.0));
}

#[test]
fn a_disabled_control_is_silent() {
    let t = tokens();
    let mut ui = simulator(column![switch(true, None, &t), switch(false, Some(1), &t), button("off", Kind::Primary, &t), button("on", Kind::Primary, &t).on_press(2)]);
    for y in [16.0, 33.0] { // the whole 32 px are the target
        ui.point_at(Point::new(10.0, y));
        ui.simulate(click());
        ui.tap_key(Named::Space);
    }
    ui.click("off").unwrap();
    ui.click("on").unwrap();
    assert_eq!(messages(ui), [1, 1, 2]);
}

/// How a piece is looked at.
#[derive(Clone, Copy, PartialEq)]
enum Pose {
    Rest,
    /// The pointer rests on it long enough for a hint.
    Hover,
    Press,
    /// Tab came to it.
    Focus,
}

struct FocusAll;

impl Operation for FocusAll {
    fn traverse(&mut self, walk: &mut dyn FnMut(&mut dyn Operation)) {
        walk(self);
    }
    fn focusable(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
        state.focus();
    }
}

/// One frame, twice its size, with every animation over.
fn shoot(element: Element<'_, u8>, size: Size, pose: Pose, at: Point) -> image::RgbaImage {
    let mut renderer = Renderer::new(Font::with_name("Inter"), 16.into());
    let wallpaper = iced::gradient::Linear::new(iced::Radians(2.6)).add_stop(0.0, Color::from_rgb8(0x29, 0x1D, 0x4D)).add_stop(1.0, Color::from_rgb8(0x5B, 0x33, 0x47));
    let glass = container(element).padding(10).width(Length::Fill).height(Length::Fill).style(|_| container::background(tokens().surface));
    let page: Element<'_, u8> = container(glass).width(Length::Fill).height(Length::Fill).style(move |_| container::background(wallpaper)).into();
    let mut ui: UserInterface<'_, u8, Theme, Renderer> = UserInterface::build(page, size, Cache::default(), &mut renderer);
    let cursor = if matches!(pose, Pose::Hover | Pose::Press) { mouse::Cursor::Available(at) } else { mouse::Cursor::Unavailable };
    if pose == Pose::Focus {
        ui.operate(&renderer, &mut FocusAll);
    }
    let mut messages = Vec::new();
    let mut send = |event| { ui.update(&[event], cursor, &mut renderer, &mut iced::advanced::clipboard::Null, &mut messages); };
    let now = Instant::now();
    send(Event::Mouse(mouse::Event::CursorMoved { position: at }));
    if pose == Pose::Press {
        send(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
    }
    send(Event::Window(window::Event::RedrawRequested(now)));
    if pose == Pose::Hover {
        std::thread::sleep(Duration::from_millis(520)); // a hint looks at the real clock
    }
    send(Event::Window(window::Event::RedrawRequested(now + Duration::from_millis(400))));
    ui.draw(&mut renderer, &Theme::Dark, &iced::advanced::renderer::Style { text_color: Color::WHITE }, cursor);
    let physical = Size::new(size.width as u32 * 2, size.height as u32 * 2);
    let pixels = iced::advanced::renderer::Headless::screenshot(&mut renderer, physical, 2.0, Color::BLACK);
    image::RgbaImage::from_raw(physical.width, physical.height, pixels).unwrap()
}

#[test]
fn full_and_empty_draw_right_and_pictures_are_round() {
    let t = tokens();
    let shot = |piece: Element<'static, u8>| shoot(piece, Size::new(120.0, 60.0), Pose::Rest, Point::ORIGIN); // the piece starts at 10, 10
    let bright = |shot: &image::RgbaImage, x: u32, y: u32| shot.get_pixel(x * 2, y * 2).0[0] > 200;
    for (value, left, right) in [(-1.0, false, false), (0.0, false, false), (0.5, true, false), (1.0, true, true), (7.0, true, true)] {
        let bar = shot(meter(value, Color::WHITE, None, &t));
        assert_eq!((bright(&bar, 13, 13), bright(&bar, 106, 13)), (left, right), "{value}");
    }
    let white = iced::widget::image::Handle::from_rgba(50, 30, vec![255; 50 * 30 * 4]);
    let avatar = shot(cover(white, 40.0, 20.0));
    assert_eq!([(11, 11), (48, 48), (30, 30), (30, 11)].map(|(x, y)| bright(&avatar, x, y)), [false, false, true, true]);
}

/// One piece per row; at rest, hovered, pressed and focused side by side.
/// KIT_PNG=/some/dir/kit.png cargo test -p shell-ui --test kit -- --ignored states
#[test]
#[ignore = "pictures to look at"]
fn states() {
    type Piece = fn(&Tokens) -> Element<'static, u8>;
    let path = std::path::PathBuf::from(std::env::var("KIT_PNG").expect("KIT_PNG: where to put the pictures"));
    let t = tokens().with_hue(0.72);
    let sheet = |name: &str, cell: Size, at: Point, pieces: &[Piece]| {
        let (width, height) = (cell.width as u32 * 2, cell.height as u32 * 2);
        let mut sheet = image::RgbaImage::new(width * 4, height * pieces.len() as u32);
        for (row, piece) in pieces.iter().enumerate() {
            for (column, pose) in [Pose::Rest, Pose::Hover, Pose::Press, Pose::Focus].into_iter().enumerate() {
                let shot = shoot(piece(&t), cell, pose, at);
                image::imageops::replace(&mut sheet, &shot, i64::from(width) * column as i64, i64::from(height) * row as i64);
            }
        }
        sheet.save(path.with_file_name(format!("kit-{name}.png"))).unwrap();
    };
    sheet("controls", Size::new(150.0, 52.0), Point::new(26.0, 26.0), &[
        |t| button("Connect", Kind::Primary, t).on_press(0).into(),
        |t| button("Connecting…", Kind::Primary, t).into(),
        |t| button("Cancel", Kind::Plain, t).on_press(0).into(),
        |t| button("Cancel", Kind::Plain, t).into(),
        |t| button("Forget Studio?", Kind::Danger, t).on_press(0).into(),
        |t| button("Show all", Kind::Quiet, t).on_press(0).into(),
        |t| row![icon_button("󰕾", false, t).on_press(0), icon_button("󰂛", true, t).on_press(0), icon_button("󰖩", false, t), icon_button("󰖩", true, t)].spacing(8).into(),
        |t| row![icon_button("󰂛", true, t).on_press(0), icon_button("󰕾", false, t).on_press(0)].spacing(8).into(),
        |t| row![switch(true, Some(0), t), switch(true, None, t)].spacing(16).into(),
        |t| row![switch(false, Some(0), t), switch(false, None, t)].spacing(16).into(),
        |t| slider(0.0, |_| 0, t).into(),
        |t| slider(0.45, |_| 0, t).mark(0.67).into(),
        |t| slider(1.0, |_| 0, t).mark(0.67).fill(t.warning).into(),
        |t| slider(0.45, |_| 0, t).fill(t.faint).into(),
        |t| segmented(&["2.4", "5", "Auto"], 0, |_| 0, t),
        |t| segmented(&["2.4", "5", "Auto"], 2, |_| 0, t),
        |t| text_field("Password", "", "a", |_| 0, t).into(),
        |t| text_field("Password", "secret", "b", |_| 0, t).secure().invalid(true).into(),
    ]);
    sheet("rows", Size::new(300.0, 236.0), Point::new(60.0, 90.0), &[
        |t| {
            let icon = |icon| glyph(icon, 18.0, 20.0, t.icon, t);
            column![
                page_header("Bluetooth", Some(0), Some(switch(true, Some(0), t)), t),
                heading("Devices", None, t),
                list_row(icon("󰋋"), "Studio headphones", Some("Connected, 82%".into()), Some(icon_button("󰅖", false, t).on_press(0).into()), true, t).on_press(0),
                list_row(icon("󰌌"), "A keyboard with a very long name indeed", None, None, false, t).on_press(0),
                separator(t),
                note("Could not connect. Bring the device closer and try again.", t.critical, t),
            ].spacing(2).into()
        },
        |t| {
            let row_of = |index: usize| list_row(glyph("󰖩", 18.0, 20.0, t.icon, t), format!("Network {index}"), None, None, index == 0, t).on_press(0).into();
            list(iced::widget::Column::with_children((0..9).map(row_of)).spacing(2), 200.0, t)
        },
    ]);
    sheet("hints", Size::new(200.0, 120.0), Point::new(26.0, 46.0), &[
        |t| {
            let tip = |words: &str| hint(icon_button("󰕾", false, t).on_press(0), words, t);
            column![space().height(20), row![tip("Mute the output"), space().width(Length::Fill), tip("Elsewhere")], line("The text of the panel under the hint, and more of it", 13.0, Weight::Normal, t.fg, t)].into()
        },
    ]);
    sheet("gauges", Size::new(300.0, 230.0), Point::new(-1.0, -1.0), &[
        |t| {
            let wave = |count: usize| (0..count).map(|i| 0.45 + 0.4 * (i as f32 * 0.37).sin() * (i as f32 * 0.11).cos()).collect::<Vec<_>>();
            column![
                meter(0.0, t.focus, None, t), meter(0.01, t.focus, Some(0.0), t), meter(0.6, t.focus, Some(0.45), t), meter(0.6, t.warning, Some(0.8), t), meter(1.0, t.critical_fill, Some(1.0), t),
                graph(wave(60), 60, 48.0, t.focus, t), row![graph(wave(20), 60, 30.0, t.focus, t), graph(vec![], 60, 30.0, t.focus, t), graph(vec![0.0, 1.0, 0.0, 1.0, f32::NAN], 5, 30.0, t.warning, t)].spacing(12),
                row![columns((0..8).map(|i| i as f32 / 7.0).collect(), 28.0, t.focus, t), columns(wave(32), 28.0, t.focus, t)].spacing(12),
            ].spacing(9).into()
        },
    ]);
}

/// KIT_PNG=/some/dir/kit.png cargo test -p shell-ui --test kit -- --ignored picture
#[test]
#[ignore = "a picture to look at"]
fn picture() {
    let path = std::path::PathBuf::from(std::env::var("KIT_PNG").expect("KIT_PNG: where to put the picture"));
    let t = tokens();
    let sheet = |t: &Tokens, selected: usize| -> Element<'static, u8> {
        let quiet = Look::quiet(t, 16.0);
        let cell = |name: &'static str, width: f32, color| container(label(name, 13.0, Weight::Medium, color, t)).center_x(width).center_y(32);
        let stat = |icon: &'static str, value: &'static str| row![glyph(icon, 18.0, 20.0, t.icon, t), digits(value, 13.0, Weight::Medium, t.fg, t)].spacing(7).align_y(iced::Alignment::Center);
        let spaces = (0..7).map(|i| pressable(cell(["1", "2", "3", "4", "5", "6", "7"][i], 42.0, t.fg), if i == 5 { Look { rest: t.critical_fill, ..quiet } } else { quiet }, t).on_press(0).into()).collect();
        let bar = row![
            island(row![stat("󰔏", "57°"), stat("󰓅", "37%"), stat("󰍛", "10.2G"), digits("Thu 01 Oct", 13.0, Weight::Medium, t.muted, t), digits("10:30", 13.0, Weight::Semibold, t.fg, t)].spacing(18).align_y(iced::Alignment::Center), 20.0, t),
            island(glide(spaces, Some(selected), t.focus, 16.0).spacing(2.0), 5.0, t),
            island(row![glyph("󰌌", 18.0, 20.0, t.icon, t), label("RU", 13.0, Weight::Medium, t.fg, t), pill(label("CAPS", 11.0, Weight::Bold, t.ink, t), t.accent_fill), stat("󰂁", "82%"), glyph("󰖩", 18.0, 20.0, t.icon, t), glyph("󰕾", 18.0, 20.0, t.icon, t)].spacing(10).align_y(iced::Alignment::Center), 20.0, t),
        ].spacing(20);
        let search = |hint, value: &'static str, t: &Tokens| row![glyph("󰍉", 22.0, 28.0, t.focus, t), search_field(hint, value, "field".into(), |_| 0, 0, t)].spacing(10).align_y(iced::Alignment::Center);
        let key = |key: &'static str, name: &'static str| row![keycap(text(key).size(12).font(t.mono), t), label(name, 13.0, Weight::Normal, t.muted, t)].spacing(5).align_y(iced::Alignment::Center);
        let empty = panel(column![
            container(search("Search apps, sites, or calculate…", "", t)).padding(10),
            container(row![key(">", "Command"), key("c:", "Clipboard"), key(":", "Emoji")].spacing(20)).padding([0, 16]),
        ].width(508), 20.0, 6.0, t);
        let result = |name: &'static str| {
            let content = row![glyph("󰨞", 20.0, 28.0, t.icon, t), line(name, 14.0, Weight::Semibold, t.fg, t), glyph("󰌑", 17.0, 24.0, t.muted, t)].spacing(10).align_y(iced::Alignment::Center);
            pressable(container(content).center_y(30), Look::quiet(t, 14.0), t).padding([7, 10]).on_press(0).into()
        };
        let results = panel(column![
            container(search("", "code", t)).padding(10),
            glide(vec![result("Visual Studio Code"), result("A result with a name so long that it can never fit into the launcher's row, not even on a wide screen")], Some(0), t.selected, 14.0).vertical(),
        ].width(508), 20.0, 6.0, t);
        let button = |name: &'static str, look, id: &'static str| pressable(label(name, 13.0, Weight::Semibold, Color::WHITE, t), look, t).padding([5, 16]).on_press(0).id(id);
        let fills = Look { rest: t.accent_fill, hover: t.accent_fill_hover, pressed: t.accent_fill_active, radius: 999.0 };
        let buttons = row![
            button("Rest", fills, "rest"), button("Hovered", Look { rest: fills.hover, ..fills }, "hovered"), button("Pressed", Look { rest: fills.pressed, ..fills }, "pressed"),
            button("Card", Look::card(t, 14.0), "card"),
            pressable(label("Accent text", 13.0, Weight::Normal, t.accent_text, t), Look { rest: t.card, ..quiet }, t).padding([5, 16]),
        ].spacing(10);
        column![bar, buttons, row![empty, results].spacing(20)].spacing(16).padding(20).into()
    };
    let content = column![sheet(&t, 3), sheet(&t.with_hue(0.72), 0)];
    let mut ui = Simulator::with_size(iced::Settings::default(), (1160.0, 640.0), content);
    let theme = iced::Theme::custom("wallpaper", iced::theme::Palette { background: Color::from_rgb8(0x2B, 0x1D, 0x4F), ..iced::theme::Palette::DARK });
    let written = path.with_file_name("kit-tiny-skia.png");
    let _ = std::fs::remove_file(&written);
    assert!(ui.snapshot(&theme).unwrap().matches_image(&path).unwrap());
    std::fs::rename(written, path).unwrap();
}
