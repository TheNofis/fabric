"""Password dialogs: polkit (admin rights for pkexec, systemctl, GParted...),
gnome-keyring (unlocking or creating a keyring, e.g. when a browser starts) and
SSH askpass (key passphrases and confirmations for ssh, ssh-add, git).

One AuthWindow per agent. The agent calls open/prompt/error/close and gets
respond(password, chosen) or cancel() back.
"""

from __future__ import annotations

from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.entry import Entry
from gi.repository import Gtk

from services.monitors import Monitor
from shared.constants import CONTENT_GAP
from shared.ui import button, icon_button, password_entry, password_field
from shared.widgets import cursor, flag, say, text, wrapped
from shared.window import Centered, PopupScroll, PopupWindow, focused_monitor

SCROLL_INSET = CONTENT_GAP + 16  # leave the rounded .auth corners outside the viewport


def _password_entry(on_activate: Any, *extra: Gtk.Widget) -> tuple[Entry, Gtk.Widget]:
    entry = password_entry(on_activate)
    box = password_field(entry, *extra)
    box.set_no_show_all(True)
    return entry, box


class AuthWindow(PopupWindow):
    outside_click_closes = False  # a stray click must not cancel a sudo prompt

    def __init__(self, monitor: Monitor, keyboard: Any):
        self.agent: Any = None
        self.failure, self.busy, self.caps, self.layout = "", False, False, "US"
        self.revealed = False
        self.title = wrapped("", "auth-title", chars=30, xalign=0.5)
        self.title.set_justify(Gtk.Justification.CENTER)
        self.message = wrapped("", "auth-message", chars=44, xalign=0.5)
        self.message.set_justify(Gtk.Justification.CENTER)
        self.label = wrapped("", "auth-label", chars=40)
        self.repeat_label = text("Confirm password", "auth-label", xalign=0)
        for label in (self.message, self.label, self.repeat_label):
            label.set_no_show_all(True)
        self.layout_badge = text("US", "auth-layout")
        self.layout_badge.set_valign(Gtk.Align.CENTER)
        self.reveal_button = icon_button("\U000F0208", self._toggle_reveal, "auth-reveal", tooltip="Show password")  # nf-md-eye
        self.entry, self.input = _password_entry(self._next, self.layout_badge, self.reveal_button)
        self.repeat, self.repeat_input = _password_entry(self._submit)  # new keyring: type it twice
        self.repeat.connect("changed", self._repeat_changed)
        self.choice = cursor(Gtk.CheckButton(), "pointer")
        self.choice_label = wrapped("", "ui-detail", chars=36)
        self.choice.add(self.choice_label)
        self.choice.get_style_context().add_class("auth-check")
        self.choice.set_no_show_all(True)
        self.hint = wrapped("", "ui-hint", chars=40)
        self.hint.set_no_show_all(True)
        self.cancel_button = button("Cancel", lambda *_: self.hide())
        self.ok_button = button("Authenticate", lambda *_: self._submit(), primary=True)
        panel = Box(
            orientation="v",
            spacing=10,
            style_classes=("auth-form",),
            children=[
                text("\U000F0483", "auth-icon"),  # nf-md-shield_lock
                self.title,
                self.message,
                self.label,
                self.input,
                self.repeat_label,
                self.repeat_input,
                self.hint,
                self.choice,
                Box(spacing=8, h_align="end", children=[self.cancel_button, self.ok_button]),
            ],
        )
        # dismissible: takes the keyboard while open; Esc cancels
        self.scroll = PopupScroll(panel, monitor.height - 2 * SCROLL_INSET)
        frame = Box(orientation="v", style_classes=("auth",), children=[self.scroll])
        super().__init__(monitor, title="fabric-auth", dismissible=True, anchor="", child=frame)
        Centered.also_dim(self)
        keyboard.subscribe(self._on_keyboard)
        self.connect("map-event", lambda *_: self._focus())
        self.connect("hide", self._dismiss)

    def _dismiss(self, *_: Any) -> None:
        for entry in (self.entry, self.repeat):
            entry.set_text("")
            entry.set_visibility(False)
        if self.agent is not None:
            self.agent.cancel()

    def _on_keyboard(self, value: dict[str, Any]) -> None:
        self.caps = bool(value.get("caps"))
        self.layout = str(value.get("layout", "us")).upper()
        self.layout_badge.set_text(self.layout)
        flag(self.layout_badge, "non-us", self.layout != "US")
        self._update_hint()

    def _toggle_reveal(self, *_: Any) -> None:
        self.revealed = not self.revealed
        self.entry.set_visibility(self.revealed)
        self.repeat.set_visibility(self.revealed)
        self.reveal_button.get_child().set_text("\U000F0209" if self.revealed else "\U000F0208")
        self.reveal_button.set_tooltip_text("Hide password" if self.revealed else "Show password")
        self.entry.grab_focus()
        self.entry.set_position(-1)

    # agent callbacks
    def open(self, title: str, message: str) -> None:
        if target := focused_monitor():
            self.move_to_monitor(target)
            self.scroll.set_max_content_height(target.height - 2 * SCROLL_INSET)
        self.scroll.get_vadjustment().set_value(0)
        self.title.set_text(title)
        self.message.set_text(message)
        self.message.set_visible(bool(message))
        self.failure = ""
        self._set_busy(False)
        flag(self.input, "failed", False)
        flag(self.repeat_input, "failed", False)
        self.show_all()

    def prompt(self, label: str, echo: bool = False, password: bool = True, repeat: bool = False,
               choice: str = "", chosen: bool = False, ok: str = "Authenticate", cancel: str = "Cancel") -> None:
        self.entry.get_accessible().set_name(label or "Password")
        self.repeat.get_accessible().set_name("Confirm password")
        self.label.set_text(label)
        self.label.set_visible(bool(label))
        self.input.set_visible(password)
        self.repeat_label.set_visible(password and repeat)
        self.repeat_input.set_visible(password and repeat)
        self.revealed = echo
        self.entry.set_visibility(echo)
        self.repeat.set_visibility(echo)
        self.reveal_button.set_visible(not echo)
        self.reveal_button.get_child().set_text("\U000F0208")
        self.reveal_button.set_tooltip_text("Show password")
        for entry in (self.entry, self.repeat):
            entry.set_text("")
        self.choice_label.set_text(choice)
        self.choice.get_accessible().set_name(choice)
        self.choice.set_active(chosen)
        self.choice.set_visible(bool(choice))
        self.ok_button.set_label(ok)
        self.cancel_button.set_label(cancel)
        self._set_busy(False)
        self._focus()

    def error(self, value: str) -> None:
        self.failure = value.strip()
        self._update_hint()
        flag(self.input, "failed", True)

    def close(self) -> None:
        self.hide()  # the agent already finished the request, so the hide handler's cancel is a no-op

    def _focus(self) -> None:
        (self.entry if self.input.get_visible() else self.ok_button).grab_focus()

    def _set_busy(self, busy: bool) -> None:
        self.busy = busy
        for widget in (self.entry, self.repeat, self.choice, self.ok_button):
            widget.set_sensitive(not busy)
        self._update_hint()

    def _update_hint(self) -> None:
        if self.busy:
            parts = ["Checking…"]
        else:
            parts = [self.failure] if self.failure else []
            if self.caps and self.input.get_visible():
                parts.append("Caps Lock is on")
        say(self.hint, " · ".join(parts), bool(self.failure) and not self.busy)

    def _next(self) -> None:
        if self.repeat_input.get_visible() and not self.repeat.get_text():
            self.repeat.grab_focus()
        else:
            self._submit()

    def _repeat_changed(self, *_: Any) -> None:
        if self.repeat_input.get_style_context().has_class("failed"):
            self.failure = ""
            flag(self.repeat_input, "failed", False)
            self._update_hint()

    def _submit(self) -> None:
        if not self.ok_button.get_sensitive() or self.agent is None:
            return
        password = self.entry.get_text()
        if self.repeat_input.get_visible() and password != self.repeat.get_text():
            self.failure = "Passwords do not match"
            self._update_hint()
            flag(self.input, "failed", False)
            flag(self.repeat_input, "failed", True)
            self.repeat.grab_focus()
            return
        self.failure = ""
        self._set_busy(True)
        flag(self.input, "failed", False)
        flag(self.repeat_input, "failed", False)
        self.agent.respond(password, self.choice.get_active())
        for entry in (self.entry, self.repeat):
            entry.set_text("")
