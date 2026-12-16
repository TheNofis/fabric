"""In-process polling sources: clock, CPU/RAM/temperature, network, backlight, battery, keyboard."""

from __future__ import annotations

import fcntl
import os
import socket
import struct
import time
from datetime import datetime
from pathlib import Path
from typing import Any

import gi

gi.require_version("GUdev", "1.0")
from gi.repository import GLib, GUdev

from services.state import PollingState, State
from services import hyprland, mock
from services.proc import capture, run


class ClockState(PollingState):
    # Every consumer shows minutes at most, so the value (and callbacks) change once per minute.
    def read(self) -> datetime:
        return mock.NOW if mock.ENABLED else datetime.now().replace(second=0, microsecond=0)


def busy(now: tuple[int, int], before: tuple[int, int]) -> float:
    """Busy percent between two (total, idle) jiffy samples of a /proc/stat cpu line."""
    total = now[0] - before[0]
    return 100 * (total - (now[1] - before[1])) / total if total else 0.0


def cpu_model(cpuinfo: str) -> str:
    """'Intel(R) Core(TM) i5-7300HQ CPU @ 2.50GHz' -> 'Intel Core i5-7300HQ'."""
    name = next((line.split(":", 1)[1] for line in cpuinfo.splitlines() if line.startswith("model name")), "")
    name = name.split("@")[0]
    for noise in ("(R)", "(TM)", " CPU", " Processor"):
        name = name.replace(noise, "")
    return " ".join(name.split())


class SystemState(PollingState):
    """CPU (total and per core), memory, swap, temperatures and root disk; the bar shows a few
    keys, the system monitor panel all of them."""

    def __init__(self):
        self.viewers = 0  # open sysmon panels: frequencies, load and disk are read only for them
        self.previous_cpu: list[tuple[int, int]] | None = None
        self.sensors, self.average = self.find_sensors()
        self.disk_sensor = next(self.hwmon_inputs("nvme"), None)
        self.frequencies = sorted(Path("/sys/devices/system/cpu").glob("cpu[0-9]*/cpufreq/scaling_cur_freq"))
        super().__init__({"cpu": 0.0, "cores": [], "used": 0.0, "total": 0.0, "swap_used": 0.0, "swap_total": 0.0, "temp": 0.0,
                          "freq": 0.0, "load": 0.0, "disk_used": 0.0, "disk_total": 0.0, "disk_temp": 0.0})

    @staticmethod
    def cpu() -> list[tuple[int, int]]:
        """(total, idle) jiffies of the aggregate line, then of every core."""
        times = []
        for line in Path("/proc/stat").read_text().splitlines():
            if not line.startswith("cpu"):
                break
            values = [int(value) for value in line.split()[1:]]
            times.append((sum(values), values[3] + (values[4] if len(values) > 4 else 0)))
        return times

    @staticmethod
    def memory() -> dict[str, int]:
        return {
            key.rstrip(":"): int(value) * 1024
            for key, value, *_ in (line.split() for line in Path("/proc/meminfo").read_text().splitlines() if line.strip())
        }

    @staticmethod
    def hwmon_inputs(name: str):
        for value_file in sorted(Path("/sys/class/hwmon").glob("hwmon*/temp1_input")):
            try:
                if (value_file.parent / "name").read_text().strip() == name:
                    yield value_file
            except OSError:
                pass

    @staticmethod
    def find_sensors() -> tuple[list[Path], bool]:
        """CPU die sensors (averaged) if the driver labels them, else every sensor (hottest wins)."""
        preferred: list[Path] = []
        fallback: list[Path] = []
        for value_file in Path("/sys/class/hwmon").glob("hwmon*/temp*_input"):
            label_file = value_file.with_name(value_file.name.replace("_input", "_label"))
            try:
                label = label_file.read_text().strip().lower()
            except OSError:
                label = ""
            # Intel coretemp: "Package id 0"; AMD k10temp: "Tccd1".. per die (Tctl runs ~8° hotter, a fan-control value)
            (preferred if "package" in label or label.startswith("tccd") else fallback).append(value_file)
        return (preferred, True) if preferred else (fallback, False)

    @staticmethod
    def read_number(path: Path) -> float | None:
        try:
            return float(path.read_text())
        except (OSError, ValueError):
            return None

    def temperature(self) -> float:
        values = [value / 1000 for value in map(self.read_number, self.sensors) if value is not None]
        if self.average and values:
            return sum(values) / len(values)
        return max(values, default=0.0)

    def details(self) -> dict[str, Any]:
        if mock.ENABLED:
            return {k: mock.system()[k] for k in ("freq", "load", "disk_used", "disk_total", "disk_temp")}
        frequencies = [value for value in map(self.read_number, self.frequencies) if value is not None]
        disk = os.statvfs("/")
        disk_temp = self.read_number(self.disk_sensor) if self.disk_sensor else None
        return {
            "freq": sum(frequencies) / len(frequencies) / 1e6 if frequencies else 0.0,  # kHz -> GHz
            "load": float(Path("/proc/loadavg").read_text().split()[0]),
            "disk_used": (disk.f_blocks - disk.f_bfree) * disk.f_frsize,
            "disk_total": disk.f_blocks * disk.f_frsize,
            "disk_temp": (disk_temp or 0) / 1000,
        }

    def refresh_details(self) -> None:
        self.emit({**self.value, **self.details()})

    def read(self) -> dict[str, Any]:
        if mock.ENABLED:
            return mock.system()
        times = self.cpu()
        before = self.previous_cpu if self.previous_cpu and len(self.previous_cpu) == len(times) else times
        self.previous_cpu = times
        loads = [busy(now, old) for now, old in zip(times, before, strict=True)]
        memory = self.memory()
        value = {
            **self.value,
            "cpu": loads[0],
            "cores": loads[1:],
            "used": memory["MemTotal"] - memory.get("MemAvailable", memory["MemFree"]),
            "total": memory["MemTotal"],
            "swap_used": memory.get("SwapTotal", 0) - memory.get("SwapFree", 0),
            "swap_total": memory.get("SwapTotal", 0),
            "temp": self.temperature(),
        }
        if self.viewers:
            value.update(self.details())
        return value


