//! The application: the only writer of `World`, the only owner of the surfaces.

use crate::{
    feature::{Action, Cx, Effect, Feature, Page},
    features::{FeatureMessage, Features},
    features::{dayline, desktop_clock, messages, notifications, osd},
    ipc::{self, Request}, runtime,
    surfaces::{Open, Place, Shown, Surface, desired, place, primary},
};
use iced::{Color, Element, Length, Padding, Point, Size, Subscription, Task, event, keyboard, widget::{container, mouse_area, opaque, space, stack}, window::Id};
use iced_layershell::{
    actions::ActionCallback, daemon,
    reexport::{Anchor, KeyboardInteractivity, Layer, NewLayerShellSettings, OutputOption},
    settings::{LayerShellSettings, Settings, StartMode},
    to_layer_message,
};
use shell_core::{Services, Update, World, config::{self, Accent, Config, Rgb}, paths, process, services::{outputs::Output, voice, wallpaper}};
use shell_ui::{Tokens, focus, theme::{BAR_HEIGHT, accent}};
use std::{collections::HashMap, hash::{Hash, Hasher}, sync::{Arc, Mutex, OnceLock}};
use tokio::sync::mpsc;

/// The one tokio runtime: services and iced's own futures share it.
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

struct Shared;

impl iced::Executor for Shared {
    fn new() -> std::io::Result<Self> {
        Ok(Self)
    }
    fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) {
        RUNTIME.get_or_init(runtime).spawn(future);
    }
    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        RUNTIME.get_or_init(runtime).block_on(future)
    }
    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = RUNTIME.get_or_init(runtime).enter();
        f()
    }
}

pub struct App {
    config: Config,
    /// The wallpaper's, when the accent follows it.
    hue: Option<f32>,
    tokens: Tokens,
    services: Services,
    requests: Requests,
    world: World,
    features: Features,
    open: Open,
    shown: Shown,
    /// The part of the popups' surface that takes clicks, as last told to the compositor.
    region: Size,
    surfaces: HashMap<Id, Surface>,
    /// The main output; a placeholder until the outputs are known (nothing is drawn before that).
    primary: Output,
}

#[to_layer_message(multi)]
#[derive(Debug, Clone)]
pub enum Message {
    World(Update),
    /// From a surface; its output is where a panel opens.
    Feature(Id, FeatureMessage),
    /// From a feature's own task or stream.
    Background(FeatureMessage),
    /// A hotkey, through `fabric-shell msg`.
    Request(Request),
    Key(Id, keyboard::Key, keyboard::Modifiers),
    ClickedOutside,
    Opened(Id),
    Closed(Id),
    Hue(Option<f32>),
}

/// A receiver as a subscription: iced starts it once and keeps it.
#[derive(Clone)]
struct Requests(Arc<Mutex<Option<mpsc::UnboundedReceiver<Request>>>>);

impl Hash for Requests {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "requests".hash(state);
    }
}

#[derive(Clone)]
struct Updates(Services);

impl Hash for Updates {
    fn hash<H: Hasher>(&self, state: &mut H) {
        "world".hash(state);
    }
}

#[allow(clippy::disallowed_methods, reason = "a colour from the config")]
fn color(Rgb(r, g, b): Rgb) -> Color {
    Color::from_rgb8(r, g, b)
}

pub fn run(mock: bool) -> Result<(), String> {
    let runtime = RUNTIME.get_or_init(runtime);
    let _guard = runtime.enter();
    let (sender, requests) = mpsc::unbounded_channel();
    // kept until the end: the name on the bus lives as long as the connection
    let _connection = runtime.block_on(ipc::serve(sender)).map_err(|error| match error {
        zbus::Error::NameTaken => "fabric-shell is already running".to_owned(),
        error => format!("session bus: {error}"),
    })?;
    let config = config::load(&paths::config()).unwrap_or_else(|error| {
        // shortcut: stderr only, show a notification once the shell has them (phase 3)
        eprintln!("{error}\ngoing on with the default settings");
        Config::default()
    });
    let services = if mock {
        process::disable();
        Services::mock()
    } else {
        Services::live()
    };
    let requests = Requests(Arc::new(Mutex::new(Some(requests))));

    daemon(move || App::new(config.clone(), services.clone(), requests.clone()), || "fabric-shell".to_owned(), App::update, App::view)
        .subscription(App::subscription)
        .style(|app: &App, _: &iced::Theme| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: app.tokens.fg })
        .executor::<Shared>()
        .settings(Settings {
            layer_settings: LayerShellSettings { start_mode: StartMode::Background, ..Default::default() },
            ..Default::default()
        })
        .run()
        .map_err(|error| error.to_string())
}

