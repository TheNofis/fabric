"""List rows: devices, networks."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from gi.repository import Gtk

from shared.ui.segmented import Glider
from shared.widgets import cursor, line, text


def row_list() -> Box:
    """Column of list_rows; bleeds into the panel padding so row fills line up with the text.
    The default row's fill is a thumb that glides to the new default when it changes."""
    rows = Box(orientation="v", spacing=2, style_classes=("ui-rows",))
    rows.glider = Glider(rows, "ui-row-thumb", follow="default")
    return rows


def list_row(icon: str, label: str, end: Gtk.Widget, *, classes: tuple[str, ...] = (), icon_classes: tuple[str, ...] = (),
             on_clicked: Callable[..., Any] | None = None, tooltip: str | None = None,
             on_menu: Callable[[], Any] | None = None) -> Button:
    """Device/network row: icon, ellipsized title, `end` on the right. No on_clicked = insensitive; on_menu = right click."""
    title = line(label, "ui-row-title")
    button = Button(
        child=Box(spacing=10, children=[text(icon, "ui-row-icon", *icon_classes), title, end]),
        tooltip_text=f"{tooltip} · {label}" if tooltip and label not in tooltip else tooltip or label,
        style_classes=("ui-row", *classes),
    )
    button.get_accessible().set_name(label)
    if on_clicked is None:
        button.set_sensitive(False)
    else:
        button.connect("clicked", on_clicked)
    if on_menu is not None:
        button.connect("button-press-event", lambda _widget, event: event.button == 3 and (on_menu() or True))
        button.connect("popup-menu", lambda *_: on_menu() or True)
    lift_inner(button)
    return cursor(button, "pointer")


def lift_inner(row: Gtk.Button) -> None:
    """GTK3 maps a button's input window above its children: once `row` is mapped, raise the
    buttons inside it (delete, options, a copy chip) back on top, or the row takes their clicks."""
    row.connect_after("map", lambda *_: _lift(row.get_child()))
    row.connect("focus", _focus_inner)


def _focus_inner(row: Gtk.Button, direction: Gtk.DirectionType) -> bool:
    # GtkButton normally ends the Tab chain at the row, skipping its inner actions.
    if direction == Gtk.DirectionType.TAB_FORWARD and (row.is_focus() or row.get_focus_child()):
        row.stop_emission_by_name("focus")
        return row.get_child().child_focus(direction)
    if direction == Gtk.DirectionType.TAB_BACKWARD and not row.is_focus():
        return row.get_child().child_focus(direction)
    return False


def _lift(widget: Gtk.Widget) -> None:
    if isinstance(widget, Gtk.Button) and widget.get_event_window():
        widget.get_event_window().raise_()
    if isinstance(widget, Gtk.Container):
        for child in widget.get_children():
            _lift(child)
