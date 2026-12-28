//! fabric-shell: run | msg <action> | askpass <question> | mcp | check.

mod app;
mod feature;
mod features;
mod icon;
mod ipc;
mod month;
mod surfaces;
#[cfg(test)]
mod testing;

use shell_core::{config, paths, services::dayline};
use std::process::ExitCode;

const USAGE: &str = "usage: fabric-shell [run [--mock]]     start the shell
       fabric-shell msg <action>        run an action of the running shell
       fabric-shell askpass <question>  ask in the shell's password dialog (SSH_ASKPASS)
       fabric-shell mcp                 Dayline for AI clients (MCP on stdin and stdout)
       fabric-shell check               check config.toml";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] | ["run"] => app::run(false),
        ["run", "--mock"] => app::run(true),
        ["msg", action] => runtime().block_on(ipc::send(action)).map_err(|error| match error {
            zbus::Error::MethodError(name, _, _) if name.as_str().ends_with("ServiceUnknown") => "the shell is not running".to_owned(),
            error => {
                let known: Vec<_> = ipc::ACTIONS.iter().map(|(name, _)| *name).collect();
                format!("{error}\nactions: {}", known.join(", "))
            }
        }),
        ["askpass", ref question @ ..] => match runtime().block_on(ipc::ask(&question.join(" "))) {
            Ok(Some(answer)) => { println!("{}", answer.expose()); Ok(()) }
            Ok(None) => return ExitCode::FAILURE, // cancelled: ssh says so itself
            Err(error) => Err(format!("askpass: {error}")),
        },
        ["mcp"] => runtime().block_on(dayline::mcp()),
        ["check"] => config::load(&paths::config()).map(|_| println!("{}: ok", paths::config().display())),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn runtime() -> tokio::runtime::Runtime {
    // two threads: the services only wait for I/O
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("tokio runtime")
}
