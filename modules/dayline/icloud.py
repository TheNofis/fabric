"""Two-way sync of the Dayline notes with iCloud Reminders (pyicloud).

Log in once: ~/.config/fabric/.venv/bin/python -m modules.dayline.icloud login
"""

from __future__ import annotations

import sys
import threading
from datetime import UTC, date, datetime, timedelta
from typing import Any, Callable

from gi.repository import GLib

from modules.dayline.store import DATA_DIR, Note, Notes, stamp

ICLOUD_DIR = DATA_DIR / "icloud"  # session cookies; the password is in the keyring (pyicloud's entry)
ACCOUNT_FILE = ICLOUD_DIR / "account"  # the Apple ID; written by `python -m modules.dayline.icloud login`


class LoginNeeded(Exception):
    pass


def from_reminder(reminder: Any, repeat: list[int]) -> Note:
    due = reminder.due_date
    if due is None:
        day, time = "", ""
    elif reminder.all_day:
        # all-day is a midnight, UTC or local depending on the client: the nearest UTC day is the date
        day, time = (due.replace(tzinfo=due.tzinfo or UTC) + timedelta(hours=12)).astimezone(UTC).date().isoformat(), ""
    else:
        local = due.replace(tzinfo=due.tzinfo or UTC).astimezone()
        day, time = local.date().isoformat(), f"{local:%H:%M}"
    done = ""
    if reminder.completed:
        done = (reminder.completed_date or datetime.now(UTC)).astimezone().date().isoformat()
    return Note(0, day, time, reminder.title, done=done, desc=reminder.desc or "", priority=reminder.priority,
                flagged=reminder.flagged, repeat=repeat, list_id=reminder.list_id, remote_id=reminder.id,
                modified=stamp(reminder.modified) if reminder.modified else "")


def due_of(note: Note) -> tuple[datetime | None, bool]:
    """(due date, all day) for iCloud: a timed note is a local moment, an all-day one a UTC midnight."""
    if not note.day:
        return None, False
    if not note.time:
        return datetime.fromisoformat(note.day).replace(tzinfo=UTC), True
    return datetime.fromisoformat(f"{note.day}T{note.time}").astimezone(), False


def push(service: Any, note: Note, list_id: str, zone: str) -> Note | None:
    """Sends one local change; returns the reminder as a Note, None once deleted."""
    def lookup(rid: str):
        if not rid:
            return None
        try:
            item = service.get(rid)
        except LookupError:
            return None
        return None if item.deleted else item

    source = lookup(note.remote_id)
    copy = lookup(note.copy_id)
    if note.deleted:
        for item in (source, copy):
            if item:
                service.delete(item)
        return None

    moving = source is not None and (source.list_id != list_id or copy is not None)
    reminder = copy if moving or not source else source
    rules = []
    if moving and source.recurrence_rule_ids:
        rules = service.recurrence_rules_for(source)
        if len(rules) != len(source.recurrence_rule_ids):
            raise ValueError("incomplete recurrence rules, keeping original reminder")
    due, all_day = due_of(note)
    if reminder is None:
        reminder = service.create(list_id=list_id, title=note.text, desc=note.desc, completed=bool(note.done), due_date=due,
                                  priority=note.priority, flagged=note.flagged, all_day=all_day, time_zone=None if all_day else zone)
        note.copy_id = reminder.id  # retry an interrupted round against this copy
    else:
        if reminder.completed != bool(note.done):
            reminder.completed_date = None  # set anew on completion
        reminder.title, reminder.desc, reminder.completed = note.text, note.desc, bool(note.done)
        reminder.due_date, reminder.all_day, reminder.time_zone = due, all_day, None if all_day else zone
        reminder.priority, reminder.flagged = note.priority, note.flagged
        service.update(reminder)
    if moving:
        for rule in rules[len(reminder.recurrence_rule_ids):]:
            service.create_recurrence_rule(reminder, frequency=rule.frequency, interval=rule.interval,
                                           occurrence_count=rule.occurrence_count, first_day_of_week=rule.first_day_of_week)
        service.delete(source)
    elif not source and note.repeat and not reminder.recurrence_rule_ids:
        service.create_recurrence_rule(reminder, frequency=note.repeat[0], interval=note.repeat[1])
    return from_reminder(reminder, note.repeat)