impl App {
    fn new(config: Config, services: Services, requests: Requests) -> Self {
        // iced wants a font name that lives forever; the config is read once
        let font = iced::Font::with_name(String::leak(config.theme.font.clone()));
        let mut app = Self {
            tokens: Tokens::new(font, color(config.theme.glass), 1.0, 1.0), config, hue: None, services, requests,
            world: World::default(), features: Features::default(), open: Open::default(), shown: Shown::default(), region: Size::ZERO,
            surfaces: HashMap::new(), primary: Output { name: String::new(), width: 1920, height: 1080 },
        };
        app.retheme();
        app
    }

    fn retheme(&mut self) {
        let theme = &self.config.theme;
        let base = Tokens::new(self.tokens.font, color(theme.glass), theme.bar_opacity.0, theme.panel_opacity.0);
        let hue = match theme.accent { Accent::Fixed(rgb) => accent::hue(color(rgb)), Accent::Wallpaper => self.hue };
        self.tokens = hue.map_or(base, |hue| base.with_hue(hue));
    }

    fn outputs(&self) -> &[Output] {
        self.world.outputs.as_ref().map_or(&[], |outputs| &outputs.0)
    }

    fn output(&self, name: &str) -> &Output {
        self.outputs().iter().find(|output| output.name == name).unwrap_or(&self.primary)
    }

    fn cx<'a>(&'a self, output: &'a Output) -> Cx<'a> {
        Cx { world: &self.world, services: &self.services, tokens: &self.tokens, open: &self.open, output }
    }

    /// Runs a feature with the context of the open page's output.
    fn with<R>(&mut self, call: impl FnOnce(&mut Features, Cx<'_>) -> R) -> R {
        let output = self.output(&self.page_output()).clone();
        let mut features = std::mem::take(&mut self.features);
        let result = call(&mut features, self.cx(&output));
        self.features = features;
        result
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.handle(message);
        Task::batch([task, self.reconcile()])
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::World(update) => {
                self.world.apply(update.clone());
                let own = match &update {
                    Update::Outputs(_) => { self.outputs_changed(); Task::none() }
                    Update::Compositor(_) => { self.retheme(); Task::none() }
                    Update::Wallpaper(Some(picture)) => {
                        let path = picture.path.clone();
                        Task::perform(async move { tokio::task::spawn_blocking(move || accent::hue_of(&path)).await.ok().flatten() }, Message::Hue)
                    }
                    _ => Task::none(),
                };
                let effects = self.with(|features, cx| features.changed(&update, cx));
                let output = self.page_output();
                let effects: Vec<_> = effects.into_iter().map(|effect| self.effect(effect, &output)).collect();
                Task::batch(std::iter::once(own).chain(effects))
            }
            Message::Hue(hue) => {
                self.hue = hue;
                self.retheme();
                Task::none()
            }
            Message::Feature(id, message) => {
                let output = self.surfaces.get(&id).map_or_else(|| self.primary.name.clone(), |surface| surface.output().to_owned());
                self.feature(message, &output)
            }
            Message::Background(message) => {
                let output = self.page_output();
                self.feature(message, &output)
            }
            Message::Request(request) => {
                let output = self.focused();
                match request {
                    // the bar's right end: panels without a slot of their own stand there
                    Request::Toggle(page) => self.toggle(page, &output, 0.0),
                    Request::Voice => { self.services.voice.send(voice::Command::Toggle); Task::none() }
                    Request::ShowVolume => self.feature(FeatureMessage::Osd(osd::Message::ShowVolume), &output),
                    Request::Brightness(up) => self.feature(FeatureMessage::Osd(osd::Message::Brightness(up)), &output),
                }
            }
            Message::Key(id, key, modifiers) => self.key(id, key, modifiers),
            Message::ClickedOutside => if self.open.dialog { Task::none() } else { self.close() },
            Message::Opened(id) => match self.surfaces.get(&id) {
                Some(Surface::Overlay(output)) if *output == self.open.output => self.page_opened(),
                Some(Surface::Toasts(_)) => input_region(id, self.region),
                _ => Task::none(),
            },
            Message::Closed(id) => {
                // the compositor closed it (an unplugged output); ours are already gone from the map
                self.surfaces.remove(&id);
                Task::none()
            }
            _ => Task::none(), // the layer-shell commands to_layer_message added: iced_layershell runs them
        }
    }

