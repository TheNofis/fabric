//! `fabric-shell mcp`: Dayline as an MCP server on stdin and stdout. The running shell does the work, over D-Bus, so
//! notes.json keeps one writer and every change syncs to iCloud like one made in the panel.
//!     claude mcp add -s user dayline -- fabric-shell mcp

use serde_json::{Map, Value, json};
use std::{io::{self, BufRead, Write}, time::Duration};
use tokio::{sync::{mpsc::UnboundedSender, oneshot}, time::timeout};
use zbus::{connection::Builder, fdo::{self, RequestNameFlags}};

const NAME: &str = "org.fabric.Dayline";
const PATH: &str = "/org/fabric/Dayline";
const LIMIT: Duration = Duration::from_secs(10);

/// A request on the bus, for the task that owns the notes.
pub(super) struct Call {
    pub command: String,
    pub args: String,
    pub reply: oneshot::Sender<String>,
}

struct Bus(UnboundedSender<Call>);

#[zbus::interface(name = "org.fabric.Dayline")]
impl Bus {
    /// Both are JSON: the arguments, and {"result": …} or {"error": …}.
    async fn call(&self, command: String, arguments: String) -> fdo::Result<String> {
        let (reply, answer) = oneshot::channel();
        let _ = self.0.send(Call { command, args: arguments, reply });
        answer.await.map_err(|_| fdo::Error::Failed("Dayline has ended".into()))
    }
}

/// Until the bus goes away. While the name is taken we stand in its queue.
pub(super) async fn serve(builder: zbus::Result<Builder<'static>>, calls: UnboundedSender<Call>) -> zbus::Result<()> {
    let bus = builder?.serve_at(PATH, Bus(calls))?.build().await?;
    match bus.request_name_with_flags(NAME, std::iter::empty::<RequestNameFlags>().collect()).await {
        Ok(_) | Err(zbus::Error::NameTaken) => {}
        Err(error) => return Err(error),
    }
    bus.closed().await;
    Err(zbus::Error::Failure("the bus closed the connection".into()))
}

