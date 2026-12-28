//! The connected outputs, over the shell's own Wayland connection: iced_layershell keeps its list to itself.

use super::fixed;
use crate::service::{Never, Publisher, Service, channel, supervise};
use smithay_client_toolkit::{
    delegate_output, delegate_registry, output::{OutputHandler, OutputState}, registry::{ProvidesRegistryState, RegistryState}, registry_handlers,
    reexports::client::{Connection, QueueHandle, globals::registry_queue_init, protocol::wl_output::WlOutput},
};
use tokio::sync::{mpsc::UnboundedReceiver, oneshot};

pub(crate) const MOCK: &str = "DP-1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// Connector: "DP-1".
    pub name: String,
    /// Logical size.
    pub width: u32,
    pub height: u32,
}

/// Sorted by position, left to right.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outputs(pub Vec<Output>);

struct State {
    registry: RegistryState,
    outputs: OutputState,
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    // the whole list is read after each dispatch
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers!(OutputState);
}

delegate_output!(State);
delegate_registry!(State);

impl State {
    /// Outputs whose name and size are not known yet are left out.
    fn read(&self) -> Outputs {
        sorted(self.outputs.outputs().filter_map(|output| {
            let info = self.outputs.info(&output)?;
            let (width, height) = info.logical_size?;
            let output = Output { name: info.name?, width: width.try_into().ok()?, height: height.try_into().ok()? };
            Some((info.logical_position.unwrap_or(info.location), output))
        }).collect())
    }
}

fn sorted(mut outputs: Vec<((i32, i32), Output)>) -> Outputs {
    outputs.sort_by_key(|(position, _)| *position);
    Outputs(outputs.into_iter().map(|(_, output)| output).collect())
}

/// Blocks for as long as the connection lives.
fn follow(publisher: &Publisher<Outputs>) -> Result<(), Box<dyn std::error::Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init(&connection)?;
    let handle = queue.handle();
    let mut state = State { registry: RegistryState::new(&globals), outputs: OutputState::new(&globals, &handle) };
    queue.roundtrip(&mut state)?;
    loop {
        publisher.set(state.read());
        queue.blocking_dispatch(&mut state)?;
    }
}

/// A thread of its own: one that never ends would keep the runtime's blocking pool from shutting down.
async fn thread(publisher: Publisher<Outputs>) -> Result<(), String> {
    let (ended, end) = oneshot::channel();
    std::thread::Builder::new().name("outputs".into())
        .spawn(move || ended.send(follow(&publisher).map_err(|error| error.to_string())))
        .map_err(|error| error.to_string())?;
    end.await.unwrap_or_else(|_| Err("the thread panicked".into()))
}

pub fn live() -> Service<Outputs> {
    let (service, publisher, _) = channel();
    tokio::spawn(supervise("outputs", move || thread(publisher.clone())));
    service
}

pub fn mock() -> (Service<Outputs>, UnboundedReceiver<Never>) {
    fixed(Some(Outputs(vec![Output { name: MOCK.into(), width: 1920, height: 1080 }])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_to_right_then_down() {
        let output = |name: &str| Output { name: name.into(), width: 1920, height: 1080 };
        let Outputs(all) = sorted(vec![((1920, 0), output("c")), ((0, 1080), output("b")), ((0, 0), output("a"))]);
        assert_eq!(all.iter().map(|output| output.name.as_str()).collect::<String>(), "abc");
    }

    #[tokio::test]
    #[ignore = "reads the running compositor"]
    async fn live() {
        let mut state = super::live().watch();
        let value = tokio::time::timeout(std::time::Duration::from_secs(5), state.wait_for(Option::is_some)).await;
        println!("{:#?}", *value.unwrap().unwrap());
    }
}