def human_bytes(value: float) -> str:
    units = "BKMG"
    index = 0
    while value >= 1000 and index < len(units) - 1:
        value /= 1024
        index += 1
    return f"{value:.1f}{units[index]}" if index and value < 10 else f"{int(value)}{units[index]}"


def default_interface(route_table: str) -> str:
    """Interface of the lowest-metric default route in /proc/net/route format."""
    best: tuple[int, str] | None = None
    for line in route_table.splitlines()[1:]:
        fields = line.split()
        if len(fields) > 6 and fields[1] == "00000000" and int(fields[3], 16) & 1:
            candidate = (int(fields[6]), fields[0])
            best = min(best, candidate) if best else candidate
    return best[1] if best else ""


HOTSPOT = "172.20.10."  # every iPhone hotspot hands out 172.20.10.0/28, over Wi-Fi, Bluetooth or USB


def link_kind(iface: str) -> str:
    """"Wi-Fi", "Bluetooth" (PAN), "Ethernet" (a USB tether too) or "" offline, by interface name."""
    return "" if not iface else "Wi-Fi" if iface.startswith("w") else "Bluetooth" if iface.startswith("bnep") else "Ethernet"


class NetworkState(PollingState):
    """Default-route interface, IPv4 and per-second traffic, read in-process.
    kind: link_kind; hotspot: the route goes through an iPhone's Personal Hotspot."""

    SIOCGIFADDR = 0x8915

    def __init__(self):
        self.counters: tuple[str, int, int] | None = None
        self.viewers = 0
        self.socket = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        super().__init__({"iface": "", "kind": "", "hotspot": False, "ip": "offline", "down": "", "up": ""})

    def address(self, iface: str) -> str:
        try:
            request = struct.pack("256s", iface[:15].encode())
            return socket.inet_ntoa(fcntl.ioctl(self.socket.fileno(), self.SIOCGIFADDR, request)[20:24])
        except OSError:
            return ""

    def read(self) -> dict[str, Any]:
        if mock.ENABLED:
            return mock.network()
        try:
            iface = default_interface(Path("/proc/net/route").read_text())
        except (OSError, ValueError):
            iface = ""
        if not iface:
            self.counters = None
            return {"iface": "", "kind": "", "hotspot": False, "ip": "offline", "down": "", "up": ""}
        down = up = ""
        if self.viewers > 0:
            try:
                stats = Path("/sys/class/net", iface, "statistics")
                rx = int((stats / "rx_bytes").read_text())
                tx = int((stats / "tx_bytes").read_text())
                # a new interface resets the baseline, otherwise the delta is garbage
                _, rx0, tx0 = self.counters if self.counters and self.counters[0] == iface else (iface, rx, tx)
                self.counters = (iface, rx, tx)
                down = human_bytes(max(rx - rx0, 0))
                up = human_bytes(max(tx - tx0, 0))
            except (OSError, ValueError):
                self.counters = None
        else:
            self.counters = None
        ip = self.address(iface)
        return {
            "iface": iface,
            "kind": link_kind(iface),
            "hotspot": ip.startswith(HOTSPOT),
            "ip": ip,
            "down": down,
            "up": up,
        }


