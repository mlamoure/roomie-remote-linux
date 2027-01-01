"""Bridge Roomie's selected room to Linux desktop controls."""
import argparse
import asyncio
import base64
import binascii
import json
import os
from pathlib import Path
import signal as os_signal
import stat
import sys
import tempfile
import time
import uuid

from dbus_next import Message, MessageType, Variant
from dbus_next.aio import MessageBus
from dbus_next.constants import NameFlag, PropertyAccess, RequestNameReply
from dbus_next.service import ServiceInterface, dbus_property, method, signal

APP_ID = "io.github.mlamoure.RoomieLinux"
APP = "/app/bin/roomie-linux"
TRAY_NAME = APP_ID + ".Tray"
WATCHER = "org.kde.StatusNotifierWatcher"
MPRIS_NAME = "org.mpris.MediaPlayer2.RoomieLinux"
MPRIS_PATH = "/org/mpris/MediaPlayer2"
NO_TRACK = MPRIS_PATH + "/TrackList/NoTrack"
MENU_PATH = "/MenuBar"
PORTAL = "org.freedesktop.portal.Desktop"
PORTAL_PATH = "/org/freedesktop/portal/desktop"
MICROSECONDS = 1_000_000
READ = PropertyAccess.READ


def warn(message):
    print(f"roomie-desktop: {message}", file=sys.stderr)


