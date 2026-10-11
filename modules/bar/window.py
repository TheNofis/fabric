"""Status bar: system stats, clock, workspaces, keyboard, tray and the control center's status cluster."""

from __future__ import annotations

from typing import Any, Callable

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from fabric.widgets.centerbox import CenterBox
from fabric.widgets.eventbox import EventBox
from fabric.widgets.image import Image
from fabric.widgets.label import Label
from fabric.system_tray.widgets import get_tray_watcher
from gi.repository import Gdk, GLib, Gtk

from services import mock
from services.monitors import Monitor
from services.state import JsonState, State
from services.tether import link
from services.system import BatteryState, ClockState, KeyboardState, NetworkState, SystemState
from shared.constants import BAR_HEIGHT, GIB, HOT
from shared.ui import Glider
from shared.widgets import battery_icon, flag, hover_reveal, island, run, scroll_up, slide, stat, text, toggle_mute, volume_icon
from shared.window import BarPanel, MonitorWindow


class WorkspacesView(EventBox):
    def __init__(self, monitor: str, state: State):
        self.monitor = monitor
        self.shown: list[dict[str, Any]] | None = None
        # buttons sit in a bare box inside the island: the focused thumb is painted under them
        self.buttons = Box(spacing=2)
        self.row = Box(style_classes=("island", "workspaces"), children=[self.buttons])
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
        buttons = []
        for workspace in mine:
            classes = ["ws"]
            classes += [name for name in ("focused", "visible", "urgent") if workspace.get(name)]
            name = str(workspace.get("name", ""))
            buttons.append(
                Button(
                    label=name,
                    style_classes=classes,
                    on_clicked=lambda _button, workspace_name=name: run(
                        "i3-msg", "-q", "workspace", workspace_name
                    ),
                )
            )
        self.buttons.children = buttons
        self.row.show_all()

    @staticmethod
    def on_scroll(_widget: Gtk.Widget, event: Gdk.EventScroll) -> bool:
        command = "prev_on_output" if scroll_up(event) else "next_on_output"
        run("i3-msg", "-q", "workspace", command)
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
                self.add(Button(child=text(glyph, "icon"), style_classes=("bar-button", "tray-item"), tooltip_text=title))
            self.show_all()
            return
        self.watcher = get_tray_watcher()
        self.watcher.connect("item-added", lambda _watcher, key: self.add_item(key))
        self.watcher.connect("item-removed", lambda _watcher, key: self.remove_item(key))
        for key in list(self.watcher.items):
            self.add_item(key)

    def add_item(self, key: str) -> None:
        item = self.watcher.items.get(key)
        # an app that quit before Fabric got its proxy never sends the name-owner change: a dead, blank slot
        if item is None or key in self.buttons or not item._proxy.get_name_owner():
            return
        image = Image()
        image.show()
        button = Button(child=image, style_classes=("bar-button", "tray-item"))
        button.add_events(Gdk.EventMask.SCROLL_MASK)
        button.connect("button-press-event", lambda widget, event: self.on_press(widget, item, event))
        button.connect("scroll-event", lambda _widget, event: item.scroll_for_event(event) or True)

        def update(*_: Any) -> None:
            try:
                pixbuf = item.get_preferred_icon_pixbuf(16, "hyper")
            except GLib.Error:
                pixbuf = None
            if pixbuf is None:
                image.set_from_icon_name("application-x-executable", Gtk.IconSize.MENU)
            else:
                image.set_from_pixbuf(pixbuf)
            button.set_tooltip_text(item.tooltip.title or item.title or None)
            button.set_visible(item.status != "Passive")
            self.set_visible(any(other.get_visible() for other in self.buttons.values()))

        self.buttons[key] = button
        self.add(button)
        item.changed.connect(update)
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
        control: BarPanel,
        notifications: Callable[[], Any],
    ):
        temp = text("0°", "value")
        temp_stat = stat("󰔏", temp)
        cpu = text("0%", "value", "w-pct")
        used = text("0.0G", "value")
        total = text("", "muted")
        memory_revealer = slide(total, "right")
        memory = hover_reveal(stat("󰍛", used, memory_revealer), memory_revealer)

        date = text("", "muted")
        time = text("", "time")
        clock_widget = EventBox(
            events="button-press",
            child=Box(spacing=8, style_classes=("clock",), children=[date, time]),
            on_button_press_event=lambda widget, *_: calendar.toggle_at(widget) or True,
        )

        stats = EventBox(
            events="button-press",
            child=Box(spacing=18, children=[temp_stat, stat("󰓅", cpu), memory]),
            on_button_press_event=lambda widget, *_: sysmon.toggle_at(widget) or True,
        )
        left = island(stats, claude, clock_widget)

        layout = text("US", "value")
        caps = text("caps", "caps")

        # network, volume and Focus as three state glyphs; their values and sliders live in the control center
        net_icon = text("󰈂", "icon")
        volume_icon_label = text("󰕾", "icon")
        bell_label = text("󰂚", "icon")
        # Screen Mirroring shows only while the receiver is on: the desktop is discoverable on the network
        mirror_icon = text("󰄘", "icon")
        mirror_icon.set_no_show_all(True)
        # the iPhone shows only while it is linked: the glyph is the answer to "is my phone connected"
        phone_icon = text("󰄜", "icon")
        phone_icon.set_no_show_all(True)
        cluster = Button(
            child=Box(spacing=10, children=[mirror_icon, phone_icon, net_icon, volume_icon_label, bell_label]),
            style_classes=("bar-button", "cc-slot"),
            tooltip_text="Control Center",
            on_clicked=lambda button: control.toggle_at(button),
        )
        cluster.add_events(Gdk.EventMask.SCROLL_MASK)
        # same cap as ~/.config/i3/scripts/volume.sh (200%)
        cluster.connect("scroll-event", lambda _widget, event: run(
            "wpctl", "set-volume", "-l", "2", "@DEFAULT_AUDIO_SINK@", "5%+" if scroll_up(event) else "5%-") or True)
        cluster.connect("button-press-event", lambda _widget, event: event.button == 2 and (toggle_mute() or True))
        control.slot = cluster
        control.connect("show", lambda *_: flag(cluster, "open", True))
        control.connect("hide", lambda *_: flag(cluster, "open", False))

        def refresh_bell(*_: Any) -> bool:
            bell_label.set_text("󰂛" if getattr(notifications(), "dnd", False) else "󰂚")
            return False

        def attach_bell() -> bool:
            # the hub is built after the bar; DnD changes only in the center and the control center, so re-read on close
            center = getattr(notifications(), "center_window", None)
            if center is not None:
                center.connect("hide", refresh_bell)
            control.connect("hide", refresh_bell)
            return refresh_bell()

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
        super().__init__(
            monitor,
            title=f"fabric-bar-{monitor.name}",
            type_hint="dock",
            geometry="top-left",
            focusable=False,
            size=(monitor.width, BAR_HEIGHT),
            visible=False,
            child=content,
        )

        def update_system(value: dict[str, float]) -> None:
            temp.set_text(f"{value['temp']:.0f}°")
            flag(temp_stat, "alert", value["temp"] >= HOT)
            cpu.set_text(f"{value['cpu']:.0f}%")
            used.set_text(f"{value['used'] / GIB:.1f}G")
            total.set_text(f"of {value['total'] / GIB:.0f}G")

        def update_audio(value: dict[str, Any]) -> None:
            muted, volume = bool(value.get("muted")), int(value.get("vol", 0))
            volume_icon_label.set_text(volume_icon(volume, muted))
            flag(volume_icon_label, "alert", muted)
            flag(volume_icon_label, "warn", volume > 100 and not muted)

        def update_network(value: dict[str, Any]) -> None:
            interface = str(value.get("iface", ""))
            net_icon.set_text("󰖪" if not interface else "󰖩" if interface.startswith("w") else "󰈀")
            flag(net_icon, "alert", not interface)

        def update_mirror(value: dict[str, Any]) -> None:
            state = value.get("state")
            mirror_icon.set_visible(state != "off")
            mirror_icon.set_text("󰄙" if state == "connected" else "󰞊" if state == "error" else "󰄘")
            flag(mirror_icon, "live", state == "connected")
            flag(mirror_icon, "warn", state == "error")

        def update_battery(value: dict[str, Any] | None) -> None:
            battery_stat.set_visible(value is not None)
            if value is None:
                return
            pct, status, eta = value["pct"], value["status"], value["eta"]
            charging = status == "Charging"
            battery_glyph.set_text(battery_icon(pct, charging))
            battery_label.set_text(f"{pct}%")
            draining = status == "Discharging"
            flag(battery_stat, "alert", draining and pct <= 10)
            flag(battery_stat, "warn", draining and 10 < pct <= 20)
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

        self.clip_to(12, left, workspaces_view.row, right)
        self.show_all()
        clock.subscribe(lambda now: (date.set_text(now.strftime("%a %d %b")), time.set_text(now.strftime("%H:%M"))))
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
        GLib.idle_add(attach_bell)
