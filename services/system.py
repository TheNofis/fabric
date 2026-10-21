"""In-process polling sources: clock, CPU/RAM/temperature, network, backlight, battery, keyboard."""

from __future__ import annotations

import ctypes
import ctypes.util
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
from shared.widgets import capture, run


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
            for key, value, *_ in (line.split() for line in Path("/proc/meminfo").read_text().splitlines())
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

    def read(self) -> dict[str, Any]:
        if mock.ENABLED:
            return mock.system()
        times = self.cpu()
        before = self.previous_cpu if self.previous_cpu and len(self.previous_cpu) == len(times) else times
        self.previous_cpu = times
        loads = [busy(now, old) for now, old in zip(times, before)]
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
            frequencies = [value for value in map(self.read_number, self.frequencies) if value is not None]
            disk = os.statvfs("/")
            disk_temp = self.read_number(self.disk_sensor) if self.disk_sensor else None
            value.update(
                freq=sum(frequencies) / len(frequencies) / 1e6 if frequencies else 0.0,  # kHz -> GHz
                load=float(Path("/proc/loadavg").read_text().split()[0]),
                disk_used=(disk.f_blocks - disk.f_bfree) * disk.f_frsize,
                disk_total=disk.f_blocks * disk.f_frsize,
                disk_temp=(disk_temp or 0) / 1000,
            )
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
        self.socket = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        super().__init__({"iface": "", "kind": "", "hotspot": False, "ip": "offline", "down": "", "up": ""})

    def address(self, iface: str) -> str:
        try:
            request = struct.pack("256s", iface[:15].encode())
            return socket.inet_ntoa(fcntl.ioctl(self.socket.fileno(), self.SIOCGIFADDR, request)[20:24])
        except OSError:
            return ""

    def read(self) -> dict[str, str]:
        if mock.ENABLED:
            return mock.network()
        try:
            iface = default_interface(Path("/proc/net/route").read_text())
            stats = Path("/sys/class/net", iface, "statistics") if iface else None
            rx = int((stats / "rx_bytes").read_text()) if stats else 0
            tx = int((stats / "tx_bytes").read_text()) if stats else 0
        except (OSError, ValueError):
            iface, rx, tx = "", 0, 0
        if not iface:
            self.counters = None
            return {"iface": "", "kind": "", "hotspot": False, "ip": "offline", "down": "", "up": ""}
        # a new interface resets the baseline, otherwise the delta is garbage
        _, rx0, tx0 = self.counters if self.counters and self.counters[0] == iface else (iface, rx, tx)
        self.counters = (iface, rx, tx)
        ip = self.address(iface)
        return {
            "iface": iface,
            "kind": link_kind(iface),
            "hotspot": ip.startswith(HOTSPOT),
            "ip": ip,
            "down": human_bytes(max(rx - rx0, 0)),
            "up": human_bytes(max(tx - tx0, 0)),
        }


class BacklightState(PollingState):
    """Screen brightness in percent, None when nothing can dim the screen.
    A laptop panel goes through elogind's SetBrightness, so no video group or root is needed;
    without one, a desktop monitor goes through DDC/CI (ddcutil, needs i2c-dev and DDC/CI on in its menu)."""

    def __init__(self):
        self.device = Path("/mock/backlight") if mock.ENABLED else next(Path("/sys/class/backlight").glob("*"), None)
        self.max = 100 if mock.ENABLED else int((self.device / "max_brightness").read_text()) if self.device else 0
        self.hold = 0.0
        self.ddc_busy = False
        self.ddc_wanted: int | None = None
        self.ddc_max = 100
        super().__init__()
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
        return round(int((self.device / "brightness").read_text()) * 100 / self.max)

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