class Desktop:
    def __init__(self, cache, omarchy=False):
        self.cache = cache
        self.omarchy = omarchy
        self.snapshot = {}
        self.track_key = None
        self.track_id = NO_TRACK
        self.artwork = None
        self.art_path = None
        self.position_at = time.monotonic()
        self.bridge = None
        self.bus = None
        self.mpris = None
        self.menu = None
        self.stop = asyncio.Event()
        self.quit_task = None
        self.settings_lock = asyncio.Lock()
        self.notice = ""

    @property
    def room(self):
        return self.snapshot.get("room")

    @property
    def media(self):
        return self.snapshot.get("media") if self.snapshot.get("online") else None

    @property
    def buttons(self):
        return self.snapshot.get("buttons", []) if self.snapshot.get("online") else []

    def receive(self, snapshot):
        self.snapshot = snapshot
        media = self.media
        room = next((r for r in snapshot.get("rooms", []) if r["id"] == self.room), {})
        key = (
            self.room, room.get("activity"),
            *(media.get(field) for field in ("app", "title", "series", "artist", "season", "episode")),
        ) if media else None
        if key != self.track_key:
            self.track_key = key
            self.track_id = MPRIS_PATH + "/Track/" + uuid.uuid4().hex if key else NO_TRACK
            self.set_artwork(None)
        if media and "artwork" in media:
            self.set_artwork(media["artwork"])
        self.position_at = time.monotonic()
        if self.menu:
            self.menu.refresh()

    def set_artwork(self, artwork):
        if artwork == self.artwork:
            return
        self.artwork = artwork
        if self.art_path:
            try:
                self.art_path.unlink(missing_ok=True)
            except OSError:
                warn("Could not remove cached media artwork")
            self.art_path = None
        if artwork:
            try:
                decoded = base64.b64decode(artwork, validate=True)
                path = self.cache / ("artwork-" + uuid.uuid4().hex)
                path.write_bytes(decoded)
                self.art_path = path
            except (OSError, binascii.Error, ValueError):
                warn("Could not cache media artwork")

    def position(self):
        media = self.media or {}
        position = media.get("position")
        if position is None or media.get("live"):
            return 0
        elapsed = time.monotonic() - self.position_at if media.get("playing") else 0
        duration = media.get("duration")
        position = position + elapsed
        if duration is not None:
            position = min(position, duration)
        return int(max(position, 0) * MICROSECONDS)

    def send(self, command):
        if self.bridge and self.bridge.stdin and not self.bridge.stdin.is_closing():
            try:
                self.bridge.stdin.write(json.dumps(command).encode() + b"\n")
            except (BrokenPipeError, ConnectionResetError):
                self.stop.set()

    def press(self, button):
        if self.room and button in self.buttons:
            self.send({"op": "press", "room": self.room, "button": button})

    def launch(self, op, room=None):
        if op == "quit":
            if self.quit_task is None:
                self.quit_task = asyncio.create_task(self.run_app(["--quit"]))
                self.stop.set()
            return
        if op == "settings":
            args = ["--settings"]
        else:
            args = ["--room", room] if room else []
        asyncio.create_task(self.run_app(args))

    async def run_app(self, args):
        try:
            process = await asyncio.create_subprocess_exec(
                APP, *args, stdin=asyncio.subprocess.DEVNULL, stdout=sys.stderr,
                start_new_session=True,
            )
            await process.wait()
        except OSError as error:
            warn(str(error))

    async def command(self, command):
        op = command.get("op")
        self.notice = ""
        if op in ("open", "settings", "quit"):
            self.launch(op, command.get("room") or self.room)
        elif op == "setting" and command.get("name") == "autostart":
            value = command.get("value")
            if type(value) is bool:
                async with self.settings_lock:
                    try:
                        await request_autostart(self.bus, value)
                    except (OSError, RuntimeError, asyncio.TimeoutError) as error:
                        warn(f"Autostart was not changed: {error}")
                        self.notice = "The desktop could not change autostart."
                        self.publish(self.snapshot)
                    else:
                        self.send(command)
        elif op in ("select", "pin", "start", "off", "press", "seek", "setting"):
            self.send(command)

    def publish(self, snapshot):
        if self.omarchy:
            if self.notice:
                snapshot = {**snapshot, "notice": self.notice}
            try:
                print(json.dumps(snapshot, separators=(",", ":")), flush=True)
            except BrokenPipeError:
                self.stop.set()

    async def update_mpris(self):
        if not self.bus:
            return
        enabled = self.snapshot.get("settings", {}).get("mpris", False)
        if enabled and self.mpris is None:
            root, player = MprisRoot(self), MprisPlayer(self)
            self.bus.export(MPRIS_PATH, root)
            self.bus.export(MPRIS_PATH, player)
            try:
                reply = await self.bus.request_name(MPRIS_NAME, NameFlag.DO_NOT_QUEUE)
                if reply in (RequestNameReply.PRIMARY_OWNER, RequestNameReply.ALREADY_OWNER):
                    self.mpris = player
                else:
                    self.bus.unexport(MPRIS_PATH)
            except Exception as error:
                self.bus.unexport(MPRIS_PATH)
                warn(f"Could not register media controls: {error}")
        elif not enabled and self.mpris is not None:
            self.mpris = None
            self.bus.unexport(MPRIS_PATH)
            await self.bus.release_name(MPRIS_NAME)
        if self.mpris:
            self.mpris.refresh()


class MprisRoot(ServiceInterface):
    def __init__(self, desktop):
        super().__init__("org.mpris.MediaPlayer2")
        self.desktop = desktop

    @method()
    def Raise(self):
        self.desktop.launch("open", self.desktop.room)

    @method()
    def Quit(self):
        if self.CanQuit:
            self.desktop.launch("quit")

    @dbus_property(access=READ)
    def CanQuit(self) -> "b":
        return not self.desktop.omarchy

    @dbus_property(access=READ)
    def CanRaise(self) -> "b":
        return True

    @dbus_property(access=READ)
    def HasTrackList(self) -> "b":
        return False

    @dbus_property(access=READ)
    def Identity(self) -> "s":
        return "Roomie Remote"

    @dbus_property(access=READ)
    def DesktopEntry(self) -> "s":
        return APP_ID

    @dbus_property(access=READ)
    def SupportedUriSchemes(self) -> "as":
        return []

    @dbus_property(access=READ)
    def SupportedMimeTypes(self) -> "as":
        return []


