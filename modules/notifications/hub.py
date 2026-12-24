"""The notification stack and the notification center (Fabric's D-Bus service behind them)."""

from __future__ import annotations

import time
from datetime import date, datetime
from itertools import groupby
from typing import Callable
from types import SimpleNamespace

from fabric.notifications import Notifications
from fabric.widgets.box import Box
from fabric.widgets.button import Button
from fabric.widgets.revealer import Revealer
from gi.repository import Gdk, GLib, Gtk

from modules.notifications import record as history
from modules.notifications.card import NotificationCard
from modules.notifications.record import NotificationRecord, from_notification
from services.monitors import Monitor
from services import mock
from services.tether import code_in
from services.paths import STATE
from services.state import State
from shared.constants import CONTENT_GAP, POPUP_TOP
from shared.ui import Confirm
from services.proc import copy_text
from shared.widgets import cursor, day_label, flag, line, slide, text
from shared.window import BarPanel, Centered, OverlayWindow, PopupScroll, PopupWindow, focused_monitor

MAX_POPUPS = 4
MAX_HISTORY = 50
HOVER_LIMIT = 10  # s: a popup that opens under a resting pointer, or misses the leave, must still go away
DND_FILE = STATE / "dnd"


def groups(records: list[NotificationRecord]) -> list[tuple[date, list[list[NotificationRecord]]]]:
    """Newest-first records -> per day, one stack per sender (app and title: a chat's title is the person),
    each stack where its newest card falls."""
    days = []
    for day, of_day in groupby(records, key=lambda record: datetime.fromtimestamp(record.time).date()):
        stacks: dict[tuple[str, str], list[NotificationRecord]] = {}
        for record in of_day:
            stacks.setdefault((record.app, record.title), []).append(record)
        days.append((day, list(stacks.values())))
    return days