def exchange(service: Any, pending: list[Note], cursor: str | None, default_list: str, zone: str):
    """One sync round against the Reminders service; runs off the main loop, touches no local state.
    Returns what Notes.applied() takes."""
    lists = [[item.id, item.title, item.color or ""] for item in service.lists() if not item.deleted and not item.is_group]
    ids = [item[0] for item in lists]
    fallback = default_list if default_list in ids else (ids[0] if ids else "")
    # the first round only reads: local notes are matched against iCloud before any is pushed
    pushed = [] if not ids or cursor is None else [
        (note.id, note.revision, push(service, note, note.list_id if note.list_id in ids else fallback, zone))
        for note in pending
    ]
    new_cursor = service.sync_cursor()  # taken before reading: a change racing the read comes again next round
    changes = []
    for event in service.iter_changes(since=cursor):
        reminder = event.reminder
        if reminder is None or reminder.deleted:
            changes.append((event.reminder_id, None))
            continue
        rules = service.recurrence_rules_for(reminder) if reminder.recurrence_rule_ids else []
        changes.append((reminder.id, from_reminder(reminder, [int(rules[0].frequency), rules[0].interval] if rules else [])))
    return pushed, changes, lists, new_cursor


def connect() -> Any:
    """The Reminders service of the saved account; LoginNeeded when a person has to step in."""
    from pyicloud import PyiCloudService
    from pyicloud.exceptions import PyiCloudAPIResponseException, PyiCloudFailedLoginException

    # Skip loading the keyring password so background sync can only reuse the session.
    api = PyiCloudService(ACCOUNT_FILE.read_text().strip(), cookie_directory=str(ICLOUD_DIR), authenticate=False)
    try:
        api.authenticate()
    except PyiCloudFailedLoginException as error:
        # pyicloud falls back to password auth after a failed token request, even when offline.
        token_error = getattr(error.__context__, "__cause__", None)
        if isinstance(token_error, PyiCloudAPIResponseException) and token_error.code in (None, 429, 502, 503, 504):
            raise token_error from error
        raise LoginNeeded from error
    if api.requires_2fa or api.requires_2sa:
        raise LoginNeeded
    return api.reminders


class Sync:
    """Two-way sync of Notes with iCloud Reminders: every 5 minutes, when the panel opens and right after a local edit.

    Network work runs in a thread; results come back to the main loop, the only place Notes changes.
    """

    def __init__(self, notes: Notes, login_needed: Callable[[bool], None], connect: Callable[[], Any] = connect):
        self.notes, self.login_needed, self.connect = notes, login_needed, connect
        self.service: Any = None
        self.busy = self.again = False
        self.debounce_timer = 0
        self.blocked: int | None = None  # account file mtime at a failed login: no retry until it changes
        notes.on_change = self.soon
        GLib.timeout_add_seconds(300, lambda: self.run() or True)
        self.run()

    def soon(self) -> None:
        if self.debounce_timer:
            GLib.source_remove(self.debounce_timer)
        self.debounce_timer = GLib.timeout_add(1500, self._debounced)  # a burst of edits goes out as one round

    def _debounced(self) -> bool:
        self.debounce_timer = 0
        self.run()
        return False

    def run(self) -> None:
        try:
            account_mtime = ACCOUNT_FILE.stat().st_mtime_ns
        except FileNotFoundError:
            return
        if self.blocked == account_mtime:
            return
        if self.busy:
            self.again = True
            return
        self.busy = True
        args = (self.notes.pending(), self.notes.cursor, self.notes.list, account_mtime)
        threading.Thread(target=self.work, args=args, daemon=True).start()

    def work(self, pending: list[Note], cursor: str | None, default_list: str, account_mtime: int) -> None:
        try:
            if self.service is None:
                self.service = self.connect()
            from tzlocal import get_localzone_name

            result = exchange(self.service, pending, cursor, default_list, get_localzone_name())
            GLib.idle_add(self.done, result, None, account_mtime)
        except Exception as error:  # noqa: BLE001 — offline, Apple hiccup, expired session: next round retries
            self.service = None
            GLib.idle_add(self.done, None, error, account_mtime, pending)

    def done(self, result: tuple | None, error: Exception | None, account_mtime: int, pending: list[Note] | None = None) -> bool:
        self.busy = False
        if pending:
            self.notes.remember_copies(pending)
        if result:
            self.notes.applied(*result)
            if self.blocked is not None:
                self.blocked = None
                self.login_needed(False)
        elif isinstance(error, LoginNeeded):
            self.blocked = account_mtime
            self.login_needed(True)
        else:
            print(f"dayline sync: {type(error).__name__}: {error}", file=sys.stderr)
        if self.again:
            self.again = False
            self.run()
        return False