class MprisPlayer(ServiceInterface):
    def __init__(self, desktop):
        super().__init__("org.mpris.MediaPlayer2.Player")
        self.desktop = desktop
        self.published = {}
        self.last_position = None

    @method()
    def Next(self):
        self.desktop.press("NextTrack")

    @method()
    def Previous(self):
        self.desktop.press("PreviousTrack")

    @method()
    def PlayPause(self):
        if "PlayPause" in self.desktop.buttons:
            self.desktop.press("PlayPause")
        elif self.PlaybackStatus == "Playing":
            self.Pause()
        else:
            self.Play()

    @method()
    def Play(self):
        if self.PlaybackStatus != "Playing":
            if "Play" in self.desktop.buttons:
                self.desktop.press("Play")
            elif self.desktop.media:
                self.desktop.press("PlayPause")

    @method()
    def Pause(self):
        if self.PlaybackStatus != "Paused":
            if "Pause" in self.desktop.buttons:
                self.desktop.press("Pause")
            elif self.PlaybackStatus == "Playing":
                self.desktop.press("PlayPause")

    @method()
    def Stop(self):
        self.desktop.press("Stop")

    @method()
    def OpenUri(self, uri: "s"):
        pass

    @method()
    def Seek(self, offset: "x"):
        if self.CanSeek:
            target = max(0, self.Position + offset)
            if target > self.desktop.media["duration"] * MICROSECONDS:
                self.Next()
            else:
                self.SetPosition(self.desktop.track_id, target)

    @method()
    def SetPosition(self, track_id: "o", position: "x"):
        if self.CanSeek and track_id == self.desktop.track_id:
            duration = self.desktop.media["duration"]
            if 0 <= position <= duration * MICROSECONDS:
                self.desktop.send({
                    "op": "seek", "room": self.desktop.room, "seconds": position // MICROSECONDS,
                })

    @signal()
    def Seeked(self, position) -> "x":
        return position

    @dbus_property(access=READ)
    def PlaybackStatus(self) -> "s":
        if self.desktop.media:
            return "Playing" if self.desktop.media.get("playing") else "Paused"
        return "Stopped"

    @dbus_property(access=READ)
    def Metadata(self) -> "a{sv}":
        result = {"mpris:trackid": Variant("o", self.desktop.track_id)}
        media = self.desktop.media
        if media:
            if media.get("title"):
                result["xesam:title"] = Variant("s", media["title"])
            album = media.get("series") or media.get("app")
            if album:
                result["xesam:album"] = Variant("s", album)
            if media.get("artist"):
                result["xesam:artist"] = Variant("as", [media["artist"]])
            if media.get("duration") is not None and not media.get("live"):
                result["mpris:length"] = Variant("x", media["duration"] * MICROSECONDS)
            if self.desktop.art_path:
                result["mpris:artUrl"] = Variant("s", self.desktop.art_path.as_uri())
        return result

    @dbus_property(access=READ)
    def Position(self) -> "x":
        return self.desktop.position()

    @dbus_property(access=READ)
    def Rate(self) -> "d":
        return 1.0

    @dbus_property(access=READ)
    def MinimumRate(self) -> "d":
        return 1.0

    @dbus_property(access=READ)
    def MaximumRate(self) -> "d":
        return 1.0

    @dbus_property(access=READ)
    def Volume(self) -> "d":
        volume = self.desktop.snapshot.get("volume")
        return volume / 100 if volume is not None else 1.0

    @dbus_property(access=READ)
    def CanControl(self) -> "b":
        return True

    @dbus_property(access=READ)
    def CanPlay(self) -> "b":
        return bool({"Play", "PlayPause"}.intersection(self.desktop.buttons))

    @dbus_property(access=READ)
    def CanPause(self) -> "b":
        return bool({"Pause", "PlayPause"}.intersection(self.desktop.buttons))

    @dbus_property(access=READ)
    def CanGoNext(self) -> "b":
        return "NextTrack" in self.desktop.buttons

    @dbus_property(access=READ)
    def CanGoPrevious(self) -> "b":
        return "PreviousTrack" in self.desktop.buttons

    @dbus_property(access=READ)
    def CanSeek(self) -> "b":
        media = self.desktop.media or {}
        return bool(
            self.desktop.room and media.get("can_seek") and not media.get("live")
            and media.get("duration") is not None and media.get("position") is not None
        )

    def refresh(self):
        props = {key: getattr(self, key) for key in (
            "PlaybackStatus", "Metadata", "Volume", "CanPlay", "CanPause", "CanGoNext",
            "CanGoPrevious", "CanSeek",
        )}
        changed = {key: value for key, value in props.items() if value != self.published.get(key)}
        if changed:
            self.emit_properties_changed(changed)
        self.published = props
        now = time.monotonic()
        if self.last_position:
            track, previous, last_at, playing = self.last_position
            expected = previous + int((now - last_at) * MICROSECONDS) if playing else previous
            if track == self.desktop.track_id != NO_TRACK and abs(self.Position - expected) > 2 * MICROSECONDS:
                self.Seeked(self.Position)
        self.last_position = (self.desktop.track_id, self.Position, now, self.PlaybackStatus == "Playing")


