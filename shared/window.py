"""Window base classes: every shell window is a Hyprland layer surface (gtk-layer-shell) and extends one of these.

Placement is layer-shell's own: `anchor` edges ("top right"), `margin` (top, right, bottom, left) pushing each
anchored edge inwards, `layer` (bar: top, wallpaper clock: bottom, everything else: overlay). Hyprland blurs the
surfaces by alpha (hypr/conf/rules.lua), so windows need no shape.
"""

from __future__ import annotations

import builtins
from collections.abc import Callable
from typing import Any

from fabric.core.service import Property
from fabric.widgets.box import Box
from fabric.widgets.scrolledwindow import ScrolledWindow
from gi.repository import Gdk, GLib, Gtk

from services import hyprland
from services.monitors import Monitor, hyprland_monitors, read_monitors
from shared.constants import CONTENT_GAP, POPUP_TOP

# PyGObject 3.5x hands GtkLayerShell's enums (no GType) over as Python IntEnums, and GObject.Property
# rejects those as a type; Fabric (@285439d, same on main) passes int subclasses straight through, so
# fabric.widgets.wayland fails at import. Register them as `object`, like Fabric does every other
# non-primitive type: the setters take "top"/"exclusive" strings, which an int property would refuse.
_property_init = Property.__init__


def _int_enum_property(self: Property, type: Any, *args: Any, **kwargs: Any) -> None:
    if isinstance(type, builtins.type) and issubclass(type, int) and type not in (int, bool):
        type = object
        kwargs.pop("default_value", None)  # object properties take no default
    _property_init(self, type, *args, **kwargs)


Property.__init__ = _int_enum_property
from fabric.widgets.wayland import WaylandWindow  # noqa: E402 - needs the patch above
from gi.repository import GtkLayerShell  # noqa: E402


def gdk_monitor(monitor: Monitor) -> Gdk.Monitor | None:
    display = Gdk.Display.get_default()
    for index in range(display.get_n_monitors()):
        geometry = display.get_monitor(index).get_geometry()
        if (geometry.x, geometry.y) == (monitor.x, monitor.y):
            return display.get_monitor(index)
    return None


def focused_monitor(fallback: list[Monitor] | None = None) -> Monitor | None:
    """Currently focused Hyprland output, falling back to the first known monitor."""
    raw = hyprland.query("monitors") or []
    active = next((m for m in raw if m.get("focused") and not m.get("disabled")), None)
    if active:
        parsed = hyprland_monitors([active])
        if parsed:
            if fallback:
                match = next((m for m in fallback if m.name == parsed[0].name), None)
                if match:
                    return match
            return parsed[0]
    return fallback[0] if fallback else None


class MonitorWindow(WaylandWindow):
    """A layer surface on `monitor`. size is the minimum (-1: natural); layer-shell sizes the surface to its child."""

    # a plain attribute: shadows WaylandWindow's `monitor` property (a Gdk index), every window reads ours
    monitor: Monitor | None = None

    def __init__(self, monitor: Monitor, size: tuple[int, int] = (-1, -1), visible: bool = True, **kwargs: Any):
        self.monitor = monitor
        super().__init__(**{"layer": "overlay", **kwargs, "visible": False})
        self.set_size_request(*size)
        if kwargs.get("exclusivity", "none") == "none":
            # -1: margins count from the output's edge, not from below the bar's zone
            GtkLayerShell.set_exclusive_zone(self, -1)
        if output := gdk_monitor(monitor):
            GtkLayerShell.set_monitor(self, output)
        if visible:
            self.show()

    def move_to_monitor(self, monitor: Monitor | None) -> None:
        if monitor is None or monitor == self.monitor:
            return
        self.monitor = monitor
        if output := gdk_monitor(monitor):
            GtkLayerShell.set_monitor(self, output)


class OverlayWindow(MonitorWindow):
    """Transient window that shows without taking the keyboard (OSD, notification popups)."""

    def __init__(self, monitor: Monitor, **kwargs: Any):
        super().__init__(monitor, **{"visible": False, **kwargs})


