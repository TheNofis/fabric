"""Value controls: switch, slider, meter."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from fabric.widgets.scale import Scale
from gi.repository import GLib, Gtk

from shared.widgets import css, cursor


class Switch(Gtk.Switch):
    """On/off toggle driving a backend: on_change(switch, active) runs for the user's flips only
    (True keeps the old state until the backend confirms); sync(active) follows the backend silently."""

    def __init__(self, on_change: Callable[[Gtk.Switch, bool], bool], *classes: str):
        super().__init__(valign=Gtk.Align.CENTER)
        css(self, "ui-switch", *classes)
        cursor(self, "pointer")
        self.handler = self.connect("state-set", on_change)
        self.show()  # plain Gtk widget: not visible by default like Fabric's

    def sync(self, active: bool) -> None:
        with self.handler_block(self.handler):
            self.set_active(active)


def switch(on_change: Callable[[Gtk.Switch, bool], bool], *classes: str) -> Switch:
    return Switch(on_change, *classes)


class Slider(Scale):
    """Scale driving a backend. A drag emits dozens of value-changed per second: on_change(value) runs
    at most every 50ms, with the latest position. sync(value) follows the backend without echoing
    back to it, and leaves the knob alone while the user drags."""

    def __init__(self, on_change: Callable[[int], Any] | None, **kwargs: Any):
        kwargs.setdefault("increments", (5, 10))  # arrows, Page Up/Down: Fabric's default step is 0
        super().__init__(**kwargs)
        cursor(self, "pointer", active="grabbing")
        self.on_change, self.pending, self.syncing = on_change, 0, False
        self.connect("value-changed", self._drag)
        self.connect("destroy", lambda *_: self.pending and GLib.source_remove(self.pending))

    def _drag(self, *_: Any) -> None:
        if self.on_change and not self.syncing and not self.pending:
            self.pending = GLib.timeout_add(50, self._apply)

    def _apply(self) -> bool:
        self.pending = 0
        self.on_change(int(self.get_value()))
        return False

    def sync(self, value: float) -> None:
        if self.pending:
            return  # the user is dragging; don't yank the knob back to a stale value
        self.syncing = True
        self.set_value(value)
        self.syncing = False


def slider(*classes: str, max_value: int = 100, min_value: int = 0, on_change: Callable[[int], Any] | None = None, **kwargs: Any) -> Slider:
    kwargs.setdefault("h_expand", "size" not in kwargs)
    return Slider(on_change, min_value=min_value, max_value=max_value, style_classes=("ui-slider", *classes), **kwargs)


VOLUME_MAX = 150  # past 100% is boost: the track runs on to here, a mark and .warn show where it starts


def volume_slider(on_change: Callable[[int], Any]) -> Slider:
    scale = slider(max_value=VOLUME_MAX, on_change=on_change)
    scale.add_mark(100, Gtk.PositionType.BOTTOM, None)
    return scale


class Tween:
    """Eases a value to a target on `widget`'s frame clock: ease-out cubic over 220ms (the "normal"
    motion token). Retargeting mid-way starts from where the value is; frames run only while mapped."""

    DURATION = 220_000  # µs

    def __init__(self, widget: Gtk.Widget, get: Callable[[], float], set: Callable[[float], Any]):
        self.widget, self.get, self.set = widget, get, set
        self.tick = self.start = 0
        self.origin = self.target = 0.0
        self.duration, self.linear = self.DURATION, False

    def to(self, target: float, duration: int = DURATION, linear: bool = False) -> None:
        """duration in µs; linear for chained segments, where easing each one would pulse."""
        if not self.widget.get_settings().props.gtk_enable_animations:
            self.jump(target)
            return
        self.origin, self.target, self.duration, self.linear = self.get(), target, duration, linear
        # start on the clock's "now", not the next tick: a restart every key repeat (~33ms) would
        # otherwise spend its first frame at t=0 and the thumb stutters stop-move-stop
        clock = self.widget.get_frame_clock()
        self.start = clock.get_frame_time() if clock else 0
        if not self.tick:
            self.tick = self.widget.add_tick_callback(self.step)

    def jump(self, value: float) -> None:
        if self.tick:
            self.widget.remove_tick_callback(self.tick)
            self.tick = 0
        self.set(value)

    def step(self, _widget: Gtk.Widget, clock: Any) -> bool:
        now = clock.get_frame_time()
        self.start = self.start or now
        t = min((now - self.start) / self.duration, 1.0)
        eased = t if self.linear else 1 - (1 - t) ** 3  # quick to move, soft to land
        self.set(self.origin + (self.target - self.origin) * eased)
        if t < 1:
            return True
        self.tick = 0
        return False


class Meter(Gtk.ProgressBar):
    """ProgressBar whose set_fraction glides to the new value while it is on screen."""

    def __init__(self, glide: bool, **kwargs: Any):
        super().__init__(**kwargs)
        self.glide = glide
        self.tween = Tween(self, self.get_fraction, lambda value: Gtk.ProgressBar.set_fraction(self, value))
        self.show()  # plain Gtk widget: not visible by default like Fabric's

    def do_get_preferred_width(self) -> tuple[int, int]:
        # GTK3's 150px default would stretch the 28px gauge in the bar.
        return 0, 0

    def set_fraction(self, fraction: float) -> None:
        (self.tween.to if self.glide and self.get_mapped() else self.tween.jump)(fraction)


def meter(*classes: str, glide: bool = True) -> Meter:
    """glide=False for bars driven every frame (countdowns), where easing would only lag."""
    return css(Meter(glide, hexpand=True, valign=Gtk.Align.CENTER), "ui-meter", *classes)