class TrayMenu(ServiceInterface):
    def __init__(self, desktop):
        super().__init__("com.canonical.dbusmenu")
        self.desktop = desktop
        self.ids = {}
        self.items = {}
        self.revision = 0
        self.refresh()

    def refresh(self):
        snap = self.desktop.snapshot
        settings = snap.get("settings", {})
        items = {}

        def add(key, label, parent=0, command=None, enabled=True, toggle=None):
            item_id = self.ids.setdefault(key, len(self.ids) + 1)
            props = {"label": Variant("s", label), "enabled": Variant("b", enabled)}
            if parent == 0 and command is None:
                props["children-display"] = Variant("s", "submenu")
            if toggle is not None:
                props["toggle-type"] = Variant("s", "checkmark")
                props["toggle-state"] = Variant("i", int(toggle))
            items[item_id] = (parent, props, command)
            return item_id

        for room in sorted(snap.get("rooms", []), key=lambda r: not r.get("pinned", False)):
            room_id = room["id"]
            parent = add(("room", room_id), room["name"], enabled=snap.get("online", False))
            add(
                ("select", room_id), "Use quick controls", parent,
                {"op": "select", "room": room_id}, toggle=room_id == self.desktop.room,
            )
            add(
                ("pin", room_id), "Pin room", parent,
                {"op": "pin", "room": room_id}, toggle=room.get("pinned", False),
            )
            for activity in room.get("activities", []):
                add(
                    ("activity", room_id, activity["id"]), activity["name"], parent,
                    {"op": "start", "room": room_id, "activity": activity["id"]},
                    toggle=room.get("activity") == activity["id"],
                )
            add(("off", room_id), "All off", parent, {"op": "off", "room": room_id},
                enabled=bool(room.get("activity")))
        for button, label in (
            ("PreviousTrack", "Previous track"), ("PlayPause", "Play / pause"),
            ("NextTrack", "Next track"), ("VolumeDown", "Volume down"),
            ("VolumeMuteToggle", "Mute"), ("VolumeUp", "Volume up"),
        ):
            if button in self.desktop.buttons and self.desktop.room:
                add(button, label, command={"op": "press", "room": self.desktop.room, "button": button})
        add("open", "Open Roomie Remote", command={"op": "open"})
        add("settings", "Integration settings…", command={"op": "settings"})
        parent = add("desktop", "Desktop settings")
        for name, label in (
            ("scroll", "Scroll to adjust volume"), ("mpris", "System media controls"),
            ("background", "Keep quick controls active"), ("autostart", "Start at login"),
        ):
            value = settings.get(name, name == "background")
            add(name, label, parent, {"op": "setting", "name": name, "value": not value},
                toggle=value)
        add("quit", "Quit Roomie Remote", command={"op": "quit"})
        if list(items.items()) != list(self.items.items()):
            self.items = items
            self.revision = (self.revision + 1) % (1 << 32)
            self.LayoutUpdated(self.revision, 0)

    def properties(self, item_id, names):
        if item_id == 0:
            return {"children-display": Variant("s", "submenu")} if not names or "children-display" in names else {}
        props = self.items.get(item_id, (0, {}, None))[1]
        return {key: value for key, value in props.items() if not names or key in names}

    def layout(self, parent, depth, names):
        children = []
        if depth != 0:
            for item_id, (owner, _, _) in self.items.items():
                if owner == parent:
                    children.append(Variant("(ia{sv}av)", self.layout(item_id, depth - 1, names)))
        return [parent, self.properties(parent, names), children]

    def activate(self, item_id, event_id):
        entry = self.items.get(item_id)
        if entry and event_id == "clicked":
            parent, props, command = entry
            parent_enabled = not parent or self.items[parent][1]["enabled"].value
            if command and props["enabled"].value and parent_enabled:
                if command["op"] == "quit":
                    self.desktop.launch("quit")
                else:
                    asyncio.create_task(self.desktop.command(command))
            return True
        return item_id == 0 or entry is not None

    @dbus_property(access=READ)
    def Version(self) -> "u":
        return 3

    @dbus_property(access=READ)
    def TextDirection(self) -> "s":
        return "ltr"

    @dbus_property(access=READ)
    def Status(self) -> "s":
        return "normal"

    @dbus_property(access=READ)
    def IconThemePath(self) -> "as":
        return []

    @signal()
    def LayoutUpdated(self, revision, parent) -> "ui":
        return [revision, parent]

    @method()
    def GetLayout(self, parent: "i", depth: "i", names: "as") -> "u(ia{sv}av)":
        return [self.revision, self.layout(parent, depth, names)]

    @method()
    def GetGroupProperties(self, items: "ai", names: "as") -> "a(ia{sv})":
        return [[item_id, self.properties(item_id, names)] for item_id in items]

    @method()
    def GetProperty(self, item_id: "i", name: "s") -> "v":
        return self.properties(item_id, [name]).get(name, Variant("s", ""))

    @method()
    def AboutToShow(self, item_id: "i") -> "b":
        return False

    @method()
    def AboutToShowGroup(self, items: "ai") -> "aiai":
        return [[], [item_id for item_id in items if item_id and item_id not in self.items]]

    @method()
    def Event(self, item_id: "i", event_id: "s", data: "v", timestamp: "u"):
        self.activate(item_id, event_id)

    @method()
    def EventGroup(self, events: "a(isvu)") -> "ai":
        return [item_id for item_id, event_id, _, _ in events if not self.activate(item_id, event_id)]


