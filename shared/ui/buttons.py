"""Buttons shared by panels."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from fabric.widgets.button import Button
from gi.repository import Gdk, GLib, Gtk

from shared.widgets import cursor, flag, text


def button(label: str, on_clicked: Callable[..., Any] | None, *classes: str, primary: bool = False) -> Button:
    """Dialog/form button; primary = the accent-filled default action."""
    widget = Button(label=label, style_classes=("ui-button", *classes, *(("primary",) if primary else ())))
    if on_clicked is not None:
        widget.connect("clicked", on_clicked)
    return cursor(widget, "pointer")


def icon_button(glyph: str, on_clicked: Callable[..., Any] | None, *classes: str, tooltip: str | None = None, focusable: bool = True) -> Button:
    """Glyph button; focusable by default so keyboard users can reach every action."""
    widget = Button(style_classes=classes, child=text(glyph), tooltip_text=tooltip)
    if on_clicked is not None:  # None: the caller wires the click (Confirm)
        widget.connect("clicked", on_clicked)

    def name(*_: Any) -> None:
        widget.get_accessible().set_name(widget.get_tooltip_text() or widget.get_child().get_text())

    name()
    widget.connect("notify::tooltip-text", name)
    if not focusable:
        widget.set_can_focus(False)
    return cursor(widget, "pointer")


def nav_button(glyph: str, on_clicked: Callable[..., Any], focusable: bool = True) -> Button:
    """Month arrow."""
    title = "Previous month" if glyph == "\uf053" else "Next month"
    return icon_button(glyph, on_clicked, "ui-nav", "ui-nav-arrow", tooltip=title, focusable=focusable)


class Confirm:
    """Two clicks for a destructive action: the first arms `button` (flag "armed", on_arm(True)),
    the second runs on_confirm. Disarms on timeout, focus loss, unmap or pointer exit."""

    def __init__(self, button: Gtk.Button, on_confirm: Callable[[], Any], on_arm: Callable[[bool], Any] | None = None, area: Gtk.Widget | None = None, *, prompt: str = "Delete?"):
        self.button = button
        if on_arm is None:
            label = button.get_child()
            original, tooltip = label.get_text(), button.get_tooltip_text()

            def on_arm(on: bool) -> None:
                label.set_text(prompt if on else original)
                button.set_tooltip_text("Activate again to confirm" if on else tooltip)

        self.on_arm = on_arm
        self.armed, self.timer = False, 0

        def clicked(*_: Any) -> None:
            if self.armed:
                self.arm(False)
                on_confirm()
            else:
                self.arm(True)

        button.connect("clicked", clicked)
        button.connect("focus-out-event", lambda *_: self.arm(False))
        button.connect("unmap", lambda *_: self.arm(False))
        (area or button).connect("leave-notify-event", lambda _widget, event: event.detail != Gdk.NotifyType.INFERIOR and self.arm(False))
        button.connect("destroy", lambda *_: self.timer and GLib.source_remove(self.timer))

    def arm(self, on: bool) -> bool:
        if self.armed == on:
            return False
        if self.timer:
            GLib.source_remove(self.timer)
        self.timer = GLib.timeout_add_seconds(3, self._expire) if on else 0
        self.armed = on
        flag(self.button, "armed", on)
        self.on_arm(on)
        return False

    def _expire(self) -> bool:
        self.timer = 0
        return self.arm(False)