class BacklightState(PollingState):
    """Screen brightness in percent, None when nothing can dim the screen.
    A laptop panel goes through elogind's SetBrightness, so no video group or root is needed;
    without one, a desktop monitor goes through DDC/CI (ddcutil, needs i2c-dev and DDC/CI on in its menu)."""

    def __init__(self):
        self.device = Path("/mock/backlight") if mock.ENABLED else next(Path("/sys/class/backlight").glob("*"), None)
        try:
            self.max = 100 if mock.ENABLED else int((self.device / "max_brightness").read_text()) if self.device else 0
        except (OSError, ValueError):
            self.max = 0
        if self.device and self.max <= 0:
            self.device = None
        self.hold = 0.0
        self.ddc_busy = False
        self.ddc_wanted: int | None = None
        self.ddc_max = 100
        super().__init__(poll=bool(self.device))
        if not mock.ENABLED and not self.device:
            self.ddc(["getvcp", "10", "--brief"], self.ddc_read)

    def tick(self) -> bool:
        # busctl is async: right after set() sysfs still has the old value and would yank the slider back
        if time.monotonic() >= self.hold:
            super().tick()
        return True

    def read(self) -> int | None:
        if mock.ENABLED:
            return self.value if self.value is not None else 72
        if not self.device:
            # ponytail: DDC is read once at startup (each read is ~0.4s on the i2c bus);
            # a change from the monitor's own buttons shows up after a restart
            return self.value
        try:
            return round(int((self.device / "brightness").read_text()) * 100 / self.max)
        except (OSError, ValueError, ZeroDivisionError):
            return self.value

    def set(self, percent: int) -> None:
        if mock.ENABLED:
            self.emit(max(1, min(percent, 100)))
            return
        if not self.device:
            if self.value is None:
                return  # no DDC/CI monitor
            self.ddc_wanted = max(1, min(percent, 100))
            self.emit(self.ddc_wanted)
            self.ddc_flush()
            return
        raw = max(1, round(min(percent, 100) * self.max / 100))  # never 0: a black screen is hard to undo
        run("busctl", "call", "org.freedesktop.login1", "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session", "SetBrightness", "ssu", "backlight", self.device.name, str(raw))
        self.hold = time.monotonic() + 1
        self.emit(round(raw * 100 / self.max))

    def ddc_flush(self) -> None:
        """One setvcp at a time: a slider drag sends only the latest value once the bus is free."""
        if self.ddc_busy or self.ddc_wanted is None:
            return
        value, self.ddc_wanted = self.ddc_wanted, None
        self.ddc(["setvcp", "10", str(round(value * self.ddc_max / 100)), "--noverify"], lambda _out: self.ddc_flush())

    def ddc(self, args: list[str], done) -> None:
        self.ddc_busy = True

        def finish(ok: bool, out: str, _error: str) -> None:  # not ok: ddcutil failed or isn't installed
            self.ddc_busy = False
            done(out if ok else "")

        capture(["ddcutil", *args], finish)

    def ddc_read(self, out: str) -> None:
        # --brief: "VCP 10 C 70 100"
        parts = out.split()
        if len(parts) == 5 and parts[2] == "C":
            self.ddc_max = max(1, int(parts[4]))
            self.emit(round(int(parts[3]) * 100 / self.ddc_max))
        self.ddc_flush()