    fn outputs_changed(&mut self) {
        let Some(primary) = primary(self.outputs(), self.config.primary.as_deref()).cloned() else { return };
        if primary.name != self.primary.name && self.config.theme.accent == Accent::Wallpaper {
            self.services.wallpaper.send(wallpaper::Command::Follow(primary.name.clone()));
        }
        self.primary = primary;
        if self.open.top().is_some() && !self.outputs().iter().any(|o| o.name == self.open.output) {
            if let Some(page) = self.open.page.take() {
                self.with(|features, cx| features.closed(&page, cx));
            }
            self.open.output = self.primary.name.clone(); // a password question moves
        }
    }

    /// Where the user is, not where the shell's main output is.
    fn focused(&self) -> String {
        let focused = self.world.compositor.as_ref().and_then(|c| c.focused_output.clone());
        focused.filter(|name| self.outputs().iter().any(|o| o.name == *name)).unwrap_or(self.primary.name.clone())
    }

    /// The output of the open page, or the main one.
    fn page_output(&self) -> String {
        if self.open.top().is_some() { &self.open.output } else { &self.primary.name }.clone()
    }

    fn feature(&mut self, message: FeatureMessage, output: &str) -> Task<Message> {
        let effect = self.with(|features, cx| features.update(message, cx));
        self.effect(effect, output)
    }

    fn effect(&mut self, effect: Effect<FeatureMessage>, output: &str) -> Task<Message> {
        let mut tasks = vec![effect.task.map(Message::Background)];
        for action in effect.actions {
            tasks.push(match action {
                Action::Toggle { page, at } => self.toggle(page, output, at.unwrap_or_default()),
                Action::Open(page) if self.open.top().as_ref() != Some(&page) => {
                    let output = if self.open.top().is_some() { output.to_owned() } else { self.focused() };
                    self.toggle(page, &output, 0.0)
                }
                Action::Open(_) => Task::none(),
                Action::Close => self.close(),
                Action::Day(day) => self.show(Page::Dayline, FeatureMessage::Dayline(dayline::Message::Show(day)), output),
                Action::Conversation(name) => self.show(Page::Messages, FeatureMessage::Messages(messages::Message::Find(name)), output),
            });
        }
        Task::batch(tasks)
    }

    /// Opens a page at something. The message comes after the previous page is closed, maybe before `opened`.
    fn show(&mut self, page: Page, message: FeatureMessage, output: &str) -> Task<Message> {
        let open = self.effect(Action::Open(page).into(), output);
        Task::batch([open, self.feature(message, output)])
    }

    fn toggle(&mut self, page: Page, output: &str, at: f32) -> Task<Message> {
        if self.open.dialog {
            return Task::none(); // answer first
        }
        // a new Overlay tells when it is ready (Message::Opened); on a shown one the page is there at once
        let shown = self.surfaces.values().any(|s| matches!(s, Surface::Overlay(o) if o == output));
        if page == Page::Auth {
            (self.open.dialog, self.open.output) = (true, output.to_owned());
        } else {
            let before = self.open.page.take();
            if let Some(before) = &before {
                self.with(|features, cx| features.closed(before, cx));
            }
            if before.as_ref() == Some(&page) {
                return Task::none();
            }
            self.open = Open { page: Some(page), dialog: false, output: output.to_owned(), at };
        }
        if shown { self.page_opened() } else { Task::none() }
    }

    fn close(&mut self) -> Task<Message> {
        if let Some(page) = self.open.top() {
            self.with(|features, cx| features.closed(&page, cx));
            if self.open.dialog { self.open.dialog = false } else { self.open.page = None }
        }
        Task::none()
    }

    fn page_opened(&mut self) -> Task<Message> {
        let Some(page) = self.open.top() else { return Task::none() };
        let effect = self.with(|features, cx| features.opened(&page, cx));
        let output = self.open.output.clone();
        self.effect(effect, &output)
    }

