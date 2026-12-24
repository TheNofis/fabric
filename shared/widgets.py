"""Small widget helpers reused across modules: labels, flags, glyphs, dates, hover reveal.
Commands: services/proc.py (processes), services/audio.py (volume)."""

from __future__ import annotations

from datetime import date, datetime, timedelta
from math import pi
from typing import Any, TypeVar

import cairo
from fabric.widgets.box import Box
from fabric.widgets.eventbox import EventBox
from fabric.widgets.label import Label
from fabric.widgets.revealer import Revealer
from gi.repository import Gdk, GdkPixbuf, GLib, Gtk, Pango

W = TypeVar("W", bound=Gtk.Widget)

_CURSOR_FALLBACKS: dict[str, tuple[str, ...]] = {
    "pointer": ("pointer", "hand2"),
    "text": ("text", "xterm"),
    "grab": ("grab", "hand1", "pointer"),
    "grabbing": ("grabbing", "closedhand", "fleur", "pointer"),
    "default": ("default", "left_ptr"),
}
_CURSORS: dict[tuple[Gdk.Display, str], Gdk.Cursor | None] = {}


def gdk_cursor(display: Gdk.Display | None, name: str) -> Gdk.Cursor | None:
    if display is None:
        return None
    key = (display, name)
    if key not in _CURSORS:
        found = None
        for candidate in _CURSOR_FALLBACKS.get(name, (name,)):
            found = Gdk.Cursor.new_from_name(display, candidate)
            if found is not None:
                break
        _CURSORS[key] = found
    return _CURSORS[key]


def cursor(widget: W, name: str = "pointer", *, active: str | None = None, when: Gtk.Widget | None = None) -> W:
    """Attach a Gdk.Cursor to an interactive widget; insensitive widgets fall back to default."""
    widget._cursor_name = name  # type: ignore[attr-defined]
    source = when or widget
    state: dict[str, Any] = {"window": None, "inside": False, "dragging": False}

    def enabled() -> bool:
        return widget.is_sensitive() and source.is_sensitive()

    def pick_cursor(target: Gdk.Window) -> Gdk.Cursor | None:
        if not enabled():
            return None
        chosen = active if active and state["dragging"] else name
        return gdk_cursor(target.get_display(), chosen)

    if isinstance(widget, Gtk.Button) or widget.get_has_window():
        def own_window() -> Gdk.Window | None:
            return widget.get_event_window() if isinstance(widget, Gtk.Button) else widget.get_window()

        def apply(*_: Any) -> None:
            if window := own_window():
                window.set_cursor(pick_cursor(window))

        widget.connect("realize", apply)
        widget.connect("state-flags-changed", apply)
        if source is not widget:
            source.connect("state-flags-changed", apply)
        if active:
            widget.add_events(Gdk.EventMask.BUTTON_PRESS_MASK | Gdk.EventMask.BUTTON_RELEASE_MASK)
            widget.connect("button-press-event", lambda _w, e: (e.button == 1 and (state.__setitem__("dragging", True) or apply())) or False)
            widget.connect("button-release-event", lambda _w, e: (e.button == 1 and (state.__setitem__("dragging", False) or apply())) or False)
        if widget.get_realized():
            apply()
        return widget

    mask = Gdk.EventMask.ENTER_NOTIFY_MASK | Gdk.EventMask.LEAVE_NOTIFY_MASK
    if active:
        mask |= Gdk.EventMask.BUTTON_PRESS_MASK | Gdk.EventMask.BUTTON_RELEASE_MASK
    widget.add_events(mask)

    def refresh_private() -> None:
        if window := state["window"]:
            window.set_cursor(pick_cursor(window) if (state["inside"] or state["dragging"]) else None)

    def on_enter(_w: Gtk.Widget, event: Gdk.EventCrossing) -> bool:
        state["window"] = event.window
        state["inside"] = True
        refresh_private()
        return False

    def on_leave(_w: Gtk.Widget, event: Gdk.EventCrossing) -> bool:
        if event.detail != Gdk.NotifyType.INFERIOR:
            state["inside"] = False
            if not state["dragging"]:
                if window := state["window"]:
                    window.set_cursor(None)
                state["window"] = None
        return False

    widget.connect("enter-notify-event", on_enter)
    widget.connect("leave-notify-event", on_leave)
    widget.connect("state-flags-changed", lambda *_: refresh_private())
    if source is not widget:
        source.connect("state-flags-changed", lambda *_: refresh_private())
    if active:
        def on_press(_w: Gtk.Widget, event: Gdk.EventButton) -> bool:
            if event.button == 1 and enabled():
                state["window"] = event.window
                state["dragging"] = True
                refresh_private()
            return False

        def on_release(_w: Gtk.Widget, event: Gdk.EventButton) -> bool:
            if event.button == 1:
                state["dragging"] = False
                refresh_private()
                if not state["inside"]:
                    state["window"] = None
            return False

        widget.connect("button-press-event", on_press)
        widget.connect("button-release-event", on_release)
    return widget


