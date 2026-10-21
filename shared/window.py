"""Window base classes: every shell window extends one of these."""

from __future__ import annotations

import builtins
import ctypes
import ctypes.util
import math
from collections.abc import Callable
from typing import Any

import cairo
from fabric.utils.helpers import extract_css_values
from gi.repository import Gdk, GLib, Gtk

from services import hyprland
from services.monitors import Monitor, read_monitors
from shared.constants import CONTENT_GAP, POPUP_TOP

WAYLAND = hyprland.ACTIVE

if WAYLAND:
    from fabric.core.service import Property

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
    from fabric.widgets.wayland import WaylandWindow as _Base
    from gi.repository import GtkLayerShell
else:
    from fabric.widgets.x11 import X11Window as _Base

    _xlib = ctypes.CDLL(ctypes.util.find_library("X11"))
    _xext = ctypes.CDLL(ctypes.util.find_library("Xext"))
    _xlib.XOpenDisplay.restype = ctypes.c_void_p
    _xlib.XQueryTree.argtypes = [ctypes.c_void_p, ctypes.c_ulong] + [ctypes.POINTER(ctypes.c_ulong)] * 2 + [ctypes.POINTER(ctypes.POINTER(ctypes.c_ulong)), ctypes.POINTER(ctypes.c_uint)]
    _xlib.XFree.argtypes = [ctypes.c_void_p]
    _xlib.XFlush.argtypes = [ctypes.c_void_p]
    _xlib.XSetInputFocus.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_ulong]
    _xext.XShapeCombineShape.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong, ctypes.c_int, ctypes.c_int]
    _display = _xlib.XOpenDisplay(None)


def _copy_shape_to_frame(xid: int) -> None:
    # i3 reparents managed windows (docks, notifications) into an unshaped frame and picom
    # blurs the frame, so it needs the client's shape. Override-redirect popups have no frame.
    root, parent, children, count = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
    if not _xlib.XQueryTree(_display, xid, ctypes.byref(root), ctypes.byref(parent), ctypes.byref(children), ctypes.byref(count)):
        return
    if children:
        _xlib.XFree(children)
    if parent.value and parent.value != root.value:
        _xext.XShapeCombineShape(_display, parent.value, 0, 0, 0, xid, 0, 0)  # ShapeBounding, ShapeSet
        _xlib.XFlush(_display)


# X11Window geometry -> layer-shell anchor edges ("center" anchors none)
ANCHORS = {
    "top": "top", "top-left": "top left", "top-right": "top right", "bottom": "bottom",
    "bottom-left": "bottom left", "bottom-right": "bottom right", "left": "left", "right": "right", "center": "",
}


def layer_kwargs(monitor: Monitor, kwargs: dict[str, Any]) -> dict[str, Any]:
    """X11Window kwargs (geometry, margin, size, type_hint, layer) as WaylandWindow ones.

    X11Window places the window at its geometry point shifted by (right - left, top - bottom) margin;
    layer-shell pushes each anchored edge inwards by its margin. A full-width (or full-size) window
    anchors both opposite edges instead, so it follows the output.
    """
    kwargs = dict(kwargs)
    geometry = kwargs.pop("geometry", "top")
    margin = kwargs.pop("margin", (0, 0, 0, 0))
    top, right, bottom, left = extract_css_values(margin) if isinstance(margin, str) else margin
    dx, dy = right - left, top - bottom
    edges = set(ANCHORS[geometry].split())
    width, height = kwargs.get("size") or (-1, -1)
    if width == monitor.width:
        edges |= {"left", "right"}
        width = -1
    if height == monitor.height:
        edges |= {"top", "bottom"}
        height = -1
    kwargs["size"] = (width, height)
    hint = kwargs.pop("type_hint", None)
    kwargs.pop("type", None)  # GTK popup windows can't become layer surfaces
    kwargs.pop("focusable", None)  # keyboard_mode "none" until a dismissible popup takes it (PopupWindow._grab)
    kwargs["anchor"] = " ".join(sorted(edges))
    kwargs["margin"] = (
        dy if "top" in edges and "bottom" not in edges else 0,
        -dx if "right" in edges and "left" not in edges else 0,
        -dy if "bottom" in edges and "top" not in edges else 0,
        dx if "left" in edges and "right" not in edges else 0,
    )
    # the bar reserves its strip; the wallpaper clock sits under windows; everything else floats over them
    kwargs["layer"] = "top" if hint == "dock" else "bottom" if kwargs.get("layer") == "bottom" else "overlay"
    kwargs["exclusivity"] = "auto" if hint == "dock" else "none"
    return kwargs


