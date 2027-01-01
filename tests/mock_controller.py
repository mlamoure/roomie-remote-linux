"""Synthetic Roomie Primary Controller for tests. Never point it at, or use it beside, real equipment.

Usage: python3 tests/mock_controller.py [default|large]   (or MOCK_SCENARIO=large)

Listens on 127.0.0.1:${MOCK_PORT:-47147} and prints each POST body (a Python dict) on stdout,
one per line; the test scripts redirect that to /evidence/requests.txt.

Scenarios:
  default  exactly what tests/desktop.sh always served: two rooms, Apple-TV-style capabilities,
           static state (starting an activity or pressing Off changes nothing).
  large    15 rooms with long names, a room that is off, one with no activities, one running an
           activity missing from its list, a toggle pair (ids ending in + and -), a TV-style
           activity with channel, digit, colour and extended buttons, and an Apple-TV-style one.
           State follows commands: runactivity makes that activity current (after start-delay),
           ActivityOff turns the room off.

Behaviour switches, read again on every request from the control file
${MOCK_CONTROL:-/tmp/roomie-mock-control} (one per line; write or delete the file at any time):
  offline        close every connection without answering (connection reset)
  hang           accept but never answer (the client times out)
  delay 1.5      wait this many seconds before every answer
  fail VolumeUp  answer a press of this button with HTTP 422 (repeat the line for more buttons)
  start-delay 3  large only: report a started activity as current only after this many seconds
The same switches can be set at launch with MOCK_OFFLINE=1, MOCK_HANG=1, MOCK_DELAY=1.5,
MOCK_FAIL=VolumeUp,Guide and MOCK_START_DELAY=3.

Volume feedback (GET /api/v1/remote/state and the /api/v1/remote/events stream) is off unless
MOCK_VOLUME is set, so by default both answer 404 like a Roomie without it. MOCK_VOLUME=40 starts
every running room at level 40; MOCK_VOLUME=unknown offers the endpoints with no level or mute
reported yet. VolumeUp, VolumeDown and VolumeMuteToggle then change the room's state. MOCK_EVENTS=0
keeps the state endpoint but answers 404 for the stream. The JSON is this project's guess at what
Roomie will send (its field names are not published yet): keep it in step with src/volume.rs.
"""
import json
import os
import socket
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

SCENARIO = sys.argv[1] if len(sys.argv) > 1 else os.environ.get("MOCK_SCENARIO", "default")
PORT = int(os.environ.get("MOCK_PORT", "47147"))
CONTROL = os.environ.get("MOCK_CONTROL", "/tmp/roomie-mock-control")

APPLE_TV = ("Left Right Up Down Select PlayPause Back Home Menu VolumeUp VolumeDown "
            "VolumeMuteToggle PreviousTrack NextTrack Rewind FastForward").split()
TV = (APPLE_TV + "ChannelUp ChannelDown ChannelPrevious ChannelEnter Guide Info Exit Stop Record "
      "SkipForward SkipBackward Replay Advance Play Pause Red Green Yellow Blue Dash Enter "
      "PageUp PageDown DVR OnDemand Live Audio CC Subtitle AspectRatio PictureMode InputToggle "
      "PowerToggle ActivityOff".split() + [f"Digit{n}" for n in range(10)])
AUDIO = "VolumeUp VolumeDown VolumeMuteToggle PlayPause PreviousTrack NextTrack".split()


def default_scenario():
    activities = [{"name": name, "activityuuid": str(i)} for i, name in
                  enumerate(["Watch Plex", "Watch Netflix", "Watch TV"])]
    activities[0]["ic"] = "logo-appletv"
    activities[1]["ic"] = "logo-netflix"
    activities[2]["ic"] = "ch-abc"
    rooms = [{"roomname": "Living Room", "roomuuid": "R1", "currentactivityuuid": "0",
              "currentactivityoff": False, "activities": activities},
             {"roomname": "Studio", "roomuuid": "R2", "activities": []}]
    return rooms, {}