    fn key(&mut self, id: Id, key: keyboard::Key, modifiers: keyboard::Modifiers) -> Task<Message> {
        let (Some(page), Some(Surface::Overlay(_))) = (self.open.top(), self.surfaces.get(&id)) else {
            return Task::none();
        };
        if let Some(effect) = self.with(|features, cx| features.key(&page, &key, modifiers, cx)) {
            let output = self.open.output.clone();
            return self.effect(effect, &output);
        }
        match key {
            keyboard::Key::Named(keyboard::key::Named::Escape) => self.close(),
            keyboard::Key::Named(keyboard::key::Named::Tab) => focus::step(SCOPE.into(), modifiers.shift()),
            _ => Task::none(),
        }
    }

    /// After every message: opens the missing surfaces, closes the extra ones.
    fn reconcile(&mut self) -> Task<Message> {
        let (toasts, osd, region) = self.with(|features, cx| (features.notifications.visible(cx), features.osd.visible(cx), features.notifications.region()));
        // they stay on the output they came up on
        let place = |shown: bool, before: &Option<String>, focused: String| shown.then(|| before.clone().filter(|name| self.outputs().iter().any(|o| o.name == *name)).unwrap_or(focused));
        self.shown = Shown { toasts: place(toasts, &self.shown.toasts, self.focused()), osd: place(osd, &self.shown.osd, self.focused()) };

        let mut missing = desired(self.outputs(), &self.open, &self.shown);
        let mut tasks = Vec::new();
        self.surfaces.retain(|id, surface| {
            let keep = missing.remove(surface);
            if !keep {
                tasks.push(Task::done(Message::RemoveWindow(*id)));
            }
            keep
        });
        if region != self.region {
            self.region = region;
            tasks.extend(self.surfaces.iter().filter(|(_, s)| matches!(s, Surface::Toasts(_))).map(|(id, _)| input_region(*id, region)));
        }
        for surface in missing {
            let (id, open) = Message::layershell_open(settings(&surface, self.output(surface.output()), self.gaps()));
            self.surfaces.insert(id, surface);
            tasks.push(open);
        }
        Task::batch(tasks)
    }

    /// Outer gaps of tiled windows, top and side: panels line up with them.
    fn gaps(&self) -> (u32, u32) {
        self.world.compositor.as_ref().and_then(|c| c.gaps).unwrap_or((20, 30))
    }

    fn view(&self, id: Id) -> Element<'_, Message> {
        let Some(surface) = self.surfaces.get(&id) else { return space().into() };
        let cx = self.cx(self.output(surface.output()));
        let view = match surface {
            Surface::Bar(_) => self.features.bar.view(cx).map(FeatureMessage::Bar),
            Surface::Clock(_) => self.features.desktop_clock.view(cx).map(FeatureMessage::DesktopClock),
            Surface::Toasts(_) => self.features.notifications.toasts(cx).map(FeatureMessage::Notifications),
            Surface::Osd(_) => self.features.osd.view(cx).map(FeatureMessage::Osd),
            Surface::Overlay(output) => return self.overlay(id, output),
        };
        view.map(move |message| Message::Feature(id, message))
    }

    fn overlay(&self, id: Id, name: &str) -> Element<'_, Message> {
        let outside = || mouse_area(space().width(Length::Fill).height(Length::Fill)).on_press(Message::ClickedOutside).on_right_press(Message::ClickedOutside);
        let here = name == self.open.output;
        let mut layers = stack![outside()].width(Length::Fill).height(Length::Fill);
        if let Some(page) = self.open.page.as_ref().filter(|_| here) {
            layers = layers.push(self.placed(id, page, !self.open.dialog));
        }
        if self.open.dialog {
            let dim = container(outside()).style(|_| container::Style { background: Some(Color::BLACK.scale_alpha(0.45).into()), ..container::Style::default() });
            layers = layers.push(opaque(dim)).push(here.then(|| self.placed(id, &Page::Auth, true)));
        }
        layers.into()
    }

    fn placed(&self, id: Id, page: &Page, top: bool) -> Element<'_, Message> {
        let output = self.output(&self.open.output);
        let (gap_top, gap_side) = self.gaps();
        let side = gap_side as f32 + INSET;
        let content = container(shell_ui::shadowed(opaque(self.features.page(page, self.cx(output)).map(move |m| Message::Feature(id, m)))));
        let content = if top { content.id(SCOPE) } else { content };
        // the Overlay starts under the bar, positions count from the output's edge
        let below = gap_top as f32 + INSET;
        match place(page) {
            Place::Top(share) => {
                let top = (output.height as f32 * share - BAR_HEIGHT).max(below);
                container(content).center_x(Length::Fill).padding(Padding::ZERO.top(top).bottom(side)).into()
            }
            Place::Middle => container(content).center(Length::Fill).padding(Padding::ZERO.bottom(BAR_HEIGHT)).into(),
            Place::UnderSlot => shell_ui::anchored(content, Point::new(self.open.at.max(side), below), side),
            Place::Right => shell_ui::anchored(content, Point::new(output.width as f32, below), side),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            Subscription::run_with(Updates(self.services.clone()), |updates| updates.0.updates()).map(Message::World),
            Subscription::run_with(self.requests.clone(), |requests| {
                let mut receiver = requests.0.lock().expect("requests").take();
                iced::futures::stream::poll_fn(move |cx| receiver.as_mut().map_or(std::task::Poll::Pending, |r| r.poll_recv(cx)))
            }).map(Message::Request),
            // every key, taken or not: a focused text field swallows Esc
            event::listen_with(|event, _status, id| match event {
                iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => Some(Message::Key(id, key, modifiers)),
                _ => None,
            }),
            iced::window::open_events().map(Message::Opened),
            iced::window::close_events().map(Message::Closed),
            self.features.subscription(self.cx(&self.primary)).map(Message::Background),
        ])
    }
}