def gdk_monitor(monitor: Monitor) -> Gdk.Monitor | None:
    display = Gdk.Display.get_default()
    for index in range(display.get_n_monitors()):
        geometry = display.get_monitor(index).get_geometry()
        if (geometry.x, geometry.y) == (monitor.x, monitor.y):
            return display.get_monitor(index)
    return None


class MonitorWindow(_Base):
    # a plain attribute: shadows WaylandWindow's `monitor` property (a Gdk index), every window reads ours
    monitor: Monitor | None = None

    def __init__(self, monitor: Monitor, **kwargs: Any):
        self.monitor = monitor
        if not WAYLAND:
            super().__init__(**kwargs)
            return
        visible = kwargs.pop("visible", True)
        layer = layer_kwargs(monitor, kwargs)
        super().__init__(**{**layer, "visible": False})
        # Fabric's Window takes `size` as a default size, which X11 honours and layer-shell ignores (it sizes
        # the surface to the child): make it the minimum, as it acts on X11 (-1 keeps the natural size)
        self.set_size_request(*layer["size"])
        if layer["exclusivity"] == "none":
            # -1: margins count from the output's edge, like X11 coordinates, not from below the bar's zone
            GtkLayerShell.set_exclusive_zone(self, -1)
        if output := gdk_monitor(monitor):
            GtkLayerShell.set_monitor(self, output)
        if visible:
            self.show()

    def clip_to(self, radius: int, *watch: Gtk.Widget, parts: Callable[[], list[Gtk.Widget]] | None = None) -> None:
        """Shape the window to rounded panels so picom blurs only behind them.

        radius must match the panels' CSS border-radius. parts lists the panels when
        they change at runtime (e.g. notification cards); watch widgets trigger a reshape.
        """

        if WAYLAND:
            return  # Hyprland blurs layer surfaces by alpha (layer rule ignore_alpha), no shape needed
        shaped: list[tuple[int, int, int, int]] = []

        def reshape(*_: Any, force: bool = False) -> None:
            window = self.get_window()
            if window is None:
                return
            rects = []
            for panel in parts() if parts else watch:
                if not panel.get_visible():
                    continue
                x, y = panel.translate_coordinates(self, 0, 0)
                width, height = panel.get_allocated_width(), panel.get_allocated_height()
                if width >= 2 * radius and height >= 2 * radius:  # else not laid out yet
                    rects.append((x, y, width, height))
            # size-allocate fires on every relayout (a row's font-weight on each arrow key); an
            # unchanged shape still makes picom redo the blur, which stutters held-key navigation
            if not rects or (rects == shaped and not force):
                return  # an empty shape would make the mapped window invisible; the next allocation reshapes
            shaped[:] = rects
            region = cairo.Region()
            for x, y, width, height in rects:
                for row in range(height):
                    edge = min(row, height - 1 - row)
                    inset = round(radius - math.sqrt(radius**2 - (radius - edge - 0.5) ** 2)) if edge < radius else 0
                    region.union(cairo.RectangleInt(x + inset, y + row, width - 2 * inset, 1))
            window.shape_combine_region(region, 0, 0)
            window.get_display().flush()
            _copy_shape_to_frame(window.get_xid())
            # picom drops damage that races a shape change and keeps stale pixels; repaint once it caught up.
            # Copy again too: the copy above can land before the X server applied GDK's shape, leaving
            # the frame (what picom draws) one shape behind and cutting off a grown panel.
            GLib.timeout_add(50, lambda: _copy_shape_to_frame(window.get_xid()) or self.queue_draw() or False)

        for widget in watch:
            widget.connect("size-allocate", reshape)
        # i3 reparents on map, so the new frame needs the shape too; idle so the first map sees the allocation
        self.connect("map-event", lambda *_: GLib.idle_add(lambda: reshape(force=True) or False))

    def take_focus(self) -> None:
        """Give the window X input focus: override-redirect popups never get it from i3,
        and without it GTK entries ignore typed keys. Layer-shell: the keyboard mode does it."""
        if WAYLAND:
            return
        window = self.get_window()
        if window is not None:
            _xlib.XSetInputFocus(_display, window.get_xid(), 1, 0)  # RevertToPointerRoot, CurrentTime
            _xlib.XFlush(_display)

    def do_get_display_props(self):
        display = Gdk.Display.get_default()
        rectangle = Gdk.Rectangle()
        rectangle.x, rectangle.y = self.monitor.x, self.monitor.y
        rectangle.width, rectangle.height = self.monitor.width, self.monitor.height
        return display, rectangle, 1