class NotificationHub:
    def __init__(self, monitor: Monitor):
        self.reply: Callable[[NotificationRecord], bool] | None = None  # set by Messages: tether's Reply opens it
        self.records: list[NotificationRecord] = []
        self.history_widgets: dict[int, NotificationCard] = {}  # made on the first render that shows them, then kept: render() only regroups
        self.expanded: set[tuple[str, str]] = set()  # stacks opened with "N more"
        self.popup_widgets: dict[int, NotificationCard] = {}
        self.timers: dict[int, int] = {}
        self.deadlines: dict[int, tuple[float, float]] = {}  # id -> (monotonic end, timeout s)
        self.paused: dict[int, tuple[float, float]] = {}  # hovered: id -> (remaining s, timeout s)
        self.progress_timer = 0
        self.save_timer = 0
        self.dnd = False if mock.ENABLED else DND_FILE.exists()
        self.dnd_state = State(self.dnd)
        self.history = Box(orientation="v", spacing=10)
        self.empty = text("No notifications", "notification-empty")
        self.empty.set_no_show_all(True)
        self.empty.show()
        self.history.pack_end(self.empty, True, True, 0)
        self.popups = Box(orientation="v", spacing=8, style_classes=("notification-stack",))
        self.dnd_label = text("󰂛" if self.dnd else "󰂚")
        self.dnd_button = cursor(Button(
            child=self.dnd_label,
            style_classes=("notification-action", *(('active',) if self.dnd else ())),
            on_clicked=lambda *_: self.toggle_dnd(),
        ), "pointer")
        self.dnd_button.get_accessible().set_name("Disable Focus" if self.dnd else "Enable Focus")
        self.dnd_button.set_tooltip_text("Do not disturb: on" if self.dnd else "Do not disturb: off")
        # clearing is unrecoverable: the first click grows the icon into a red "Clear N?" pill, the second clears
        self.clear_label = text("", "notification-clear-label")
        self.clear_reveal = Revealer(child=self.clear_label, transition_type="slide-left", transition_duration=160)
        self.clear_button = cursor(Button(
            child=Box(h_align="center", children=[text("󰃢"), self.clear_reveal]),  # centered: the folded label is 0px wide
            tooltip_text="Clear all",
            style_classes=("notification-action", "notification-clear"),
        ), "pointer")
        self.clear_button.get_accessible().set_name("Clear all notifications")
        self.clear_confirm = Confirm(self.clear_button, self.clear, self.on_arm_clear)
        self.clear_button.set_sensitive(False)
        for button in (self.dnd_button, self.clear_button):
            button.set_valign(Gtk.Align.CENTER)
        # the bar already shows the clock: the head names the panel and how much is in it
        self.count_label = text("", "notification-center-count", xalign=0)
        self.count_label.set_no_show_all(True)
        history_scroll = PopupScroll(self.history, -1)
        center_body = Box(
            orientation="v",
            spacing=8,
            style_classes=("notification-center",),
            children=[
                Box(
                    spacing=10,
                    style_classes=("notification-center-head",),
                    children=[
                        Box(orientation="v", h_expand=True, v_align="center", children=[text("Notifications", "ui-title", xalign=0), self.count_label]),
                        self.dnd_button,
                        self.clear_button,
                    ],
                ),
                history_scroll,
            ],
        )
        self.popup_scroll = PopupScroll(self.popups, monitor.height - POPUP_TOP - CONTENT_GAP)
        self.popup_window = OverlayWindow(
            monitor,
            title="fabric-notification-popups",
            anchor="top right",
            margin=(POPUP_TOP, CONTENT_GAP, 0, 0),
            size=(380, -1),
            child=self.popup_scroll,
        )
        class CenterWindow(PopupWindow):
            def move_to_monitor(self, mon: Monitor | None) -> None:
                super().move_to_monitor(mon)
                if mon is not None:
                    self.center_clearance = mon.width // 2 - CONTENT_GAP - self.get_size_request()[0]
                    # The header and the frame stay in place as the history scrolls.
                    history_scroll.set_max_content_height(min(720, mon.height - POPUP_TOP - CONTENT_GAP) - 90)

        self.center_window = CenterWindow(
            monitor,
            title="fabric-notification-center",
            dismissible=True,
            anchor="top right",
            margin=(POPUP_TOP, CONTENT_GAP, 0, 0),
            size=(408, -1),
            child=center_body,
        )
        self.center_window.move_to_monitor(monitor)
        self.center_window.connect("hide", lambda *_: self.clear_confirm.arm(False))
        self.center_window.connect("show", lambda *_: self.render())  # "Today" and "Yesterday" move at midnight
        Centered.add(self.center_window)
        self.service = SimpleNamespace(notifications={}) if mock.ENABLED else Notifications(on_notification_added=self.add)
        # closed by the app (CloseNotification) or by us: drop the popup, keep history
        if not mock.ENABLED:
            self.service.connect("notification-removed", lambda _service, nid: self.remove_popup(nid))
            self.restore()

    def card(self, record: NotificationRecord, center: bool) -> NotificationCard:
        card = NotificationCard(record, center, self.activate, self.close)
        # a link opens the browser: drop the center's grab so it takes focus
        card.body.connect("activate-link", lambda *_: self.center_window.hide() or False)
        return card

    def add_history(self, record: NotificationRecord, render: bool = True) -> None:
        self.records.insert(0, record)
        if render:
            self.render()

    def render(self) -> None:
        """Day headings, then a stack per sender: its newest card and "N more" for the rest.
        Only while the center is open: it renders again on show."""
        if not self.center_window.get_visible():
            return
        for card in self.history_widgets.values():
            if parent := card.get_parent():
                parent.remove(card)
        for child in self.history.get_children():
            if child is not self.empty:
                child.destroy()
        today = mock.now().date()
        for day, stacks in groups(self.records):
            self.history.pack_start(text(day_label(day, today), "notification-day", xalign=0), False, False, 0)
            for stack in stacks:
                self.history.pack_start(self.stack(stack), False, False, 0)
        self.history.show_all()
        self.empty.set_visible(not self.records)
        self.clear_button.set_sensitive(bool(self.records))
        senders = len({record.app for record in self.records})
        self.count_label.set_text(f"{len(self.records)} from {senders} app{'s' if senders > 1 else ''}" if self.records else "")
        self.count_label.set_visible(bool(self.records))  # empty, it would push the title off the buttons' line

    def stack(self, records: list[NotificationRecord]) -> Box:
        key = (records[0].app, records[0].title)
        opened = key in self.expanded
        shown = records if opened else records[:1]
        for record in shown:
            if record.id not in self.history_widgets:
                self.history_widgets[record.id] = self.card(record, True)
        box = Box(orientation="v", spacing=6, children=[self.history_widgets[record.id] for record in shown])
        if len(records) > 1:
            def toggle(*_: object) -> None:
                self.expanded.symmetric_difference_update({key})
                self.render()

            # ellipsized: a long sender name must not widen the center
            more = line("Show less" if opened else f"{len(records) - 1} more from {records[0].title or 'this app'}", chars=40)
            more.set_hexpand(False)
            box.add(cursor(Button(child=more, style_classes=("notification-more",), h_align="start", on_clicked=toggle), "pointer"))
        return box

    def save(self) -> None:
        # coalesce bursts (clear all, a spammy sender) into one write
        if not mock.ENABLED and not self.save_timer:
            self.save_timer = GLib.timeout_add(500, self.flush)

    def flush(self) -> bool:
        if self.save_timer:
            GLib.source_remove(self.save_timer)
            self.save_timer = 0
        history.save(self.records)
        return False

    def restore(self) -> None:
        for record in history.load():
            self.add_history(record, render=False)
        self.render()

    def add(self, service: Notifications, notification_id: int) -> None:
        notification = service.get_notification_from_id(notification_id)
        if not notification:
            return
        # Fabric always allocates a new id, so honour replaces_id ourselves
        # (volume/progress notifications would otherwise pile up).
        if notification.replaces_id:
            service.remove_notification(notification.replaces_id)
            self.remove_record(notification.replaces_id)
        record = from_notification(notification)
        self.add_history(record)
        for old in self.records[MAX_HISTORY:]:
            self.close(old)
        self.save()
        timeout = notification.timeout if notification.timeout > 0 else 8000
        # do-not-disturb holds back everything but critical (low battery and the like); hyprlock covers popups itself
        if not self.dnd or record.urgency == 2:
            while len(self.popup_widgets) >= MAX_POPUPS:  # a burst: the oldest yields, it stays in the center
                self.remove_popup(next(iter(self.popup_widgets)))
            popup = self.card(record, False)
            popup.add_events(Gdk.EventMask.ENTER_NOTIFY_MASK | Gdk.EventMask.LEAVE_NOTIFY_MASK)
            popup.connect("enter-notify-event", lambda _w, event: self.hover(record.id, True, event))
            popup.connect("leave-notify-event", lambda _w, event: self.hover(record.id, False, event))
            revealer = slide(popup, "down")
            self.popups.pack_start(revealer, False, False, 0)
            self.popup_widgets[record.id] = popup
            revealer.show_all()
            revealer.reveal()  # animates only if the window is already mapped
            if target := focused_monitor():
                self.popup_window.move_to_monitor(target)
                self.popup_scroll.set_max_content_height(target.height - POPUP_TOP - CONTENT_GAP)
            self.popup_window.show_all()  # a handful of popups, cheap
            if not record.persistent:
                self.arm(record.id, timeout / 1000, timeout / 1000)

    def arm(self, notification_id: int, remaining: float, total: float) -> None:
        self.deadlines[notification_id] = (time.monotonic() + remaining, total)
        self.timers[notification_id] = GLib.timeout_add(int(remaining * 1000), self.expire, notification_id)
        if not self.progress_timer:
            # frame clock, not a fixed timer: the bar moves once per vsync instead of stepping
            self.progress_timer = self.popup_window.add_tick_callback(lambda *_: self.tick_progress())

    def hover(self, notification_id: int, inside: bool, event: Gdk.EventCrossing) -> bool:
        if event.detail == Gdk.NotifyType.INFERIOR:  # pointer moved onto the close button, still inside
            return False
        if inside and (deadline := self.deadlines.pop(notification_id, None)):
            GLib.source_remove(self.timers[notification_id])
            self.paused[notification_id] = (deadline[0] - time.monotonic(), deadline[1])
            self.timers[notification_id] = GLib.timeout_add(HOVER_LIMIT * 1000, self.expire, notification_id)
        elif not inside and (paused := self.paused.pop(notification_id, None)):
            GLib.source_remove(self.timers[notification_id])
            self.arm(notification_id, max(paused[0], 1.5), paused[1])  # never vanish the instant the pointer leaves
        return False

    def tick_progress(self) -> bool:
        # one shared frame callback for all popups; stops itself when the stack is empty
        if not self.deadlines:
            self.progress_timer = 0
            return False
        now = time.monotonic()
        for notification_id, (end, total) in self.deadlines.items():
            if widget := self.popup_widgets.get(notification_id):
                widget.progress.set_fraction(max(end - now, 0) / total)
        return True

    def expire(self, notification_id: int) -> bool:
        # only the popup expires: closing on the bus makes the sender drop its actions,
        # and clicking the card in the center would then do nothing
        self.timers.pop(notification_id, None)
        self.remove_popup(notification_id)
        return False

    def remove_popup(self, notification_id: int) -> None:
        self.deadlines.pop(notification_id, None)
        self.paused.pop(notification_id, None)
        if timer := self.timers.pop(notification_id, None):
            GLib.source_remove(timer)
        if widget := self.popup_widgets.pop(notification_id, None):
            if not self.deadlines and self.progress_timer:
                self.popup_window.remove_tick_callback(self.progress_timer)
                self.progress_timer = 0
            revealer = widget.get_parent()
            if self.popup_widgets:
                revealer.unreveal()  # slide this card out, the rest of the stack stays
                GLib.timeout_add(revealer.get_transition_duration(), lambda: revealer.destroy() or False)
            else:
                # unmap before emptying the window so the compositor animates the last card, not a blank
                self.popup_window.hide()
                revealer.destroy()

    def remove_record(self, notification_id: int) -> None:
        self.records = [record for record in self.records if record.id != notification_id]
        if widget := self.history_widgets.pop(notification_id, None):
            widget.destroy()
        self.render()
        self.remove_popup(notification_id)
        self.save()

    def on_arm_clear(self, on: bool) -> None:
        # Confirm disarms after 3s or when the pointer leaves the button; closing the center does too
        if on:
            self.clear_label.set_text(f"Clear {len(self.records)}?")
        self.clear_button.get_accessible().set_name(self.clear_label.get_text() if on else "Clear all notifications")
        self.clear_reveal.set_reveal_child(on)
        self.clear_button.set_tooltip_text(None if on else "Clear all")

    def activate(self, record: NotificationRecord, action: str) -> None:
        code = code_in(f"{record.title} {record.body}") if action == "copy-code" else None
        if code:  # copied here, so the card closes with it
            copy_text(code, sensitive=True)
            self.close(record)
            return
        if action == "reply" and self.reply and record.app.lower() in ("tether", "iphone") and self.reply(record):
            self.center_window.hide()
            self.close(record)  # answered in the Messages panel instead of tether's own window
            return
        if action:
            self.service.invoke_notification_action(record.id, action)
            self.center_window.hide()  # drop the grab so the opened window takes input
            self.close(record)  # one-shot: the sender drops the notification after its action
            return
        self.remove_popup(record.id)
        if record.id in self.service.notifications:
            self.service.notifications[record.id].close("dismissed-by-user")

    def close(self, record: NotificationRecord) -> None:
        if record.id in self.service.notifications:
            self.service.notifications[record.id].close("dismissed-by-user")
        self.remove_record(record.id)

    def clear(self) -> None:
        self.clear_confirm.arm(False)
        for notification in list(self.service.notifications.values()):
            notification.close("dismissed-by-user")
        for record in self.records:
            self.remove_popup(record.id)
        for widget in self.history_widgets.values():
            widget.destroy()
        self.records, self.history_widgets = [], {}
        self.render()  # once, not per record
        self.save()

    def seed_mock(self) -> None:
        """Populate history without a D-Bus notification producer."""
        today = mock.now().replace(second=0, microsecond=0)
        for record in (
            NotificationRecord(9001, "Fabric", "Voice input ready", "Speak a phrase and it will be typed into the focused field.", 0, "", today.replace(hour=10, minute=29).timestamp()),
            NotificationRecord(9002, "Dayline", "Reminder in 30 minutes", "Ship the new shell panels", 0, "", today.replace(hour=10, minute=0).timestamp()),
            NotificationRecord(9003, "Claude", "Usage is on pace", "Session 63% · resets today 12:48", 0, "", today.replace(hour=9, minute=45).timestamp()),
        ):
            self.records.append(record)
            if record.id != 9003:
                popup = self.card(record, False)
                self.popups.add(slide(popup, "down"))
                self.popup_widgets[record.id] = popup
        self.popups.show_all()
        for revealer in self.popups.get_children():
            revealer.reveal()

    def toggle_dnd(self) -> None:
        self.dnd = not self.dnd
        if not mock.ENABLED:
            DND_FILE.touch() if self.dnd else DND_FILE.unlink(missing_ok=True)
        self.dnd_label.set_text("󰂛" if self.dnd else "󰂚")
        flag(self.dnd_button, "active", self.dnd)
        self.dnd_button.get_accessible().set_name("Disable Focus" if self.dnd else "Enable Focus")
        self.dnd_button.set_tooltip_text("Do not disturb: on" if self.dnd else "Do not disturb: off")
        self.dnd_state.emit(self.dnd)

    def toggle_center(self) -> None:
        if not self.center_window.get_visible():
            for panel in BarPanel.instances:
                panel.hide()
        self.center_window.toggle()


