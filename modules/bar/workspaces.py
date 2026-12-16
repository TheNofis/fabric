"""Workspaces over Hyprland's IPC (services/hyprland.py), in-process: no hyprctl/jq per event."""

from __future__ import annotations

from typing import Any

from gi.repository import GLib

from services import hyprland, mock
from services.state import State


def hyprland_workspaces(workspaces: list[dict[str, Any]], monitors: list[dict[str, Any]], urgent: set[int]) -> list[dict[str, Any]]:
    """value: [{id, name, focused, visible, urgent, output}]; special workspaces (negative ids) are left out."""
    shown = {m["activeWorkspace"]["id"] for m in monitors}
    focused = next((m["activeWorkspace"]["id"] for m in monitors if m.get("focused")), None)
    return [
        {"id": w["id"], "name": w["name"], "focused": w["id"] == focused, "visible": w["id"] in shown,
         "urgent": w["id"] in urgent and w["id"] != focused, "output": w["monitor"]}
        for w in sorted(workspaces, key=lambda w: w["id"]) if w["id"] > 0
    ]


def relevant(event: str) -> bool:
    """Events that move or change workspaces; v1 and v2 of one change both arrive, refresh() runs once for them."""
    return event == "reconnect" or "workspace" in event or "mon" in event or event == "activespecial"


class Workspaces(State):
    """Read whole on the first relevant socket2 event of a main-loop iteration: a switch sends
    workspace, workspacev2 and focusedmon at once, and they cost one pair of queries."""

    def __init__(self):
        super().__init__([])
        self.urgent: set[int] = set()
        self.pending = 0
        if mock.ENABLED:
            self.emit(mock.json_for("workspaces"))
            return
        hyprland.Events.subscribe(self.on_event)

    def on_event(self, event: str, data: str) -> None:
        if event == "urgent":
            address = "0x" + data.removeprefix("0x")
            client = next((c for c in hyprland.query("clients") or [] if c.get("address") == address), None)
            if client:
                self.urgent.add(client["workspace"]["id"])
        elif not relevant(event):
            return
        if not self.pending:
            self.pending = GLib.idle_add(self.refresh)

    def refresh(self) -> bool:
        self.pending = 0
        workspaces, monitors = hyprland.query("workspaces"), hyprland.query("monitors")
        if workspaces is not None and monitors is not None:
            self.urgent -= {m["activeWorkspace"]["id"] for m in monitors if m.get("focused")}  # seen: no longer urgent
            self.emit(hyprland_workspaces(workspaces, monitors, self.urgent))
        return False


def focus(workspace: int | str) -> None:
    """Buttons use numeric IDs, scrolling uses a monitor-relative selector."""
    target = str(workspace) if isinstance(workspace, int) else hyprland.lua_string(workspace)
    hyprland.dispatch(f"hl.dsp.focus({{ workspace = {target} }})")


def check() -> None:
    monitors = [{"name": "DP-1", "focused": True, "activeWorkspace": {"id": 2}}, {"name": "HDMI-A-1", "focused": False, "activeWorkspace": {"id": 5}}]
    spaces = [{"id": 5, "name": "5", "monitor": "HDMI-A-1"}, {"id": 2, "name": "2", "monitor": "DP-1"},
              {"id": 1, "name": "1", "monitor": "DP-1"}, {"id": -98, "name": "special:magic", "monitor": "DP-1"}]
    assert hyprland_workspaces(spaces, monitors, {1, 2}) == [
        {"id": 1, "name": "1", "focused": False, "visible": False, "urgent": True, "output": "DP-1"},
        {"id": 2, "name": "2", "focused": True, "visible": True, "urgent": False, "output": "DP-1"},
        {"id": 5, "name": "5", "focused": False, "visible": True, "urgent": False, "output": "HDMI-A-1"}]
    assert [relevant(e) for e in ("workspacev2", "focusedmon", "activewindow", "windowtitle", "reconnect")] == [True, True, False, False, True]
