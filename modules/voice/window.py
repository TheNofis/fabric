"""Voice input overlay (Super+V): scripts/voice.py types each phrase into the focused field."""

from __future__ import annotations

from typing import Any

from fabric.widgets.box import Box
from gi.repository import Pango

from services.monitors import Monitor
from services.state import JsonState
from shared.constants import CONTENT_GAP
from shared.ui import icon_button
from shared.widgets import flag, text
from shared.window import OverlayWindow, focused_monitor


class VoiceWindow(OverlayWindow):
    """Doesn't take focus (OverlayWindow), so typed text lands in the field that had it."""

    def __init__(self, monitor: Monitor, voice: JsonState):
        self.voice = voice
        self.icon = text("󰍬", "voice-osd-icon")
        self.label = text("Loading model… · Super+V to stop", "voice-osd-text", xalign=0)
        self.label.set_ellipsize(Pango.EllipsizeMode.START)  # the newest words stay visible
        self.label.set_hexpand(True)
        stop = icon_button("×", lambda *_: self.stop(), "voice-osd-close", tooltip="Stop voice input (Super+V)")
        body = Box(spacing=10, style_classes=("volume-osd", "voice-osd"), children=[self.icon, self.label, stop])
        super().__init__(
            monitor,
            title="fabric-voice",
            anchor="bottom",
            margin=(0, 0, CONTENT_GAP, 0),
            size=(460, 58),
            child=body,
        )
        voice.subscribe(self.update)

    def update(self, value: dict[str, Any]) -> None:
        state = value.get("state")
        flag(self.icon, "speaking", state == "speaking")
        flag(self.icon, "error", state == "error")
        if state == "loading":
            self.label.set_text("Loading model… · Super+V to stop")
        elif state == "error":
            self.label.set_text(value.get("error") or "Voice input unavailable")
        elif state == "speaking":
            self.label.set_text(value.get("partial") or "Listening…")
        else:
            last = value.get("last")
            self.label.set_text(f"Listening · {last}" if last else "Listening… speak naturally · Super+V to stop")
        flag(self.label, "muted", state not in ("speaking", "error"))
        flag(self.label, "failed", state == "error")

    def stop(self) -> None:
        if self.get_visible():
            self.hide()
            self.voice.stop()
            self.voice.emit({"state": "loading"})  # next open starts from a fresh process

    def toggle(self) -> None:
        if self.get_visible():
            self.stop()
        else:
            if target := focused_monitor():
                self.move_to_monitor(target)
            self.show_all()
            self.voice.start()
