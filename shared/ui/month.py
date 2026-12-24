"""Month grid that slides when the month turns, and the big date heading beside it."""

from __future__ import annotations

from collections.abc import Callable
from datetime import date, timedelta
from typing import Any

from fabric.widgets.box import Box
from fabric.widgets.button import Button
from gi.repository import Gdk, Gtk

from shared.ui.buttons import nav_button
from shared.widgets import cursor, flag, text

Cell = tuple[Gtk.Button, Gtk.Label]
MONDAY = date(2024, 1, 1)


def month_start(day: date, shift: int = 0) -> date:
    index = day.year * 12 + day.month - 1 + shift
    return date(index // 12, index % 12 + 1, 1)


def grid_days(month: date) -> list[date]:
    """Six Monday-first weeks covering the month, so the panel never changes height."""
    first = month - timedelta(days=month.weekday())
    return [first + timedelta(days=i) for i in range(42)]


class MonthPages(Gtk.Stack):
    """Two pages of 42 day cells: turning the month fills the hidden page and slides it in
    from the side it comes from, so the direction of travel is visible."""

    def __init__(self, make_cell: Callable[[int], Cell]):
        super().__init__(transition_duration=180)
        self.pages: list[list[Cell]] = []
        for name in ("a", "b"):
            grid = Gtk.Grid(column_homogeneous=True)
            cells = [make_cell(index) for index in range(42)]
            for index, (cell, _) in enumerate(cells):
                grid.attach(cell, index % 7, index // 7, 1, 1)
            self.add_named(grid, name)
            self.pages.append(cells)
        self.current = 0

    def show(self, direction: int, fill: Callable[[list[Cell]], None]) -> None:
        """direction > 0 a later month, < 0 an earlier one, 0 refreshes the visible page in place."""
        if direction:
            self.current ^= 1
        fill(self.pages[self.current])
        kind = Gtk.StackTransitionType
        self.set_visible_child_full("ab"[self.current], kind.SLIDE_LEFT if direction > 0 else kind.SLIDE_RIGHT if direction < 0 else kind.NONE)


class MonthView(Box):
    """Month title (a click goes back to today), arrows, Monday-first weekday heads and the sliding
    grid. The module owns the month: render() paints it, on_shift(±1) asks for the next or previous
    one, on_pick(day) reports a clicked cell."""

    def __init__(self, on_back: Callable[[], Any], on_shift: Callable[[int], Any], on_pick: Callable[[date], Any], focusable: bool = True):
        self.days: list[date] = []
        self.on_shift = on_shift
        self.title = text("", "ui-month-title", xalign=0)
        self.back = cursor(Button(style_classes=("ui-nav", "ui-month-back"), child=self.title, on_clicked=lambda *_: on_back()), "pointer")
        self.back.get_accessible().set_name("Return to today")
        if not focusable:
            self.back.set_can_focus(False)

        def make_cell(index: int) -> Cell:
            number = text("", "ui-day-num")
            cell = cursor(Button(style_classes=("ui-day-cell",), h_align="center", child=Box(orientation="v", children=[number, text("•", "ui-day-dot")]),
                                 on_clicked=lambda *_: on_pick(self.days[index])), "pointer")
            if not focusable:
                cell.set_can_focus(False)
            return cell, number

        self.pages = MonthPages(make_cell)
        heads = Gtk.Grid(column_homogeneous=True)  # same columns as the pages, so the initials line up
        for column in range(7):
            heads.attach(text((MONDAY + timedelta(days=column)).strftime("%a")[:2], "ui-month-head"), column, 0, 1, 1)
        super().__init__(orientation="v", spacing=6, children=[
            Box(children=[self.back, Box(h_expand=True), nav_button("󰅁", lambda *_: on_shift(-1), focusable=focusable), nav_button("󰅂", lambda *_: on_shift(1), focusable=focusable)]),
            Box(orientation="v", children=[heads, self.pages]),
        ])

    def move_day(self, focus: Gtk.Widget | None, key: int) -> bool:
        step = {Gdk.KEY_Left: -1, Gdk.KEY_Right: 1, Gdk.KEY_Up: -7, Gdk.KEY_Down: 7}.get(key)
        if not step or not focus:
            return False
        cells = [cell for cell, _ in self.pages.pages[self.pages.current]]
        if focus not in cells:
            return False
        # Adjacent six-week grids overlap. Keep the date, not the cell index.
        target = self.days[cells.index(focus)] + timedelta(days=step)
        if target not in self.days:
            self.on_shift(-1 if step < 0 else 1)
        self.pages.pages[self.pages.current][self.days.index(target)][0].grab_focus()
        return True

    def render(self, month: date, days: list[date], today: date, direction: int = 0, away: bool = False,
             marks: Callable[[date], dict[str, bool]] = lambda _day: {}) -> None:
        """days: the 42 cells from the Monday before `month`; away lights the title as a way back to today;
        marks(day) flags extra cell states (busy, selected, overdue) over outside and today."""
        self.days = days
        self.title.set_markup(f'{month:%B} <span fgalpha="76%">{month.year}</span>')
        flag(self.back, "away", away)
        self.back.set_sensitive(away)
        self.back.set_tooltip_text("Return to today" if away else None)

        def fill(cells: list[Cell]) -> None:
            for (cell, number), day in zip(cells, days, strict=True):
                number.set_text(str(day.day))
                states = marks(day)
                tags = [name for name, on in {"today": day == today, **states}.items() if on]
                cell.get_accessible().set_name(", ".join([f"{day:%A, %d %B %Y}", *tags]))
                flag(cell, "outside", day.month != month.month)
                flag(cell, "today", day == today)
                for name, on in states.items():
                    flag(cell, name, on)

        self.pages.show(direction, fill)


class DateHeading(Box):
    """A day as a big light numeral beside its weekday and a detail line (calendar, Dayline)."""

    def __init__(self):
        self.number = text("", "ui-date-day", xalign=0)
        self.weekday = text("", "ui-date-weekday", xalign=0)
        self.detail = text("", "ui-date-detail", xalign=0)
        super().__init__(spacing=12, children=[self.number, Box(orientation="v", spacing=2, v_align="center", children=[self.weekday, self.detail])])

    def set_day(self, day: date, detail: str) -> None:
        self.number.set_text(str(day.day))
        self.weekday.set_text(day.strftime("%A"))
        self.detail.set_text(detail)


def check() -> None:
    assert month_start(date(2026, 12, 15), 1) == date(2027, 1, 1)
    assert month_start(date(2026, 1, 31), -1) == date(2025, 12, 1)
    days = grid_days(date(2026, 9, 1))
    assert days[0] == date(2026, 8, 31) and days[0].weekday() == 0 and len(days) == 42
