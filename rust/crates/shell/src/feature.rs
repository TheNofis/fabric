//! The contract of a feature, and the list of them.
//!
//! A feature keeps only its own interface state (a draft, the picked row). It reads the world through `Cx`, commands
//! services, and asks for everything outside itself with an `Action`. Features never import each other.

use crate::surfaces::Open;
use iced::{Element, Subscription, Task, keyboard};
use jiff::civil::Date;
use shell_core::{Services, Update, World, services::outputs::Output};
use shell_ui::Tokens;

/// What a feature sees, the same in every method.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    pub world: &'a World,
    pub services: &'a Services,
    pub tokens: &'a Tokens,
    pub open: &'a Open,
    /// The output the view is drawn on; elsewhere the one the open page is on, or the main one.
    pub output: &'a Output,
}

/// A page of the Overlay. Its place on the screen: `surfaces::place`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Page {
    Launcher,
    TrayMenu(String),
    Control,
    Notifications,
    Calendar,
    Dayline,
    Messages,
    Sysmon,
    Claude,
    Music,
    /// Stands over the open page; a click beside it does not close it.
    Auth,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Opens a page, or closes it when it is the open one. `at`: where the bar slot starts, for panels under it.
    Toggle { page: Page, at: Option<f32> },
    /// Opens a page unless it is open already.
    Open(Page),
    /// Closes the top page.
    Close,
    /// Opens Dayline on a day.
    Day(Date),
    /// Opens Messages at the conversation with a person, by name.
    Conversation(String),
}

/// The outcome of an update: something to run, something to ask of the application.
pub struct Effect<M> {
    pub task: Task<M>,
    pub actions: Vec<Action>,
}

impl<M> Effect<M> {
    pub fn none() -> Self {
        Self { task: Task::none(), actions: Vec::new() }
    }

    pub fn task(task: Task<M>) -> Self {
        Self { task, actions: Vec::new() }
    }
}

impl<M> From<Action> for Effect<M> {
    fn from(action: Action) -> Self {
        Self { task: Task::none(), actions: vec![action] }
    }
}

pub trait Feature: Default {
    type Message: std::fmt::Debug + Clone + Send + 'static;

    fn update(&mut self, message: Self::Message, cx: Cx<'_>) -> Effect<Self::Message>;

    fn view<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Self::Message>;

    /// Its page is on the screen: load what it shows, focus the first field.
    fn opened(&mut self, _cx: Cx<'_>) -> Effect<Self::Message> {
        Effect::none()
    }

    /// Its page is gone: forget drafts and passwords, stop what runs only for it.
    fn closed(&mut self, _cx: Cx<'_>) {}

    /// Something in the world changed; `cx.world` already has it. For what must react unseen: OSD, password questions.
    fn changed(&mut self, _update: &Update, _cx: Cx<'_>) -> Effect<Self::Message> {
        Effect::none()
    }

    /// A key while its page is on top. `None`: not ours, the application handles Tab and Esc.
    fn key(&mut self, _key: &keyboard::Key, _modifiers: keyboard::Modifiers, _cx: Cx<'_>) -> Option<Effect<Self::Message>> {
        None
    }

    /// Streams this feature alone needs. Return them only while its page is open: a stream that is no longer
    /// returned is dropped, with the process behind it.
    fn subscription(&self, _cx: Cx<'_>) -> Subscription<Self::Message> {
        Subscription::none()
    }
}

#[macro_export]
macro_rules! features { ($($field:ident: $kind:ident),* $(,)?) => {
    #[derive(Debug, Clone)]
    pub enum FeatureMessage { $($kind(<$kind as $crate::feature::Feature>::Message)),* }

    #[derive(Default)]
    pub struct Features { $(pub $field: $kind),* }

    impl Features {
        pub fn update(&mut self, message: FeatureMessage, cx: Cx<'_>) -> Effect<FeatureMessage> {
            match message { $(FeatureMessage::$kind(message) => self.$field.update(message, cx).map(FeatureMessage::$kind)),* }
        }

        pub fn changed(&mut self, update: &shell_core::Update, cx: Cx<'_>) -> Vec<Effect<FeatureMessage>> {
            vec![$(self.$field.changed(update, cx).map(FeatureMessage::$kind)),*]
        }

        pub fn subscription(&self, cx: Cx<'_>) -> iced::Subscription<FeatureMessage> {
            iced::Subscription::batch([$(self.$field.subscription(cx).map(FeatureMessage::$kind)),*])
        }
    }
} }

impl<M: Send + 'static> Effect<M> {
    pub fn map<N: Send + 'static>(self, wrap: impl Fn(M) -> N + Send + Clone + 'static) -> Effect<N> {
        Effect { task: self.task.map(wrap), actions: self.actions }
    }
}