class TrayIcon(ServiceInterface):
    def __init__(self, desktop):
        super().__init__("org.kde.StatusNotifierItem")
        self.desktop = desktop

    @dbus_property(access=READ)
    def Category(self) -> "s":
        return "ApplicationStatus"

    @dbus_property(access=READ)
    def Id(self) -> "s":
        return APP_ID

    @dbus_property(access=READ)
    def Title(self) -> "s":
        return "Roomie Remote"

    @dbus_property(access=READ)
    def Status(self) -> "s":
        return "Active"

    @dbus_property(access=READ)
    def WindowId(self) -> "u":
        return 0

    @dbus_property(access=READ)
    def IconName(self) -> "s":
        return APP_ID

    @dbus_property(access=READ)
    def Menu(self) -> "o":
        return MENU_PATH

    @dbus_property(access=READ)
    def ItemIsMenu(self) -> "b":
        return False

    @method()
    def Activate(self, x: "i", y: "i"):
        self.desktop.launch("open", self.desktop.room)

    @method()
    def SecondaryActivate(self, x: "i", y: "i"):
        self.desktop.launch("open", self.desktop.room)

    @method()
    def ContextMenu(self, x: "i", y: "i"):
        # The host renders the menu exposed by the Menu property.
        pass

    @method()
    def Scroll(self, delta: "i", orientation: "s"):
        if orientation == "vertical" and delta and self.desktop.snapshot.get("settings", {}).get("scroll"):
            self.desktop.press("VolumeUp" if delta > 0 else "VolumeDown")


