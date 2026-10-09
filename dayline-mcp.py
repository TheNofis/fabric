#!/usr/bin/env python3
"""Dayline as an MCP server (stdio): lets an AI client add notes. Plain stdlib, no SDK.

The running shell does the write (D-Bus action `dayline-add`), so notes.json keeps one writer
and the note syncs to iCloud like one typed in the panel.
    claude mcp add -s user dayline -- python3 ~/.config/fabric/dayline-mcp.py
"""

import ast
import json
import subprocess
import sys
from datetime import date


def tools() -> list[dict]:
    return [{
        "name": "add_task",
        "description": f"Add a task/reminder to Dayline, the user's calendar (synced to iCloud Reminders). Today is {date.today():%A %Y-%m-%d}.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": {"type": "string", "description": "What to do"},
                "day": {"type": "string", "description": "YYYY-MM-DD; omit for an undated task"},
                "time": {"type": "string", "description": "HH:MM, 24h; needs day; a notification fires then"},
            },
            "required": ["text"],
        },
    }]


def add_task(text: str, day: str = "", time: str = "") -> tuple[bool, str]:
    """(error, message) from the shell."""
    args = json.dumps([text, day, time])  # ASCII JSON strings are valid GVariant text
    result = subprocess.run(
        ["gdbus", "call", "--session", "--dest", "org.Fabric.fabric.fabric-shell", "--object-path", "/org/Fabric/fabric",
         "--method", "org.Fabric.fabric.InvokeAction", "dayline-add", args],
        capture_output=True, text=True, timeout=10,
    )
    if result.returncode:
        return True, f"shell not reachable: {result.stderr.strip()}"
    out = result.stdout.strip()  # "(false, 'added: ...')"
    return ast.literal_eval("(" + out[1:].replace("true", "True", 1).replace("false", "False", 1))


def handle(request: dict) -> dict | None:
    method, params = request.get("method"), request.get("params") or {}
    if method == "initialize":
        result = {"protocolVersion": params.get("protocolVersion", "2025-06-18"), "capabilities": {"tools": {}},
                  "serverInfo": {"name": "dayline", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": tools()}
    elif method == "tools/call" and params.get("name") == "add_task":
        args = params.get("arguments") or {}
        error, message = add_task(str(args.get("text", "")), str(args.get("day", "")), str(args.get("time", "")))
        result = {"content": [{"type": "text", "text": message}], "isError": error}
    elif method == "ping":
        result = {}
    elif "id" not in request:
        return None  # a notification (notifications/initialized and the like)
    else:
        return {"jsonrpc": "2.0", "id": request["id"], "error": {"code": -32601, "message": f"unknown method {method}"}}
    return {"jsonrpc": "2.0", "id": request.get("id"), "result": result}


for line in sys.stdin:
    if line.strip() and (response := handle(json.loads(line))):
        print(json.dumps(response), flush=True)
