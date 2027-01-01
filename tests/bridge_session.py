"""Run under desktop.sh against the isolated mock controller and paired player."""
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile

signal.alarm(15)

with tempfile.TemporaryDirectory() as config:
    env = dict(os.environ, ROOMIE_HOST="127.0.0.1:47147", XDG_CONFIG_HOME=config,
               ROOMIE_ATV_HELPER=str(Path(__file__).resolve().with_name("mock_atv.py")))
    with subprocess.Popen([os.environ.get("ROOMIE_BIN", "/app/roomie-linux"), "--bridge"],
                          env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as proc:
        def until(predicate):
            for line in proc.stdout:
                state = json.loads(line)
                if predicate(state):
                    return state
            raise AssertionError("bridge exited before expected snapshot")

        def send(op, room="R1", **values):
            print(json.dumps(dict(op=op, room=room, **values)), file=proc.stdin, flush=True)

        state = until(lambda s: s["media"] and "VolumeMuteToggle" in s["buttons"])
        assert state["media"]["title"] == "City Lights" and state["window_open"]
        send("seek", seconds=150)
        until(lambda s: s["media"] and 150 <= s["media"]["position"] < 155)
        send("pin")
        until(lambda s: s["rooms"][0]["pinned"])
        send("select", "R2")
        state = until(lambda s: s["room"] == "R2")
        assert state["media"] is None and not state["buttons"]
        send("press", button="VolumeUp")  # stale selection must never reach the mock
        send("select")
        until(lambda s: s["room"] == "R1" and s["media"])
        (Path(config) / "roomie-linux/apple-tv.json").write_text('{"disabled":true}')
        until(lambda s: s["media"] is None and s["online"])
        proc.stdin.close()
        assert proc.wait(timeout=3) == 0
