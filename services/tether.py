"""iPhone messages through tetherd's JSON socket: threads, a thread's messages, contacts, replies.
Plus the phone's Bluetooth link as BlueZ sees it: tetherd lets go when switched off, but the iPhone's
audio (A2DP) is BlueZ's own connection and keeps streaming until the device itself disconnects.

Requests are one JSON line per connection, answered with one line. A long-lived `subscribe`
connection streams events (new and read messages, link changes); any message event refetches
the threads and tells the open conversation to reload. Socket work runs on worker threads and
hands results back on the GTK loop, so the panel never waits on Bluetooth.
"""

from __future__ import annotations

import json
import os
import re
import socket
import threading
from dataclasses import dataclass
from datetime import datetime, timedelta
from pathlib import Path
from typing import Any, Callable

from gi.repository import Gio, GLib

from services import mock
from services.state import State

SOCKET = Path(os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")) / "tether" / "tetherd.sock"
CODE = re.compile(r"(?<![\d+])(\d{4,8}|\d{3}[- ]\d{3})(?!\d)")
CODE_WORDS = re.compile(r"code|код|пароль|password|pin|otp|verif|подтвержд", re.I)


@dataclass(frozen=True)
class Thread:
    id: str  # "tel:+7..." or "sender:apple"
    name: str
    address: str
    preview: str
    time: float
    unread: int
    repliable: bool


@dataclass(frozen=True)
class Message:
    handle: str
    body: str
    outgoing: bool
    read: bool
    time: float


def code_in(body: str) -> str | None:
    """A one-time code: 4-8 digits in a message that says it is a code."""
    if not CODE_WORDS.search(body):
        return None
    match = CODE.search(body)
    return match[1].replace(" ", "").replace("-", "") if match else None


def initials(name: str) -> str:
    words = [word for word in re.split(r"[\s._-]+", name) if word[:1].isalpha()]
    return "".join(word[0] for word in words[:2]).upper()


def link(value: dict[str, Any]) -> str:
    """The iPhone link in one word: "connected" (tetherd's link, or BlueZ's alone: audio keeps the phone
    attached with tetherd off), "away" (tetherd not answering), "off" (switched off here) or "connecting"."""
    if value.get("phone") or value.get("attached"):
        return "connected"
    if not value.get("daemon") or value.get("enabled") is None:
        return "away"
    return "connecting" if value["enabled"] else "off"


BLUEZ_NONE = {"attached": False, "audio": None, "name": "iPhone", "battery": None, "codec": "", "player": None}
CODECS = {0: "SBC", 1: "MP3", 2: "AAC"}  # A2DP codec ids


def bluez_device(objects: dict[str, dict[str, Any]], address: str) -> tuple[str, dict[str, Any]]:
    """The phone in BlueZ's GetManagedObjects: its device path and the value's BlueZ fields.
    audio is "streaming" while an A2DP transport is active, "ready" while one is up but silent, None
    without one; battery is the iPhone's charge (it reports it while linked); player is AVRCP's now playing."""
    path = next((p for p, ifaces in objects.items() if ifaces.get("org.bluez.Device1", {}).get("Address") == address), "")
    device = objects[path]["org.bluez.Device1"] if path else {}
    mine = [ifaces for p, ifaces in objects.items() if path and p.startswith(path + "/")]
    transports = [ifaces["org.bluez.MediaTransport1"] for ifaces in mine if "org.bluez.MediaTransport1" in ifaces]
    states = [t.get("State") for t in transports]
    media = next((ifaces["org.bluez.MediaPlayer1"] for ifaces in mine if "org.bluez.MediaPlayer1" in ifaces), None)
    track = (media or {}).get("Track", {})
    battery = objects.get(path, {}).get("org.bluez.Battery1", {}).get("Percentage")
    return path, {
        "attached": bool(device.get("Connected")),
        "audio": "streaming" if "active" in states else "ready" if states else None,
        "name": str(device.get("Alias") or device.get("Name") or "iPhone"),
        "battery": int(battery) if battery is not None and device.get("Connected") else None,
        "codec": CODECS.get(transports[0].get("Codec"), "") if transports else "",
        "player": {"app": str(media.get("Name", "")), "status": str(media.get("Status", "")), "title": str(track.get("Title", "")),
                   "artist": str(track.get("Artist", ""))} if media and track.get("Title") else None,
    }


def _request(command: dict[str, Any], timeout: float = 8) -> Any:
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(timeout)
        sock.connect(str(SOCKET))
        sock.sendall(json.dumps(command).encode() + b"\n")
        data = b""
        while not data.endswith(b"\n"):
            chunk = sock.recv(1 << 20)
            if not chunk:
                break
            data += chunk
    try:
        return json.loads(data)
    except json.JSONDecodeError:
        return data.decode(errors="replace").strip()  # mark_read answers a bare OK


def _thread(item: dict[str, Any]) -> Thread:
    return Thread(item["thread"], item.get("name") or item.get("address") or item["thread"], item.get("address", ""),
                  item.get("preview", ""), item.get("timestamp", 0), item.get("unread", 0), bool(item.get("repliable")))


def _message(item: dict[str, Any]) -> Message:
    return Message(item.get("handle", ""), item.get("body", ""), bool(item.get("outgoing")), bool(item.get("read", True)), item.get("timestamp", 0))


def without_echoes(messages: list[Message], window: float = 120) -> list[Message]:
    """tetherd keeps its own copy of a sent text (handle "local-…", folder outbox) until it gives up on it;
    once the phone lists the same text in sent, both arrive. Drop the local copy that has a sent twin."""
    sent = [m for m in messages if m.outgoing and not m.handle.startswith("local-")]
    return [m for m in messages if not (m.handle.startswith("local-") and any(s.body == m.body and abs(s.time - m.time) <= window for s in sent))]


class Tether(State):
    """value: {"threads": [Thread], "online": bool (iPhone linked for messages), "phone": bool | None (the
    Bluetooth link itself, None until tetherd answers), "enabled": bool | None (tetherd keeps the link up;
    off = it lets go and stays away), "profiles": the last bt_connection_changed, and BlueZ's view
    (bluez_device): "attached", "audio", "name", "battery", "codec", "player"; "daemon": bool, "loaded": bool}."""

    def __init__(self):
        super().__init__({"threads": [], "online": False, "phone": None, "enabled": None, "profiles": {}, **BLUEZ_NONE, "daemon": True, "loaded": False})
        self.contacts: list[tuple[str, str]] = []  # (name, "tel:...")
        self.changed: list[Callable[[], None]] = []  # message events: the open conversation reloads
        self.debounce = 0
        if mock.ENABLED:
            now = mock.NOW.timestamp()
            self.emit({"threads": [Thread(*row[:3], row[3], now - row[4], *row[5:]) for row in _MOCK_THREADS], "online": True, "phone": True, "enabled": True, "profiles": _MOCK_PROFILES, **_MOCK_BLUEZ, "daemon": True, "loaded": True})
            self.contacts = _MOCK_CONTACTS
            return
        self.address = ""  # the phone's Bluetooth address, from tetherd's status
        self.device = ""  # its BlueZ object path
        self.bluez_pending = 0
        try:
            self.system: Gio.DBusConnection | None = Gio.bus_get_sync(Gio.BusType.SYSTEM)
            # any BlueZ change (connect, transport idle <-> active, transports coming and going): read again
            self.system.signal_subscribe("org.bluez", None, None, None, None, Gio.DBusSignalFlags.NONE, lambda *_: self._bluez_soon())
        except GLib.Error:
            self.system = None
        threading.Thread(target=self._listen, daemon=True).start()

    def _set(self, **fields: Any) -> None:
        self.emit({**self.value, **fields})

    def _work(self, job: Callable[[], Any], done: Callable[[Any], None]) -> None:
        def run() -> None:
            try:
                result = job()
            except (OSError, ValueError, KeyError) as error:
                result = error
            GLib.idle_add(lambda: done(result) and False)
        threading.Thread(target=run, daemon=True).start()

    def refresh(self) -> None:
        if mock.ENABLED:
            return

        def done(result: Any) -> None:
            if isinstance(result, dict) and "threads" in result:
                threads = sorted((_thread(item) for item in result["threads"]), key=lambda t: -t.time)
                self._set(threads=threads, loaded=True, daemon=True)
            else:
                self._set(loaded=True, daemon=not isinstance(result, (FileNotFoundError, ConnectionRefusedError)))
        self._work(lambda: _request({"command": "bt_list_threads"}), done)

    def connection(self) -> None:
        """The link as it is now: the event stream only reports changes."""
        def done(result: Any) -> None:
            if isinstance(result, dict) and result.get("command") == "bt_connection_changed":  # switched off, it has no link fields
                self._on_event(result)
        self._work(lambda: _request({"command": "bt_connection"}), done)

    def status(self) -> None:
        def done(result: Any) -> None:
            if isinstance(result, dict) and "enabled" in result:
                self.address = str(result.get("device_address", ""))
                self._set(enabled=bool(result["enabled"]), daemon=True)
                self._bluez_soon()
        self._work(lambda: _request({"command": "bt_status"}), done)

    def _bluez_soon(self) -> None:
        # a connect is a burst of signals: read once after it
        if self.system and self.address and not self.bluez_pending:
            self.bluez_pending = GLib.timeout_add(150, self._bluez_read)

    def _bluez_read(self) -> bool:
        self.bluez_pending = 0

        def done(bus: Gio.DBusConnection, result: Gio.AsyncResult) -> None:
            try:
                objects = bus.call_finish(result).unpack()[0]
            except GLib.Error:
                return
            self.device, fields = bluez_device(objects, self.address)
            if any(self.value.get(key) != item for key, item in fields.items()):
                self._set(**fields)
        self.system.call("org.bluez", "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None, None,
                         Gio.DBusCallFlags.NONE, 3000, None, done)
        return False

    def _bluez_disconnect(self) -> None:
        """Off means off: drop the whole device, or the iPhone's audio keeps streaming without tetherd."""
        if self.system and self.device:
            self.system.call("org.bluez", self.device, "org.bluez.Device1", "Disconnect", None, None,
                             Gio.DBusCallFlags.NONE, 10000, None, lambda bus, result: self._bluez_finish(bus, result))

    def _bluez_finish(self, bus: Gio.DBusConnection, result: Gio.AsyncResult) -> None:
        try:
            bus.call_finish(result)
        except GLib.Error:
            pass  # already gone; the next BlueZ signal says what is left
        self._bluez_soon()

    def set_enabled(self, on: bool) -> None:
        """Switch the link on (tetherd connects and keeps reconnecting) or off (it disconnects and stays away).
        Shown at once; the daemon's own status corrects it if the command failed."""
        self._set(enabled=on)
        if mock.ENABLED:
            self._set(phone=on, online=on, **(_MOCK_BLUEZ if on else BLUEZ_NONE))
            return

        def done(_result: Any) -> None:
            if not on:
                self._bluez_disconnect()
            self.status()
            self.connection()
        self._work(lambda: _request({"command": "bt_set_enabled", "enabled": on}), done)

    def messages(self, thread: str, done: Callable[[list[Message] | None], None]) -> None:
        if mock.ENABLED:
            done([Message(str(i), body, out, True, mock.NOW.timestamp() - ago) for i, (out, ago, body) in enumerate(_MOCK_MESSAGES.get(thread, []))])
            return

        def parse(result: Any) -> None:
            ok = isinstance(result, dict) and "messages" in result
            done(without_echoes(sorted((_message(item) for item in result["messages"]), key=lambda m: m.time)) if ok else None)
        self._work(lambda: _request({"command": "bt_list_messages", "thread": thread}), parse)

    def load_contacts(self) -> None:
        if self.contacts or mock.ENABLED:
            return

        def done(result: Any) -> None:
            if isinstance(result, dict):
                self.contacts = [(item.get("name", ""), address) for item in result.get("contacts", []) for address in item.get("addresses", [])
                                 if address.startswith("tel:")]
        self._work(lambda: _request({"command": "bt_list_contacts"}, timeout=15), done)

    def mark_read(self, thread: str, handles: list[str]) -> None:
        if handles and not mock.ENABLED:
            self._work(lambda: _request({"command": "bt_mark_read", "thread": thread, "handles": handles}), lambda _: self.refresh())

    def send(self, thread: str, body: str, done: Callable[[bool], None]) -> None:
        """The result comes as a bt_send_result event, so subscribe on the same connection first, like the CLI."""
        if mock.ENABLED:
            GLib.timeout_add(700, lambda: done(True) and False)
            return

        def job() -> bool:
            with socket.socket(socket.AF_UNIX) as sock:
                sock.settimeout(45)  # the iPhone answers over MAP; a slow link takes a while
                sock.connect(str(SOCKET))
                sock.sendall(b'{"command":"subscribe"}\n' + json.dumps({"command": "bt_send_message", "thread": thread, "body": body}).encode() + b"\n")
                for line in sock.makefile(encoding="utf-8", errors="replace"):
                    event = json.loads(line) if line.startswith("{") else {}
                    if event.get("command") == "bt_send_result":
                        return bool(event.get("success"))
            return False
        self._work(job, lambda result: done(result is True))

    def _listen(self) -> None:
        """The event stream; reconnects when tetherd restarts."""
        while True:
            try:
                with socket.socket(socket.AF_UNIX) as sock:
                    sock.connect(str(SOCKET))
                    sock.sendall(b'{"command":"subscribe"}\n')
                    GLib.idle_add(lambda: (self.refresh(), self.connection(), self.status()) and False)
                    for line in sock.makefile(encoding="utf-8", errors="replace"):
                        if line.startswith("{"):
                            event = json.loads(line)
                            GLib.idle_add(lambda event=event: self._on_event(event) or False)
            except (OSError, ValueError):
                pass
            # phone None, not False: the link is unknown while tetherd is away, not dropped
            GLib.idle_add(lambda: self._set(online=False, phone=None, enabled=None, daemon=SOCKET.exists()) or False)
            threading.Event().wait(5)

    def _on_event(self, event: dict[str, Any]) -> None:
        kind = event.get("command", "")
        if kind == "bt_connection_changed":
            phone = bool(event.get("classic_connected"))
            self._set(online=phone and bool(event.get("map_open")), phone=phone, profiles=event, daemon=True)
        elif kind.startswith("bt_message") or kind in ("bt_threads", "bt_send_result"):
            if self.debounce:
                GLib.source_remove(self.debounce)
            self.debounce = GLib.timeout_add(250, self._changed)

    def _changed(self) -> bool:
        self.debounce = 0
        self.refresh()
        for callback in self.changed:
            callback()
        return False


_MOCK_THREADS = [  # id, name, address, preview, seconds ago, unread, repliable
    ("tel:+79220827679", "Глеб Матвеев", "+79220827679", "Тогда в семь у входа, я возьму билеты", 240, 2, True),
    ("sender:apple", "Apple", "apple", "Your Apple Account Code is: 136438. Don't share it with anyone.", 900, 1, False),
    ("tel:+79617417888", "Аня", "+79617417888", "Скинь потом фотки с выходных", 5400, 0, True),
    ("sender:megafon", "MegaFon", "megafon", "Внимание! Мошенники могут звонить и представляться сотрудниками банка", 86400 + 3600, 6, False),
    ("tel:+79503045003", "Брат Тимофей", "+79503045003", "Ок, наберу вечером", 2 * 86400, 0, True),
    ("sender:cloud.ru", "Cloud.ru", "cloud.ru", "7110 - код подтверждения Cloud.ru", 5 * 86400, 0, False),
    ("tel:+79818656418", "+7 981 865-64-18", "+79818656418", "ИП Цыганко, звонил вам. Перезвоните, пожалуйста", 8 * 86400, 1, True),
]
_MOCK_MESSAGES = {  # thread: [(outgoing, seconds ago, body)]
    "tel:+79220827679": [
        (False, 86400 + 7200, "Ты в субботу свободен?"),
        (True, 86400 + 7000, "Да, после обеда"),
        (True, 86400 + 6990, "А что планируешь?"),
        (False, 86400 + 6000, "Концерт в «Космонавте», есть два билета"),
        (True, 600, "Во сколько начало?"),
        (False, 300, "В восемь, но лучше прийти пораньше"),
        (False, 240, "Тогда в семь у входа, я возьму билеты"),
    ],
    "tel:+79617417888": [(i % 3 == 0, 3 * 86400 - i * 1500, line) for i, line in enumerate(  # long enough to scroll
        ["Привет! Как съездили?", "Отлично, погода была супер", "Фоток куча, потом скину", "Где жили в итоге?",
         "В том домике у озера, который ты советовала", "Утром туман над водой, очень красиво", "Завидую!",
         "В следующий раз поехали вместе", "Давай, в октябре как раз будет свободнее", "Записала",
         "Кстати, ты книгу вернула в библиотеку?", "Ой, нет, завтра занесу", "Не забудь, там уже штраф капает"] * 3)]
    + [(False, 5400, "Скинь потом фотки с выходных")],
    "sender:apple": [(False, 3 * 86400, "Your Apple Account Code is: 297979. Don't share it with anyone."), (False, 900, "Your Apple Account Code is: 136438. Don't share it with anyone.")],
}
_MOCK_PROFILES = {"classic_connected": True, "map_open": True, "pbap_open": True, "le_connected": True, "ancs_ready": True}
_MOCK_BLUEZ = {"attached": True, "audio": "streaming", "name": "iPhone", "battery": 82, "codec": "AAC",
               "player": {"app": "Spotify", "status": "playing", "title": "Midnight City", "artist": "M83"}}
_MOCK_CONTACTS = [("Аня", "tel:+79617417888"), ("Артём Пузо", "tel:+79020113747"), ("Бабушка", "tel:+79930336379"), ("Брат Тимофей", "tel:+79503045003"), ("Глеб Матвеев", "tel:+79220827679")]


if __name__ == "__main__":
    assert code_in("Your Apple Account Code is: 136438. Don't share it with anyone.") == "136438"
    assert code_in("7110 - код подтверждения Cloud.ru") == "7110"
    assert code_in("Код 123-456 для входа") == "123456"
    assert code_in("Встречаемся в 1900 у входа") is None and code_in("Your code is ready") is None
    assert code_in("Pay +79220827679, code 4821") == "4821"
    assert initials("Глеб Матвеев") == "ГМ" and initials("MegaFon") == "M" and initials("+7 981 865") == "" and initials("cloud.ru") == "CR"
    assert [link(v) for v in ({"daemon": False, "enabled": True}, {"daemon": True, "enabled": None}, {"daemon": True, "enabled": False},
                               {"daemon": True, "enabled": True, "phone": None}, {"daemon": True, "enabled": True, "phone": True},
                               {"daemon": True, "enabled": False, "attached": True})] == ["away", "away", "off", "connecting", "connected", "connected"]
    phone, transport = "/org/bluez/hci0/dev_9C", "org.bluez.MediaTransport1"
    objects = {phone: {"org.bluez.Device1": {"Address": "9C", "Connected": True}}, "/other": {"org.bluez.Device1": {"Address": "AA", "Connected": True}},
               phone + "/sep3/fd0": {transport: {"Device": phone, "State": "idle"}}, "/other/fd0": {transport: {"Device": "/other", "State": "active"}}}
    path, fields = bluez_device(objects, "9C")
    assert path == phone and fields["attached"] and fields["audio"] == "ready" and fields["player"] is None and fields["codec"] == ""
    objects[phone + "/sep3/fd0"][transport].update(State="active", Codec=2)
    objects[phone]["org.bluez.Battery1"] = {"Percentage": 60}
    objects[phone + "/avrcp/player0"] = {"org.bluez.MediaPlayer1": {"Name": "Spotify", "Status": "playing", "Track": {"Title": "Song", "Artist": "Band"}}}
    path, fields = bluez_device(objects, "9C")
    assert (fields["audio"], fields["codec"], fields["battery"], fields["player"]["title"]) == ("streaming", "AAC", 60, "Song")
    assert bluez_device(objects, "") == ("", BLUEZ_NONE)
    assert bluez_device({phone: {"org.bluez.Device1": {"Address": "9C", "Connected": False}, "org.bluez.Battery1": {"Percentage": 5}}}, "9C") == (phone, BLUEZ_NONE)
    echo = [Message("1", "hi", True, True, 100), Message("local-100-1", "hi", True, True, 101), Message("local-200-2", "pending", True, True, 200),
            Message("2", "hi", False, True, 102)]
    assert [m.handle for m in without_echoes(echo)] == ["1", "local-200-2", "2"]
    print("tether self-check: ok")
