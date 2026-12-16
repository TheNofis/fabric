#!/usr/bin/env python3
"""Dayline as an MCP server (stdio): lets an AI client read and manage notes. Plain stdlib, no SDK.

The running shell does the work (D-Bus action `dayline`, modules/dayline/api.py), so notes.json
keeps one writer and every change syncs to iCloud like one made in the panel.
    claude mcp add -s user dayline -- python3 ~/.config/fabric/dayline-mcp.py
"""

import ast
import json
import subprocess
import sys
from datetime import date

TASK = {
    "text": {"type": "string", "description": "What to do"},
    "day": {"type": "string", "description": "YYYY-MM-DD; empty for an undated task"},
    "time": {"type": "string", "description": "HH:MM, 24h; needs day; a notification fires then; empty for all day"},
    "list": {"type": "string", "description": "List (category) title, see list_lists; default: the last one used"},
    "desc": {"type": "string", "description": "Notes"},
    "priority": {"type": "string", "enum": ["none", "high", "medium", "low"]},
    "flagged": {"type": "boolean"},
}
ID = {"id": {"type": "integer", "description": "Task id from list_tasks"}}

# tool: (D-Bus command, description, properties, required)
TOOLS = {
    "list_lists": ("lists", "The user's task lists (categories), from iCloud Reminders. New lists are made on the iPhone.", {}, []),
    "list_tasks": ("tasks", "Tasks, open ones unless include_done. Without from/to: all, undated included.", {
        "list": TASK["list"],
        "from": {"type": "string", "description": "YYYY-MM-DD, first day"},
        "to": {"type": "string", "description": "YYYY-MM-DD, last day"},
        "include_done": {"type": "boolean", "description": "Also tasks completed in the last 7 days"},
    }, []),
    "add_task": ("add", "Add a task.", TASK, ["text"]),
    "update_task": ("update", "Change a task; only the fields given change. Setting list moves it.", {**ID, **TASK}, ["id"]),
    "complete_task": ("done", "Mark a task done (a repeating one moves to its next date), or reopen it with done=false.",
                      {**ID, "done": {"type": "boolean", "default": True}}, ["id"]),
    "delete_task": ("delete", "Delete a task.", ID, ["id"]),
}


def tools() -> list[dict]:
    today = f" Today is {date.today():%A %Y-%m-%d}."
    return [{"name": name, "description": "Dayline, the user's calendar and reminders. " + description + today,
             "inputSchema": {"type": "object", "properties": properties, "required": required, "additionalProperties": False}}
            for name, (_, description, properties, required) in TOOLS.items()]


def parse_reply(out: str) -> tuple[bool, str]:
    """Parse gdbus '(false, \'...\')' tuple without mutating JSON payloads inside the string."""
    flag, _, rest = out.strip()[1:-1].partition(",")
    text = ast.literal_eval(rest.strip())
    if flag.strip() not in ("true", "false") or not isinstance(text, str):
        raise ValueError("invalid gdbus reply")
    return flag.strip() == "true", text


def shell(command: str, args: dict) -> tuple[bool, str]:
    """(error, text) from the shell."""
    variant = json.dumps([command, json.dumps(args)])  # ASCII JSON strings are valid GVariant text
    result = subprocess.run(
        ["gdbus", "call", "--session", "--dest", "org.Fabric.fabric.fabric-shell", "--object-path", "/org/Fabric/fabric",
         "--method", "org.Fabric.fabric.InvokeAction", "dayline", variant],
        capture_output=True, text=True, timeout=10,
    )
    if result.returncode:
        return True, f"shell not reachable: {result.stderr.strip()}"
    missing, text = parse_reply(result.stdout)
    if missing:
        return True, text
    reply = json.loads(text)
    if not isinstance(reply, dict):
        raise ValueError("invalid Dayline reply")
    if "error" in reply:
        return True, str(reply["error"])
    return False, json.dumps(reply["result"], ensure_ascii=False)


def failure(request_id, code: int, message: str) -> dict:
    return {"jsonrpc": "2.0", "id": request_id, "error": {"code": code, "message": message}}


def handle(request: dict) -> dict | None:
    if not isinstance(request, dict) or request.get("jsonrpc") != "2.0" or not isinstance(request.get("method"), str):
        return failure(None, -32600, "Invalid request")
    if "id" not in request:
        return None
    request_id = request["id"]
    if type(request_id) not in (int, str):
        return failure(None, -32600, "Invalid request id")
    method, params = request["method"], request.get("params", {})
    if not isinstance(params, dict):
        return failure(request_id, -32602, "Expected params object")
    if method == "initialize":
        version = params.get("protocolVersion", "2025-06-18")
        if not isinstance(version, str):
            return failure(request_id, -32602, "Invalid protocol version")
        result = {"protocolVersion": version, "capabilities": {"tools": {}},
                  "serverInfo": {"name": "dayline", "version": "2"}}
    elif method == "tools/list":
        result = {"tools": tools()}
    elif method == "tools/call":
        name, args = params.get("name"), params.get("arguments", {})
        if not isinstance(name, str) or name not in TOOLS or not isinstance(args, dict):
            return failure(request_id, -32602, "Invalid tool or arguments")
        command, _, properties, required = TOOLS[name]
        if args.keys() - properties.keys() or not args.keys() >= set(required):
            return failure(request_id, -32602, "Unknown or missing tool arguments")
        try:
            error, text = shell(command, args)
        except subprocess.TimeoutExpired:
            error, text = True, "Dayline timed out. Check task state before retrying."
        except (OSError, ValueError, SyntaxError, KeyError, TypeError, RecursionError):
            error, text = True, "Could not read the Dayline D-Bus reply"
        result = {"content": [{"type": "text", "text": text}], "isError": error}
    elif method == "ping":
        result = {}
    else:
        return failure(request_id, -32601, f"unknown method {method}")
    return {"jsonrpc": "2.0", "id": request_id, "result": result}


def process(line: bytes) -> dict | None:
    try:
        request = json.loads(line)
    except (ValueError, RecursionError):
        return failure(None, -32700, "Parse error")
    return handle(request)


if __name__ == "__main__":
    for line in sys.stdin.buffer:
        if line.strip() and (response := process(line)):
            print(json.dumps(response), flush=True)
