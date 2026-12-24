"""Status bar: system stats, clock, workspaces, keyboard, tray and the control center's status cluster."""

from __future__ import annotations

from datetime import datetime
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from fabric.widgets.centerbox import CenterBox
from fabric.widgets.eventbox import EventBox
from fabric.widgets.image import Image
from fabric.widgets.scrolledwindow import ScrolledWindow
from fabric.system_tray.widgets import get_tray_watcher
from gi.repository import Gdk, GLib, Gtk, Pango

from modules.bar.workspaces import focus
from services import mock
from services.monitors import Monitor
from services.state import JsonState, State
from services.tether import link
from services.system import BatteryState, ClockState, KeyboardState, NetworkState, SystemState
from shared.constants import BAR_HEIGHT, GIB, HOT
from shared.ui import Glider
from services.audio import set_volume, toggle_mute
from shared.widgets import battery_icon, battery_level, cursor, flag, hover_reveal, island, mirror_icon, network_icon, scroll_up, slide, stat, text, volume_icon
from shared.window import BarPanel, MonitorWindow


class WorkspacesView(EventBox):
    def __init__(self, monitor: str, state: State):
        self.monitor = monitor
        self.shown: list[dict[str, Any]] | None = None
        # buttons sit in a bare box inside the island: the focused thumb is painted under them
        self.buttons = Box(spacing=2)
        self.scroll = ScrolledWindow(child=self.buttons, h_scrollbar_policy="external", v_scrollbar_policy="never")
        self.scroll.get_child().set_hscroll_policy(Gtk.ScrollablePolicy.NATURAL)
        self.scroll.set_can_focus(False)
        self.scroll.connect_after("size-allocate", self.reveal_focused)
        self.row = Box(style_classes=("island", "workspaces"), children=[self.scroll])
        Glider(self.buttons, "ws-thumb", follow="focused")
        super().__init__(
            events="scroll",
            child=self.row,
            on_scroll_event=self.on_scroll,
        )
        state.subscribe(self.update)

    def update(self, workspaces: list[dict[str, Any]]) -> None:
        # the stream carries every output; events on another monitor must not rebuild this row
        mine = [workspace for workspace in workspaces if workspace.get("output") == self.monitor]
        if mine == self.shown:
            return
        self.shown = mine
        self.set_no_show_all(not mine)
        self.set_visible(bool(mine))
        buttons = []
        for workspace in mine:
            classes = ["ws"]
            classes += [name for name in ("focused", "visible", "urgent") if workspace.get(name)]
            name = str(workspace.get("name", ""))
            label = text(name)
            label.set_ellipsize(Pango.EllipsizeMode.MIDDLE)
            label.set_max_width_chars(10)
            button = cursor(Button(
                child=label, style_classes=classes,
                on_clicked=lambda _button, workspace_id=workspace["id"]: focus(workspace_id),
            ))
            button.get_accessible().set_name(f"Workspace {name}")
            if not name.isdigit():
                flag(button, "named", True)
                button.set_tooltip_text(name)
            buttons.append(button)
        self.buttons.children = buttons
        self.row.show_all()

    def reveal_focused(self, scroll: Gtk.ScrolledWindow, _rect: Gdk.Rectangle) -> None:
        # A tray icon or a hover label can shrink the viewport without resizing any button.
        for button in self.buttons.get_children():
            if button.get_style_context().has_class("focused"):
                rect = button.get_allocation()
                scroll.get_hadjustment().clamp_page(rect.x, rect.x + rect.width)
                break

    @staticmethod
    def on_scroll(_widget: Gtk.Widget, event: Gdk.EventScroll) -> bool:
        focus("m-1" if scroll_up(event) else "m+1")
        return True


