"""Disabled synthetic conversations and one manually run Shell keyboard probe."""

import json
import sys
import uuid
from datetime import datetime, timedelta
from pathlib import Path

root = Path(sys.argv[1])
project = Path(sys.argv[2])
(root / "runs").mkdir(parents=True, exist_ok=True)
(root / "Logs").mkdir(exist_ok=True)
now = datetime.now().astimezone().replace(microsecond=0)
routine = "keyboard-conversations"
records = []
ids = {}
for index, name in enumerate(("alpha", "beta", "gamma", "delta", "epsilon")):
    started = now - timedelta(minutes=index + 2)
    if index >= 2:
        started -= timedelta(days=1)
    ended = started + timedelta(seconds=1)
    log = root / "Logs" / (name + ".log")
    log.write_text("Synthetic keyboard transcript.\n", encoding="utf-8")
    size = log.stat().st_size
    rows = [
        {"version": 1, "type": "header", "logSize": size},
        {
            "version": 1,
            "type": "item",
            "logSize": size,
            "id": 0,
            "kind": "agent",
            # Delta's excerpt wraps, so its row grows after "Loading last message…" is measured.
            "text": "Keyboard sample "
            + name
            + (" with a longer last message that wraps onto a second line" if name == "delta" else ""),
            "complete": True,
        },
    ]
    Path(str(log) + ".chat.jsonl").write_text(
        "".join(json.dumps(row) + "\n" for row in rows), encoding="utf-8"
    )
    ids[name] = str(uuid.uuid4()).upper()
    record = {
        "id": ids[name],
        "routineID": routine,
        "trigger": "manual",
        "harness": "antigravity",
        "startedAt": started.isoformat(),
        "endedAt": ended.isoformat(),
        "outcome": {"failed": {"exitCode": 1}}
        if name == "gamma"
        else {"succeeded": {}},
        "logPath": str(log),
        "sessionID": "synthetic-keyboard-" + name,
    }
    if name not in {"delta", "epsilon"}:
        record["readAt"] = ended.isoformat()
    if name == "beta":
        record["attention"] = "Synthetic reply requested."
    records.append(record)
# A long read history exercises the section header while the list scrolls.
for index in range(24):
    record = records[0].copy()
    started = now - timedelta(days=2, minutes=index + 2)
    ended = started + timedelta(seconds=1)
    record.update(
        id=str(uuid.uuid4()).upper(),
        startedAt=started.isoformat(),
        endedAt=ended.isoformat(),
        readAt=ended.isoformat(),
        sessionID=f"synthetic-keyboard-history-{index}",
    )
    records.append(record)
ids["oldest"] = records[-1]["id"]
# The newest history session holds a transcript several pages long for Page keys.
long_log = root / "Logs" / "long.log"
long_log.write_text("Synthetic long transcript.\n", encoding="utf-8")
long_size = long_log.stat().st_size
long_rows = [{"version": 1, "type": "header", "logSize": long_size}] + [
    {
        "version": 1,
        "type": "item",
        "logSize": long_size,
        "id": index,
        "kind": "agent",
        "text": f"Long keyboard paragraph {index + 1}.",
        "complete": True,
    }
    for index in range(80)
]
Path(str(long_log) + ".chat.jsonl").write_text(
    "".join(json.dumps(row) + "\n" for row in long_rows), encoding="utf-8"
)
records[5]["logPath"] = str(long_log)
ids["long"] = records[5]["id"]
(root / "runs" / (routine + ".json")).write_text(json.dumps(records), encoding="utf-8")
(root / "runs/keyboard-running.json").write_text("[]", encoding="utf-8")
(root / "keyboard-ids.json").write_text(json.dumps(ids), encoding="utf-8")
(root / "routines.json").write_text(
    json.dumps(
        [
            {
                "id": routine,
                "name": "Keyboard conversations",
                "harness": "antigravity",
                "enabled": False,
                "schedule": "0 9 * * *",
                "workingDirectory": str(project),
                "prompt": "Read the synthetic report.",
            },
            {
                "id": "keyboard-running",
                "name": "Keyboard running",
                "harness": "shell",
                "enabled": False,
                "schedule": "0 9 * * *",
                "workingDirectory": str(project),
                "prompt": "printf 'Keyboard running sample\\n'; sleep 240",
            },
        ]
    ),
    encoding="utf-8",
)