def large_scenario():
    """Returns rooms and {activity id: buttons}; unlisted activities get APPLE_TV."""
    caps = {}

    def act(aid, name, icon=None, buttons=None):
        if buttons is not None:
            caps[aid] = buttons
        entry = {"name": name, "activityuuid": aid}
        if icon:
            entry["ic"] = icon
        return entry

    def room(rid, name, activities, current=None):
        data = {"roomname": name, "roomuuid": rid, "activities": activities,
                "currentactivityoff": current is None}
        if current is not None:
            data["currentactivityuuid"] = current
        return data

    rooms = [
        room("L01", "Family Room", [
            act("A01", "Watch TV", "ch-espn", TV),
            act("A02", "Watch Apple TV", "logo-appletv"),
            act("A03", "Watch Plex", "logo-plex"),
            act("A04", "Play Xbox", "logo-xbox"),
            act("A05", "Listen to Music", None, AUDIO),
        ], current="A01"),
        room("L02", "Kitchen", [act("A06", "Kitchen Radio", None, AUDIO),
                                act("A07", "Watch Netflix", "logo-netflix")]),
        room("L03", "Upstairs Guest Suite Media Wall and Reading Nook", [
            act("A08", "Watch Apple TV in the Guest Suite With Surround Sound", "logo-appletv"),
            act("A09", "Watch Over-the-Air Television With the Long Antenna", None, TV),
        ], current="A08"),
        room("L04", "Storage Room", []),
        room("L05", "Workshop", [act("A10", "Shop Radio", None, AUDIO)], current="X99"),
        room("L06", "Den", [act("T01+", "Fireplace Lights On"), act("T01-", "Fireplace Lights Off")],
             current="T01+"),
        room("L07", "Studio", [act("A11", "Watch Zidoo", "logo-zidoo"),
                               act("A12", "Record Session", None, AUDIO)]),
        room("L08", "Bedroom One", [act("A13", "Watch Apple TV", "logo-appletv")]),
        room("L09", "Bedroom Two", [act("A14", "Watch TV", None, TV)]),
        room("L10", "Basement Theater", [act(f"B{n:02}", f"Scene {n}") for n in range(1, 12)]),
        room("L11", "Gym", [act("A15", "Workout Mix", None, AUDIO)]),
        room("L12", "Office", [act("A16", "Focus Music", None, AUDIO)]),
        room("L13", "Patio", [act("A17", "Outdoor Speakers", None, AUDIO)]),
        room("L14", "Sunroom", [act("A18", "Watch Plex", "logo-plex")]),
        room("L15", "Attic Lounge", [act("A19", "Play Xbox", "logo-xbox")]),
    ]
    caps["X99"] = AUDIO  # The Workshop runs an activity that is not in its own list.
    return rooms, caps


ROOMS, CAPS = {"default": default_scenario, "large": large_scenario}[SCENARIO]()
STATEFUL = SCENARIO != "default"
LOCK = threading.Lock()
VOLUME = os.environ.get("MOCK_VOLUME")
EVENTS = os.environ.get("MOCK_EVENTS", "1") != "0"
# Room uuid -> [level, muted]; the level is None until "reported". CHANGED wakes the streams.
LEVELS = {room["roomuuid"]: [None if VOLUME == "unknown" else int(VOLUME), False]
          for room in ROOMS} if VOLUME else {}
CHANGED = threading.Condition(LOCK)


def room_state(room):
    """A room's state as /remote/state and /remote/events report it."""
    state = {"roomuuid": room["roomuuid"], "roomname": room["roomname"]}
    if room.get("currentactivityuuid") and not room.get("currentactivityoff"):
        state["activityuuid"] = room["currentactivityuuid"]
        level, muted = LEVELS[room["roomuuid"]]
        volume = {"canSetLevel": True, "canStep": True, "canMute": True}
        if level is not None:
            volume.update(level=level, display=f"{level - 80} dB", mute=muted)
        state["volume"] = volume
    return state
PENDING = []  # (time, room, activity) starts not yet reported


def switches():
    env = {"offline": os.environ.get("MOCK_OFFLINE") == "1",
           "hang": os.environ.get("MOCK_HANG") == "1",
           "delay": float(os.environ.get("MOCK_DELAY", "0")),
           "start-delay": float(os.environ.get("MOCK_START_DELAY", "0")),
           "fail": {b for b in os.environ.get("MOCK_FAIL", "").split(",") if b}}
    try:
        with open(CONTROL) as control:
            lines = [line.split() for line in control if line.strip()]
    except FileNotFoundError:
        return env
    for words in lines:
        if words[0] in ("offline", "hang"):
            env[words[0]] = True
        elif words[0] in ("delay", "start-delay") and len(words) > 1:
            env[words[0]] = float(words[1])
        elif words[0] == "fail" and len(words) > 1:
            env["fail"].add(words[1])
    return env