class Tray(Box):
    """StatusNotifierItem tray on Fabric's watcher. Passive items stay hidden (the spec allows it),
    an empty tray takes no room. Menus drop from the icon, like macOS menu extras."""

    def __init__(self):
        super().__init__(spacing=0, style_classes=("tray",))
        self.set_no_show_all(True)  # the bar's show_all() must not reveal passive items
        self.buttons: dict[str, Button] = {}
        if mock.ENABLED:
            for glyph, title in (("󰊤", "GitHub"), ("󰋋", "Studio Headset"), ("󰄗", "Clipboard")):
                button = Button(child=text(glyph, "icon"), style_classes=("bar-button", "tray-item"), tooltip_text=title)
                button.get_accessible().set_name(title)
                self.add(cursor(button))
            self.show_all()
            return
        self.watcher = get_tray_watcher()
        self.watcher.connect("item-added", lambda _watcher, key: self.add_item(key))
        self.watcher.connect("item-removed", lambda _watcher, key: self.remove_item(key))
        for key in list(self.watcher.items):
            self.add_item(key)

    def add_item(self, key: str) -> None:
        item = self.watcher.items.get(key)
        proxy = getattr(item, "_proxy", None)
        # an app that quit before Fabric got its proxy never sends the name-owner change: a dead, blank slot
        if item is None or key in self.buttons or (proxy is not None and not proxy.get_name_owner()):
            return
        # Dbusmenu needs an accelerator group before it receives the first shortcuts.
        menu = item.menu if item.menu_object_path else None
        if menu is not None and menu.get_client().get_accel_group() is None:
            menu.get_client().set_accel_group(Gtk.AccelGroup())
        image = Image()
        image.show()
        button = cursor(Button(child=image, style_classes=("bar-button", "tray-item")), "pointer")
        button.add_events(Gdk.EventMask.SCROLL_MASK)
        button.connect("button-press-event", lambda widget, event: self.on_press(widget, item, event))
        button.connect("scroll-event", lambda _widget, event: item.scroll_for_event(event) or True)

        def update(*_: Any) -> None:
            try:
                pixbuf = item.get_preferred_icon_pixbuf(20, "hyper")
            except GLib.Error:
                pixbuf = None
            if pixbuf is None:
                image.set_from_icon_name("application-x-executable", Gtk.IconSize.MENU)
            else:
                image.set_from_pixbuf(pixbuf)
            button.set_tooltip_text(item.tooltip.title or item.title or None)
            button.get_accessible().set_name(button.get_tooltip_text() or "Tray menu")
            button.set_visible(item.status != "Passive")
            self.set_visible(any(other.get_visible() for other in self.buttons.values()))

        self.buttons[key] = button
        self.add(button)
        handler = item.changed.connect(update)
        button.connect("destroy", lambda *_: item.changed.disconnect(handler))
        update()

    def remove_item(self, key: str) -> None:
        button = self.buttons.pop(key, None)
        if button is not None:
            button.destroy()
            self.set_visible(any(other.get_visible() for other in self.buttons.values()))

    @staticmethod
    def on_press(button: Button, item: Any, event: Gdk.EventButton) -> bool:
        x, y = int(event.x_root), int(event.y_root)
        try:
            if event.button == 1 and not item.is_menu:
                item.activate(x, y)
                return True
            if event.button == 2:
                item.secondary_activate(x, y)
                return True
        except GLib.Error:
            pass  # no Activate method (nm-applet and friends): fall back to the menu
        menu = item.menu
        if menu is None:
            item.context_menu(x, y)
            return True
        menu.set_property("rect-anchor-dy", 8)
        menu.popup_at_widget(button, Gdk.Gravity.SOUTH_WEST, Gdk.Gravity.NORTH_WEST, event)
        return True