def login(saved: bool = False) -> None:
    """Refresh the saved account from Dayline, or enter an Apple ID from the CLI."""
    from getpass import getpass

    from keyring.errors import KeyringError
    from pyicloud import PyiCloudService
    from pyicloud.exceptions import PyiCloudException, PyiCloudFailedLoginException
    from pyicloud.utils import get_password_from_keyring, store_password_in_keyring

    stored_password = None
    if saved:
        try:
            apple_id = ACCOUNT_FILE.read_text().strip()
        except FileNotFoundError:
            sys.exit("No Apple Account is configured for Dayline.")
        print(f"Apple ID: {apple_id}")
        try:
            stored_password = get_password_from_keyring(apple_id)
        except KeyringError:
            pass
    else:
        apple_id = input("Apple ID: ").strip()

    password = stored_password or getpass("Password: ")
    try:
        try:
            api = PyiCloudService(apple_id, password, cookie_directory=str(ICLOUD_DIR))
        except PyiCloudFailedLoginException:
            if not stored_password:
                raise
            print("Apple rejected the saved sign-in. Enter your current password.")
            password = getpass("Password: ")
            api = PyiCloudService(apple_id, password, cookie_directory=str(ICLOUD_DIR))
        finish_login(api)
        lists = api.reminders.lists()
    except PyiCloudException as error:
        sys.exit(f"iCloud sign-in failed: {error}")
    if password != stored_password:
        try:
            store_password_in_keyring(apple_id, password)
        except KeyringError:
            print("Signed in. The keyring could not save the password.")
    ICLOUD_DIR.mkdir(parents=True, exist_ok=True)
    ACCOUNT_FILE.write_text(apple_id)
    print("lists:", ", ".join(item.title for item in lists))


def finish_login(api: Any) -> None:
    from getpass import getpass

    if api.requires_2fa:
        print("Check your Apple device for a verification code.")
        while True:
            code = getpass("Verification code (6 digits): ").strip()
            if len(code) == 6 and code.isascii() and code.isdecimal():
                break
            print("Enter the six digits shown on your Apple device.")
        if not api.validate_2fa_code(code):
            sys.exit("Apple did not accept the code. Open iCloud sign-in again to request a new one.")
        if not api.is_trusted_session and not api.trust_session():
            sys.exit("Apple could not trust this session. Open iCloud sign-in again to retry.")
    if api.requires_2sa:
        sys.exit("This account requires legacy two-step verification, which Dayline does not support.")


def check_login() -> None:
    from pathlib import Path
    from tempfile import TemporaryDirectory
    from unittest.mock import patch

    from pyicloud.exceptions import PyiCloudAPIResponseException, PyiCloudFailedLoginException

    with TemporaryDirectory() as directory:
        account = Path(directory) / "account"
        account.write_text("test@example.com")
        with patch.dict(globals(), ACCOUNT_FILE=account, ICLOUD_DIR=account.parent), patch("pyicloud.PyiCloudService") as service:
            api = service.return_value
            api.authenticate.side_effect = PyiCloudFailedLoginException("No session token available")
            try:
                connect()
            except LoginNeeded:
                pass
            else:
                raise AssertionError("expired session must stop background sync")
            service.assert_called_once_with("test@example.com", cookie_directory=directory, authenticate=False)
            api.authenticate.assert_called_once_with()

            def offline() -> None:
                try:
                    raise PyiCloudFailedLoginException("Invalid authentication token") from PyiCloudAPIResponseException("Request failed")
                except PyiCloudFailedLoginException:
                    raise PyiCloudFailedLoginException("No password set") from None

            api.authenticate.side_effect = offline
            try:
                connect()
            except PyiCloudAPIResponseException:
                pass
            else:
                raise AssertionError("network failures must remain retryable")
            api.authenticate.side_effect = None
            api.requires_2fa = api.requires_2sa = False
            assert connect() is api.reminders

            api.requires_2fa = True
            with patch("pyicloud.utils.get_password_from_keyring", return_value="saved-password"), \
                    patch("getpass.getpass", side_effect=["12345", "012345"]) as prompt, patch("builtins.print"):
                login(saved=True)
            service.assert_called_with("test@example.com", "saved-password", cookie_directory=directory)
            assert prompt.call_count == 2
            api.validate_2fa_code.assert_called_once_with("012345")