class XkbStateRec(ctypes.Structure):
    _fields_ = [
        ("group", ctypes.c_ubyte),
        ("locked_group", ctypes.c_ubyte),
        ("base_group", ctypes.c_ushort),
        ("latched_group", ctypes.c_ushort),
        ("mods", ctypes.c_ubyte),
        ("base_mods", ctypes.c_ubyte),
        ("latched_mods", ctypes.c_ubyte),
        ("locked_mods", ctypes.c_ubyte),
        ("compat_state", ctypes.c_ubyte),
        ("grab_mods", ctypes.c_ubyte),
        ("compat_grab_mods", ctypes.c_ubyte),
        ("lookup_mods", ctypes.c_ubyte),
        ("compat_lookup_mods", ctypes.c_ubyte),
        ("ptr_buttons", ctypes.c_ushort),
    ]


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
        supplies = {path: (path / "type").read_text().strip() for path in Path("/sys/class/power_supply").glob("*")}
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
    """XKB layout group and caps lock, pushed by XkbStateNotify events on a private X connection.
    Under Hyprland: the main keyboard from IPC, on activelayout events."""

    LAYOUTS = ("us", "ru")  # index = xkb group
    XKB_USE_CORE_KBD = 0x100
    XKB_STATE_NOTIFY = 2
    XKB_STATE_DETAILS = (1 << 4) | (1 << 3)  # XkbGroupStateMask | XkbModifierLockMask
    LOCK_MASK = 1 << 1

    def __init__(self):
        if mock.ENABLED:
            State.__init__(self, {"layout": "us", "caps": False})
            return
        if hyprland.ACTIVE:
            State.__init__(self, {"layout": self.LAYOUTS[0], "caps": False})
            hyprland.Events.subscribe(lambda event, _: event in ("activelayout", "reconnect") and self.poll())
            # Hyprland sends no event for Caps Lock. It mirrors the lock onto every keyboard's LED, so the LED's
            # sysfs file is read 10x a second (a few bytes, no IPC); without LEDs, IPC once a second.
            self.caps_leds = sorted(Path("/sys/class/leds").glob("*::capslock"))
            GLib.timeout_add(100, self.poll_caps) if self.caps_leds else GLib.timeout_add_seconds(1, self.poll)
            return
        xlib = self.xlib = ctypes.CDLL(ctypes.util.find_library("X11"))
        xlib.XOpenDisplay.restype = ctypes.c_void_p
        xlib.XkbGetState.argtypes = (ctypes.c_void_p, ctypes.c_uint, ctypes.POINTER(XkbStateRec))
        xlib.XkbSelectEventDetails.argtypes = (ctypes.c_void_p, ctypes.c_uint, ctypes.c_uint, ctypes.c_ulong, ctypes.c_ulong)
        xlib.XNextEvent.argtypes = (ctypes.c_void_p, ctypes.c_void_p)
        xlib.XPending.argtypes = xlib.XFlush.argtypes = xlib.XConnectionNumber.argtypes = (ctypes.c_void_p,)
        self.display = xlib.XOpenDisplay(None)
        if not self.display:
            raise RuntimeError("Cannot open X display for keyboard state")
        self.state = XkbStateRec()
        self.event = ctypes.create_string_buffer(192)  # sizeof(XEvent)
        super().__init__({"layout": self.LAYOUTS[0], "caps": False})
        xlib.XkbSelectEventDetails(self.display, self.XKB_USE_CORE_KBD, self.XKB_STATE_NOTIFY, self.XKB_STATE_DETAILS, self.XKB_STATE_DETAILS)
        xlib.XFlush(self.display)
        self.emit(self.read())
        GLib.io_add_watch(xlib.XConnectionNumber(self.display), GLib.PRIORITY_DEFAULT, GLib.IOCondition.IN, self.on_events)

    def poll(self) -> bool:
        if (value := self.read_hyprland()) != self.value:
            self.emit(value)
        return True

    def poll_caps(self) -> bool:
        caps = False
        for led in self.caps_leds:
            try:
                caps = caps or led.joinpath("brightness").read_bytes().strip() not in (b"", b"0")
            except OSError:  # keyboard unplugged: its LED is gone
                pass
        if caps != self.value["caps"]:
            self.emit({**self.value, "caps": caps})
        return True

    def read_hyprland(self) -> dict[str, Any]:
        keyboards = (hyprland.query("devices") or {}).get("keyboards", [])
        main = next((k for k in keyboards if k.get("main")), keyboards[0] if keyboards else None)
        if main is None:
            return self.value
        return {"layout": keyboard_layout(main, self.LAYOUTS), "caps": bool(main.get("capsLock"))}

    def on_events(self, *_: Any) -> bool:
        # the event only says "changed": drain the queue, then read the state once
        while self.xlib.XPending(self.display):
            while self.xlib.XPending(self.display):
                self.xlib.XNextEvent(self.display, self.event)
            self.emit(self.read())
        return True

    def read(self) -> dict[str, Any]:
        if self.xlib.XkbGetState(self.display, self.XKB_USE_CORE_KBD, ctypes.byref(self.state)) != 0:
            return self.value
        group = self.state.group
        return {
            "layout": self.LAYOUTS[group] if group < len(self.LAYOUTS) else str(group + 1),
            "caps": bool(self.state.locked_mods & self.LOCK_MASK),
        }