async def dbus_call(bus, destination, path, interface, member, signature="", body=None):
    reply = await asyncio.wait_for(bus.call(Message(
        destination=destination, path=path, interface=interface, member=member,
        signature=signature, body=[] if body is None else body,
    )), timeout=10)
    if reply.message_type == MessageType.ERROR:
        raise RuntimeError(reply.body[0] if reply.body else reply.error_name)
    return reply.body


async def match(bus, member, rule):
    await dbus_call(
        bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
        member, "s", [rule],
    )


async def request_autostart(bus, enabled):
    if not bus:
        raise RuntimeError("No session bus")
    token = "roomie_" + uuid.uuid4().hex
    sender = bus.unique_name[1:].replace(".", "_")
    path = f"/org/freedesktop/portal/desktop/request/{sender}/{token}"
    response = asyncio.get_running_loop().create_future()
    rule = (
        f"type='signal',sender='{PORTAL}',interface='org.freedesktop.portal.Request',"
        "member='Response'"
    )

    def on_response(message):
        if (message.message_type == MessageType.SIGNAL and message.path == path
                and message.interface == "org.freedesktop.portal.Request"
                and message.member == "Response" and not response.done()):
            response.set_result(message.body)

    bus.add_message_handler(on_response)
    try:
        await match(bus, "AddMatch", rule)
        # Listen before requesting: a portal can respond before returning its handle.
        path, = await dbus_call(
            bus, PORTAL, PORTAL_PATH, "org.freedesktop.portal.Background", "RequestBackground",
            "sa{sv}", ["", {
                "handle_token": Variant("s", token),
                "reason": Variant("s", "Keep Roomie quick controls available after login"),
                "autostart": Variant("b", enabled),
                "commandline": Variant("as", [APP, "--tray"]),
            }],
        )
        status, results = await asyncio.wait_for(response, timeout=90)
        autostart = results.get("autostart", Variant("b", False)).value
        if status or enabled != autostart:
            raise RuntimeError("The Background portal did not approve this change")
    finally:
        bus.remove_message_handler(on_response)
        try:
            await match(bus, "RemoveMatch", rule)
        except (RuntimeError, OSError, asyncio.TimeoutError):
            pass


async def register_tray(bus):
    try:
        await dbus_call(
            bus, WATCHER, "/StatusNotifierWatcher", WATCHER,
            "RegisterStatusNotifierItem", "s", [TRAY_NAME],
        )
    except (OSError, RuntimeError, asyncio.TimeoutError):
        # Desktops without a tray have no watcher.
        pass