class Bar(MonitorWindow):
    def __init__(
        self,
        monitor: Monitor,
        clock: ClockState,
        system: SystemState,
        workspaces: State,
        audio: JsonState,
        network: NetworkState,
        keyboard: KeyboardState,
        battery: BatteryState,
        mirror: State,
        tether: State,
        calendar: BarPanel,
        sysmon: BarPanel,
        claude: Gtk.Widget,  # the Claude module's own slot
        control: Any,
        notifications: Any,
    ):
        compact = monitor.width < 1280
        temp = text("0°", "value", "w-temp", xalign=0)
        temp_stat = stat("󰔏", temp)
        cpu = text("0%", "value", "w-pct", xalign=0)
        used = text("0.0G", "value", "w-ram", xalign=0)
        total = text("", "muted")
        memory_revealer = slide(total, "right")
        memory_btn = cursor(Button(
            child=stat("󰍛", used, memory_revealer),
            style_classes=("bar-slot",),
            tooltip_text="System Monitor",
            on_clicked=lambda widget: sysmon.toggle_at(widget),
        ), "pointer")
        memory = hover_reveal(memory_btn, memory_revealer)

        date = text("", "muted")
        time = text("", "time")
        clock_widget = cursor(Button(
            child=Box(spacing=8, style_classes=("clock",), children=[time] if monitor.width < 1100 else [date, time]),
            style_classes=("bar-slot",),
            tooltip_text="Calendar",
            on_clicked=lambda widget: calendar.toggle_at(widget),
        ), "pointer")

        cpu_group = cursor(Button(
            child=Box(spacing=10 if compact else 18, children=[temp_stat, stat("󰓅", cpu)]),
            style_classes=("bar-slot",),
            tooltip_text="System Monitor",
            on_clicked=lambda widget: sysmon.toggle_at(widget),
        ), "pointer")
        calendar.connect("show", lambda *_: flag(clock_widget, "open", True))
        calendar.connect("hide", lambda *_: flag(clock_widget, "open", False))
        sysmon.connect("show", lambda *_: (flag(cpu_group, "open", True), flag(memory_btn, "open", True)))
        sysmon.connect("hide", lambda *_: (flag(cpu_group, "open", False), flag(memory_btn, "open", False)))
        stats = Box(spacing=18, children=[cpu_group, memory])
        left = island(stats, claude, clock_widget)

        layout = text("US", "value")
        caps = text("⇪" if compact else "CAPS", "caps")
        caps.set_tooltip_text("Caps Lock")
        caps.set_no_show_all(True)

        # network, volume and Focus as three state glyphs; their values and sliders live in the control center
        net_icon = text("󰈂", "icon")
        volume_icon_label = text("󰕾", "icon")
        bell_label = text("󰂚", "icon")
        # Screen Mirroring shows only while the receiver is on: the desktop is discoverable on the network
        mirror_glyph = text("󰄘", "icon")
        mirror_glyph.set_no_show_all(True)
        # the iPhone shows only while it is linked: the glyph is the answer to "is my phone connected"
        phone_icon = text("󰄜", "icon")
        phone_icon.set_no_show_all(True)
        cluster = cursor(Button(
            child=Box(spacing=7 if compact else 10, children=[mirror_glyph, phone_icon, net_icon, volume_icon_label, bell_label]),
            style_classes=("bar-button", "cc-slot"),
            tooltip_text="Control Center (Super+S) · Scroll: volume · Middle-click: mute",
            on_clicked=lambda button: control.toggle_at(button),
        ), "pointer")
        cluster.get_accessible().set_name("Control Center")
        cluster.add_events(Gdk.EventMask.SCROLL_MASK)
        cluster.connect("scroll-event", lambda _widget, event: set_volume("5%+" if scroll_up(event) else "5%-") or True)
        cluster.connect("button-press-event", lambda _widget, event: event.button == 2 and (toggle_mute() or True))
        control.attach_slot(cluster)

        if notifications is not None:
            notifications.dnd_state.subscribe(lambda dnd: bell_label.set_text("󰂛" if dnd else "󰂚"))

        # beside the control center, like the menu bar's battery; red/orange only while it runs low
        battery_label = text("", "value")
        battery_stat = stat("󰁹", battery_label)
        battery_stat.set_no_show_all(True)  # desktops have no battery
        battery_glyph = battery_stat.children[0]

        right = island(Tray(), stat("󰌌", layout, caps), battery_stat, cluster)

        workspaces_view = WorkspacesView(monitor.name, workspaces)
        content = CenterBox(
            name="bar",
            start_children=left,
            center_children=workspaces_view,
            end_children=right,
        )
        if compact:
            flag(content, "compact", True)
            workspaces_view.buttons.set_spacing(0)
            left.set_spacing(10)
            right.set_spacing(10)
            stats.set_spacing(10)
        super().__init__(
            monitor,
            title=f"fabric-bar-{monitor.name}",
            layer="top",
            anchor="left top right",
            exclusivity="auto",  # reserves its strip: windows tile below it
            size=(-1, BAR_HEIGHT),
            visible=False,
            child=content,
        )

        def update_system(value: dict[str, float]) -> None:
            temp.set_text(f"{value['temp']:.0f}°")
            flag(temp_stat, "alert", value["temp"] >= HOT)
            cpu.set_text(f"{value['cpu']:.0f}%")
            cpu_group.get_accessible().set_name(f"System Monitor · CPU {cpu.get_text()} · {temp.get_text()}")
            used.set_text(f"{value['used'] / GIB:.1f}G")
            total.set_text(f"of {value['total'] / GIB:.0f}G")
            memory_btn.set_tooltip_text(f"System Monitor · {used.get_text()} {total.get_text()}")
            memory_btn.get_accessible().set_name(f"System Monitor · Memory {used.get_text()} {total.get_text()}")

        def update_audio(value: dict[str, Any]) -> None:
            muted, volume = bool(value.get("muted")), int(value.get("vol", 0))
            volume_icon_label.set_text(volume_icon(volume, muted))
            flag(volume_icon_label, "alert", muted)
            flag(volume_icon_label, "warn", volume > 100 and not muted)

        def update_network(value: dict[str, Any]) -> None:
            net_icon.set_text(network_icon(value))
            flag(net_icon, "alert", not value.get("iface"))

        def update_mirror(value: dict[str, Any]) -> None:
            state = value.get("state")
            mirror_glyph.set_visible(state != "off")
            mirror_glyph.set_text(mirror_icon(state))
            flag(mirror_glyph, "live", state == "connected")
            flag(mirror_glyph, "warn", state == "error")

        def update_battery(value: dict[str, Any] | None) -> None:
            battery_stat.set_visible(value is not None)
            if value is None:
                return
            pct, status, eta = value["pct"], value["status"], value["eta"]
            charging = status == "Charging"
            battery_glyph.set_text(battery_icon(pct, charging))
            battery_label.set_text(f"{pct}%")
            draining = status == "Discharging"
            level = battery_level(pct, draining)
            flag(battery_stat, "alert", level == "alert")
            flag(battery_stat, "warn", level == "warn")
            left = f"{eta // 60}:{eta % 60:02d}" if eta is not None else ""
            battery_stat.set_tooltip_text(
                f"{left} remaining" if draining and left
                else f"Charging · full in {left}" if charging and left
                else "Charging" if charging
                else "Fully charged" if status == "Full"
                else "Plugged in, not charging" if status == "Not charging" else "Battery"
            )

        def update_keyboard(value: dict[str, Any]) -> None:
            layout.set_text(str(value.get("layout", "us")).upper())
            caps.set_visible(bool(value.get("caps")))

        self.show_all()

        def update_clock(now: datetime) -> None:
            date.set_text(now.strftime("%a %d %b"))
            time.set_text(now.strftime("%H:%M"))
            clock_widget.set_tooltip_text(now.strftime("Calendar · %A %d %B"))
            clock_widget.get_accessible().set_name(now.strftime("Calendar · %A %d %B · %H:%M"))

        clock.subscribe(update_clock)
        system.subscribe(update_system)
        audio.subscribe(update_audio)
        network.subscribe(update_network)
        keyboard.subscribe(update_keyboard)
        battery.subscribe(update_battery)
        mirror.subscribe(update_mirror)
        def update_phone(value: dict[str, Any]) -> None:
            phone_icon.set_visible(link(value) == "connected")
            flag(phone_icon, "live", value.get("audio") == "streaming")  # its audio plays here: the accent, like mirroring

        tether.subscribe(update_phone)