def room_of(activity):
    return next((r for r in ROOMS if any(a["activityuuid"] == activity for a in r["activities"])), None)


def settle():
    now = time.monotonic()
    for item in [p for p in PENDING if p[0] <= now]:
        PENDING.remove(item)
        item[1]["currentactivityuuid"] = item[2]
        item[1]["currentactivityoff"] = False


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def gate(self):
        state = switches()
        if state["offline"]:
            self.connection.shutdown(socket.SHUT_RDWR)
            self.close_connection = True
            return None
        if state["hang"]:
            time.sleep(120)
            self.close_connection = True
            return None
        time.sleep(state["delay"])
        return state

    def do_GET(self):
        if self.gate() is None:
            return
        url = urlsplit(self.path)
        if url.path in ("/api/v1/remote/state", "/api/v1/remote/events"):
            if not VOLUME or (url.path.endswith("events") and not EVENTS):
                self.send_response(404)
                self.end_headers()
            elif url.path.endswith("events"):
                self.stream()
            else:
                with LOCK:
                    self.reply([room_state(room) for room in ROOMS])
            return
        with LOCK:
            settle()
            if url.path == "/api/v1/remote/capabilities":
                activity = parse_qs(url.query).get("activityuuid", [""])[0]
                buttons = {b: {} for b in CAPS.get(activity, APPLE_TV)}
                if activity not in CAPS:
                    for key in ("Back", "Menu"):
                        buttons[key] = {"deviceuuid": "player", "command": key.upper()}
                if os.getenv("MOCK_APPLE_TV") and activity == "0":
                    buttons["PlayPause"] = {"deviceuuid": "player"}
                    if os.getenv("MOCK_EXTRAS"):
                        buttons.update({name: {} for name in TV if name not in buttons})
                data = {"buttons": buttons}
            elif url.path == "/api/v1/devices":
                data = [{"uuid": "player", "brand": "Apple", "model": "Apple TV AirPlay"}]
                if os.getenv("MOCK_APPLE_TV"):
                    data[0].update(address="192.168.99.9", name="Test player", roomname="Studio")
            else:
                data = ROOMS
            self.reply(data)

    def do_POST(self):
        state = self.gate()
        if state is None:
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        print(body, flush=True)
        if body.get("button") in state["fail"]:
            self.send_response(422)
            self.end_headers()
            return
        if VOLUME and str(body.get("button", "")).startswith("Volume"):
            with CHANGED:
                state = LEVELS.get(body.get("roomuuid"))
                if state and state[0] is not None:
                    step = {"VolumeUp": 1, "VolumeDown": -1}.get(body["button"], 0)
                    state[0] = max(0, min(100, state[0] + step))
                    state[1] ^= body["button"] == "VolumeMuteToggle"
                    CHANGED.notify_all()
        if STATEFUL:
            with LOCK:
                if "au" in body and (room := room_of(body["au"])):
                    PENDING.append((time.monotonic() + state["start-delay"], room, body["au"]))
                elif body.get("button") == "ActivityOff":
                    for room in ROOMS:
                        if room["roomuuid"] == body.get("roomuuid"):
                            room["currentactivityoff"] = True
                            room.pop("currentactivityuuid", None)
        # A hold (action press) names the session its release ends.
        self.reply({"dispatched": True, "session": "S1"} if body.get("action") == "press" else {})

    def stream(self):
        """Server-sent events: every room's state on connect, then a room's whenever it changes."""
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        sent = {}
        try:
            while True:
                with CHANGED:
                    states = {room["roomuuid"]: room_state(room) for room in ROOMS}
                    news = [state for uuid, state in states.items() if sent.get(uuid) != state]
                    if not news:
                        CHANGED.wait(1)
                        continue
                    sent = states
                for state in news:
                    self.wfile.write(f"event: state\ndata: {json.dumps(state)}\n\n".encode())
                self.wfile.flush()
        except OSError:
            pass

    def reply(self, data):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(dict(st="success", co=200, da=data)).encode())


ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
