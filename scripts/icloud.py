"""iCloud Reminders for Dayline: the part that needs pyicloud. The shell runs it, one process per sync round.

    icloud.py                   one round: the request as JSON on stdin, the answer as one JSON object on stdout
    icloud.py login [--saved]   sign in, in a terminal; --saved: the account that is already set up
    icloud.py --check           self-check against a fake service

Request: {"pending": [note…], "cursor": str | null, "list": id}, notes as in notes.json.
Answer:  {"copies": [[note id, reminder id]…], and either "result": {pushed, changes, lists, cursor}
          or "error": "login" | "temporary", "message": str}
"""

from __future__ import annotations

import json
import os
import signal
import sys
import traceback
from contextlib import redirect_stdout
from copy import copy
from datetime import UTC, date, datetime, timedelta
from pathlib import Path
from types import SimpleNamespace
from typing import Any, Callable

DATA = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local" / "share")
ICLOUD_DIR = DATA / "dayline" / "icloud"  # session cookies; the password is in the keyring (pyicloud's entry)
ACCOUNT_FILE = ICLOUD_DIR / "account"  # the Apple ID; written by `login`


class LoginNeeded(Exception):
    pass


class Stopped(BaseException):
    """The shell ended the round. Not an Exception: pyicloud must not swallow it."""


# not cut short, only stopped after it: a reminder that is created without our knowing would be created again
creating = stopped = False


def stop(*_: Any) -> None:
    global stopped
    stopped = True
    if not creating:
        raise Stopped


def from_reminder(reminder: Any, repeat: list[int]) -> dict[str, Any]:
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
    modified = reminder.modified.astimezone(UTC).isoformat(timespec="seconds") if reminder.modified else ""
    return {"id": 0, "day": day, "time": time, "text": reminder.title, "done": done, "desc": reminder.desc or "", "priority": reminder.priority,
            "flagged": reminder.flagged, "repeat": repeat, "list_id": reminder.list_id, "remote_id": reminder.id, "modified": modified}


def due_of(note: Any) -> tuple[datetime | None, bool]:
    """(due date, all day) for iCloud: a timed note is a local moment, an all-day one a UTC midnight."""
    if not note.day:
        return None, False
    if not note.time:
        return datetime.fromisoformat(note.day).replace(tzinfo=UTC), True
    return datetime.fromisoformat(f"{note.day}T{note.time}").astimezone(), False


def push(service: Any, note: Any, list_id: str, zone: str) -> dict[str, Any] | None:
    """Sends one local change; returns the reminder as a note, None once deleted."""
    global creating

    def lookup(rid: str) -> Any:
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
        # shortcut: a create whose answer is lost on the way is made again next round; pass our own record id once pyicloud takes one
        creating = True
        try:
            reminder = service.create(list_id=list_id, title=note.text, desc=note.desc, completed=bool(note.done), due_date=due,
                                      priority=note.priority, flagged=note.flagged, all_day=all_day, time_zone=None if all_day else zone)
            note.copy_id = reminder.id  # retry an interrupted round against this copy
        finally:
            creating = False
            if stopped:
                raise Stopped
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


def exchange(service: Any, pending: list[Any], cursor: str | None, default_list: str, zone: str) -> dict[str, Any]:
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
    return {"pushed": pushed, "changes": changes, "lists": lists, "cursor": new_cursor}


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


def describe(error: BaseException) -> str:
    """What went wrong and where. Not the error's own text: pyicloud puts Apple's whole response into it."""
    code = getattr(error, "code", None)
    where = traceback.extract_tb(error.__traceback__)[-1]
    return f"{type(error).__name__}{f' ({code})' if code else ''} at {Path(where.filename).name}:{where.lineno}"


