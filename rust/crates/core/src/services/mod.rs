//! Every source of the shell. A new one: a file here and a line in `services!`.
//!
//! Each module has `live()` (starts its tasks on the current tokio runtime) and `mock()` (a fixed value; commands
//! go to the returned receiver, or are dropped).

pub mod audio;
pub mod auth;
pub mod battery;
pub mod bluetooth;
pub mod claude;
pub mod clock;
pub mod compositor;
pub mod dayline;
pub mod display;
pub mod keyboard;
pub mod messages;
pub mod metrics;
pub mod mirror;
pub mod network;
pub mod notifications;
pub mod outputs;
pub mod phone;
pub mod player;
pub mod route;
pub mod sound;
pub mod system;
pub mod tray;
pub mod voice;
pub mod wallpaper;

use crate::service::{Never, Service};
use tokio_stream::{Stream, StreamExt, wrappers::WatchStream};

macro_rules! services { ($($field:ident: $state:ident, $command:ty;)*) => {
    #[derive(Debug, Clone)]
    pub struct Services { $(pub $field: Service<$field::$state, $command>),* }

    /// The latest value of every service: all the views read.
    #[derive(Debug, Clone, Default)]
    pub struct World { $(pub $field: Option<$field::$state>),* }

    #[derive(Debug, Clone)]
    pub enum Update { $($state(Option<$field::$state>)),* }

    impl World {
        /// What a shell with `Services::mock()` sees.
        pub fn mock() -> Self { Self { $($field: $field::mock().0.watch().borrow().clone()),* } }

        pub fn apply(&mut self, update: Update) {
            match update { $(Update::$state(value) => self.$field = value),* }
        }
    }

    impl Services {
        /// Needs a running tokio runtime.
        pub fn live() -> Self { Self { $($field: $field::live()),* } }

        /// Fixed values, no system calls: tests, screenshots, `run --mock`.
        pub fn mock() -> Self { Self { $($field: $field::mock().0),* } }

        /// Current values first, then every change.
        pub fn updates(&self) -> impl Stream<Item = Update> + Send + Unpin + use<> {
            let mut all: Vec<std::pin::Pin<Box<dyn Stream<Item = Update> + Send>>> = Vec::new();
            $(all.push(Box::pin(WatchStream::new(self.$field.watch()).map(Update::$state)));)*
            futures_util::stream::select_all(all)
        }
    }
} }

services! {
    audio: Audio, audio::Command;
    auth: Auth, auth::Command;
    battery: Battery, Never;
    bluetooth: Bluetooth, bluetooth::Command;
    claude: Claude, Never;
    clock: Clock, Never;
    compositor: Compositor, compositor::Command;
    dayline: Dayline, dayline::Command;
    display: Display, display::Command;
    keyboard: Keyboard, Never;
    messages: Messages, messages::Command;
    metrics: Metrics, metrics::Command;
    mirror: Mirror, mirror::Command;
    network: Network, network::Command;
    notifications: Notifications, notifications::Command;
    outputs: Outputs, Never;
    phone: Phone, phone::Command;
    player: Player, player::Command;
    route: Route, Never;
    sound: Sound, sound::Command;
    system: System, Never;
    tray: Tray, tray::Command;
    voice: Voice, voice::Command;
    wallpaper: Wallpaper, wallpaper::Command;
}

/// For `mock()` of a service: the value never changes.
pub(crate) fn fixed<T: Clone + PartialEq, C>(value: Option<T>) -> (Service<T, C>, tokio::sync::mpsc::UnboundedReceiver<C>) {
    let (service, publisher, commands) = crate::service::channel();
    if let Some(value) = value {
        publisher.set(value);
    }
    (service, commands)
}
