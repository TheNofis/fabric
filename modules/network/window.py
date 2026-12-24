"""Network page of the control center: Wi-Fi hotspot, Wi-Fi networks and wired links."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from gi.repository import Gtk

from modules.network.logic import links, networks, saved, signal_icon
from services.hotspot import BAND_LABELS, LABEL_TO_BAND, HotspotState, band_label, validate
from services.network import WifiRadio, connect_wifi, disconnect_device, forget_profiles, toggle_device
from services.proc import copy_text
from services.state import JsonState, State
from shared.ui import (
    Confirm, HintEntry, Segmented, button, check, header, icon_button, input_box,
    list_row, page_kwargs, password_entry, password_field, row_list, switch,
)
from shared.widgets import flag, line, say, text, wrapped


class NetworkPage(Box):
    def __init__(self, state: JsonState, route: State, hotspot: HotspotState, radio: WifiRadio):
        self.hotspot = hotspot
        self.value: dict[str, Any] = {}
        self.route: dict[str, Any] = {}
        self.pending = ""  # SSID or device being connected
        self.asking = ""  # secured SSID waiting for its password
        self.open = ""  # saved SSID with its options (disconnect, forget) shown
        self.ap_editing = False
        self.ap_revealed = False
        self.ap_pending: bool | None = None
        self.ap_band_value = hotspot.value["settings"]["band"]
        self.shown: Any = None
        self.shown_ap: Any = None
        self.profiles: dict[str, list[str]] = {}

        self.name = line("", "ui-big")
        self.detail = wrapped("", "ui-detail", chars=36)

        # Hotspot section: toggle switch + summary row + collapsible configuration form
        self.ap_switch = switch(self.on_hotspot_toggle)
        self.ap_switch.get_accessible().set_name("Wi-Fi hotspot")
        self.ap_list = row_list()
        self.ap_ssid = HintEntry("Hotspot name", "ui-field-entry")
        self.ap_ssid.entry.set_max_length(32)
        self.ap_ssid.entry.connect("changed", lambda *_: self.sync_ap_form())
        self.ap_ssid.entry.connect("activate", lambda *_: self.ap_pass.grab_focus())
        self.ap_ssid_box = input_box(Box(children=[self.ap_ssid]), self.ap_ssid.entry, classes=("ui-input", "net-ap-input"))

        self.ap_pass = password_entry(self.save_ap)
        self.ap_pass.get_accessible().set_name("Hotspot password")
        self.ap_pass.set_max_length(63)
        self.ap_pass.connect("changed", lambda *_: self.sync_ap_form())
        self.ap_copy = icon_button("\U000F018F", self.copy_ap_password, "ui-more", tooltip="Copy password")  # nf-md-content_copy
        self.ap_eye = icon_button("\U000F0208", self.toggle_ap_visibility, "ui-more", tooltip="Show password")  # nf-md-eye
        self.ap_pass_box = input_box(
            Box(spacing=4, children=[self.ap_pass, self.ap_copy, self.ap_eye]),
            self.ap_pass,
            classes=("ui-input", "net-ap-input"),
        )
        self.ap_band = Segmented(tuple(BAND_LABELS.values()), "net-ap-band", on_select=self.pick_ap_band)
        self.ap_hint = wrapped("", "ui-hint", chars=36)
        self.ap_save = button("Save", lambda *_: self.save_ap(), primary=True)
        self.ap_form = Box(
            orientation="v",
            spacing=8,
            style_classes=("net-ap-form",),
            children=[
                Box(orientation="v", spacing=3, children=[text("Network name", "net-ap-label", xalign=0), self.ap_ssid_box]),
                Box(orientation="v", spacing=3, children=[text("Password", "net-ap-label", xalign=0), self.ap_pass_box]),
                Box(orientation="v", spacing=3, children=[
                    text("Band", "net-ap-label", xalign=0),
                    Box(style_classes=("net-ap-band-track",), children=[self.ap_band]),
                ]),
                Box(spacing=8, children=[
                    Box(h_expand=True),
                    button("Cancel", lambda *_: self.close_ap_edit()),
                    self.ap_save,
                ]),
            ],
        )
        self.hotspot_section = Box(
            orientation="v",
            spacing=6,
            children=[header("Hotspot", self.ap_switch), self.ap_list, self.ap_form, self.ap_hint],
        )

        # Wi-Fi client section
        self.switch = switch(lambda _switch, active: radio.set_enabled(active) or True)
        self.switch.get_accessible().set_name("Wi-Fi")
        self.radio_hint = wrapped("", "ui-hint", chars=36)
        self.radio_hint.set_no_show_all(True)
        self.wifi_ap_note = text("Wi-Fi is in hotspot mode", "ui-detail", xalign=0)
        self.wifi_list = row_list()
        self.wifi_rows: dict[str, Gtk.Widget] = {}
        self.entry = password_entry(self.submit)
        self.password = password_field(self.entry, classes=("net-password",))
        self.hint = wrapped("", "ui-hint", chars=36)
        self.join_button = button("Join", self.submit, primary=True)
        self.join_button.set_sensitive(False)
        self.entry.connect("changed", self.password_changed)
        self.buttons = Box(
            spacing=8,
            children=[
                Box(h_expand=True),
                button("Cancel", lambda *_: self.ask("")),
                self.join_button,
            ],
        )
        self.wifi = Box(
            orientation="v",
            spacing=6,
            children=[
                header("Wi-Fi", self.switch),
                self.radio_hint,
                self.wifi_ap_note,
                self.wifi_list,
                self.password,
                self.hint,
                self.buttons,
            ],
        )
        self.wired_list = row_list()
        self.wired = Box(orientation="v", spacing=6, children=[header("Ethernet"), self.wired_list])
        for widget in (self.ap_form, self.ap_hint, self.wifi, self.wifi_ap_note, self.wifi_list, self.password, self.buttons, self.hint, self.wired):
            widget.set_no_show_all(True)
            widget.hide()  # Fabric widgets start visible

        self.connection = Box(orientation="v", spacing=2, children=[self.name, self.detail])
        self.connection.set_no_show_all(True)
        super().__init__(**page_kwargs(), children=[
            self.connection,
            self.hotspot_section,
            self.wifi,
            self.wired,
        ])
        self.render_hotspot(hotspot.value)
        # scan only while the page is on screen: mapped when the control center slides to it
        self.connect("map", lambda *_: (state.start(), hotspot.refresh()))
        self.connect("unmap", lambda *_: (state.stop(), setattr(self, "open", ""), self.ask(""), self.close_ap_edit()))
        state.subscribe(self.update)
        route.subscribe(self.on_route)
        hotspot.subscribe(self.on_hotspot)
        radio.subscribe(self.radio_changed)

    def sync_section_visibility(self) -> None:
        devices = self.value.get("devices", "")
        has_wifi = bool(links(devices, "wifi")) if devices else True
        wired = links(devices, "ethernet")
        self.connection.set_visible(not self.ap_editing)
        self.hotspot_section.set_visible(has_wifi)
        self.wifi.set_visible(has_wifi and not self.ap_editing)
        self.wired.set_visible(bool(wired) and not (self.ap_editing or self.asking))

    # header: the connection carrying the default route, from the bar's own network state
    def on_route(self, value: dict[str, Any]) -> None:
        self.route = value
        ap = self.hotspot.value
        iface = str(value.get("iface", ""))
        connection = next((link["connection"] for link in links(self.value.get("devices", ""), "wifi") + links(self.value.get("devices", ""), "ethernet") if link["device"] == iface), "")
        kind = str(value.get("kind", ""))
        if iface:
            self.name.set_text(connection or ("iPhone" if value.get("hotspot") else kind or "Offline"))
            base = f"{kind} · {value.get('ip', '')}"
            self.detail.set_text(f"{base} · Hotspot" if ap.get("active") else base)
            flag(self.name, "dim", False)
        elif ap.get("active"):
            self.name.set_text(str(ap.get("active_ssid") or "Hotspot"))
            self.detail.set_text(f"Hotspot · {ap.get('ip') or 'Active'}")
            flag(self.name, "dim", False)
        else:
            self.name.set_text("Offline")
            self.detail.set_text("Not connected")
            flag(self.name, "dim", True)
        self.name.set_tooltip_text(self.name.get_text() if iface else None)

    def on_hotspot(self, ap: dict[str, Any]) -> None:
        self.on_route(self.route)
        self.sync_section_visibility()
        self.render_hotspot(ap)

    def update(self, value: dict[str, Any]) -> None:
        if not value:
            return
        self.value = value
        self.hotspot.sync_runtime(value.get("ap", ""), value.get("devices", ""))
        self.on_route(self.route)
        devices = value.get("devices", "")
        radio = value.get("radio") == "enabled"
        ap = self.hotspot.value
        ap_active = bool(ap.get("active"))
        ap_ssid = str(ap.get("active_ssid") or "")
        self.profiles = saved(value.get("known", ""))
        found = [] if ap_active else networks(value.get("wifi", ""), set(self.profiles), exclude_ssid=ap_ssid)
        if any(n["ssid"] == self.pending and n["active"] for n in found):
            self.pending = ""

        wired = links(devices, "ethernet")
        self.switch.sync(radio)
        self.wifi_ap_note.set_visible(radio and ap_active)
        self.wifi_list.set_visible(radio and not ap_active)
        if ap_active or not radio:
            if self.asking:
                self.entry.set_text("")
                self.set_hint("")
            self.asking = ""
            self.open = ""
        self.sync_section_visibility()
        if self.hotspot_section.get_visible():
            self.render_hotspot(ap)
        if self.asking:  # only the network being joined; kept even if it drops out of a scan
            found = [n for n in found if n["ssid"] == self.asking] or [{"ssid": self.asking, "signal": 0, "secure": True, "active": False, "known": False}]

        # A scan can change the percentage without changing the icon or the tab order.
        for network in found:
            signal = network.pop("signal")
            network["icon"], network["weak"] = signal_icon(signal), signal < 40
        shown = (found, wired, self.pending, self.asking, self.open)
        if shown != self.shown:
            self.shown = shown
            self.wifi_rows.clear()
            self.wifi_list.children = [widget for n in found for widget in self.network_rows(n)] or [
                text("No Wi-Fi networks found", "ui-detail", "net-empty", xalign=0)]
            self.wired_list.children = [self.wired_row(link) for link in wired]
        if self.wifi.get_visible():
            self.password.set_visible(bool(self.asking))
            self.buttons.set_visible(bool(self.asking))
            self.hint.set_visible(bool(self.hint.get_text()))

    def render_hotspot(self, ap: dict[str, Any]) -> None:
        settings = ap["settings"]
        active, busy = bool(ap["active"]), bool(ap["busy"])
        display_active = self.ap_pending if (busy and self.ap_pending is not None) else active
        self.ap_switch.sync(display_active)
        self.ap_switch.set_sensitive(not busy)
        self.ap_switch.set_tooltip_text("Turn off hotspot" if active else "Start Wi-Fi hotspot")

        ssid = str(ap["active_ssid"] if active else settings["ssid"])
        band = band_label(str(ap["active_band"] if active else settings["band"]))
        ip = str(ap["ip"]) if active and ap.get("ip") else ""
        meta = f"{band} · {ip}" if ip else band

        shown_ap = (ssid, meta, active, busy, self.ap_editing, self.ap_pending)
        if shown_ap != self.shown_ap:
            self.shown_ap = shown_ap
            if busy:
                doing = "Stopping…" if self.ap_pending is False else "Starting…" if not active else "Applying…"
                end: Gtk.Widget = text(doing, "ui-detail")
            else:
                glyph = text("󰅃" if self.ap_editing else "󰏫", "net-ap-edit-icon")
                end = Box(spacing=6, children=[text(meta, "ui-detail"), *([check()] if active else []), glyph])
            self.ap_list.children = [list_row(
                "󰀃",
                ssid,
                end,
                classes=("default",) if active or self.ap_editing else (),
                icon_classes=("net-signal",),
                on_clicked=None if busy else lambda *_: self.toggle_ap_edit(),
                tooltip="Close hotspot settings" if self.ap_editing else "Edit hotspot settings",
            )]
        if self.ap_editing:
            self.sync_ap_form()

    def toggle_ap_edit(self) -> None:
        if self.ap_editing:
            self.close_ap_edit()
            return
        settings = self.hotspot.value["settings"]
        self.ap_editing = True
        self.ap_revealed = False
        self.ap_pass.set_visibility(False)
        self.ap_eye.get_child().set_text("\U000F0208")
        self.ap_eye.set_tooltip_text("Show password")
        self.ap_ssid.entry.set_text(settings["ssid"])
        self.ap_pass.set_text(settings["password"])
        self.ap_band_value = settings["band"]
        self.sync_section_visibility()
        self.ap_form.set_visible(True)
        self.ap_form.show_all()
        self.ap_band.select(band_label(self.ap_band_value), animate=False)
        self.sync_ap_form()
        self.render_hotspot(self.hotspot.value)
        self.ap_ssid.entry.grab_focus()

    def close_ap_edit(self) -> None:
        if not self.ap_editing:
            return
        self.ap_editing = False
        self.ap_revealed = False
        self.ap_pass.set_visibility(False)
        self.ap_pass.set_text("")
        self.ap_form.set_visible(False)
        say(self.ap_hint, "")
        self.sync_section_visibility()
        self.render_hotspot(self.hotspot.value)
        if self.get_mapped():
            self.ap_list.get_children()[0].grab_focus()

    def pick_ap_band(self, label: str) -> None:
        self.ap_band_value = LABEL_TO_BAND.get(label, "auto")
        self.ap_band.select(label)
        self.sync_ap_form()

    def toggle_ap_visibility(self, *_args: Any) -> None:
        self.ap_revealed = not self.ap_revealed
        self.ap_pass.set_visibility(self.ap_revealed)
        self.ap_eye.get_child().set_text("\U000F0209" if self.ap_revealed else "\U000F0208")
        self.ap_eye.set_tooltip_text("Hide password" if self.ap_revealed else "Show password")

    def copy_ap_password(self, *_args: Any) -> None:
        password = self.ap_pass.get_text()
        if not password:
            return
        copy_text(password, sensitive=True)
        say(self.ap_hint, "Password copied")

    def sync_ap_form(self) -> None:
        if not self.ap_editing:
            return
        ap = self.hotspot.value
        saved_cfg = ap["settings"]
        ssid = self.ap_ssid.entry.get_text()
        password = self.ap_pass.get_text()
        band = self.ap_band_value
        err = validate(ssid, password, band)
        dirty = (ssid.strip(), password, band) != (saved_cfg["ssid"], saved_cfg["password"], saved_cfg["band"])

        flag(self.ap_ssid_box.get_child(), "failed", bool(err and "name" in err.lower()))
        flag(self.ap_pass_box.get_child(), "failed", bool(err and "password" in err.lower()))
        self.ap_save.set_label("Save & Apply" if ap["active"] else "Save")
        self.ap_save.set_sensitive(not err and dirty and not ap["busy"])

        if err:
            say(self.ap_hint, err, True)
        elif ap.get("error"):
            say(self.ap_hint, str(ap["error"]), True)
        elif dirty and ap["active"]:
            say(self.ap_hint, "Hotspot will restart with the new settings")
        else:
            say(self.ap_hint, "")

    def save_ap(self, *_args: Any) -> None:
        if not self.ap_save.is_sensitive():
            return
        ssid = self.ap_ssid.entry.get_text()
        password = self.ap_pass.get_text()
        band = self.ap_band_value
        if validate(ssid, password, band):
            self.sync_ap_form()
            return

        def done(ok: bool, error: str) -> None:
            if ok:
                self.close_ap_edit()
            else:
                say(self.ap_hint, error or "Couldn't save hotspot settings", True)

        self.hotspot.save_settings(ssid, password, band, done)

    def on_hotspot_toggle(self, _switch: Gtk.Switch, active: bool) -> bool:
        self.ap_pending = active
        say(self.ap_hint, "")

        def done(ok: bool, error: str) -> None:
            self.ap_pending = None
            if not ok:
                say(self.ap_hint, error or "Couldn't toggle hotspot", True)
            self.render_hotspot(self.hotspot.value)

        self.hotspot.set_enabled(active, done)
        return False

    def network_rows(self, n: dict[str, Any]) -> list[Gtk.Widget]:
        ssid = n["ssid"]
        if ssid == self.pending:
            end = text("Connecting…", "ui-detail")
        elif n["active"]:
            end = check()
        else:
            end = text("󰌾" if n["secure"] else "", "net-lock")
        needs_password = n["secure"] and not n["known"]
        menu = (lambda: self.toggle_options(ssid)) if n["known"] and not self.asking else None
        if menu and not n["active"] and ssid != self.pending:
            more = icon_button("\U000F01D8", lambda *_: menu(), "ui-more", tooltip="Options")  # nf-md-dots_horizontal
            end = Box(spacing=6, children=[end, more])
        elif not n["active"] and ssid != self.pending:
            end = Box(spacing=6, children=[end, check(False)])  # keeps the locks in one column
        if n["active"]:
            click, tooltip = menu and (lambda *_: menu()), "Options"
        else:
            click = lambda *_: self.ask("" if self.asking == ssid else ssid) if needs_password else self.join(ssid)
            tooltip = "Cancel" if ssid == self.asking else "Join"
        selected = n["active"] or ssid in (self.asking, self.open)
        rows: list[Gtk.Widget] = [list_row(
            n["icon"], ssid, end, classes=("default",) if selected else (), on_clicked=click, tooltip=tooltip,
            icon_classes=("net-signal", "weak") if n["weak"] else ("net-signal",), on_menu=menu,
        )]
        self.wifi_rows[ssid] = rows[0]
        if ssid == self.open:
            forget = button("Forget", None)
            Confirm(forget, lambda: self.forget(ssid), prompt="Forget?")
            buttons = [forget]
            if n["active"]:
                buttons.append(button("Disconnect", lambda *_: self.disconnect()))
            rows.append(Box(spacing=8, style_classes=("ui-options",), children=[Box(h_expand=True), *buttons]))
        return rows

    def toggle_options(self, ssid: str) -> None:
        self.open = "" if self.open == ssid else ssid
        self.update(self.value)
        if row := self.wifi_rows.get(ssid):
            row.grab_focus()

    def disconnect(self) -> None:
        self.open = ""
        for link in links(self.value.get("devices", ""), "wifi"):
            if link["state"] == "connected":
                device = link["device"]
                self.run(device, lambda done, dev=device: disconnect_device(dev, done), "Couldn't disconnect")

    def forget(self, ssid: str) -> None:
        self.open = ""
        uuids = self.profiles.get(ssid, [])
        self.run("", lambda done: forget_profiles(uuids, done), f"Couldn't forget {ssid}")

    def wired_row(self, link: dict[str, str]) -> Button:
        device, connected = link["device"], link["state"] == "connected"
        if link["state"] == "unavailable":
            return list_row("󰈀", "Ethernet", text("Cable unplugged", "ui-detail"), icon_classes=("net-signal",))
        if device == self.pending:
            end = text("Connecting…", "ui-detail")
        else:
            end = check(connected)
        return list_row(
            "󰈀",
            link["connection"] if connected else "Ethernet",
            end,
            classes=("default",) if connected else (),
            icon_classes=("net-signal",),
            on_clicked=lambda *_: self.run(device, lambda done: toggle_device(device, not connected, done), "Couldn't connect Ethernet"),
            tooltip="Disconnect" if connected else "Connect",
        )

    def ask(self, ssid: str, hint: str = "") -> None:
        previous = self.asking
        self.asking = ssid
        self.open = ""
        self.entry.set_text("")
        self.entry.get_accessible().set_name(f"Password for {ssid}" if ssid else "Password")
        flag(self.password, "failed", bool(hint))
        self.set_hint(hint or (f"Enter the password for {ssid}" if ssid else ""), bool(hint))
        self.update(self.value)
        if ssid:
            self.entry.grab_focus()
        elif previous and self.get_mapped():
            self.wifi_rows.get(previous, self.switch).grab_focus()

    def password_changed(self, *_: Any) -> None:
        self.join_button.set_sensitive(bool(self.entry.get_text()))
        flag(self.password, "failed", False)
        if self.asking:
            self.set_hint(f"Enter the password for {self.asking}")

    def submit(self, *_: Any) -> None:
        if self.join_button.is_sensitive():
            self.join(self.asking, self.entry.get_text())

    def set_hint(self, message: str, error: bool = False) -> None:
        say(self.hint, message, error)

    def join(self, ssid: str, password: str = "") -> None:
        if not ssid:
            return

        def failed(error: str) -> None:
            if "Secrets were required" in error or "psk" in error:
                self.ask(ssid, "Wrong password" if password else "")
            else:
                reason = error.strip().splitlines()[0] if error.strip() else ""
                self.set_hint(f"Couldn't join {ssid}: {reason}" if reason else f"Couldn't join {ssid}", True)

        self.asking = ""
        self.entry.set_text("")
        self.set_hint("")
        self.run(ssid, lambda done: connect_wifi(ssid, password, done), failed)

    def run(self, target: str, action: Callable[[Callable[[bool, str], None]], None], failed: str | Callable[[str], None]) -> None:
        self.pending = target

        def done(ok: bool, error: str) -> None:
            self.pending = ""
            if not ok:
                failed(error) if callable(failed) else self.set_hint(failed, True)
            self.update(self.value)

        action(done)
        self.update(self.value)

    def radio_changed(self, value: tuple[bool, bool | None, str]) -> None:
        busy, confirmed, message = value
        self.switch.set_sensitive(not busy)
        if confirmed is not None:
            self.switch.sync(confirmed)
        elif not busy and self.value:
            self.switch.sync(self.value.get("radio") == "enabled")
        say(self.radio_hint, message, not busy and bool(message))