def answer(connect: Callable[[], Any], request: dict[str, Any], zone: str) -> dict[str, Any]:
    pending = [SimpleNamespace(**note) for note in request["pending"]]
    known = {note.id: note.copy_id for note in pending}
    try:
        out = {"result": exchange(connect(), pending, request["cursor"], request["list"], zone)}
    except LoginNeeded:
        out = {"error": "login"}
    except (Exception, Stopped) as error:  # offline, Apple hiccup, expired session, time is up: the next round retries
        out = {"error": "temporary", "message": describe(error)}
    return out | {"copies": [(note.id, note.copy_id) for note in pending if note.copy_id != known[note.id]]}


def sync() -> None:
    signal.signal(signal.SIGTERM, stop)
    request = json.load(sys.stdin)
    with redirect_stdout(sys.stderr):  # stdout is the answer and nothing else
        from tzlocal import get_localzone_name

        out = answer(connect, request, get_localzone_name())
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
    print(json.dumps(out))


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


class FakeReminders:
    """In-memory iCloud: a change log drives the cursor, like CloudKit's sync token. The shell's tests use it too."""

    def __init__(self) -> None:
        self.items: dict[str, SimpleNamespace] = {}
        self.log: list[str] = []

    def lists(self) -> list[Any]:
        return [SimpleNamespace(id=f"L{i}", title=title, color="", deleted=False, is_group=False) for i, title in enumerate(("Home", "Work"))]

    def get(self, rid: str) -> Any:
        if rid not in self.items or self.items[rid].deleted:
            raise LookupError(rid)
        return copy(self.items[rid])

    def write(self, reminder: Any) -> None:  # also how a test plays the iPhone
        reminder.modified = datetime.now(UTC)
        self.items[reminder.id] = copy(reminder)
        self.log.append(reminder.id)

    def create(self, list_id: str, title: str, desc: str = "", completed: bool = False, due_date: datetime | None = None, priority: int = 0,
               flagged: bool = False, all_day: bool = False, time_zone: str | None = None) -> Any:
        reminder = SimpleNamespace(id=f"R{len(self.items) + 1}", list_id=list_id, title=title, desc=desc, completed=completed, completed_date=None,
                                   due_date=due_date, all_day=all_day, time_zone=time_zone, priority=priority, flagged=flagged, deleted=False,
                                   recurrence_rule_ids=[])
        self.write(reminder)
        return reminder

    def update(self, reminder: Any) -> None:
        self.write(reminder)

    def delete(self, reminder: Any) -> None:
        reminder.deleted = True
        self.write(reminder)

    def sync_cursor(self) -> str:
        return str(len(self.log))

    def iter_changes(self, since: str | None = None) -> Any:
        for rid in dict.fromkeys(self.log[int(since):]) if since is not None else list(self.items):
            yield SimpleNamespace(reminder_id=rid, reminder=copy(self.items[rid]))

    def recurrence_rules_for(self, _reminder: Any) -> list[Any]:
        return [SimpleNamespace(frequency=2, interval=1, occurrence_count=4, first_day_of_week=1)]  # weekly

    def create_recurrence_rule(self, reminder: Any, **rule: Any) -> None:
        assert rule == dict(frequency=2, interval=1, occurrence_count=4, first_day_of_week=1)
        reminder.recurrence_rule_ids = ["copied"]
        self.write(reminder)


