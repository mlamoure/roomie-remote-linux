"""Synthetic tests for the direct Apple TV helper. No equipment or keyring."""

import asyncio
from ipaddress import IPv4Address
from types import SimpleNamespace
import unittest
from unittest.mock import AsyncMock, Mock, patch

import aiohttp
from pyatv.const import DeviceState, FeatureName, Protocol

from roomie_atv import (
    DeviceError,
    Helper,
    MAX_ARTWORK,
    PlaybackListener,
    encode_artwork,
    local_address,
    reject_http,
    snapshot,
)


def playback():
    return SimpleNamespace(
        title=" Episode ",
        series_name="Series",
        artist=None,
        season_number=3,
        episode_number=2,
        position=58.9,
        total_time=60,
        device_state=DeviceState.Playing,
    )


class DataTests(unittest.TestCase):
    def test_packaged_pairing_can_initialize_pin(self):
        # pyatv 0.18 accepts srptools 2.x at install time but fails at PIN entry.
        from pyatv.protocols.airplay import pairing

        setup = pairing.pair_setup(pairing.AuthenticationType.HAP, None)
        setup.srp.step1("0000")

    def test_limits_addresses_to_private_ipv4(self):
        for address in ("10.1.2.3", "172.19.9.9", "192.168.3.4"):
            self.assertEqual(local_address(address), IPv4Address(address))
        for address in ("172.32.0.1", "127.0.0.1", "8.8.8.8", "::1", "apple-tv.local"):
            with self.subTest(address=address), self.assertRaises(ValueError):
                local_address(address)

    def test_snapshot_normalizes_and_clamps_metadata(self):
        atv = SimpleNamespace(
            metadata=SimpleNamespace(app=SimpleNamespace(name=" TV ")),
            features=SimpleNamespace(in_state=lambda *args: args[-1] == FeatureName.App),
        )
        playing = playback()
        playing.position = 90
        playing.episode_number = float("inf")
        result = snapshot(atv, playing)
        self.assertEqual(result, {
            "app": "TV", "title": "Episode", "series": "Series", "artist": "",
            "season": 3, "episode": None, "live": False, "playing": True, "position": 60,
            "duration": 60, "can_seek": False,
        })

    def test_artwork_accepts_bounded_png_or_jpeg(self):
        self.assertEqual(encode_artwork(SimpleNamespace(bytes=b"\xff\xd8\xff")), "/9j/")
        self.assertIsNone(encode_artwork(SimpleNamespace(bytes=b"not an image")))
        self.assertIsNone(encode_artwork(SimpleNamespace(bytes=b"\xff\xd8\xff" + bytes(MAX_ARTWORK))))


class HelperTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.keyring = Mock()
        self.keyring.load.return_value = None
        self.events = []
        self.helper = Helper("192.168.200.1", self.keyring, self.record)
        self.scan = self.enterContext(patch("roomie_atv.pyatv.scan", new_callable=AsyncMock))
        self.service = SimpleNamespace(identifier="synthetic-id", credentials=None)
        self.config = Mock(address=self.helper.address)
        self.config.get_service.return_value = self.service
        self.scan.return_value = [self.config]

    def record(self, phase, message="", **data):
        self.events.append((phase, message, data))

    async def test_unpaired_startup_and_eof_do_not_scan(self):
        await self.helper.start_saved()
        self.assertEqual(self.events, [("available", "", {})])
        reader = asyncio.StreamReader()
        reader.feed_eof()
        await self.helper.run(reader)
        self.scan.assert_not_awaited()

    async def test_saved_pairing_allows_connection_without_pairing_prompt(self):
        self.keyring.load.return_value = ("synthetic-id", "synthetic-credential")
        reconnect = self.enterContext(patch.object(self.helper, "reconnect", new_callable=AsyncMock))
        pair = self.enterContext(patch("roomie_atv.pyatv.pair", new_callable=AsyncMock))
        await self.helper.start_saved()
        reconnect.assert_awaited_once_with("synthetic-id", "synthetic-credential")
        pair.assert_not_awaited()

    async def test_different_device_identity_never_receives_saved_credentials(self):
        connect = self.enterContext(patch("roomie_atv.pyatv.connect", new_callable=AsyncMock))
        with self.assertRaises(DeviceError):
            await self.helper.connect("another-id", "private")
        self.scan.assert_awaited_once_with(
            asyncio.get_running_loop(), timeout=4, protocol=Protocol.AirPlay,
            hosts=["192.168.200.1"],
        )
        connect.assert_not_awaited()
        self.assertIsNone(self.service.credentials)

    async def test_unexpected_discovery_address_is_rejected(self):
        self.config.address = IPv4Address("192.168.200.2")
        with self.assertRaises(ConnectionError):
            await self.helper.discover()

    async def begin_pairing(self):
        pair = self.enterContext(patch("roomie_atv.pyatv.pair", new_callable=AsyncMock))
        handler = Mock(device_provides_pin=True, has_paired=True)
        handler.begin = AsyncMock()
        handler.finish = AsyncMock()
        handler.close = AsyncMock()
        handler.service.credentials = "synthetic-credential"
        pair.return_value = handler
        original_output = self.helper.output
        pin_requested = asyncio.Event()

        def output(phase, message="", **data):
            original_output(phase, message, **data)
            if phase == "pin":
                pin_requested.set()

        self.helper.output = output
        self.addAsyncCleanup(self.helper.stop)
        await self.helper.handle({"cmd": "pair"})
        await asyncio.wait_for(pin_requested.wait(), timeout=1)
        return handler

    async def test_explicit_pin_pairing_and_forget(self):
        reconnect = self.enterContext(patch.object(self.helper, "reconnect", new_callable=AsyncMock))
        handler = await self.begin_pairing()
        self.keyring.save.assert_not_called()
        await self.helper.handle({"cmd": "pin", "pin": "１２３４"})
        self.assertFalse(self.helper.pending_pin.done())
        await self.helper.handle({"cmd": "pin", "pin": "0123"})
        await asyncio.wait_for(self.helper.task, 1)
        handler.pin.assert_called_once_with(123)
        handler.finish.assert_awaited_once()
        handler.close.assert_awaited_once()
        self.keyring.save.assert_called_once_with("synthetic-id", "synthetic-credential")
        reconnect.assert_awaited_once_with("synthetic-id", "synthetic-credential")
        self.assertNotIn("synthetic-credential", repr(self.events))
        await self.helper.handle({"cmd": "forget"})
        self.keyring.forget.assert_called_once()
        self.assertEqual(self.events[-1], ("available", "", {}))

    async def test_cancel_closes_pairing_and_ignores_later_pin(self):
        handler = await self.begin_pairing()
        await self.helper.handle({"cmd": "cancel"})
        await self.helper.handle({"cmd": "pin", "pin": "0123"})
        handler.close.assert_awaited_once()
        handler.finish.assert_not_awaited()
        self.keyring.save.assert_not_called()
        self.assertEqual(self.events[-1], ("available", "", {}))

    async def test_artwork_updates_and_seek_follow_current_capabilities(self):
        atv = Mock()
        atv.metadata.playing = AsyncMock(return_value=playback())
        atv.metadata.artwork_id = "first"
        atv.metadata.artwork = AsyncMock(return_value=SimpleNamespace(bytes=b"\xff\xd8\xff"))
        atv.remote_control.set_position = AsyncMock()
        listener = PlaybackListener()
        self.helper.listener = listener
        atv.features.in_state.side_effect = lambda _state, feature: feature in available
        available = {FeatureName.Artwork, FeatureName.SetPosition}

        def output(phase, message="", **data):
            self.record(phase, message, **data)
            if len(self.events) == 1:
                self.helper.seek_to = 100
            elif len(self.events) == 2:
                self.helper.seek_to = 30
                available.remove(FeatureName.SetPosition)
                atv.metadata.artwork_id = None
            else:
                listener.connection_closed()
            listener.changed.set()

        self.helper.output = output
        await asyncio.wait_for(self.helper.watch(atv, listener), 1)
        self.assertEqual(self.events[0][2]["artwork"], "/9j/")
        self.assertNotIn("artwork", self.events[1][2])
        self.assertIsNone(self.events[2][2]["artwork"])
        atv.metadata.artwork.assert_awaited_once()
        atv.remote_control.set_position.assert_awaited_once_with(60)

    async def test_artwork_http_fails_before_fetching(self):
        fetch = AsyncMock()
        with self.assertRaises(aiohttp.ClientError):
            await reject_http(None, fetch)
        fetch.assert_not_awaited()


if __name__ == "__main__":
    unittest.main()
