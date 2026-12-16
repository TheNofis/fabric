"""Dayline stdio and D-Bus failures, without a running shell."""
import json
import runpy
import subprocess
import sys
from pathlib import Path
from unittest.mock import patch

server = Path(__file__).with_name("dayline-mcp.py")
lines = b'bad\n[]\n{"jsonrpc":"2.0","id":2,"method":"ping"}\n'
out = subprocess.check_output([sys.executable, server], input=lines)
bad, invalid, pong = map(json.loads, out.splitlines())
assert bad["error"]["code"] == -32700 and invalid["error"]["code"] == -32600
assert pong == {"jsonrpc": "2.0", "id": 2, "result": {}}

handle = runpy.run_path(str(server))["handle"]
call = {"jsonrpc": "2.0", "method": "tools/call", "params": {"name": "list_tasks"}}
with patch("subprocess.run") as run:
    assert handle(call) is None
    assert handle(dict(call, id=1, params={"name": []}))["error"]["code"] == -32602
    assert handle(dict(call, id=1, params={"name": "delete_task"}))["error"]["code"] == -32602
    assert handle(dict(call, id=1, params={"name": "list_tasks", "arguments": {"bad": 1}}))["error"]["code"] == -32602
    run.assert_not_called()
    call["id"] = 1
    run.side_effect = subprocess.TimeoutExpired("gdbus", 10)
    assert handle(call)["result"]["isError"]
    run.side_effect = None
    run.return_value.returncode = 0
    run.return_value.stdout = "bad"
    assert handle(call)["result"]["isError"]
    run.return_value.stdout = f"(false, {json.dumps({'result': ['true', 'false']})!r})"
    assert json.loads(handle(call)["result"]["content"][0]["text"]) == ["true", "false"]
print("Dayline MCP: ok")
