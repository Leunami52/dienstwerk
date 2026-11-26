"""Closing the browser ends Dienstwerk; a second start opens the running instance; a busy port is avoided (A4)."""

import http.cookiejar
import os
import re
import socket
import subprocess
import sys
import time
import urllib.parse
import urllib.request

import pytest

from dienstwerk.cli import main
from dienstwerk.web.lifecycle import TabWatch

from test_web import web  # noqa: F401  (fixture)


class Clock:
    def __init__(self) -> None:
        self.now = 1000.0

    def __call__(self) -> float:
        return self.now


# ---------------------------------------------------------------- the watcher

def test_nothing_stops_before_the_first_tab():
    clock = Clock()
    tabs = TabWatch(timeout=150, grace=8, clock=clock)
    clock.now += 10_000
    assert not tabs.should_stop()


def test_last_tab_closed_stops_after_grace():
    clock = Clock()
    tabs = TabWatch(timeout=150, grace=8, clock=clock)
    tabs.alive("a")
    tabs.alive("b")
    tabs.bye("a")
    clock.now += 60
    assert not tabs.should_stop() and tabs.open_tabs() == 1    # b still open (last heartbeat 60 s ago)
    tabs.bye("b")
    clock.now += 7
    assert not tabs.should_stop()
    clock.now += 1
    assert tabs.should_stop()


def test_navigating_between_pages_doesnt_stop():
    clock = Clock()
    tabs = TabWatch(timeout=150, grace=8, clock=clock)
    tabs.alive("a")
    tabs.bye("a")                 # leaving a page …
    clock.now += 0.3
    tabs.alive("a")               # … and the next one reports in
    clock.now += 100
    assert not tabs.should_stop()


def test_vanished_tab_counts_as_closed_after_timeout():
    clock = Clock()
    tabs = TabWatch(timeout=150, grace=8, clock=clock)
    tabs.alive("a")               # browser crashed: no goodbye
    clock.now += 149
    assert not tabs.should_stop()
    clock.now += 1
    assert tabs.should_stop()


# ---------------------------------------------------------------- web side

def test_pages_report_in_only_when_watched(web):
    page = web.client.get("/").get_data(as_text=True)
    assert 'name="tab-watch"' not in page                       # tests / --keep-running: no watcher
    tabs = TabWatch()
    app = web.client.application
    app.config["TAB_WATCH"] = tabs
    app.config["SHUTDOWN"] = lambda: None
    page = web.client.get("/").get_data(as_text=True)
    assert '<meta name="tab-watch" content="20">' in page
    token = re.search(r'name="csrf-token" content="([^"]+)"', page).group(1)
    assert web.client.post("/tab/alive", data={"tab": "t1", "csrf_token": token}).status_code == 204
    assert tabs.open_tabs() == 1
    assert web.client.post("/tab/bye", data={"tab": "t1", "csrf_token": token}).status_code == 204
    assert tabs.open_tabs() == 0
    assert web.client.post("/tab/alive", data={"tab": "t1"}).status_code == 400        # CSRF still enforced
    quit_page = web.client.post("/beenden", data={"csrf_token": token}).get_data(as_text=True)
    assert 'name="tab-watch"' not in quit_page


# ---------------------------------------------------------------- the real server process

def _free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


@pytest.fixture
def served(tmp_path):
    env = dict(os.environ, DIENSTWERK_CONFIG_DIR=str(tmp_path / "config"), DIENSTWERK_STATE_DIR=str(tmp_path / "state"))
    old = {k: os.environ.get(k) for k in ("DIENSTWERK_CONFIG_DIR", "DIENSTWERK_STATE_DIR")}
    os.environ.update({k: env[k] for k in old})
    try:
        assert main(["init", str(tmp_path / "Sync"), "--new", "--device-name", "laptop"]) == 0
    finally:
        for k, v in old.items():
            os.environ[k] = v
    procs = []

    def start(port: int, *extra: str, configured: bool = False) -> subprocess.Popen:
        """configured=True: the port comes from config.toml (then a busy port is avoided), else --port."""
        if configured:
            config = tmp_path / "config" / "config.toml"
            config.write_text(re.sub(r"(?m)^port = .*\n", "", config.read_text()) + f"port = {port}\n")
        args = [] if configured else ["--port", str(port)]
        proc = subprocess.Popen([sys.executable, "-m", "dienstwerk", "serve", "--no-browser", *args, *extra],
                                env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        procs.append(proc)
        return proc

    yield start
    for proc in procs:
        if proc.poll() is None:
            proc.kill()
            proc.wait()


def _wait_until_up(port: int, proc: subprocess.Popen, seconds: float = 15) -> None:
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            pytest.fail(f"server exited: {proc.stdout.read()}")
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/ping", timeout=1) as resp:
                if resp.read() == b"dienstwerk":
                    return
        except OSError:
            time.sleep(0.2)
    pytest.fail("server didn't start")


def test_closing_the_last_tab_ends_the_server(served):
    port = _free_port()
    proc = served(port)
    _wait_until_up(port, proc)
    opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
    page = opener.open(f"http://127.0.0.1:{port}/").read().decode()
    token = re.search(r'name="csrf-token" content="([^"]+)"', page).group(1)

    def post(path: str) -> None:
        opener.open(f"http://127.0.0.1:{port}{path}", data=urllib.parse.urlencode({"tab": "t", "csrf_token": token}).encode())

    post("/tab/alive")
    time.sleep(3)
    assert proc.poll() is None                                   # a tab is open: keeps running
    post("/tab/bye")
    assert proc.wait(timeout=20) == 0                            # grace (8 s) + check interval (2 s)
    assert "Dienstwerk läuft auf" in proc.stdout.read()


def test_second_start_opens_the_running_instance(served):
    port = _free_port()
    first = served(port)
    _wait_until_up(port, first)
    second = served(port)
    assert second.wait(timeout=20) == 0
    assert "läuft bereits" in second.stdout.read()
    assert first.poll() is None                                  # the first one keeps running


def test_busy_port_is_avoided(served):
    with socket.socket() as blocker:                             # another program holds the port
        blocker.bind(("127.0.0.1", 0))
        blocker.listen()
        port = blocker.getsockname()[1]
        strict = served(port, "--keep-running")                   # an explicit --port is honoured strictly …
        assert strict.wait(timeout=20) == 1 and "belegt" in strict.stdout.read()
        proc = served(port, "--keep-running", configured=True)   # … the configured one falls back to the next
        _wait_until_up(port + 1, proc)
        again = served(port, configured=True)                    # and a second start finds it there
        assert again.wait(timeout=20) == 0 and f"127.0.0.1:{port + 1}" in again.stdout.read()