class PopupWindow(MonitorWindow):
    """Hidden-by-default dialog that opens/closes with toggle().

    Children whose visibility is driven by state must set_no_show_all(True),
    otherwise show_all() on open reveals them.

    dismissible takes the keyboard while shown (Esc closes) and puts a Backdrop under it: a click
    outside hides it. Hyprland's own binds still fire, so the hotkey that opened it closes it too.
    Dismissible popups stack: one opening over another (a polkit prompt over the network panel)
    takes the keyboard and the one below stays open; closing the top hands the keyboard back.
    """

    grabbed: list[PopupWindow] = []  # open dismissible popups, the one with the keyboard last
    # False (password prompts): a click outside does nothing, only Esc and the buttons close
    outside_click_closes = True
    center_clearance = 0  # horizontal distance from the middle of the output to the nearest popup edge

    def __init__(self, monitor: Monitor, dismissible: bool = False, **kwargs: Any):
        # on-demand, set before mapping: Hyprland hands such a layer the keyboard when it maps, and unlike an
        # exclusive one it doesn't take the pointer too (an exclusive layer gets every click, the backdrop none)
        super().__init__(monitor, **{"visible": False, **({"keyboard_mode": "on-demand"} if dismissible else {}), **kwargs})
        if dismissible:
            self.add_events(Gdk.EventMask.KEY_PRESS_MASK)
            self.connect("map-event", lambda *_: self._grab())
            self.connect("unmap-event", lambda *_: self._release())
            self.connect("key-press-event", self._on_key_press)

    def _grab(self) -> bool:
        if self.get_visible():
            if self in PopupWindow.grabbed:
                PopupWindow.grabbed.remove(self)
            PopupWindow.grabbed.append(self)
            Backdrop.show_all_monitors()
        return False

    def _release(self) -> None:
        if self not in PopupWindow.grabbed:
            return
        holder = PopupWindow.grabbed[-1] is self
        PopupWindow.grabbed.remove(self)
        if not PopupWindow.grabbed:
            Backdrop.hide_all_monitors()
        elif holder:
            # Hyprland refocuses the last window when the top popup unmaps. A switch to exclusive and back
            # hands the keyboard to the popup below (two commits: one frame apart, or they merge into none)
            below = PopupWindow.grabbed[-1]
            below.keyboard_mode = "exclusive"
            GLib.timeout_add(50, lambda: (below.get_visible() and setattr(below, "keyboard_mode", "on-demand")) or False)

    def _on_key_press(self, _widget: Any, event: Gdk.EventKey) -> bool:
        if event.keyval == Gdk.KEY_Escape:
            self.hide()
            return True
        return False

    def toggle(self) -> None:
        if self.get_visible():
            self.hide()
        else:
            if target := focused_monitor():
                self.move_to_monitor(target)
            self.show_all()


class Centered:
    """Popups in the middle of the screen (launcher, Dayline, Messages, music): one at a time, so they
    never pile up."""

    windows: list[PopupWindow] = []
    dimmers: list[PopupWindow] = []
    watchers: list[Callable[[list[PopupWindow]], Any]] = []

    @classmethod
    def notify(cls) -> None:
        active = [w for w in (*cls.dimmers, *cls.windows) if w.get_visible()]
        for watcher in cls.watchers:
            watcher(active)

    @classmethod
    def also_dim(cls, window: PopupWindow) -> None:
        cls.dimmers.append(window)
        window.connect("show", lambda *_: cls.notify())
        window.connect("hide", lambda *_: cls.notify())

    @classmethod
    def add(cls, window: PopupWindow) -> None:
        def shown(*_: Any) -> None:
            for other in cls.windows:
                if other is not window:
                    other.hide()
            cls.notify()

        cls.windows.append(window)
        window.connect("show", shown)
        window.connect("hide", lambda *_: cls.notify())


class PopupScroll(ScrolledWindow):
    """Layer surfaces can get GTK's minimum height, even when the natural height fits."""

    def __init__(self, child: Gtk.Widget, height: int):
        super().__init__(child=child, h_scrollbar_policy="never", v_scrollbar_policy="automatic", overlay_scroll=True)
        self.set_max_content_height(height)
        self.set_can_focus(False)

    def do_get_request_mode(self) -> Gtk.SizeRequestMode:
        return Gtk.SizeRequestMode.HEIGHT_FOR_WIDTH  # GTK caches the mode of a list that was still empty

    def do_get_preferred_height(self) -> tuple[int, int]:
        _, height = Gtk.ScrolledWindow.do_get_preferred_height(self)
        return height, height

    def do_get_preferred_height_for_width(self, width: int) -> tuple[int, int]:
        # GTK's viewport drops the width, so text that wraps only at its natural width would leave a blank line below
        _, height = self.get_child().get_child().get_preferred_height_for_width(width)
        limit = self.get_max_content_height()
        height = height if limit < 0 else min(height, limit)
        return height, height


