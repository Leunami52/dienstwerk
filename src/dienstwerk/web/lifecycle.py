"""Stop the local server once no browser tab is open any more (closing the browser ends Dienstwerk).

Every page reports in regularly ("alive", with an id per tab kept in sessionStorage) and says goodbye when it is
closed or left ("bye", via navigator.sendBeacon). Moving between pages of the app is a goodbye followed at once by
a new "alive" of the same tab, so the server only stops after a short grace period without any tab. A tab that
vanished without a goodbye (browser crash) counts as gone after TIMEOUT; it is generous because browsers throttle
timers in background tabs to about once a minute.

The clock is monotonic: on Linux it doesn't advance while the computer sleeps, so waking up never ends the app.
Nothing stops before the first tab has reported in (e.g. started with --no-browser).
"""

from __future__ import annotations

import threading
import time
from collections.abc import Callable

HEARTBEAT_SECONDS = 20   # how often a page reports in (app.js)
TIMEOUT = 150            # a tab without any sign of life for this long counts as closed
GRACE = 8                # after the last tab is gone: wait this long for a new page before stopping


class TabWatch:
    def __init__(self, *, timeout: float = TIMEOUT, grace: float = GRACE,
                 clock: Callable[[], float] = time.monotonic) -> None:
        self.timeout, self.grace, self.clock = timeout, grace, clock
        self._tabs: dict[str, float] = {}
        self._last_event: float | None = None
        self._lock = threading.Lock()

    def alive(self, tab: str) -> None:
        with self._lock:
            now = self.clock()
            self._tabs[tab[:64]] = now
            self._last_event = now

    def bye(self, tab: str) -> None:
        with self._lock:
            self._tabs.pop(tab[:64], None)
            self._last_event = self.clock()

    def open_tabs(self) -> int:
        with self._lock:
            now = self.clock()
            return sum(1 for seen in self._tabs.values() if now - seen < self.timeout)

    def should_stop(self) -> bool:
        with self._lock:
            if self._last_event is None:
                return False                  # no page has ever reported in
            now = self.clock()
            if any(now - seen < self.timeout for seen in self._tabs.values()):
                return False
            return now - self._last_event >= self.grace


def watch(tabs: TabWatch, stop: Callable[[], None], *, interval: float = 2.0) -> threading.Thread:
    """Background thread calling `stop` once when the last tab is gone."""
    def run() -> None:
        while True:
            time.sleep(interval)
            if tabs.should_stop():
                stop()
                return

    thread = threading.Thread(target=run, name="tab-watch", daemon=True)
    thread.start()
    return thread