class OverlayWindow(MonitorWindow):
    """Transient window that shows without taking focus (OSD, notification popups).

    Override-redirect, so i3 doesn't manage it: a managed window gets focused on map,
    which moves focus to its monitor and warps the pointer there.
    """

    def __init__(self, monitor: Monitor, **kwargs: Any):
        super().__init__(monitor, **{"type": "popup", "type_hint": "notification", "focusable": False, "visible": False, **kwargs})


class PopupWindow(MonitorWindow):
    """Hidden-by-default dialog that opens/closes with toggle().

    Children whose visibility is driven by state must set_no_show_all(True),
    otherwise show_all() on open reveals them.

    dismissible grabs pointer and keyboard while shown: Esc or a click outside
    the popup (and outside other shell windows) hides it; the click is swallowed.
    While open, i3 keybindings don't fire (the keyboard is grabbed), so hotkey
    names the key of the i3 Super+<key> binding that opens it; it closes the popup too.

    Dismissible popups stack: one opening over another (a polkit prompt over the network
    panel) takes the grab and the one below stays open; closing the top hands the grab back.
    """

    grabbed: list[PopupWindow] = []  # popups holding the grab, the current holder last
    # False (password prompts): a click outside is swallowed and a lost grab is re-taken, only Esc/hotkey close
    outside_click_closes = True

    def __init__(self, monitor: Monitor, dismissible: bool = False, hotkey: str | None = None, **kwargs: Any):
        super().__init__(monitor, **{"type": "popup", "type_hint": "dialog", "visible": False, **kwargs})
        self.hotkey = Gdk.keyval_from_name(hotkey) if hotkey else None
        if dismissible and WAYLAND:
            # set before mapping: Hyprland hands an on-demand layer the keyboard when it maps, and unlike an
            # exclusive one it doesn't take the pointer too (an exclusive layer gets every click, the backdrop none)
            self.keyboard_mode = "on-demand"
        if dismissible:
            self.add_events(Gdk.EventMask.BUTTON_PRESS_MASK | Gdk.EventMask.KEY_PRESS_MASK)
            self.connect("map-event", lambda *_: self._grab())
            self.connect("unmap-event", lambda *_: self._release())
            self.connect("button-press-event", self._on_button_press)
            self.connect("key-press-event", self._on_key_press)
            # grab_window is set when one of our own windows took the grab: stay open below it
            self.connect("grab-broken-event", self._on_grab_broken)

    def _seat(self) -> Gdk.Seat:
        return self.get_display().get_default_seat()

    def _grab(self, attempts: int = 50) -> bool:
        if WAYLAND:
            # no global grabs on Wayland: the holder takes the keyboard exclusively, a backdrop under it
            # catches clicks outside (the bar sits above the backdrop, so its slots still work)
            if not self.get_visible():
                return False
            if self in PopupWindow.grabbed:
                PopupWindow.grabbed.remove(self)
            PopupWindow.grabbed.append(self)
            Backdrop.show_all_monitors()
            return False
        # owner_events=True: events for our own windows are delivered normally,
        # everything else is reported to this window.
        # Fails with ALREADY_GRABBED while i3 still holds the opening hotkey or the bar
        # holds the implicit grab of the opening click, so retry until it's released.
        if not self.get_visible() or self.get_window() is None:
            return False
        status = self._seat().grab(self.get_window(), Gdk.SeatCapabilities.ALL, True, None, None, None, None)
        if status == Gdk.GrabStatus.SUCCESS:
            if self in PopupWindow.grabbed:
                PopupWindow.grabbed.remove(self)
            PopupWindow.grabbed.append(self)
        elif attempts > 0:
            GLib.timeout_add(20, self._grab, attempts - 1)
        return False

    def _release(self) -> None:
        # ungrab only our own grab: after a popup above took it, ungrabbing would strip that
        # popup's keyboard (its entry stops taking input)
        if self not in PopupWindow.grabbed:
            return
        holder = PopupWindow.grabbed[-1] is self
        PopupWindow.grabbed.remove(self)
        if WAYLAND:
            if not PopupWindow.grabbed:
                Backdrop.hide_all_monitors()
            elif holder:
                # Hyprland refocuses the last window when the top popup unmaps. A switch to exclusive and back
                # hands the keyboard to the popup below (two commits: one frame apart, or they merge into none)
                below = PopupWindow.grabbed[-1]
                below.keyboard_mode = "exclusive"
                GLib.timeout_add(50, lambda: setattr(below, "keyboard_mode", "on-demand") or False)
            return
        if holder:
            self._seat().ungrab()
            if PopupWindow.grabbed:
                below = PopupWindow.grabbed[-1]
                below._grab()
                below.take_focus()

    def _on_grab_broken(self, _widget: Any, event: Gdk.EventGrabBroken) -> bool:
        if event.grab_window is None:
            self.hide() if self.outside_click_closes else GLib.timeout_add(100, self._grab)
        return False

    def _on_button_press(self, _widget: Any, event: Gdk.EventButton) -> bool:
        x, y = self.get_window().get_origin()[1:]
        width, height = self.get_size()
        if not (x <= event.x_root < x + width and y <= event.y_root < y + height):
            if self.outside_click_closes:
                self.hide()
            return True
        return False

    def _on_key_press(self, _widget: Any, event: Gdk.EventKey) -> bool:
        # keyval as on the first layout, like i3's bindsym, so Super+ь still matches m
        base = Gdk.Keymap.get_for_display(self.get_display()).translate_keyboard_state(event.hardware_keycode, 0, 0)[1]
        is_hotkey = base == self.hotkey and event.state & (Gdk.ModifierType.MOD4_MASK | Gdk.ModifierType.SUPER_MASK)
        if event.keyval == Gdk.KEY_Escape or is_hotkey:
            self.hide()
            return True
        return False

    def toggle(self) -> None:
        self.hide() if self.get_visible() else self.show_all()