async def connect_desktop(desktop):
    try:
        bus = await asyncio.wait_for(MessageBus().connect(), timeout=10)
    except Exception as error:
        warn(f"Session bus unavailable: {error}")
        return
    desktop.bus = bus
    try:
        def tray_name_lost(message):
            if (message.message_type == MessageType.SIGNAL
                    and message.interface == "org.freedesktop.DBus"
                    and message.member == "NameLost" and message.body == [TRAY_NAME]):
                desktop.stop.set()

        bus.add_message_handler(tray_name_lost)
        # The Omarchy bar takes over a generic tray started by the login portal.
        flags = NameFlag.REPLACE_EXISTING if desktop.omarchy else NameFlag.ALLOW_REPLACEMENT
        reply = await bus.request_name(TRAY_NAME, flags | NameFlag.DO_NOT_QUEUE)
        if reply not in (RequestNameReply.PRIMARY_OWNER, RequestNameReply.ALREADY_OWNER):
            desktop.stop.set()
            return
        if desktop.omarchy:
            return
        desktop.menu = TrayMenu(desktop)
        bus.export("/StatusNotifierItem", TrayIcon(desktop))
        bus.export(MENU_PATH, desktop.menu)

        def watcher_changed(message):
            if (message.message_type == MessageType.SIGNAL
                    and message.interface == "org.freedesktop.DBus"
                    and message.member == "NameOwnerChanged"
                    and message.body[0] == WATCHER and message.body[2]):
                asyncio.create_task(register_tray(bus))

        bus.add_message_handler(watcher_changed)
        await match(
            bus, "AddMatch", "type='signal',sender='org.freedesktop.DBus',"
            f"interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{WATCHER}'",
        )
        await register_tray(bus)
    except Exception as error:
        warn(f"Could not register desktop controls: {error}")


async def read_bridge(desktop):
    async for line in desktop.bridge.stdout:
        try:
            snapshot = json.loads(line)
            if not isinstance(snapshot, dict):
                continue
            desktop.receive(snapshot)
            desktop.publish(snapshot)
            await desktop.update_mpris()
        except (ValueError, TypeError, KeyError) as error:
            warn(f"Invalid bridge snapshot: {type(error).__name__}")
    desktop.stop.set()


async def read_stdin(desktop):
    if not stat.S_ISFIFO(os.fstat(0).st_mode) and not stat.S_ISSOCK(os.fstat(0).st_mode):
        return
    stream = asyncio.StreamReader(limit=1024 * 1024)
    transport, _ = await asyncio.get_running_loop().connect_read_pipe(
        lambda: asyncio.StreamReaderProtocol(stream), sys.stdin.buffer,
    )
    commands = set()
    try:
        async for line in stream:
            try:
                command = json.loads(line)
            except ValueError:
                continue
            if isinstance(command, dict):
                task = asyncio.create_task(desktop.command(command))
                commands.add(task)
                task.add_done_callback(commands.discard)
    finally:
        transport.close()
        for task in commands:
            task.cancel()
        if desktop.omarchy:
            desktop.stop.set()


async def run(desktop):
    loop = asyncio.get_running_loop()
    for signum in (os_signal.SIGINT, os_signal.SIGTERM):
        loop.add_signal_handler(signum, desktop.stop.set)
    tasks = []
    try:
        await connect_desktop(desktop)
        if desktop.stop.is_set():
            return
        desktop.bridge = await asyncio.create_subprocess_exec(
            APP, "--bridge", stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
            limit=16 * 1024 * 1024,
        )
        tasks = [asyncio.create_task(task(desktop)) for task in (read_bridge, read_stdin)]
        stopped = asyncio.create_task(desktop.stop.wait())
        done, _ = await asyncio.wait((tasks[0], stopped), return_when=asyncio.FIRST_COMPLETED)
        stopped.cancel()
        for task in done:
            task.result()
    finally:
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)
        bridge = desktop.bridge
        if bridge and bridge.returncode is None:
            bridge.stdin.close()
            try:
                await asyncio.wait_for(bridge.wait(), timeout=2)
            except asyncio.TimeoutError:
                if bridge.returncode is None:
                    bridge.kill()
                await bridge.wait()
        if desktop.quit_task:
            try:
                await asyncio.wait_for(desktop.quit_task, timeout=3)
            except asyncio.TimeoutError:
                warn("Timed out waiting for the full remote to quit")
        if desktop.bus:
            desktop.bus.disconnect()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--omarchy", action="store_true")
    args = parser.parse_args()
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "roomie-linux"
    try:
        cache.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="desktop-", dir=cache) as folder:
            asyncio.run(run(Desktop(Path(folder), args.omarchy)))
    except (OSError, ValueError) as error:
        warn(str(error))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