/// The open page's container: Tab stays inside it.
const SCOPE: &str = "page";
/// Panels stand this far inside the area of tiled windows.
const INSET: f32 = 10.0;

/// Clicks beside the popups go to what is under them.
fn input_region(id: Id, size: Size) -> Task<Message> {
    let callback = ActionCallback::new(move |region| region.add(0, 0, size.width.ceil() as i32, size.height.ceil() as i32));
    Task::done(Message::SetInputRegion { id, callback })
}

fn settings(surface: &Surface, output: &Output, (gap_top, gap_side): (u32, u32)) -> NewLayerShellSettings {
    let sides = Anchor::Top | Anchor::Left | Anchor::Right;
    let common = NewLayerShellSettings {
        output_option: OutputOption::OutputName(surface.output().to_owned()), events_transparent: false, margin: None, exclusive_zone: Some(0),
        keyboard_interactivity: KeyboardInteractivity::None, layer: Layer::Overlay, ..Default::default()
    };
    match surface {
        Surface::Bar(_) => NewLayerShellSettings {
            size: Some((0, BAR_HEIGHT as u32)), layer: Layer::Top, anchor: sides, exclusive_zone: Some(BAR_HEIGHT as i32), namespace: Some("fabric-bar".into()), ..common
        },
        // zone -1: centred on the whole output, not on what the bar leaves
        Surface::Clock(_) => NewLayerShellSettings {
            size: Some(desktop_clock::SIZE), layer: Layer::Bottom, anchor: Anchor::empty(), exclusive_zone: Some(-1), events_transparent: true,
            namespace: Some("fabric-desktop-clock".into()), ..common
        },
        // zone 0: laid out below the bar's reserved strip, so the bar stays clickable
        Surface::Overlay(_) => NewLayerShellSettings {
            size: None, anchor: sides | Anchor::Bottom, keyboard_interactivity: KeyboardInteractivity::OnDemand, namespace: Some("fabric-overlay".into()), ..common
        },
        Surface::Toasts(_) => NewLayerShellSettings {
            size: Some((notifications::WIDTH, output.height.saturating_sub(BAR_HEIGHT as u32 + 2 * gap_top).max(200))), anchor: Anchor::Top | Anchor::Right,
            margin: Some((gap_top as i32 + INSET as i32, gap_side as i32 + INSET as i32, 0, 0)), namespace: Some("fabric-toasts".into()), ..common
        },
        Surface::Osd(_) => NewLayerShellSettings {
            size: Some(osd::SIZE), anchor: Anchor::Bottom, margin: Some((0, 0, gap_side as i32 + INSET as i32, 0)), events_transparent: true,
            namespace: Some("fabric-osd".into()), ..common
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyboard::{Key, Modifiers, key::Named};
    use shell_core::services::outputs::Outputs;

    fn app() -> App {
        let _guard = RUNTIME.get_or_init(runtime).enter();
        App::new(Config::default(), Services::mock(), Requests(Arc::default()))
    }

    fn plug(app: &mut App, names: &[&str]) {
        let outputs = names.iter().map(|name| Output { name: (*name).into(), width: 1920, height: 1080 }).collect();
        let _ = app.update(Message::World(Update::Outputs(Some(Outputs(outputs)))));
    }

    fn overlay(app: &App, output: &str) -> Option<Id> {
        app.surfaces.iter().find(|(_, s)| **s == Surface::Overlay(output.into())).map(|(id, _)| *id)
    }

    #[test]
    fn a_hotkey_opens_on_the_focused_output_and_esc_closes() {
        let mut app = app();
        assert!(app.surfaces.is_empty(), "nothing before the outputs are known");
        plug(&mut app, &["HDMI-A-1", "DP-1"]);
        assert_eq!(app.surfaces.len(), 4);
        let compositor = shell_core::services::compositor::Compositor { focused_output: Some("DP-1".into()), ..Default::default() };
        let _ = app.update(Message::World(Update::Compositor(Some(compositor))));
        let _ = app.update(Message::Request(Request::Toggle(Page::Launcher)));
        assert_eq!((app.surfaces.len(), app.open.output.as_str()), (6, "DP-1"));
        let id = overlay(&app, "DP-1").unwrap();
        let _ = app.update(Message::Key(id, Key::Named(Named::Escape), Modifiers::empty()));
        assert!(app.open.page.is_none());
        assert_eq!(app.surfaces.len(), 4);
    }

    #[test]
    fn unplugging_the_output_of_an_open_page_closes_it() {
        let mut app = app();
        plug(&mut app, &["DP-1", "HDMI-A-1"]);
        let _ = app.toggle(Page::Launcher, "HDMI-A-1", 0.0);
        let _ = app.reconcile();
        assert!(overlay(&app, "HDMI-A-1").is_some());
        plug(&mut app, &["DP-1"]);
        assert!(app.open.page.is_none());
        assert!(app.surfaces.len() == 2 && app.surfaces.values().all(|s| s.output() == "DP-1"));
    }

    #[test]
    fn a_surface_the_compositor_closed_comes_back() {
        let mut app = app();
        plug(&mut app, &["DP-1"]);
        let id = *app.surfaces.keys().next().unwrap();
        let _ = app.update(Message::Closed(id));
        assert_eq!(app.surfaces.len(), 2);
        assert!(!app.surfaces.contains_key(&id));
    }

    #[test]
    fn a_bar_slot_opens_its_panel_on_its_own_output() {
        let mut app = app();
        plug(&mut app, &["DP-1", "HDMI-A-1"]);
        let id = *app.surfaces.iter().find(|(_, s)| **s == Surface::Bar("HDMI-A-1".into())).unwrap().0;
        let click = crate::features::bar::Message::Toggle { page: Page::TrayMenu("GitHub".into()), at: 1500.0 };
        let _ = app.update(Message::Feature(id, FeatureMessage::Bar(click)));
        assert_eq!((app.open.output.as_str(), app.open.at), ("HDMI-A-1", 1500.0));
    }

    #[test]
    fn a_password_question_stands_over_the_page() {
        let mut app = app();
        plug(&mut app, &["DP-1", "HDMI-A-1"]);
        let _ = app.toggle(Page::Control, "HDMI-A-1", 0.0);
        let _ = app.effect(Action::Open(Page::Auth).into(), "HDMI-A-1");
        let _ = app.update(Message::ClickedOutside);
        let _ = app.update(Message::Request(Request::Toggle(Page::Launcher)));
        assert_eq!((app.open.top(), app.open.output.as_str()), (Some(Page::Auth), "HDMI-A-1"), "nothing but an answer closes it");
        plug(&mut app, &["DP-1"]);
        assert_eq!((app.open.top(), app.open.output.as_str()), (Some(Page::Auth), "DP-1"), "it moves to an output that is there");
        let _ = app.effect(Action::Close.into(), "DP-1");
        assert_eq!(app.open.top(), None);
    }
}