class FocusPopup(PopupWindow):
    """Dismissible popup centred near the top that takes the keyboard (launcher, Dayline, Messages):
    monitor.height // drop below the top edge."""

    def __init__(self, monitor: Monitor, title: str, child: Gtk.Widget, drop: int, width: int = -1):
        self.drop = drop
        super().__init__(monitor, title=title, dismissible=True, anchor="top",
                         margin=(monitor.height // drop, 0, 0, 0), size=(width, -1), child=child)
        Centered.add(self)

    def move_to_monitor(self, monitor: Monitor | None) -> None:
        if monitor is None or monitor == self.monitor:
            return
        super().move_to_monitor(monitor)
        self.margin = (monitor.height // self.drop, 0, 0, 0)


class BarPanel(PopupWindow):
    """Dropdown under a bar slot (calendar, system monitor), like a macOS menu extra.

    toggle_at(slot) aligns the panel's left edge with the slot, kept inside the tiled-window
    area. One panel is open at a time: opening one closes the rest. Esc or a click outside
    closes it; clicks on the bar still reach it, so the slot toggles and a sibling slot switches.
    """

    instances: list[BarPanel] = []

    def __init__(self, monitor: Monitor, name: str, child: Gtk.Widget):
        # Keep the rounded frame stationary while tall menus scroll inside its 10px insets.
        height = monitor.height - POPUP_TOP - CONTENT_GAP
        self.scroll = PopupScroll(child, height - 20)
        frame = Box(style_classes=("popup",), children=[self.scroll])
        if height < 480:
            frame.get_style_context().add_class("compact")
        super().__init__(monitor, dismissible=True, title=f"fabric-{name}-{monitor.name}", anchor="top left", child=frame)
        Centered.also_dim(self)
        BarPanel.instances.append(self)

    def toggle_at(self, slot: Gtk.Widget) -> None:
        if self.get_visible():
            self.hide()
            return
        for panel in BarPanel.instances:
            if panel is not self:
                panel.hide()  # first, so a panel sharing a stream stops it before this one starts it
        for window in Centered.windows:
            window.hide()
        x = (slot.translate_coordinates(slot.get_toplevel(), 0, 0) or (0, 0))[0]
        width = self.get_child().get_preferred_width()[1]
        x = min(max(x - 18, CONTENT_GAP), self.monitor.width - width - CONTENT_GAP)
        middle = self.monitor.width // 2
        self.center_clearance = max(0, x - middle, middle - x - width)
        self.scroll.get_vadjustment().set_value(0)
        self.margin = (POPUP_TOP, 0, 0, x)
        self.show_all()


class Backdrop:
    """A transparent full-output surface under the open dismissible popups: a click on it is a click
    outside, and the popup holding the keyboard closes (unless it's a password prompt)."""

    windows: list[Any] = []

    @classmethod
    def show_all_monitors(cls) -> None:
        monitors = read_monitors()
        if not cls.windows or (monitors and len(cls.windows) != len(monitors)):
            for old in cls.windows:
                old.destroy()
            cls.windows = []
            for monitor in monitors:
                # "top" with no exclusive zone: laid out inside the bar's reserved strip, so the bar stays clickable
                window = WaylandWindow(title="fabric-backdrop", layer="top", anchor="top bottom left right",
                                       exclusivity="none", keyboard_mode="none", visible=False, child=Gtk.Box())
                if output := gdk_monitor(monitor):
                    GtkLayerShell.set_monitor(window, output)
                window.add_events(Gdk.EventMask.BUTTON_PRESS_MASK)
                window.connect("button-press-event", cls._on_click)
                cls.windows.append(window)
        for window in cls.windows:
            window.show()

    @classmethod
    def hide_all_monitors(cls) -> None:
        for window in cls.windows:
            window.hide()

    @staticmethod
    def _on_click(*_: Any) -> bool:
        if PopupWindow.grabbed and PopupWindow.grabbed[-1].outside_click_closes:
            PopupWindow.grabbed[-1].hide()
        return True