def check_login() -> None:
    from tempfile import TemporaryDirectory
    from unittest.mock import patch

    from pyicloud.exceptions import PyiCloudAPIResponseException, PyiCloudFailedLoginException

    with TemporaryDirectory() as directory:
        account = Path(directory) / "account"
        account.write_text("test@example.com")
        with patch.dict(globals(), ACCOUNT_FILE=account, ICLOUD_DIR=account.parent), patch("pyicloud.PyiCloudService") as service:
            nothing = {"pending": [], "cursor": None, "list": ""}
            api = service.return_value
            api.authenticate.side_effect = PyiCloudFailedLoginException("No session token available")
            assert answer(connect, nothing, "UTC") == {"error": "login", "copies": []}, "expired session must stop background sync"
            service.assert_called_once_with("test@example.com", cookie_directory=directory, authenticate=False)
            api.authenticate.assert_called_once_with()

            def offline() -> None:
                try:
                    raise PyiCloudFailedLoginException("Invalid authentication token") from PyiCloudAPIResponseException("a secret response", 503)
                except PyiCloudFailedLoginException:
                    raise PyiCloudFailedLoginException("No password set") from None

            api.authenticate.side_effect = offline
            out = answer(connect, nothing, "UTC")
            assert out["error"] == "temporary", "network failures must remain retryable"
            assert "PyiCloudAPIResponseException (503)" in out["message"] and "secret" not in out["message"]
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
    """What needs pyicloud, and a round by itself; the rounds against the store are the shell's tests (dayline/tests.rs)."""
    from unittest.mock import patch

    check_login()
    cloud = FakeReminders()
    later = date.today() + timedelta(days=3)

    def note(**fields: Any) -> dict[str, Any]:
        return {"id": 1, "day": "", "time": "", "text": "Gym", "done": "", "desc": "", "priority": 0, "flagged": False, "repeat": [], "list_id": "L0",
                "remote_id": "", "revision": 1, "copy_id": "", "deleted": False} | fields

    def sync(*pending: dict[str, Any], cursor: str | None = "0") -> dict[str, Any]:
        return json.loads(json.dumps(answer(lambda: cloud, {"pending": pending, "cursor": cursor, "list": "L0"}, "UTC")))

    assert sync(note(), cursor=None)["result"]["pushed"] == [] and not cloud.items  # the first round only reads
    # an all-day and a timed note come back as they went
    for time in ("", "18:00"):
        [[_, _, back]] = sync(note(day=later.isoformat(), time=time, list_id="gone"))["result"]["pushed"]
        assert (back["day"], back["time"], back["list_id"]) == (later.isoformat(), time, "L0")
    assert [cloud.items[rid].all_day for rid in ("R1", "R2")] == [True, False]

    # stopped while a reminder is created: it is still told
    create = cloud.create
    with patch.object(cloud, "create", side_effect=lambda **fields: stop() or create(**fields)), patch.dict(globals(), creating=False, stopped=False):
        out = sync(note())
    assert out["copies"] == [[1, "R3"]] and out["message"].startswith("Stopped"), out

    # a failed move never drops the original; a retry goes on with the copy
    source = cloud.create("L0", "Gym")
    source.recurrence_rule_ids = ["rule"]
    cloud.write(source)
    moved, copies = note(remote_id=source.id, list_id="L1", repeat=[2, 1]), []
    for failure in ("create", "create_recurrence_rule", "delete", "sync_cursor"):
        with patch.object(cloud, failure, side_effect=Stopped if failure == "delete" else OSError("offline")):
            out = sync(moved)
        copies += out["copies"]
        moved["copy_id"] = dict(copies).get(1, "")
        assert out["error"] == "temporary" and "offline" not in out["message"]
        assert not cloud.items[source.id].deleted or failure == "sync_cursor"
    assert copies == [[1, "R5"]] and sync(moved)["result"]["pushed"][0][2]["remote_id"] == "R5"
    assert [(r.id, r.recurrence_rule_ids) for r in cloud.items.values() if r.list_id == "L1" and not r.deleted] == [("R5", ["copied"])]
    assert sync(note(remote_id="R5", deleted=True))["result"]["pushed"] == [[1, 1, None]] and cloud.items["R5"].deleted
    print("icloud.py: ok")


if __name__ == "__main__":
    if sys.argv[1:] == []:
        sync()
    elif sys.argv[1:] in (["login"], ["login", "--saved"]):
        try:
            login(saved="--saved" in sys.argv)
        except (EOFError, KeyboardInterrupt):
            sys.exit("iCloud sign-in cancelled.")
    elif sys.argv[1:] == ["--check"]:
        check()
    else:
        sys.exit(__doc__)
