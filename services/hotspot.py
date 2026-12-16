"""Wi-Fi Hotspot (AP) settings and NetworkManager control without blocking the GTK loop.

Settings (SSID, WPA2 password, band, and linked NM profile UUID) live in DATA/fabric-shell/hotspot.json
with 0600 permissions. On first run, an existing NetworkManager AP profile is imported asynchronously.
"""

from __future__ import annotations

import fcntl
import getpass
import json
import os
import re
import secrets
import socket
import string
import sys
from collections.abc import Callable
from pathlib import Path
from typing import Any

from services import mock
from services.network import nmcli, read_devices, table
from services.paths import DATA
from services.proc import capture
from services.state import State, backup_broken

FILE = DATA / "fabric-shell" / "hotspot.json"
BANDS = ("auto", "bg", "a")
BAND_LABELS = {"auto": "Auto", "bg": "2.4 GHz", "a": "5 GHz"}
LABEL_TO_BAND = {label: key for key, label in BAND_LABELS.items()}
DEFAULT_CON_NAME = "fabric-hotspot"
_PASSWORD_ALPHABET = string.ascii_letters + string.digits
_SIOCGIFADDR = 0x8915


def _current_user() -> str:
    return getpass.getuser()


def _is_owned_by_user(permissions: str) -> bool:
    user = _current_user()
    return any(entry.strip().split(":", 2)[:2] == ["user", user] for entry in permissions.split(",") if entry.strip())


def band_label(band: str) -> str:
    return BAND_LABELS.get(band, "Auto")


def parse_ap(raw: str) -> dict[str, str] | None:
    """Parse `uuid:band:ssid` from scripts/wifi.sh active_ap(), or None when inactive."""
    line = raw.strip().splitlines()[0] if raw.strip() else ""
    parts = line.split(":", 2)
    if len(parts) != 3 or not parts[0]:
        return None
    uuid, band, ssid = parts
    return {"uuid": uuid, "band": band if band in ("bg", "a") else "auto", "ssid": ssid}


def validate(ssid: str, password: str, band: str = "auto") -> str:
    """Validate hotspot settings; returns an error message or '' when valid."""
    clean = ssid.strip()
    if not clean:
        return "Enter a network name"
    if len(clean.encode("utf-8")) > 32:
        return "Network name must be 32 bytes or less"
    if len(password) < 8:
        return "Password must be at least 8 characters"
    if len(password) > 63:
        return "Password must be 63 characters or less"
    if band not in BANDS:
        return "Unsupported frequency band"
    return ""


def _default_ssid() -> str:
    if mock.ENABLED:
        return "Studio-AP"
    host = socket.gethostname().split(".")[0].strip()
    return (host[:24] + "-AP") if host else "Fabric-Hotspot"


def _default_password() -> str:
    if mock.ENABLED:
        return "mock-password"
    return "".join(secrets.choice(_PASSWORD_ALPHABET) for _ in range(10))


def _iface_ip(iface: str) -> str:
    if not iface or mock.ENABLED:
        return "10.42.0.1" if iface and mock.ENABLED else ""
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
            req = struct_pack_ifreq(iface)
            return socket.inet_ntoa(fcntl.ioctl(sock.fileno(), _SIOCGIFADDR, req)[20:24])
    except OSError:
        return ""


def struct_pack_ifreq(iface: str) -> bytes:
    return iface[:15].encode().ljust(256, b"\x00")


def _parse_nm_blocks(raw: str) -> list[dict[str, str]]:
    """Parse `nmcli -t -f ... connection show ...` key:value output into dicts."""
    blocks: list[dict[str, str]] = []
    current: dict[str, str] = {}
    for line in raw.splitlines():
        if ":" not in line:
            continue
        key, value = line.split(":", 1)
        value = value.replace("\\:", ":").replace("\\\\", "\\")
        if key == "connection.uuid" and current:
            blocks.append(current)
            current = {}
        current[key] = value
    if current:
        blocks.append(current)
    return blocks


def _add_args(device: str, settings: dict[str, str]) -> list[str]:
    args = [
        "connection", "add",
        "type", "wifi",
        "ifname", device,
        "con-name", DEFAULT_CON_NAME,
        "autoconnect", "no",
        "ssid", settings["ssid"],
        "--",
        "connection.permissions", f"user:{_current_user()}",
        "802-11-wireless.mode", "ap",
        "802-11-wireless-security.key-mgmt", "wpa-psk",
        "802-11-wireless-security.psk", settings["password"],
        "ipv4.method", "shared",
        "ipv6.method", "ignore",
    ]
    if settings["band"] in ("bg", "a"):
        args += ["802-11-wireless.band", settings["band"]]
    return args