def check() -> None:
    import tempfile
    from pathlib import Path

    check_login()

    # --- sync against a fake Reminders service ---
    from copy import copy
    from types import SimpleNamespace

    class FakeReminders:
        """In-memory iCloud: a change log drives the cursor, like CloudKit's sync token."""

        def __init__(self):
            self.items: dict[str, SimpleNamespace] = {}
            self.log: list[str] = []
            self.lists_ = [SimpleNamespace(id=f"L{i}", title=title, color="", deleted=False, is_group=False) for i, title in enumerate(("Home", "Work"))]

        def lists(self):
            return self.lists_

        def get(self, rid):
            if rid not in self.items or self.items[rid].deleted:
                raise LookupError(rid)
            return copy(self.items[rid])

        def write(self, reminder, modified=None):  # also how a test plays the iPhone
            reminder.modified = modified or datetime.now(UTC)
            self.items[reminder.id] = copy(reminder)
            self.log.append(reminder.id)

        def create(self, list_id, title, desc="", completed=False, due_date=None, priority=0, flagged=False, all_day=False, time_zone=None, modified=None):
            reminder = SimpleNamespace(id=f"R{len(self.items) + 1}", list_id=list_id, title=title, desc=desc, completed=completed, completed_date=None,
                                       due_date=due_date, all_day=all_day, time_zone=time_zone, priority=priority, flagged=flagged, deleted=False, recurrence_rule_ids=[])
            self.write(reminder, modified)
            return reminder

        def update(self, reminder):
            self.write(reminder)

        def delete(self, reminder):
            reminder.deleted = True
            self.write(reminder)

        def sync_cursor(self):
            return str(len(self.log))

        def iter_changes(self, since=None):
            for rid in dict.fromkeys(self.log[int(since):]) if since is not None else list(self.items):
                yield SimpleNamespace(reminder_id=rid, reminder=copy(self.items[rid]))

        def recurrence_rules_for(self, reminder):
            return [SimpleNamespace(frequency=2, interval=1, occurrence_count=4, first_day_of_week=1)]  # weekly

        def create_recurrence_rule(self, reminder, **rule):
            assert rule == dict(frequency=2, interval=1, occurrence_count=4, first_day_of_week=1)
            reminder.recurrence_rule_ids = ["copied"]
            self.write(reminder)

    def sync(store: Notes, cloud: FakeReminders) -> None:
        store.applied(*exchange(cloud, store.pending(), store.cursor, store.list, "UTC"))

    cloud = FakeReminders()
    path = Path(tempfile.mkdtemp()) / "notes.json"
    store = Notes(path)
    later = date.today() + timedelta(days=3)
    store.add(later, "09:30", "Standup")  # typed before the first login
    store.add(later, "", "Buy milk")
    cloud.create("L1", "Standup", due_date=datetime.fromisoformat(f"{later}T09:30").astimezone(), time_zone="UTC")
    cloud.create("L0", "Call mom")  # undated, made on the iPhone

    sync(store, cloud)  # first round: reads, matches Standup, pushes nothing
    assert len(cloud.items) == 2 and store.lists == [["L0", "Home", ""], ["L1", "Work", ""]] and store.list == "L0"
    standup = next(n for n in store.all if n.text == "Standup")
    assert standup.remote_id == "R1" and standup.list_id == "L1" and not standup.dirty
    assert [n.text for n in store.on(None)] == ["Call mom"]
    milk = next(n for n in store.all if n.text == "Buy milk")
    assert milk.dirty and milk.list_id == "L0" and not milk.remote_id

    sync(store, cloud)  # Buy milk goes up as an all-day reminder, its echo comes back unchanged
    milk = next(n for n in store.all if n.text == "Buy milk")
    assert milk.remote_id == "R3" and not milk.dirty and milk.day == later.isoformat() and milk.time == ""
    assert cloud.items["R3"].all_day and len(store.all) == 3

    # the iPhone completes Standup
    phone = cloud.get("R1")
    phone.completed, phone.completed_date = True, datetime.now(UTC)
    cloud.write(phone)
    sync(store, cloud)
    assert next(n for n in store.value if n.remote_id == "R1").done == date.today().isoformat()

    # edited on both sides: the later edit wins, whichever side it is
    store.update(milk.id, later, "", "Buy oat milk")
    phone = cloud.get("R3")
    phone.title = "Buy soy milk"
    cloud.write(phone, datetime.now(UTC) - timedelta(hours=1))  # older than the local edit
    sync(store, cloud)
    assert cloud.items["R3"].title == "Buy oat milk" and store.find(milk.id).text == "Buy oat milk"
    phone = cloud.get("R3")
    phone.title = "Buy milk, 2l"
    cloud.write(phone, datetime.now(UTC) + timedelta(hours=1))
    sync(store, cloud)
    assert store.find(milk.id).text == "Buy milk, 2l" and not store.find(milk.id).dirty

    # moved to the other list: a new reminder there, the old one deleted
    store.update(milk.id, later, "", "Buy milk, 2l", list_id="L1")
    sync(store, cloud)
    moved = store.find(milk.id)
    assert moved.list_id == "L1" and moved.remote_id != "R3" and cloud.items["R3"].deleted and cloud.items[moved.remote_id].list_id == "L1"

    # deleted here: a tombstone until iCloud has it, then gone
    store.delete(moved.id)
    assert store.find(moved.id).deleted and moved.id not in {n.id for n in store.value}
    sync(store, cloud)
    assert store.find(moved.id) is None and cloud.items[moved.remote_id].deleted

    # deleted on the iPhone
    mom = store.on(None)[0]
    cloud.delete(cloud.get(mom.remote_id))
    sync(store, cloud)
    assert store.find(mom.id) is None

    # a weekly reminder: done here moves it a week on and keeps it open
    weekly = cloud.create("L0", "Gym", due_date=datetime.fromisoformat(f"{later}T18:00").astimezone(), time_zone="UTC")
    weekly.recurrence_rule_ids = ["rule"]
    cloud.write(weekly)
    sync(store, cloud)
    gym = next(n for n in store.value if n.text == "Gym")
    assert gym.repeat == [2, 1] and gym.time == "18:00"
    store.toggle_done(gym.id)
    assert store.find(gym.id).day == (later + timedelta(days=7)).isoformat() and not store.find(gym.id).done
    sync(store, cloud)
    assert cloud.items[gym.remote_id].due_date.astimezone().date() == later + timedelta(days=7) and not cloud.items[gym.remote_id].completed

    from unittest.mock import patch

    # A failed move never drops the original. A retry reuses the already created target.
    store.update(gym.id, later, "18:00", "Gym", list_id="L1")
    for failure in ("create", "create_recurrence_rule", "delete", "sync_cursor"):
        batch = store.pending()
        with patch.object(cloud, failure, side_effect=OSError("offline")):
            try:
                exchange(cloud, batch, store.cursor, store.list, "UTC")
            except OSError:
                store.remember_copies(batch)
            else:
                raise AssertionError(failure)
        store = Notes(path)
        assert not cloud.items[gym.remote_id].deleted or failure == "sync_cursor"
    sync(store, cloud)
    copies = [r for r in cloud.items.values() if r.title == "Gym" and not r.deleted]
    assert len(copies) == 1 and copies[0].recurrence_rule_ids == ["copied"] and copies[0].list_id == "L1"

    with patch("modules.dayline.store.stamp", return_value=stamp()):
        store.add(None, "", "first")
        first = store.pending()[0]
        result = exchange(cloud, store.pending(), store.cursor, store.list, "UTC")
        store.delete(first.id)
        store.add(None, "", "second")
        store.applied(*result)
        second = next(n for n in store.value if n.text == "second")
        assert second.id != first.id and not second.remote_id and store.find(first.id).deleted
        result = exchange(cloud, store.pending(), store.cursor, store.list, "UTC")
        store.update(second.id, None, "", "newer", list_id="L1")
        store.applied(*result)
        assert store.find(first.id) is None and store.find(second.id).dirty
        assert store.find(second.id).text == "newer" and store.find(second.id).list_id == "L1"
        sync(store, cloud)
        assert cloud.get(store.find(second.id).remote_id).title == "newer"

    # completed over a week ago: not shown, then forgotten
    old = cloud.create("L0", "Old task", completed=True)
    old.completed_date = datetime.now(UTC) - timedelta(days=9)
    cloud.write(old)
    sync(store, cloud)
    assert all(n.text != "Old task" for n in store.all)
    assert Notes(path).cursor == store.cursor and Notes(path).lists == store.lists  # persisted


if __name__ == "__main__":
    if sys.argv[1:] in (["login"], ["login", "--saved"]):
        try:
            login(saved="--saved" in sys.argv)
        except (EOFError, KeyboardInterrupt):
            sys.exit("iCloud sign-in cancelled.")
    else:
        check()
