"""Drive the Python 1.x Store from the Rust interop test (tests/interop_python.rs).

Usage: python python_store.py <join|open|add|list> <data_dir> <state_dir> <device> [date note]
Prints a JSON object: {"services": [[number, date, note], ...], "messages": [...]}.
"""

import datetime as dt
import json
import sys
from pathlib import Path

from dienstwerk.config import Device
from dienstwerk.domain import catalog, services
from dienstwerk.sync import store as store_mod
from dienstwerk.sync.store import Store

store_mod.ORPHAN_GRACE = dt.timedelta(0)

command, data_dir, state_dir, device = sys.argv[1:5]
with Store(Path(data_dir), Path(state_dir), Device(id=device, name=device)) as store:
    if command == "join":
        store.join()
    else:
        store.open()
    if command == "add":
        date, note = sys.argv[5:7]
        with store.transaction() as conn:
            venue = catalog.ensure_venue(conn, "Eidenberg")
            services.create_service(conn, date=date, venue_id=venue, note=note)
    with store.read() as conn:
        rows = [list(r) for r in conn.execute(
            "SELECT number, date, note FROM service WHERE deleted_at IS NULL ORDER BY number")]
    print(json.dumps({"services": rows, "messages": store.messages}, ensure_ascii=False))