def _modify_args(uuid: str, device: str, settings: dict[str, str]) -> list[str]:
    band = "" if settings["band"] == "auto" else settings["band"]
    args = ["connection", "modify", "uuid", uuid]
    if device:
        args += ["connection.interface-name", device]
    args += [
        "802-11-wireless.ssid", settings["ssid"],
        "802-11-wireless.band", band,
        "802-11-wireless.channel", "0",
        "802-11-wireless-security.key-mgmt", "wpa-psk",
        "802-11-wireless-security.psk", settings["password"],
        "ipv4.method", "shared",
        "ipv6.method", "ignore",
    ]
    return args


class HotspotState(State):
    """Persistent Wi-Fi hotspot settings + live AP runtime state."""

    def __init__(self, path: Path = FILE):
        self.path = path
        self._seeded = False
        data: dict[str, Any] = {}
        has_file = False
        if not mock.ENABLED:
            try:
                data = json.loads(path.read_text())
                if not isinstance(data, dict):
                    raise ValueError("expected hotspot settings object")
                has_file = True
            except FileNotFoundError:
                pass
            except ValueError as error:
                data = {}
                backup_broken(path)
                print(f"hotspot: {path} unreadable ({error}), moved aside", file=sys.stderr)

        settings = self._clean_settings(data.get("settings") if isinstance(data.get("settings"), dict) else data)
        super().__init__({
            "settings": settings,
            "active": False,
            "busy": False,
            "active_ssid": "",
            "active_band": "auto",
            "device": "wlan0" if mock.ENABLED else "",
            "ip": "",
            "error": "",
        })
        if not mock.ENABLED:
            self._seeded = has_file
            self._probe_nm(import_settings=not has_file)

    @staticmethod
    def _clean_settings(raw: dict[str, Any]) -> dict[str, str]:
        ssid = str(raw.get("ssid") or "").strip()[:32] or _default_ssid()
        password = str(raw.get("password") or "")
        if len(password) < 8 or len(password) > 63:
            password = _default_password()
        band = str(raw.get("band") or "auto")
        if band not in BANDS:
            band = "auto"
        uuid = str(raw.get("uuid") or "").strip()
        return {"ssid": ssid, "password": password, "band": band, "uuid": uuid}

    def _write(self, settings: dict[str, str]) -> None:
        if mock.ENABLED:
            return
        self.path.parent.mkdir(parents=True, exist_ok=True)
        temp = self.path.with_suffix(".tmp")
        fd = os.open(temp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            json.dump(settings, fh, ensure_ascii=False, indent=1)
        os.chmod(temp, 0o600)
        temp.replace(self.path)

    def _update(self, **changes: Any) -> None:
        self.emit({**self.value, **changes})

    def _probe_nm(self, *, import_settings: bool = False, done: Callable[[], Any] | None = None) -> None:
        """Read Wi-Fi device, active AP, and (optionally) existing NM AP profile secrets."""
        if mock.ENABLED:
            if done:
                done()
            return

        def got_devices(rows: list[list[str]]) -> None:
            wifi_dev = next((row[0] for row in rows if row[1] == "wifi"), "")
            capture(
                ["nmcli", "-t", "-f", "UUID,TYPE,ACTIVE", "connection", "show"],
                lambda ok, out, _err: got_conns(wifi_dev, ok, out),
            )

        def got_conns(wifi_dev: str, ok: bool, out: str) -> None:
            uuids = [row[0] for row in table(out) if len(row) >= 2 and row[1] == "802-11-wireless"] if ok else []
            active_uuids = {row[0] for row in table(out) if len(row) >= 3 and row[2] == "yes"} if ok else set()
            if not uuids:
                self._update(device=wifi_dev, active=False, active_ssid="", active_band="auto", ip="")
                if done:
                    done()
                return
            fields = (
                "connection.uuid,connection.id,connection.permissions,802-11-wireless.mode,"
                "802-11-wireless.band,802-11-wireless.ssid,802-11-wireless-security.psk"
            )
            cmd = ["nmcli", *(["-s"] if import_settings else []), "-t", "-f", fields, "connection", "show", *uuids]
            capture(cmd, lambda ok2, out2, _err2: got_details(wifi_dev, active_uuids, ok2, out2))

        def got_details(wifi_dev: str, active_uuids: set[str], ok: bool, out: str) -> None:
            if not ok:
                if done:
                    done()
                return
            aps = [b for b in _parse_nm_blocks(out) if b.get("802-11-wireless.mode") == "ap"]
            owned_aps = [b for b in aps if _is_owned_by_user(b.get("connection.permissions", ""))]
            active_ap = next((b for b in aps if b.get("connection.uuid") in active_uuids), None)
            owned_match = next((b for b in owned_aps if b.get("connection.uuid") == self.value["settings"]["uuid"]), None)
            if owned_match is None:
                owned_match = next((b for b in owned_aps if b.get("connection.id") == DEFAULT_CON_NAME), owned_aps[0] if owned_aps else None)
            import_source = owned_match or active_ap or next((b for b in aps if b.get("connection.id") == "Hotspot"), aps[0] if aps else None)

            settings = dict(self.value["settings"])
            if import_settings and import_source and not self._seeded:
                imported = {
                    "ssid": import_source.get("802-11-wireless.ssid") or settings["ssid"],
                    "password": import_source.get("802-11-wireless-security.psk") or settings["password"],
                    "band": import_source.get("802-11-wireless.band") if import_source.get("802-11-wireless.band") in ("bg", "a") else "auto",
                    "uuid": owned_match.get("connection.uuid", "") if owned_match else "",
                }
                settings = self._clean_settings(imported)
                self._seeded = True
                self._write(settings)
            else:
                # Never bind settings["uuid"] to a system-wide profile that requires polkit auth to edit.
                owned_uuid = owned_match.get("connection.uuid", "") if owned_match else ""
                if settings["uuid"] != owned_uuid:
                    settings["uuid"] = owned_uuid
                    if self._seeded:
                        self._write(settings)

            is_active = active_ap is not None
            band = active_ap.get("802-11-wireless.band", "") if active_ap else ""
            self._update(
                settings=settings,
                device=wifi_dev,
                active=is_active,
                active_ssid=active_ap.get("802-11-wireless.ssid", "") if active_ap else "",
                active_band=band if band in ("bg", "a") else "auto",
                ip=_iface_ip(wifi_dev) if is_active else "",
            )
            if done:
                done()

        read_devices(got_devices)

    def refresh(self) -> None:
        self._probe_nm(import_settings=False)

    def sync_runtime(self, ap_raw: str, devices_raw: str) -> None:
        """Update runtime state from network.sh output without spawning nmcli."""
        if mock.ENABLED and self.value["active"]:
            return
        parsed = parse_ap(ap_raw)
        wifi_dev = next((row[0] for row in table(devices_raw) if len(row) == 4 and row[1] == "wifi"), "")
        is_active = parsed is not None
        settings = dict(self.value["settings"])
        if parsed and parsed["uuid"] and settings["uuid"] != parsed["uuid"]:
            # Only cache uuid here if it already matches an owned connection; _probe_nm owns system-vs-user filtering.
            pass
        self._update(
            settings=settings,
            device=wifi_dev or self.value["device"],
            active=is_active,
            active_ssid=parsed["ssid"] if parsed else "",
            active_band=parsed["band"] if parsed else "auto",
            ip=_iface_ip(wifi_dev) if is_active else "",
        )

    def save_settings(
        self,
        ssid: str,
        password: str,
        band: str,
        done: Callable[[bool, str], None] = lambda *_: None,
    ) -> None:
        clean_ssid = ssid.strip()
        err = validate(clean_ssid, password, band)
        if err:
            self._update(error=err)
            done(False, err)
            return

        new_settings = {**self.value["settings"], "ssid": clean_ssid, "password": password, "band": band}
        self._seeded = True
        self._write(new_settings)

        if mock.ENABLED:
            changes: dict[str, Any] = {"settings": new_settings, "error": ""}
            if self.value["active"]:
                changes["active_ssid"] = clean_ssid
                changes["active_band"] = band
            self._update(**changes)
            done(True, "")
            return

        self._update(settings=new_settings, busy=True, error="")
        was_active = self.value["active"]

        def finish(ok: bool, error: str) -> None:
            msg = error.strip().splitlines()[0] if not ok and error.strip() else ("" if ok else "Couldn't apply settings")
            self._probe_nm(done=lambda: (self._update(busy=False, error=msg), done(ok, msg)))

        def after_find(uuid: str, device: str) -> None:
            if not uuid:
                self._update(busy=False)
                done(True, "")
                return
            updated = {**new_settings, "uuid": uuid}
            self._write(updated)
            self._update(settings=updated)

            def modified(ok: bool, error: str) -> None:
                if not ok:
                    finish(False, error)
                elif was_active:
                    nmcli(["connection", "up", "uuid", uuid], finish)
                else:
                    finish(True, "")

            nmcli(_modify_args(uuid, device, updated), modified)

        self._find_ap_profile(after_find)

    def set_enabled(self, active: bool, done: Callable[[bool, str], None] = lambda *_: None) -> None:
        if mock.ENABLED:
            self._update(
                active=active,
                busy=False,
                error="",
                active_ssid=self.value["settings"]["ssid"] if active else "",
                active_band=self.value["settings"]["band"] if active else "auto",
                ip="10.42.0.1" if active else "",
            )
            done(True, "")
            return

        if active:
            s = self.value["settings"]
            err = validate(s["ssid"], s["password"], s["band"])
            if err:
                self._update(error=err)
                done(False, err)
                return

        self._update(busy=True, error="")

        def finish(ok: bool, error: str) -> None:
            msg = error.strip().splitlines()[0] if not ok and error.strip() else ("" if ok else "Hotspot failed")
            self._probe_nm(done=lambda: (self._update(busy=False, error=msg), done(ok, msg)))

        if not active:
            def down_active(ok: bool, out: str, _err: str) -> None:
                if not ok:
                    finish(False, "Couldn't read active connections")
                    return
                active_wifi = [row[0] for row in table(out) if len(row) >= 2 and row[1] == "802-11-wireless"]
                if not active_wifi:
                    finish(True, "")
                    return
                capture(
                    ["nmcli", "-t", "-f", "connection.uuid,802-11-wireless.mode", "connection", "show", *active_wifi],
                    lambda ok2, out2, _e2: drop_aps(
                        [b["connection.uuid"] for b in _parse_nm_blocks(out2) if b.get("802-11-wireless.mode") == "ap" and b.get("connection.uuid")]
                        if ok2 else []
                    ),
                )

            def drop_aps(uuids: list[str]) -> None:
                target = uuids or ([self.value["settings"]["uuid"]] if self.value["settings"]["uuid"] else [])
                if not target:
                    finish(True, "")
                    return
                nmcli(["connection", "down", *(arg for u in target for arg in ("uuid", u))], finish)

            capture(["nmcli", "-t", "-f", "UUID,TYPE", "connection", "show", "--active"], down_active)
            return

        def start_on_device(uuid: str, device: str) -> None:
            if not device:
                finish(False, "No Wi-Fi adapter")
                return
            s = self.value["settings"]
            def modified(ok: bool, error: str) -> None:
                if not ok:
                    finish(False, error)
                elif was_active:
                    nmcli(["connection", "up", "uuid", uuid], finish)
                else:
                    finish(True, "")

            def start_personal() -> None:
                if uuid:
                    updated = {**s, "uuid": uuid}
                    self._seeded = True
                    self._write(updated)
                    self._update(settings=updated)
                    nmcli(_modify_args(uuid, device, updated), modified)
                else:
                    def added(ok: bool, out: str, error: str) -> None:
                        if not ok:
                            finish(False, error)
                            return
                        m = re.search(r"\(([0-9a-fA-F-]{36})\)", out)
                        if m:
                            updated = {**s, "uuid": m.group(1)}
                            self._seeded = True
                            self._write(updated)
                            self._update(settings=updated)
                            nmcli(["connection", "up", "uuid", m.group(1)], finish)
                        else:
                            nmcli(["connection", "up", "id", DEFAULT_CON_NAME], finish)

                    capture(["nmcli", *_add_args(device, s)], added)

            # Drop any foreign active AP first, then start our personal AP profile.
            def on_active(ok: bool, out: str, _err: str) -> None:
                active_wifi = [row[0] for row in table(out) if len(row) >= 2 and row[1] == "802-11-wireless"] if ok else []
                foreign = [u for u in active_wifi if u != uuid] if uuid else active_wifi
                if not foreign:
                    start_personal()
                    return
                capture(
                    ["nmcli", "-t", "-f", "connection.uuid,802-11-wireless.mode", "connection", "show", *foreign],
                    lambda ok2, out2, _e2: drop_then_start(
                        [b["connection.uuid"] for b in _parse_nm_blocks(out2) if b.get("802-11-wireless.mode") == "ap" and b.get("connection.uuid")]
                        if ok2 else []
                    ),
                )

            def drop_then_start(foreign_aps: list[str]) -> None:
                if not foreign_aps:
                    start_personal()
                else:
                    nmcli(["connection", "down", *(arg for u in foreign_aps for arg in ("uuid", u))], lambda _ok, _err: start_personal())

            was_active = True
            capture(["nmcli", "-t", "-f", "UUID,TYPE", "connection", "show", "--active"], on_active)

        def ensure_radio(radio_ok: bool, radio_out: str, radio_err: str) -> None:
            if radio_ok and radio_out.strip() == "disabled":
                nmcli(["radio", "wifi", "on"], lambda ok, err: self._find_ap_profile(start_on_device) if ok else finish(False, err or "Wi-Fi blocked"))
            elif not radio_ok:
                finish(False, radio_err or "Wi-Fi unavailable")
            else:
                self._find_ap_profile(start_on_device)

        capture(["nmcli", "-t", "-f", "WIFI", "radio"], ensure_radio)

    def _find_ap_profile(self, done: Callable[[str, str], None]) -> None:
        def got_devices(rows: list[list[str]]) -> None:
            wifi_dev = next((row[0] for row in rows if row[1] == "wifi"), "")
            capture(
                ["nmcli", "-t", "-f", "UUID,TYPE", "connection", "show"],
                lambda ok, out, _err: got_conns(wifi_dev, ok, out),
            )

        def got_conns(wifi_dev: str, ok: bool, out: str) -> None:
            uuids = [row[0] for row in table(out) if len(row) >= 2 and row[1] == "802-11-wireless"] if ok else []
            if not uuids:
                done("", wifi_dev)
                return
            capture(
                ["nmcli", "-t", "-f", "connection.uuid,connection.id,connection.permissions,802-11-wireless.mode", "connection", "show", *uuids],
                lambda ok2, out2, _err2: picked(wifi_dev, ok2, out2),
            )

        def picked(wifi_dev: str, ok: bool, out: str) -> None:
            if not ok:
                done("", wifi_dev)
                return
            aps = [
                b for b in _parse_nm_blocks(out)
                if b.get("802-11-wireless.mode") == "ap" and _is_owned_by_user(b.get("connection.permissions", ""))
            ]
            saved_uuid = self.value["settings"]["uuid"]
            match = next((b for b in aps if b.get("connection.uuid") == saved_uuid), None)
            if match is None:
                match = next((b for b in aps if b.get("connection.id") == DEFAULT_CON_NAME), aps[0] if aps else None)
            done(match.get("connection.uuid", "") if match else "", wifi_dev)

        read_devices(got_devices)


def check() -> None:
    from tempfile import TemporaryDirectory
    from unittest.mock import patch

    assert validate("MyAP", "secret12", "auto") == ""
    assert validate("  ", "secret12", "auto") == "Enter a network name"
    assert validate("a" * 33, "secret12", "auto") != ""
    assert validate("MyAP", "short", "auto") != ""
    assert validate("MyAP", "secret12", "6ghz") != ""
    assert parse_ap("uuid-1:bg:My:AP\n") == {"uuid": "uuid-1", "band": "bg", "ssid": "My:AP"}
    assert parse_ap("") is None
    assert band_label("a") == "5 GHz" and band_label("bg") == "2.4 GHz" and band_label("auto") == "Auto"
    assert _is_owned_by_user(f"user:{_current_user()}:") and not _is_owned_by_user("")
    add_cmd = _add_args("wlan0", {"ssid": "MyAP", "password": "secret12", "band": "a", "uuid": ""})
    assert "connection.permissions" in add_cmd and f"user:{_current_user()}" in add_cmd and "802-11-wireless.band" in add_cmd

    blocks = _parse_nm_blocks(
        "connection.uuid:u1\n802-11-wireless.mode:ap\n802-11-wireless.band:\n802-11-wireless.ssid:My\\:Net\n"
        "connection.uuid:u2\n802-11-wireless.mode:infrastructure\n802-11-wireless.ssid:Home\n"
    )
    assert blocks[0]["802-11-wireless.ssid"] == "My:Net" and blocks[1]["802-11-wireless.mode"] == "infrastructure"

    with TemporaryDirectory() as directory, patch("services.hotspot.capture"), patch("services.hotspot.read_devices"):
        path = Path(directory) / "hotspot.json"
        path.write_text("[]")
        store = HotspotState(path)
        assert path.with_suffix(".broken.json").read_text() == "[]"
        calls: list[list[str]] = []
        with patch("services.hotspot.nmcli", side_effect=lambda args, cb: (calls.append(args), cb(True, ""))), patch.object(
            store, "_find_ap_profile", side_effect=lambda cb: cb("u1", "wlan0")
        ):
            store.save_settings("DeskAP", "pass1234", "a")
            assert path.exists() and (path.stat().st_mode & 0o777) == 0o600
            assert calls and "802-11-wireless.band" in calls[-1]
        reloaded = HotspotState(path)
        assert reloaded.value["settings"]["ssid"] == "DeskAP" and reloaded.value["settings"]["band"] == "a"
        reloaded.sync_runtime("u1:a:DeskAP\n", "wlan0:wifi:connected:Hotspot\n")
        assert reloaded.value["active"] and reloaded.value["active_ssid"] == "DeskAP"
