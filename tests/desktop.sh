#!/bin/bash
# Run in an isolated Sway test container with no external network and a writable /evidence.
set -eu
export XDG_RUNTIME_DIR=$(mktemp -d) WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
export ROOMIE_HOST=127.0.0.1:47147
printf 'output * mode 820x700\ndefault_border none\n' > /tmp/sway.conf
sway -c /tmp/sway.conf >/tmp/sway.log 2>&1 &
sleep 1
export WAYLAND_DISPLAY=wayland-1
if [[ ! -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]; then cat /tmp/sway.log; exit 1; fi
wtype -s 60000 "" &
python3 -u - <<'PY' >/evidence/requests.txt &
from http.server import BaseHTTPRequestHandler, HTTPServer
import json

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        activities = [{"name": name, "activityuuid": str(i)} for i, name in
                      enumerate(["Watch Plex", "Watch Netflix", "Watch TV"])]
        data = [{"roomname": "Living Room", "roomuuid": "R1", "currentactivityuuid": "0",
                 "currentactivityoff": False, "activities": activities},
                {"roomname": "Studio", "roomuuid": "R2", "activities": []}]
        if "capabilities" in self.path:
            data = {"buttons": dict.fromkeys(("Left Right Up Down Select PlayPause Back Home Menu "
                                            "VolumeUp VolumeDown VolumeMuteToggle PreviousTrack "
                                            "NextTrack Rewind FastForward").split(), {})}
        self.reply(data)

    def do_POST(self):
        print(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        self.reply({})

    def reply(self, data):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(dict(st="success", co=200, da=data)).encode())

HTTPServer(("127.0.0.1", 47147), Handler).serve_forever()
PY
sleep 0.5
/app/roomie-linux --check
unset ROOMIE_HOST
export XDG_CONFIG_HOME=/tmp/test-config
/app/roomie-linux &
pid=$!
sleep 4
kill -0 "$pid"
grim /evidence/setup.png
wtype "127.0.0.1:47147"
sleep 0.3
wtype -k Return
sleep 1
grep -Fxq 127.0.0.1:47147 "$XDG_CONFIG_HOME/roomie-linux/controller"
/app/roomie-linux --check
grim /evidence/full.png
wtype -k Left
sleep 0.3
wtype -M ctrl -k k -m ctrl
sleep 0.4
wtype 'netflix'
sleep 0.4
grim /evidence/search.png
wtype -k Return
sleep 0.5
wtype 't'
sleep 0.5
grim /evidence/mini.png
# Without a compositor rule, Mini must fill the original tile.
python3 - <<'PYTEST'
from PIL import Image
full = Image.open("/evidence/full.png")
mini = Image.open("/evidence/mini.png")
assert full.size == mini.size
assert mini.getpixel((700, 480))[:3] != (0, 0, 0)
assert full.tobytes() != mini.tobytes()
PYTEST
wtype 't'
sleep 0.5
kill -0 "$pid"
cat /evidence/requests.txt
grep -q "'button': 'Left'" /evidence/requests.txt
grep -q "'au': '1'" /evidence/requests.txt
test "$(wc -l < /evidence/requests.txt)" -eq 2
kill "$pid"
