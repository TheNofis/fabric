"""Bluetooth page of the control center: the network page's grammar for accessories.

Paired devices sit under the power switch; a click connects one, a click on a connected one (or ⋯)
opens Disconnect and Forget. Nearby devices are searched for only while the page is on screen;
a click pairs, trusts and connects."""

from __future__ import annotations

from typing import Any

from fabric.widgets.box import Box
from gi.repository import Gtk

from services.bluez import Bluez, devices
from shared.ui import Confirm, button, check, header, icon_button, list_row, page_kwargs, row_list, switch
from shared.widgets import flag, line, say, text, wrapped


class BluetoothPage(Box):
    def __init__(self, bluez: Bluez):
        self.bluez = bluez
        self.value: dict[str, Any] = {}
        self.pending: dict[str, str] = {}  # device path -> what is happening to it ("Connecting…")
        self.open = ""  # paired device with its options (disconnect, forget) shown
        self.shown: Any = None
        self.shown_nearby: Any = None
        self.paired_buttons: dict[str, Gtk.Widget] = {}

        self.name = line("", "ui-big")
        self.detail = wrapped("", "ui-detail", chars=36)

        self.switch = switch(self.on_power)
        self.switch.get_accessible().set_name("Bluetooth")
        self.paired_list = row_list()
        self.hint = wrapped("", "ui-hint", chars=36)
        self.mine = Box(orientation="v", spacing=6, children=[header("Devices", self.switch), self.paired_list, self.hint])
        self.searching = text("", "ui-detail")
        self.nearby_list = row_list()
        self.empty = wrapped("Put an accessory in pairing mode to see it here", "ui-detail", "bt-empty", chars=36)
        self.nearby = Box(orientation="v", spacing=6, children=[header("Nearby", self.searching), self.nearby_list, self.empty])
        for widget in (self.paired_list, self.hint, self.nearby, self.empty):
            widget.set_no_show_all(True)
            widget.hide()  # Fabric widgets start visible

        sections = Box(orientation="v", spacing=14, style_classes=("bt-sections",), children=[self.mine, self.nearby])
        super().__init__(**page_kwargs(), children=[Box(orientation="v", spacing=2, children=[self.name, self.detail]), sections])
        # search only while the page is on screen: mapped when the control center slides to it
        self.connect("map", lambda *_: (bluez.scan(True), self.update(self.value)))
        self.connect("unmap", lambda *_: (bluez.scan(False), setattr(self, "open", "")))
        bluez.subscribe(self.update)

    def update(self, value: dict[str, Any]) -> None:
        self.value = value
        if not self.get_mapped():
            return  # a scan changes the tree several times a second; map renders
        present, powered = bool(value.get("path")), bool(value.get("powered"))
        paired, nearby = devices(value.get("objects", {}), value.get("path", "")) if powered else ([], [])
        connected = [d for d in paired if d["connected"]]

        # the heading names what is in use, the way Wi-Fi names its network
        if not present:
            self.name.set_text("Unavailable")
            self.detail.set_text("No Bluetooth adapter")
        elif not powered:
            self.name.set_text("Off")
            self.detail.set_text("Turn on to use your accessories")
        elif len(connected) == 1:
            battery = connected[0]["battery"]
            self.name.set_text(connected[0]["name"])
            self.detail.set_text(f"Connected · {battery}% battery" if battery is not None else "Connected")
        else:
            self.name.set_text(f"{len(connected)} connected" if connected else "Not connected")
            self.detail.set_text(", ".join(d["name"] for d in connected) if connected else "Bluetooth is on")
        flag(self.name, "dim", not connected)
        self.name.set_tooltip_text(self.name.get_text() if len(connected) == 1 else None)

        self.switch.sync(powered)
        self.switch.set_sensitive(present)
        self.searching.set_text("Searching…" if value.get("discovering") else "")

        # Discovery changes signal strength constantly. Only the resulting order is visible.
        for device in paired + nearby:
            device.pop("rssi")
            device["busy"] = self.pending.get(device["path"])
        shown = (paired, self.open)
        if shown != self.shown:
            self.shown = shown
            self.paired_buttons.clear()
            self.paired_list.children = [widget for d in paired for widget in self.paired_rows(d)]
        if nearby != self.shown_nearby:
            self.shown_nearby = nearby
            self.nearby_list.children = [self.nearby_row(d) for d in nearby]
        self.paired_list.set_visible(bool(paired))
        self.nearby.set_visible(powered)
        self.nearby_list.set_visible(bool(nearby))
        self.empty.set_visible(not nearby)
        self.hint.set_visible(bool(self.hint.get_text()))

    def paired_rows(self, d: dict[str, Any]) -> list[Gtk.Widget]:
        path, busy = d["path"], d["busy"]
        battery = text(f"{d['battery']}%" if d["battery"] is not None else "", "ui-detail")
        if busy:
            end: Gtk.Widget = text(busy, "ui-detail")
        elif d["connected"]:
            end = Box(spacing=8, children=[battery, check()])
        else:
            more = icon_button("\U000F01D8", lambda *_: self.toggle_options(path), "ui-more", tooltip="Options")  # nf-md-dots_horizontal
            end = Box(spacing=6, children=[battery, more])
        menu = lambda: self.toggle_options(path)
        if d["connected"]:
            click, tooltip = (lambda *_: menu()), "Options"
        else:
            click, tooltip = (lambda *_: self.act(path, "Connecting…", self.bluez.connect_device, f"Couldn't connect {d['name']}")), "Connect"
        rows: list[Gtk.Widget] = [list_row(
            d["icon"], d["name"], end, classes=("bt-on",) if d["connected"] else (),
            on_clicked=None if busy else click, tooltip=tooltip, on_menu=menu,
        )]
        self.paired_buttons[path] = rows[0]
        if path == self.open and not busy:
            forget = button("Forget", None)
            Confirm(forget, lambda: self.forget(d), prompt="Forget?")
            buttons = [forget]
            if d["connected"]:
                buttons.append(button("Disconnect", lambda *_: self.act(path, "Disconnecting…", self.bluez.disconnect, f"Couldn't disconnect {d['name']}")))
            rows.append(Box(spacing=8, style_classes=("ui-options",), children=[Box(h_expand=True), *buttons]))
        return rows

    def nearby_row(self, d: dict[str, Any]) -> Gtk.Widget:
        busy = d["busy"]
        return list_row(
            d["icon"], d["name"], text(busy or "", "ui-detail"),
            on_clicked=None if busy else lambda *_: self.act(d["path"], "Pairing…", self.bluez.pair, f"Couldn't pair {d['name']}"),
            tooltip="Pair and connect",
        )

    def toggle_options(self, path: str) -> None:
        self.open = "" if self.open == path else path
        self.update(self.value)
        if row := self.paired_buttons.get(path):
            row.grab_focus()

    def forget(self, d: dict[str, Any]) -> None:
        self.act(d["path"], "Forgetting…", self.bluez.forget, f"Couldn't forget {d['name']}")

    def act(self, path: str, doing: str, call: Any, failed: str) -> None:
        self.pending[path], self.open = doing, ""
        say(self.hint, "")

        def done(ok: bool, error: str) -> None:
            self.pending.pop(path, None)
            if not ok:
                say(self.hint, f"{failed}: {error}" if error else failed, True)
            self.update(self.value)

        call(path, done)
        self.update(self.value)

    def on_power(self, _switch: Gtk.Switch, active: bool) -> bool:
        say(self.hint, "")

        def done(ok: bool, error: str) -> None:
            if ok and active and self.get_mapped():
                self.bluez.scan(True)  # switched on while the page is open: search right away
            elif not ok:
                say(self.hint, f"Couldn't turn Bluetooth {'on' if active else 'off'}: {error}", True)
                self.update(self.value)

        self.bluez.power(active, done)
        return False