def scroll_up(event: Gdk.EventScroll) -> bool:
    return event.direction == Gdk.ScrollDirection.UP


def css(widget: Gtk.Widget, *classes: str) -> Gtk.Widget:
    for name in classes:
        widget.get_style_context().add_class(name)
    return widget


def flag(widget: Gtk.Widget, name: str, enabled: bool) -> None:
    context = widget.get_style_context()
    (context.add_class if enabled else context.remove_class)(name)


def square(pixbuf: GdkPixbuf.Pixbuf, size: int) -> GdkPixbuf.Pixbuf:
    width, height = pixbuf.get_width(), pixbuf.get_height()
    side = min(width, height)
    crop = pixbuf.new_subpixbuf((width - side) // 2, (height - side) // 2, side, side)
    return crop.scale_simple(size, size, GdkPixbuf.InterpType.BILINEAR)


def rounded(pixbuf: GdkPixbuf.Pixbuf) -> Gtk.Image:
    # GTK3 CSS border-radius doesn't clip images: clip with cairo instead
    size = pixbuf.get_width()
    radius = size / 4
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, size, size)
    cr = cairo.Context(surface)
    for x, y, angle in ((size - radius, radius, -0.5), (size - radius, size - radius, 0), (radius, size - radius, 0.5), (radius, radius, 1)):
        cr.arc(x, y, radius, angle * pi, (angle + 0.5) * pi)
    cr.close_path()
    cr.clip()
    Gdk.cairo_set_source_pixbuf(cr, pixbuf, 0, 0)
    cr.paint()
    return Gtk.Image.new_from_surface(surface)


def text(value: str = "", *classes: str, xalign: float | None = None) -> Label:
    label = Label(label=value, style_classes=classes)
    if xalign is not None:
        label.set_xalign(xalign)
    return label


def line(value: str, *classes: str, lines: int = 1, chars: int = 1, xalign: float = 0) -> Label:
    """Label that never widens its column: ellipsized after `lines` lines; chars caps its natural width."""
    label = text(value, *classes, xalign=xalign)
    label.set_ellipsize(Pango.EllipsizeMode.END)
    label.set_max_width_chars(chars)  # the column, not the text, sets the width
    label.set_hexpand(True)
    if lines > 1:
        label.set_line_wrap(True)
        label.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
        label.set_lines(lines)
    return label


def wrapped(value: str, *classes: str, chars: int, xalign: float = 0) -> Label:
    """Label that wraps at `chars` (inside a long word too) instead of widening its column."""
    label = text(value, *classes, xalign=xalign)
    label.set_line_wrap(True)
    label.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR)
    label.set_max_width_chars(chars)
    return label


def say(label: Gtk.Label, message: str, failed: bool = False) -> None:
    """Hint line under a form: hidden while empty, flagged "failed" for an error."""
    label.set_text(message)
    flag(label, "failed", failed)
    label.set_visible(bool(message))


def short_time(timestamp: float, today: datetime) -> str:
    """List time: 14:05, Yesterday, Mon, 5 Oct, 5 Oct 2025."""
    moment = datetime.fromtimestamp(timestamp)
    days = (today.date() - moment.date()).days
    if days <= 0:
        return f"{moment:%H:%M}"
    if days == 1:
        return "Yesterday"
    return f"{moment:%a}" if days < 7 else f"{moment.day} {moment:%b}" if moment.year == today.year else f"{moment.day} {moment:%b %Y}"


def relative(day: date, today: date) -> str:
    """Today, Tomorrow, Yesterday, In 3 days, 4 days ago."""
    delta = (day - today).days
    return {0: "Today", 1: "Tomorrow", -1: "Yesterday"}.get(delta) or (f"In {delta} days" if delta > 0 else f"{-delta} days ago")


def day_label(day: date, today: date) -> str:
    """Section heading: Today, Yesterday, Monday, Tuesday, 8 September, 8 September 2025."""
    days = (today - day).days
    if days <= 0:
        return "Today"
    if days == 1:
        return "Yesterday"
    return f"{day:%A}" if days < 7 else f"{day:%A}, {day.day} {day:%B}" + ("" if day.year == today.year else f" {day.year}")


def volume_icon(volume: int, muted: bool) -> str:
    return "󰖁" if muted else "󰕿" if volume < 34 else "󰖀" if volume < 67 else "󰕾"