/// Answers line by line until stdin ends.
pub async fn mcp() -> Result<(), String> {
    for line in io::stdin().lock().split(b'\n') {
        let line = line.map_err(|error| error.to_string())?;
        if line.trim_ascii().is_empty() {
            continue;
        }
        let ask = async |command: &str, args: String| match timeout(LIMIT, request(Builder::session(), command, &args)).await {
            Ok(Ok(reply)) => read(&reply),
            Ok(Err(error)) => Err(format!("shell not reachable: {error}")),
            Err(_) => Err("Dayline timed out. Check task state before retrying.".into()),
        };
        if let Some(response) = answer(&line, ask).await {
            writeln!(io::stdout(), "{response}").map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

pub(super) async fn request(builder: zbus::Result<Builder<'static>>, command: &str, args: &str) -> zbus::Result<String> {
    let bus = builder?.build().await?;
    bus.call_method(Some(NAME), PATH, Some(NAME), "Call", &(command, args)).await?.body().deserialize()
}

/// The result as JSON, or what went wrong.
pub(super) fn read(reply: &str) -> Result<String, String> {
    let reply: Map<String, Value> = serde_json::from_str(reply).unwrap_or_default();
    match (reply.get("error"), reply.get("result")) {
        (Some(Value::String(error)), _) => Err(error.clone()),
        (None, Some(result)) => Ok(result.to_string()),
        _ => Err("Could not read the Dayline D-Bus reply".into()),
    }
}

/// `None`: a notification, nothing is said to it.
pub(super) async fn answer(line: &[u8], ask: impl AsyncFnOnce(&str, String) -> Result<String, String>) -> Option<Value> {
    let failure = |id: &Value, code: i32, message: &str| Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
    let Ok(request) = serde_json::from_slice::<Value>(line) else { return failure(&Value::Null, -32700, "Parse error") };
    let (true, Some(method)) = (request["jsonrpc"] == "2.0", request["method"].as_str()) else { return failure(&Value::Null, -32600, "Invalid request") };
    let id = request.get("id")?;
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return failure(&Value::Null, -32600, "Invalid request id");
    }
    let none = Map::new();
    let Some(params) = request.get("params").map_or(Some(&none), Value::as_object) else { return failure(id, -32602, "Expected params object") };
    let result = match method {
        "initialize" => {
            let version = params.get("protocolVersion").map_or(Some("2025-06-18"), Value::as_str);
            let Some(version) = version else { return failure(id, -32602, "Invalid protocol version") };
            json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": { "name": "dayline", "version": "2" } })
        }
        "tools/list" => {
            let today = jiff::Zoned::now().strftime("%A %Y-%m-%d").to_string();
            let describe = |Tool { name, description, properties, required, .. }| json!({
                "name": name, "description": format!("Dayline, the user's calendar and reminders. {description} Today is {today}."),
                "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
            });
            json!({ "tools": tools().map(describe) })
        }
        "tools/call" => {
            let tool = tools().into_iter().find(|tool| params.get("name").is_some_and(|name| name == tool.name));
            let (Some(tool), Some(args)) = (tool, params.get("arguments").map_or(Some(&none), Value::as_object)) else {
                return failure(id, -32602, "Invalid tool or arguments");
            };
            if args.keys().any(|key| tool.properties.get(key).is_none()) || tool.required.iter().any(|key| !args.contains_key(*key)) {
                return failure(id, -32602, "Unknown or missing tool arguments");
            }
            let (error, text) = match ask(tool.command, Value::Object(args.clone()).to_string()).await { Ok(text) => (false, text), Err(text) => (true, text) };
            json!({ "content": [{ "type": "text", "text": text }], "isError": error })
        }
        "ping" => json!({}),
        _ => return failure(id, -32601, &format!("unknown method {method}")),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

struct Tool {
    name: &'static str,
    /// Its name on the bus.
    command: &'static str,
    description: &'static str,
    properties: Value,
    required: &'static [&'static str],
}

fn tools() -> [Tool; 6] {
    let task = json!({
        "text": { "type": "string", "description": "What to do" },
        "day": { "type": "string", "description": "YYYY-MM-DD; empty for an undated task" },
        "time": { "type": "string", "description": "HH:MM, 24h; needs day; a notification fires then; empty for all day" },
        "list": { "type": "string", "description": "List (category) title, see list_lists; default: the last one used" },
        "desc": { "type": "string", "description": "Notes" },
        "priority": { "type": "string", "enum": ["none", "high", "medium", "low"] },
        "flagged": { "type": "boolean" },
    });
    let id = json!({ "type": "integer", "description": "Task id from list_tasks" });
    let mut changed = task.clone();
    changed["id"] = id.clone();
    [
        Tool { name: "list_lists", command: "lists", description: "The user's task lists (categories), from iCloud Reminders. New lists are made on the iPhone.", properties: json!({}), required: &[] },
        Tool {
            name: "list_tasks", command: "tasks", description: "Tasks, open ones unless include_done. Without from/to: all, undated included.",
            properties: json!({
                "list": task["list"],
                "from": { "type": "string", "description": "YYYY-MM-DD, first day" },
                "to": { "type": "string", "description": "YYYY-MM-DD, last day" },
                "include_done": { "type": "boolean", "description": "Also tasks completed in the last 7 days" },
            }),
            required: &[],
        },
        Tool { name: "add_task", command: "add", description: "Add a task.", properties: task, required: &["text"] },
        Tool { name: "update_task", command: "update", description: "Change a task; only the fields given change. Setting list moves it.", properties: changed, required: &["id"] },
        Tool {
            name: "complete_task", command: "done", description: "Mark a task done (a repeating one moves to its next date), or reopen it with done=false.",
            properties: json!({ "id": id, "done": { "type": "boolean", "default": true } }), required: &["id"],
        },
        Tool { name: "delete_task", command: "delete", description: "Delete a task.", properties: json!({ "id": id }), required: &["id"] },
    ]
}
