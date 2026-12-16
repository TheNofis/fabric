"""Claude plan limits every 60s, from the endpoint behind Claude Code's /usage. Polled in a thread
in-process; the numbers come back to the main loop.

Reads the OAuth token Claude Code keeps in ~/.claude/.credentials.json on every poll and never
refreshes it (that would rotate the refresh token under Claude Code). On failure the last good
numbers are repeated with an "error": login (token missing/expired) or offline.
"""

from __future__ import annotations

import json
import threading
import time
import urllib.error
import urllib.request
from datetime import datetime
from pathlib import Path

from gi.repository import GLib

from services import mock
from services.state import State

CREDENTIALS = Path.home() / ".claude" / ".credentials.json"
URL = "https://api.anthropic.com/api/oauth/usage"
INTERVAL = 60


def window(data: dict, key: str, kind: str) -> dict | None:
    limit = data.get(key) or {}
    if limit.get("utilization") is None:
        return None
    severity = next((item.get("severity") for item in data.get("limits") or [] if item.get("kind") == kind), "normal")
    resets = limit.get("resets_at")
    return {
        "pct": round(limit["utilization"]),
        "resets": int(datetime.fromisoformat(resets).timestamp()) if resets else 0,
        "severity": severity or "normal",
    }


def parse(data: dict) -> dict:
    rows = (data.get("seven_day_breakdown") or {}).get("rows") or []
    return {
        "session": window(data, "five_hour", "session"),
        "week": window(data, "seven_day", "weekly_all"),
        "sources": [[row["display_name"], row["percent"]] for row in rows if row.get("percent")],
    }


def poll() -> dict:
    try:
        oauth = json.loads(CREDENTIALS.read_text())["claudeAiOauth"]
        plan = oauth.get("subscriptionType", "")
        if oauth.get("expiresAt", 0) / 1000 < time.time() or not oauth.get("accessToken"):
            return {"error": "login", "plan": plan}
    except (OSError, ValueError, KeyError, TypeError, AttributeError, OverflowError):
        return {"error": "login"}
    request = urllib.request.Request(URL, headers={
        "Authorization": f"Bearer {oauth['accessToken']}",
        "anthropic-beta": "oauth-2025-04-20",
        "User-Agent": "claude-code/2.1.283",  # the endpoint 429s any other client
    })
    try:
        with urllib.request.urlopen(request, timeout=15) as response:
            data = parse(json.load(response))
    except urllib.error.HTTPError as error:
        return {"error": "login" if error.code in (401, 403) else "offline"}
    except (OSError, ValueError, TypeError, KeyError, AttributeError, OverflowError):
        return {"error": "offline"}
    return {**data, "plan": plan, "at": int(time.time()), "error": ""}


class Usage(State):
    """value: {"session", "week", "sources", "plan", "at", "error"}; {} until the first poll."""

    def __init__(self):
        super().__init__({})
        if mock.ENABLED:
            self.emit(mock.json_for("claude"))
            return
        threading.Thread(target=self.loop, daemon=True).start()

    def loop(self) -> None:
        last: dict = {}
        while True:
            last = {**last, **poll()}
            GLib.idle_add(self.emit, last)
            time.sleep(INTERVAL)


def check() -> None:
    from unittest.mock import patch

    with patch("pathlib.Path.read_text", return_value='{"claudeAiOauth":null}'), patch("urllib.request.urlopen") as request:
        assert poll() == {"error": "login"}
        request.assert_not_called()
    with patch("pathlib.Path.read_text", return_value='{"claudeAiOauth":{"accessToken":"mock","expiresAt":9999999999999}}'), patch("urllib.request.urlopen") as request:
        request.return_value.__enter__.return_value.read.return_value = '{"five_hour":{"utilization":1,"resets_at":"bad"}}'
        assert poll() == {"error": "offline"}
