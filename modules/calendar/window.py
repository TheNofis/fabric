"""Calendar panel: one per monitor, dropped from the bar clock. Under the month, Dayline's Up next:
what is coming (and what was missed) at a glance; a click opens that day in Dayline."""

from __future__ import annotations

from datetime import date, datetime, timedelta
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from gi.repository import Gdk, Gtk

from shared.ui.month import grid_days, month_start
from services import mock
from services.monitors import Monitor
from services.system import ClockState
from shared.ui import DateHeading, MonthView
from shared.widgets import cursor, flag, line, relative, text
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

    def _on_key_press(self, widget: Any, event: Gdk.EventKey) -> bool:
        if event.keyval == Gdk.KEY_Page_Up:
            self.shift(-1)
            return True
        if event.keyval == Gdk.KEY_Page_Down:
            self.shift(1)
            return True
        step = {Gdk.KEY_Left: -1, Gdk.KEY_Right: 1, Gdk.KEY_Up: -7, Gdk.KEY_Down: 7}.get(event.keyval)
        if step is not None and (focus := self.get_focus()):
            cells = [cell for cell, _ in self.grid.pages.pages[self.grid.pages.current]]
            if focus in cells:
                target = cells.index(focus) + step
                if 0 <= target < len(cells):
                    cells[target].grab_focus()
                    return True
                self.shift(-1 if step < 0 else 1)
                new_cells = [cell for cell, _ in self.grid.pages.pages[self.grid.pages.current]]
                new_cells[target % len(new_cells)].grab_focus()
                return True
        return super()._on_key_press(widget, event)

    def on_clock(self, now: datetime) -> None:
        if now.date() == self.today and self.heading.number.get_text():
            return
        following = self.month == month_start(self.today)
        self.today = now.date()
        self.render_next()  # also the heading's detail: the grid below already names the month
        self.show_month(self.today if following else self.month)

    def dayline(self) -> Any:
        """The Dayline module (built after the calendars): its notes and Up next."""
        return self.shell.modules.get("dayline")

    def open_day(self, day: date) -> None:
        if dayline := self.dayline():
            self.hide()
            dayline.window.show_day(day, self.monitor)

    def show_month(self, day: date, direction: int = 0) -> None:
        """direction: sign says which way the grid slides (0: in place)."""
        self.month = month_start(day)
        notes = self.dayline().notes.value if self.dayline() else []
        now = datetime.combine(self.today, datetime.now().time())
        busy = {n.day for n in notes if n.day and not n.done}
        late = {n.day for n in notes if n.overdue(now)}
        self.grid.render(self.month, grid_days(self.month), self.today, direction, away=self.month != month_start(self.today),
                       marks=lambda cell: {"busy": cell.isoformat() in busy, "overdue": cell.isoformat() in late})

    def render_next(self) -> None:
        dayline = self.dayline()
        shown = dayline.notes.value if dayline else []  # the visible notes: no tombstones
        now = datetime.combine(self.today, datetime.now().time())
        today = [n for n in shown if n.day == self.today.isoformat() and not n.done]
        late = sum(n.overdue(now) for n in shown)
        detail = f"{len(today)} note{'s' if len(today) != 1 else ''} today" if today else "Nothing today"
        self.heading.set_day(self.today, f"{detail} · {late} missed" if late else detail)
        for child in self.next.get_children():
            child.destroy()
        coming = dayline.up_next(now) if dayline else []
        self.next.set_visible(bool(coming))
        for note in coming:
            day = date.fromisoformat(note.day)
            when = text(f"{relative(day, self.today) if abs((day - self.today).days) < 2 else f'{day:%a %d}'} {note.time}".strip(), "cal-when", xalign=0)
            label = line(note.text, "cal-text")  # the grid, not a long note, sets the width
            row = cursor(Button(child=Box(spacing=10, children=[when, label]), style_classes=("cal-note",), on_clicked=lambda *_, day=day: self.open_day(day)), "pointer")
            flag(row, "overdue", note.overdue(now))
            self.next.add(row)
        self.next.show_all()