def battery(values: dict[str, str]) -> dict[str, Any]:
    """A power_supply battery's sysfs files -> percent, status and minutes to empty/full (None when
    the rate is unknown). Drivers report charge_*/current_now (µAh, µA) or energy_*/power_now (µWh, µW)."""
    kind = "charge" if "charge_now" in values else "energy"
    now, full = int(values.get(f"{kind}_now", 0)), int(values.get(f"{kind}_full", 0))
    rate = abs(int(values.get("current_now" if kind == "charge" else "power_now", 0)))
    status = values.get("status", "Unknown")
    left = full - now if status == "Charging" else now
    eta = round(left * 60 / rate) if rate and status in ("Charging", "Discharging") else None
    return {"pct": int(values.get("capacity", 0)), "status": status, "eta": eta}


class BatteryState(PollingState):
    """The laptop battery and the charger, None without a battery (desktops).

    The kernel announces plugging, unplugging and status changes as power_supply uevents: GUdev
    hears them on its netlink socket and the state re-reads at once. Not every battery announces
    each percent, so a slow read catches the charge level in between.
    """

    interval = 30
    FILES = ("capacity", "status", "charge_now", "charge_full", "current_now", "energy_now", "energy_full", "power_now")

    def __init__(self):
        supplies: dict[Path, str] = {}
        for path in Path("/sys/class/power_supply").glob("*"):
            try:
                supplies[path] = (path / "type").read_text().strip()
            except OSError:
                pass
        self.device = next((path for path, kind in supplies.items() if kind == "Battery"), None)
        self.mains = next((path for path, kind in supplies.items() if kind == "Mains"), None)
        super().__init__()
        if self.device and not mock.ENABLED:
            self.udev = GUdev.Client(subsystems=["power_supply"])  # kept: the socket lives as long as the client
            self.udev.connect("uevent", lambda *_: self.tick())

    def read(self) -> dict[str, Any] | None:
        if mock.ENABLED:
            return mock.battery()
        if not self.device:
            return None
        values = {}
        for name in self.FILES:
            try:
                values[name] = (self.device / name).read_text().strip()
            except OSError:
                pass  # each driver has only one of the charge/energy families
        value = battery(values)
        try:
            value["plugged"] = (self.mains / "online").read_text().strip() == "1"
        except (OSError, TypeError):  # no charger device: the battery's own status tells
            value["plugged"] = value["status"] != "Discharging"
        return value


def keyboard_layout(keyboard: dict[str, Any], layouts: tuple[str, ...]) -> str:
    """Short layout name of a Hyprland keyboard: kb_layout "us,ru" indexed by the active layout."""
    names = [name.strip() for name in str(keyboard.get("layout", "")).split(",") if name.strip()] or list(layouts)
    index = keyboard.get("active_layout_index")
    if not isinstance(index, int):  # older Hyprland: only the XKB description ("English (US)", "Russian")
        keymap = str(keyboard.get("active_keymap", "")).lower()
        index = next((i for i, name in enumerate(names) if keymap.startswith({"us": "english", "ru": "russian"}.get(name, name))), 0)
    return names[index] if 0 <= index < len(names) else str(index + 1)