def network_icon(route: dict[str, Any]) -> str:
    """The default route as a glyph (NetworkState's value): an iPhone's hotspot is one glyph however it is carried."""
    kind = route.get("kind", "")
    return "󰖪" if not kind else "\U000F0002" if route.get("hotspot") else "󰖩" if kind == "Wi-Fi" else "󰂯" if kind == "Bluetooth" else "󰈀"


def mirror_icon(state: str) -> str:
    """The AirPlay receiver (scripts/mirror.sh state) as a glyph."""
    return "󰄙" if state == "connected" else "󰞊" if state == "error" else "󰄘"


def brightness_icon(brightness: int) -> str:
    return "󰃞" if brightness < 34 else "󰃟" if brightness < 67 else "󰃠"


def battery_icon(percent: int, charging: bool) -> str:
    return "󰂄" if charging else ("󰂎", "󰁺", "󰁻", "󰁼", "󰁽", "󰁾", "󰁿", "󰂀", "󰂁", "󰂂", "󰁹")[min(max(percent, 0) // 10, 10)]


def battery_level(percent: int, draining: bool = True) -> str:
    """The one battery rule (bar, OSD, iPhone): "alert" at 10% or less, "warn" up to 20%, while it drains."""
    return "" if not draining else "alert" if percent <= 10 else "warn" if percent <= 20 else ""


def volume_text(volume: int, muted: bool) -> str:
    return "off" if muted else f"{volume}%"


def hover_reveal(child: Gtk.Widget, revealer: Revealer, **kwargs: Any) -> EventBox:
    """EventBox that slides `revealer` open while the pointer is over `child`."""
    events = ("enter-notify", "leave-notify", *kwargs.pop("events", ()))
    pending = {"source": 0}

    def cancel() -> None:
        if pending["source"]:
            GLib.source_remove(pending["source"])
            pending["source"] = 0

    def close() -> bool:
        pending["source"] = 0
        revealer.unreveal()
        return False

    def on_enter(*_: Any) -> bool:
        cancel()
        bar = child.get_toplevel()
        # On narrow outputs the tooltip carries the detail instead of pushing the tray off screen.
        extra = revealer.get_child().get_preferred_width()[1] - revealer.get_preferred_width()[0]
        if bar.get_preferred_width()[1] + extra <= bar.monitor.width:
            revealer.reveal()
        return False

    def on_leave(_widget: Gtk.Widget, event: Gdk.EventCrossing) -> bool:
        # Moving onto a child with its own GdkWindow (Button, Scale) is not leaving.
        if event.detail == Gdk.NotifyType.INFERIOR:
            return False
        # Delay the close: the revealer resizes the island and reshapes the window,
        # which can briefly push the pointer out and back in (open/close flicker).
        cancel()
        pending["source"] = GLib.timeout_add(200, close)
        return False

    box = EventBox(
        events=events,
        child=child,
        on_enter_notify_event=on_enter,
        on_leave_notify_event=on_leave,
        **kwargs,
    )
    box.connect("destroy", lambda *_: cancel())
    return box


def slide(child: Gtk.Widget, direction: str) -> Revealer:
    return Revealer(child=child, transition_type=f"slide-{direction}", transition_duration=160)


def stat(icon: str, *children: Gtk.Widget) -> Box:
    return Box(
        spacing=7,
        style_classes=("stat",),
        children=[text(icon, "icon"), *children],
    )


def island(*children: Gtk.Widget, classes: tuple[str, ...] = ()) -> Box:
    return Box(spacing=18, style_classes=("island", *classes), children=children)


def check() -> None:
    today = datetime(2026, 10, 8, 21, 0)
    stamps = [today.replace(hour=9), today - timedelta(days=1), today - timedelta(days=3), today - timedelta(days=30), today - timedelta(days=400)]
    assert [short_time(s.timestamp(), today) for s in stamps] == ["09:00", "Yesterday", "Mon", "8 Sep", "3 Sep 2025"]
    assert [day_label(s.date(), today.date()) for s in stamps[:4]] == ["Today", "Yesterday", "Monday", "Tuesday, 8 September"]
    day = today.date()
    assert [relative(day + timedelta(days=d), day) for d in (0, 1, -1, 3, -4)] == ["Today", "Tomorrow", "Yesterday", "In 3 days", "4 days ago"]
    assert [volume_icon(v, m) for v, m in ((50, True), (10, False), (50, False), (90, False))] == ["󰖁", "󰕿", "󰖀", "󰕾"]
    assert [network_icon({"kind": kind, "hotspot": hotspot}) for kind, hotspot in (("", False), ("Wi-Fi", False), ("Bluetooth", True), ("Ethernet", False))] == [
        "󰖪", "󰖩", "\U000F0002", "󰈀"]
    assert [battery_level(p) for p in (5, 10, 15, 20, 21)] == ["alert", "alert", "warn", "warn", ""] and battery_level(5, draining=False) == ""
