//! driftwm: one JSON line per change on its socket, and per frame while something moves. It has no workspaces.

use super::Compositor;
use crate::service::{Publisher, supervise};
use serde::Deserialize;
use std::path::PathBuf;
use tokio::{io::{AsyncBufReadExt, AsyncWriteExt, BufReader}, net::UnixStream};

/// Only the fields the shell shows: the parser skips the windows and the cameras.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Line {
    state: Option<State>,
    err: Option<String>,
}

#[derive(Deserialize)]
struct State {
    layout_short: Option<String>,
    #[serde(default)]
    outputs: Vec<Output>,
}

#[derive(Deserialize)]
struct Output {
    name: String,
    active: bool,
}

/// `None` for the acknowledgement of the request.
fn parse(line: &str) -> Result<Option<Compositor>, String> {
    let line: Line = serde_json::from_str(line).map_err(|error| error.to_string())?;
    if let Some(error) = line.err {
        return Err(error);
    }
    Ok(line.state.map(|state| Compositor {
        focused_output: state.outputs.into_iter().find(|output| output.active).map(|output| output.name),
        layout: state.layout_short,
        ..Compositor::default()
    }))
}

async fn session(socket: PathBuf, publisher: Publisher<Compositor>) -> Result<(), String> {
    let io = |error: std::io::Error| error.to_string();
    let mut stream = UnixStream::connect(socket).await.map_err(io)?;
    stream.write_all(b"\"Subscribe\"\n").await.map_err(io)?;
    let mut lines = BufReader::new(stream).lines();
    while let Some(line) = lines.next_line().await.map_err(io)? {
        if let Some(state) = parse(&line)? {
            publisher.set(state);
        }
    }
    Err("the connection closed".into())
}

pub fn start(socket: PathBuf, publisher: Publisher<Compositor>) {
    tokio::spawn(supervise("driftwm", move || session(socket.clone(), publisher.clone())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        let line = r#"{"State":{"camera":[1.5,2.0],"zoom":1.0,"layout":"Russian","layout_short":"ru","windows":[{"id":1,"title":"a \"b\""}],
            "outputs":[{"name":"HDMI-A-2","camera":[0,0],"active":false},{"name":"DP-1","active":true,"active_bookmark":null}]}}"#;
        let expected = Compositor { focused_output: Some("DP-1".into()), layout: Some("ru".into()), ..Compositor::default() };
        assert_eq!(parse(line), Ok(Some(expected)));
        assert_eq!(parse(r#"{"Ok":"Ok"}"#), Ok(None));
        assert_eq!(parse(r#"{"Err":"no"}"#), Err("no".into()));
        assert!(parse("junk").is_err());
    }
}
