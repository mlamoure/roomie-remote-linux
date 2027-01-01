#!/usr/bin/env python3
"""Pipe fixture for shots.sh with MOCK_APPLE_TV=1 and ROOMIE_ATV_HELPER set to this path."""
import base64
import io
import os
import json
import sys
from PIL import Image

assert sys.argv[1] == "192.168.99.9"
art = io.BytesIO()
Image.new("RGB", (48, 48), (21, 213, 141)).save(art, "PNG")


def emit(phase, **data):
    print(json.dumps(dict(phase=phase, **data)), flush=True)


def playing(position):
    emit("connected", title="City Lights", series="Night Trains", season=2,
         episode=4, app="Cinema", playing=True, duration=3600, position=position,
         artwork=base64.b64encode(art.getvalue()).decode(), can_seek=True)


if os.getenv("MOCK_PAIRED"):
    playing(1230)
else:
    emit("available")
for line in sys.stdin:
    command = json.loads(line)
    action = command["cmd"]
    if action == "pair":
        emit("pin")
    elif action == "pin" and command["pin"] == "0123":
        playing(1230)
    elif action == "seek":
        playing(command["seconds"])
    elif action in ("cancel", "forget"):
        emit("available")
    else:
        emit("error", message="Unexpected command")
