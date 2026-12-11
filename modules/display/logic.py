"""Display without GTK: how a setting reads."""

from __future__ import annotations


def shown(key: str, value: int) -> str:
    if key == "warmth":
        return "Neutral" if value >= 6500 else f"{value}K"
    return f"{value}%"


def check() -> None:
    assert [shown("warmth", 6500), shown("warmth", 4000), shown("brightness", 90)] == ["Neutral", "4000K", "90%"]