def check() -> None:
    from tempfile import TemporaryDirectory
    from pathlib import Path
    from unittest.mock import Mock, patch

    noon, yesterday = datetime(2026, 10, 11, 12).timestamp(), datetime(2026, 10, 10, 12).timestamp()
    records = [NotificationRecord(i, "vesktop", title, "", 0, "", at) for i, title, at in ((1, "A", noon), (2, "B", noon), (3, "A", noon), (4, "A", yesterday))]
    assert [(day.day, [[r.id for r in stack] for stack in stacks]) for day, stacks in groups(records)] == [(11, [[1, 3], [2]]), (10, [[4]])]

    # hovering pauses the countdown, but only up to HOVER_LIMIT; leaving resumes it
    hub = SimpleNamespace(timers={1: 11}, deadlines={1: (time.monotonic() + 2, 2.5)}, paused={}, expire=None, arm=Mock())
    with patch.object(GLib, "source_remove") as removed, patch.object(GLib, "timeout_add", return_value=12) as added:
        crossing = SimpleNamespace(detail=Gdk.NotifyType.ANCESTOR)
        for _ in range(2):  # a repeated enter must not extend the limit
            NotificationHub.hover(hub, 1, True, crossing)
        added.assert_called_once_with(HOVER_LIMIT * 1000, None, 1)
        assert hub.timers == {1: 12} and not hub.deadlines
        NotificationHub.hover(hub, 1, False, crossing)
        assert [call.args[0] for call in removed.call_args_list] == [11, 12] and not hub.paused
        hub.arm.assert_called_once()

    with TemporaryDirectory() as directory:
        bad = Path(directory) / "notifications.json"
        bad.write_text("{}")
        with patch.object(history, "HISTORY_FILE", bad):
            assert history.load() == []
            bad.write_text('[null, 1, "bad"]')
            assert history.load() == []
