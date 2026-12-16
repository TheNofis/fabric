"""Text inputs: an entry with its own placeholder, the masked password entry and the rounded field around it."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.entry import Entry
from fabric.widgets.eventbox import EventBox
from fabric.widgets.overlay import Overlay
from gi.repository import Gtk

from shared.widgets import cursor, flag, text


def track_focus(entry: Entry, container: Gtk.Widget) -> None:
    """Mirror entry focus onto a rounded parent (.ui-input / .ui-field) since GTK3 has no :focus-within."""
    tracked: set[int] = getattr(container, "_tracked_entries", set())
    if id(entry) in tracked:
        return
    tracked.add(id(entry))
    container._tracked_entries = tracked  # type: ignore[attr-defined]
    entries: list[Entry] = getattr(container, "_focus_entries", [])
    entries.append(entry)
    container._focus_entries = entries  # type: ignore[attr-defined]
    update = lambda *_: flag(container, "focused", any(item.has_focus() for item in entries)) or False
    entry.connect_after("focus-in-event", update)
    entry.connect_after("focus-out-event", update)


def input_box(child: Box, entry: Entry, *extra_entries: Entry, classes: tuple[str, ...] = ("ui-input",)) -> EventBox:
    """Wrap an input container so the entire field carries the text cursor, focuses `entry` on click,
    and gets `.focused` while any of its entries holds focus. Styles stay on the inner `Box` because
    GTK3 `EventBox` ignores CSS padding, border, and min-width during size negotiation."""
    for name in classes:
        child.get_style_context().add_class(name)
    box = EventBox(
        events="button-press",
        child=child,
        on_button_press_event=lambda _w, event: (event.button == 1 and entry.is_sensitive() and entry.grab_focus()) or False,
    )
    cursor(box, "text", when=entry)
    for item in (entry, *extra_entries):
        track_focus(item, child)
    return box


def password_entry(on_activate: Callable[[], Any]) -> Entry:
    entry = Entry(h_expand=True, style_classes=("ui-field-entry",))
    entry.get_accessible().set_name("Password")
    entry.set_visibility(False)  # Fabric's Entry ignores a visibility kwarg
    entry.set_invisible_char("●")
    entry.connect("activate", lambda *_: on_activate())
    return entry


class HintEntry(Overlay):
    """Entry with its own placeholder, shown while the entry is empty: GTK3 hides an Entry's
    placeholder while it has focus, and these entries always have it. .entry is the Entry."""

    def __init__(self, hint: str, *classes: str, hint_class: str = "ui-entry-hint"):
        self.entry = Entry(h_expand=True, style_classes=classes)
        self.entry.get_accessible().set_name(hint)
        self.hint = text(hint, hint_class, xalign=0)
        self.hint.set_no_show_all(True)  # a show_all() of the panel must not put it over typed text
        super().__init__(child=self.entry, overlays=[self.hint], h_expand=True)
        self.set_overlay_pass_through(self.hint, True)
        self.entry.connect("changed", lambda *_: self.hint.set_visible(not self.entry.get_text()))
        self.connect("realize", self._bind_ancestor_focus)

    def _bind_ancestor_focus(self, *_: Any) -> None:
        parent = self.get_parent()
        while parent is not None:
            ctx = parent.get_style_context()
            if ctx.has_class("ui-input") or ctx.has_class("ui-field"):
                track_focus(self.entry, parent)
                break
            parent = parent.get_parent()


def password_field(entry: Entry, *extra: Gtk.Widget, classes: tuple[str, ...] = ()) -> EventBox:
    """Lock icon + entry (+ extra widgets on the right, e.g. the keyboard layout)."""
    inner = Box(spacing=10, children=[text("\U000F033E", "ui-field-icon"), entry, *extra])  # nf-md-lock
    return input_box(inner, entry, classes=("ui-field", *classes))
