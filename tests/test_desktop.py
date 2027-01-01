import asyncio
from pathlib import Path
import tempfile
import unittest
from unittest.mock import AsyncMock, patch

import desktop
from desktop import Desktop, MprisPlayer, NO_TRACK, TrayMenu


def snapshot(**changes):
    return {
        "online": True,
        "room": "R1",
        "rooms": [{
            "id": "R1", "name": "Living Room", "pinned": True, "activity": "A1",
            "activities": [{"id": "A1", "name": "Watch TV"}],
        }],
        "buttons": ["PlayPause", "NextTrack", "VolumeUp"],
        "volume": 42,
        "media": {
            "title": "Episode", "series": "Series", "artist": "Artist", "app": "TV",
            "position": 5, "duration": 60, "playing": False, "can_seek": True, "live": False,
        },
        "settings": {"mpris": False, "scroll": False, "background": True, "autostart": False},
        **changes,
    }


class DesktopTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        folder = self.enterContext(tempfile.TemporaryDirectory())
        self.desktop = Desktop(Path(folder))
        self.desktop.receive(snapshot())
        self.player = MprisPlayer(self.desktop)
        self.sent = []
        self.desktop.send = self.sent.append

    async def test_mpris_metadata_artwork_and_offline_clear(self):
        state = snapshot()
        state["media"]["artwork"] = "YWJj"
        self.desktop.receive(state)
        metadata = self.player.Metadata
        self.assertEqual(metadata["xesam:title"].value, "Episode")
        self.assertEqual(metadata["xesam:album"].value, "Series")
        self.assertEqual(metadata["xesam:artist"].value, ["Artist"])
        self.assertEqual(metadata["mpris:length"].value, 60_000_000)
        artwork = self.desktop.art_path
        self.assertEqual(metadata["mpris:artUrl"].value, artwork.as_uri())
        self.assertEqual(artwork.read_bytes(), b"abc")
        self.desktop.receive(snapshot())
        self.assertEqual(self.desktop.art_path, artwork)
        self.desktop.receive(snapshot(online=False))
        self.assertFalse(artwork.exists())
        self.assertEqual(self.player.Metadata["mpris:trackid"].value, NO_TRACK)
        self.assertEqual(self.player.PlaybackStatus, "Stopped")
        self.assertFalse(self.player.CanSeek)

    async def test_transport_routes_to_selected_room(self):
        self.player.Next()
        self.player.Previous()
        self.player.PlayPause()
        self.player.Pause()
        self.assertEqual(self.sent, [
            {"op": "press", "room": "R1", "button": "NextTrack"},
            {"op": "press", "room": "R1", "button": "PlayPause"},
        ])
        self.desktop.receive(snapshot(online=False))
        self.player.Next()
        self.assertEqual(len(self.sent), 2)

    async def test_seek_bounds_and_stale_track(self):
        track = self.desktop.track_id
        self.player.Seek(-12_000_000)
        self.player.SetPosition(track, 20_000_000)
        self.player.SetPosition(track, 61_000_000)
        self.player.SetPosition(track, -1)
        self.desktop.receive(snapshot(room="R2"))
        self.player.SetPosition(track, 30_000_000)
        self.assertEqual(self.sent, [
            {"op": "seek", "room": "R1", "seconds": 0},
            {"op": "seek", "room": "R1", "seconds": 20},
        ])

    async def test_mpris_is_opt_in(self):
        bus = AsyncMock()
        bus.export = lambda *args: None
        bus.unexport = lambda *args: None
        bus.request_name.return_value = desktop.RequestNameReply.PRIMARY_OWNER
        self.desktop.bus = bus
        await self.desktop.update_mpris()
        bus.request_name.assert_not_awaited()
        self.desktop.receive(snapshot(settings={"mpris": True}))
        await self.desktop.update_mpris()
        self.assertIsNotNone(self.desktop.mpris)
        self.desktop.receive(snapshot())
        await self.desktop.update_mpris()
        self.assertIsNone(self.desktop.mpris)
        bus.release_name.assert_awaited_once_with(desktop.MPRIS_NAME)

    async def test_menu_routes_activity_and_settings_and_rejects_offline(self):
        menu = TrayMenu(self.desktop)
        room = menu.ids[("room", "R1")]
        activity = menu.ids[("activity", "R1", "A1")]
        self.assertEqual(menu.layout(room, 1, ["label"])[1]["label"].value, "Living Room")
        menu.activate(activity, "clicked")
        menu.activate(menu.ids["mpris"], "clicked")
        await asyncio.sleep(0)
        self.assertEqual(self.sent, [
            {"op": "start", "room": "R1", "activity": "A1"},
            {"op": "setting", "name": "mpris", "value": True},
        ])
        self.desktop.receive(snapshot(online=False))
        menu.refresh()
        menu.activate(activity, "clicked")
        await asyncio.sleep(0)
        self.assertEqual(len(self.sent), 2)

    async def test_autostart_persists_only_after_portal_approval(self):
        command = {"op": "setting", "name": "autostart", "value": True}
        with patch.object(desktop, "request_autostart", new_callable=AsyncMock) as portal:
            portal.side_effect = RuntimeError("denied")
            with patch.object(desktop, "warn"):
                await self.desktop.command(command)
            self.assertEqual(self.sent, [])
            portal.side_effect = None
            await self.desktop.command(command)
            self.assertEqual(self.sent, [command])