class Centered:
    """Popups in the middle of the screen (launcher, Dayline, Messages, music): one at a time, so they
    never pile up, and watchers (the wallpaper clock) hear whether any is open."""

    windows: list[PopupWindow] = []
    watchers: list[Callable[[bool], Any]] = []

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

    @classmethod
    def notify(cls) -> None:
        shown = any(window.get_visible() for window in cls.windows)
        for watcher in cls.watchers:
            watcher(shown)


class FocusPopup(PopupWindow):
    """Dismissible popup centred near the top that takes the keyboard (launcher, Dayline, Messages):
    monitor.height // drop below the top edge, shaped to `child` with the panel radius."""

    def __init__(self, monitor: Monitor, title: str, hotkey: str, child: Gtk.Widget, drop: int, width: int = -1, radius: int = 20):
        super().__init__(monitor, title=title, dismissible=True, hotkey=hotkey, geometry="top",
                         margin=f"{monitor.height // drop}px 0px 0px 0px", size=(width, -1), child=child)
        self.clip_to(radius, child)
        self.connect("map-event", lambda *_: self.take_focus())
        Centered.add(self)


class BarPanel(PopupWindow):
    """Dropdown under a bar slot (calendar, system monitor), like a macOS menu extra.

    toggle_at(slot) aligns the panel's left edge with the slot, kept inside the tiled-window
    area. One panel is open at a time: opening one closes the rest. Esc or a click outside
    closes it; clicks on the bar still reach it, so the slot toggles and a sibling slot switches.
    """

    instances: list[BarPanel] = []

    def __init__(self, monitor: Monitor, name: str, child: Gtk.Widget, radius: int = 18, hotkey: str | None = None):
        super().__init__(monitor, dismissible=True, hotkey=hotkey, title=f"fabric-{name}-{monitor.name}", geometry="top-left", child=child)
        BarPanel.instances.append(self)
        self.clip_to(radius, child)

    def toggle_at(self, slot: Gtk.Widget) -> None:
        if self.get_visible():
            self.hide()
            return
        for panel in BarPanel.instances:
            if panel is not self:
                panel.hide()  # first, so a panel sharing a stream stops it before this one starts it
        x = slot.translate_coordinates(slot.get_toplevel(), 0, 0)[0]
        width = self.get_child().get_preferred_width()[1]
        # 16px = .popup side padding, so the panel's content lines up with the slot's
        x = min(max(x - 16, CONTENT_GAP), self.monitor.width - width - CONTENT_GAP)
        # Fabric X11: x offset = right - left margin; layer-shell: the left edge's margin
        self.margin = (POPUP_TOP, 0, 0, x) if WAYLAND else (POPUP_TOP, x, 0, 0)
        self.show_all()


class Backdrop:
    """Layer-shell stand-in for the X pointer grab: a transparent full-output surface under the open
    dismissible popups. A click on it is a click outside: the holder closes (unless it's a password prompt)."""

    windows: list[Any] = []

    @classmethod
    def show_all_monitors(cls) -> None:
        if not cls.windows:
            from fabric.widgets.wayland import WaylandWindow

            for monitor in read_monitors():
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
