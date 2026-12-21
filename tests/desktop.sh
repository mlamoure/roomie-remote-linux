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
        activities[0]["ic"] = "logo-appletv"
        activities[1]["ic"] = "logo-netflix"
        activities[2]["ic"] = "ch-abc"
        data = [{"roomname": "Living Room", "roomuuid": "R1", "currentactivityuuid": "0",
                 "currentactivityoff": False, "activities": activities},
                {"roomname": "Studio", "roomuuid": "R2", "activities": []}]
        if "capabilities" in self.path:
            data = {"buttons": dict.fromkeys(("Left Right Up Down Select PlayPause Back Home Menu "
                                            "VolumeUp VolumeDown VolumeMuteToggle PreviousTrack "
                                            "NextTrack Rewind FastForward").split(), {})}
            for key in ("Back", "Menu"):
                data["buttons"][key] = {"deviceuuid": "player", "command": key.upper()}
        elif self.path == "/api/v1/devices":
            data = [{"uuid": "player", "brand": "Apple", "model": "Apple TV AirPlay"}]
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
mkdir -p "$XDG_CONFIG_HOME/roomie-linux/icons"
python3 - <<'PYICON'
from PIL import Image
Image.new("RGB", (32, 32), (19, 234, 97)).save("/tmp/test-config/roomie-linux/icons/ch-abc.png")
PYICON
echo broken > "$XDG_CONFIG_HOME/roomie-linux/icons/logo-netflix.png"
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
wtype -k Escape
sleep 0.3
# A virtual pointer gives the headless seat mouse capabilities.
python3 "$(dirname "$0")/pointer.py"
sleep 0.3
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
python3 "$(dirname "$0")/pointer.py" mini
# Without a compositor rule, Mini must fill the original tile.
python3 - <<'PYTEST'
from PIL import Image, ImageChops
full = Image.open("/evidence/full.png")
mini = Image.open("/evidence/mini.png")
# Compare the area beside each button, excluding the pointer and hover fill.
for mode, baseline, bounds in [("full", full, (445, 425, 555, 441)),
                               ("mini", mini, (430, 165, 590, 190))]:
    def difference(stage):
        frame = Image.open(f"/evidence/{mode}-{stage}.png")
        delta = ImageChops.difference(frame.crop(bounds).convert("RGB"),
                                      baseline.crop(bounds).convert("RGB"))
        return sum(max(pixel) > 30 for pixel in delta.getdata())

    assert difference("early") < 50, f"{mode} tooltip appeared immediately"
    assert difference("hint") > 500, f"{mode} tooltip missing after hover"
    assert difference("away") < 50, f"{mode} tooltip stayed after leaving"

# The mock deliberately names the Apple TV activity "Watch Plex".
def contains(image, bounds, color):
    return any(pixel[:3] == color for pixel in image.crop(bounds).getdata())

for image, bounds in [(full, (310, 80, 360, 130)), (full, (20, 285, 55, 320)),
                      (mini, (14, 55, 62, 106))]:
    assert contains(image, bounds, (25, 31, 48)), "missing embedded TV icon"
assert contains(full, (20, 325, 55, 360), (172, 23, 48)), "missing corrupt PNG fallback"
assert contains(full, (20, 365, 55, 405), (19, 234, 97)), "missing local PNG"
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
test "$(wc -l < /evidence/requests.txt)" -eq 4
test "$(grep -c "'button': 'Menu'" /evidence/requests.txt)" -eq 2
kill "$pid"