class KeyboardState(State):
    """The main keyboard's layout (Hyprland IPC, on activelayout events) and Caps Lock."""

    LAYOUTS = ("us", "ru")  # kb_layout order
    CAPS_POLL = 250  # ms; calibration knob: how soon the bar and the password fields see Caps Lock

    def __init__(self):
        super().__init__({"layout": self.LAYOUTS[0], "caps": False})
        self.caps_leds: list[Path] = []
        self._timer_kind = ""
        if mock.ENABLED:
            return
        # Hyprland sends no event for Caps Lock. It mirrors the lock onto every keyboard's LED, so the LED's
        # sysfs file is read a few times a second (a few bytes, no IPC); without LEDs, IPC once a second.
        self.caps_leds = self._find_leds()
        hyprland.Events.subscribe(self._on_event)
        self._start_caps_poll()

    @staticmethod
    def _find_leds() -> list[Path]:
        return [led / "brightness" for led in sorted(Path("/sys/class/leds").glob("*::capslock"))]

    def _start_caps_poll(self) -> None:
        if self.caps_leds and self._timer_kind != "caps":
            self._timer_kind = "caps"
            GLib.timeout_add(self.CAPS_POLL, self.poll_caps)
        elif not self.caps_leds and self._timer_kind != "poll":
            self._timer_kind = "poll"
            GLib.timeout_add_seconds(1, self.poll)

    def _on_event(self, event: str, _: str) -> None:
        if event == "reconnect":
            self.caps_leds = self._find_leds()
            if self._timer_kind:
                self._start_caps_poll()
        if event in ("activelayout", "reconnect"):
            self.poll()

    def poll(self) -> bool:
        if (value := self.read()) != self.value:
            self.emit(value)
        if self.caps_leds:
            return False
        return True

    def poll_caps(self) -> bool:
        if not self.caps_leds:
            self._timer_kind = ""
            self._start_caps_poll()
            return False
        caps, missing = False, False
        for led in self.caps_leds:
            try:
                caps = caps or led.read_bytes().strip() not in (b"", b"0")
            except OSError:  # keyboard unplugged: refresh the LED list
                missing = True
        if missing:
            self.caps_leds = self._find_leds()
            if not self.caps_leds:
                self._timer_kind = ""
                self._start_caps_poll()
                return False
        if caps != self.value["caps"]:
            self.emit({**self.value, "caps": caps})
        return True

    def read(self) -> dict[str, Any]:
        keyboards = (hyprland.query("devices") or {}).get("keyboards", [])
        main = next((k for k in keyboards if k.get("main")), keyboards[0] if keyboards else None)
        if main is None:
            return self.value
        return {"layout": keyboard_layout(main, self.LAYOUTS), "caps": bool(main.get("capsLock"))}


def check() -> None:
    routes = (
        "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n"
        "wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\n"
        "eth0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\n"
        "docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\n"
    )
    assert default_interface(routes) == "eth0"
    assert default_interface(routes.splitlines()[0]) == ""
    assert [link_kind(iface) for iface in ("", "wlan0", "bnep0", "enp0s20f0u1")] == ["", "Wi-Fi", "Bluetooth", "Ethernet"]
    assert battery({"capacity": "40", "status": "Discharging", "charge_now": "1000000", "charge_full": "2000000", "current_now": "500000"}) == {"pct": 40, "status": "Discharging", "eta": 120}
    assert battery({"capacity": "90", "status": "Charging", "energy_now": "45", "energy_full": "50", "power_now": "-10"})["eta"] == 30
    assert battery({"capacity": "100", "status": "Full", "charge_now": "1", "charge_full": "1", "current_now": "0"})["eta"] is None
    assert busy((200, 50), (100, 25)) == 75.0 and busy((100, 25), (100, 25)) == 0.0
    assert cpu_model("processor\t: 0\nmodel name\t: Intel(R) Core(TM) i5-7300HQ CPU @ 2.50GHz\n") == "Intel Core i5-7300HQ"
    assert cpu_model("model name\t: AMD Ryzen 7 5800X 8-Core Processor\n") == "AMD Ryzen 7 5800X 8-Core" and cpu_model("") == ""
    assert [human_bytes(v) for v in (0, 999, 1000, 5 * 1024, 20 * 1024, 3 * 1024**3)] == ["0B", "999B", "1.0K", "5.0K", "20K", "3.0G"]
    assert keyboard_layout({"layout": "us,ru", "active_layout_index": 1}, ("us", "ru")) == "ru"
    assert keyboard_layout({"layout": "us,ru", "active_keymap": "Russian"}, ("us", "ru")) == "ru"
    assert keyboard_layout({"layout": "us,ru", "active_keymap": "English (US)"}, ("us", "ru")) == "us"

    from unittest.mock import patch
    with patch.object(mock, "ENABLED", False), \
            patch.object(hyprland.Events, "subscribe", side_effect=lambda cb: cb("reconnect", "")), \
            patch.object(hyprland, "query", return_value={"keyboards": [{"main": True, "layout": "us,ru", "active_layout_index": 1, "capsLock": True}]}), \
            patch.object(GLib, "timeout_add", return_value=1), \
            patch.object(GLib, "timeout_add_seconds", return_value=1):
        kb = KeyboardState()
        assert kb.value == {"layout": "ru", "caps": True}
