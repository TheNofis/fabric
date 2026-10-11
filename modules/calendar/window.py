"""Calendar panel: one per monitor, dropped from the bar clock. Under the month, Dayline's Up next:
what is coming (and what was missed) at a glance; a click opens that day in Dayline."""

from __future__ import annotations

from datetime import date, datetime
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from gi.repository import Gdk, Gtk, Pango

from shared.ui.month import grid_days, month_start
from services import mock
from services.monitors import Monitor
from modules.dayline.store import up_next
from modules.dayline.times import relative
from services.system import ClockState
from shared.ui import DateHeading, MonthView
from shared.widgets import flag, text
from shared.window import BarPanel


class CalendarWindow(BarPanel):
    def __init__(self, monitor: Monitor, clock: ClockState, shell: Any):
        self.shell = shell  # Dayline is built after the calendars: read it lazily
        self.today = mock.now().date()
        self.month = month_start(self.today)
        self.heading = DateHeading()
        self.grid = MonthView(lambda: self.show_month(self.today, self.today.toordinal() - self.month.toordinal()), self.shift, self.open_day)
        self.next = Box(orientation="v", spacing=2, style_classes=("cal-next",))
        self.next.set_no_show_all(True)  # render_next() owns it: hidden with nothing coming
        super().__init__(monitor, "calendar", Box(orientation="v", spacing=14, style_classes=("popup", "cal"), children=[self.heading, self.grid, self.next]))
        self.add_events(Gdk.EventMask.SCROLL_MASK)
        self.connect("scroll-event", self.on_scroll)
        self.connect("show", lambda *_: (self.show_month(self.today), self.render_next()))
        clock.subscribe(self.on_clock)

    def shift(self, months: int) -> None:
        self.show_month(month_start(self.month, months), months)

    def on_scroll(self, _window: Gtk.Widget, event: Gdk.EventScroll) -> bool:
        if event.direction in (Gdk.ScrollDirection.UP, Gdk.ScrollDirection.DOWN):
            self.shift(-1 if event.direction == Gdk.ScrollDirection.UP else 1)
        return True

    def on_clock(self, now: datetime) -> None:
        if now.date() == self.today and self.heading.number.get_text():
            return
        following = self.month == month_start(self.today)
        self.today = now.date()
        self.render_next()  # also the heading's detail: the grid below already names the month
        self.show_month(self.today if following else self.month)

    def open_day(self, day: date) -> None:
        if dayline := self.shell.modules.get("dayline"):
            self.hide()
            dayline.window.show_day(day)

    def show_month(self, day: date, direction: int = 0) -> None:
        """direction: sign says which way the grid slides (0: in place)."""
        self.month = month_start(day)
        notes = getattr(self.shell.modules.get("dayline"), "notes", None)
        now = datetime.combine(self.today, datetime.now().time())
        busy = {n.day for n in notes.value if n.day and not n.done and not n.deleted} if notes else set()
        late = {n.day for n in notes.value if n.overdue(now)} if notes else set()
        self.grid.render(self.month, grid_days(self.month), self.today, direction, away=self.month != month_start(self.today),
                       marks=lambda cell: {"busy": cell.isoformat() in busy, "overdue": cell.isoformat() in late})

    def render_next(self) -> None:
        notes = getattr(self.shell.modules.get("dayline"), "notes", None)
        shown = [n for n in notes.value if not n.deleted] if notes else []
        now = datetime.combine(self.today, datetime.now().time())
        today = [n for n in shown if n.day == self.today.isoformat() and not n.done]
        late = sum(n.overdue(now) for n in shown)
        detail = f"{len(today)} note{'s' if len(today) != 1 else ''} today" if today else "Nothing today"
        self.heading.set_day(self.today, f"{detail} · {late} missed" if late else detail)
        for child in self.next.get_children():
            child.destroy()
        coming = up_next(shown, now)
        self.next.set_visible(bool(coming))
        for note in coming:
            day = date.fromisoformat(note.day)
            when = text(f"{relative(day, self.today) if abs((day - self.today).days) < 2 else f'{day:%a %d}'} {note.time}".strip(), "cal-when", xalign=0)
            label = text(note.text, "cal-text", xalign=0)
            label.set_ellipsize(Pango.EllipsizeMode.END)
            label.set_max_width_chars(1)  # the grid, not a long note, sets the width
            label.set_hexpand(True)
            row = Button(child=Box(spacing=10, children=[when, label]), style_classes=("cal-note",), on_clicked=lambda *_, day=day: self.open_day(day))
            row.set_can_focus(False)
            flag(row, "overdue", note.overdue(now))
            self.next.add(row)
        self.next.show_all()
