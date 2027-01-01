#!/usr/bin/env python3
"""Optional local Apple TV Now Playing helper for Roomie Linux."""

import asyncio
import base64
from contextlib import suppress
from ipaddress import IPv4Address, IPv4Network
import json
import logging
import re
import sys

import aiohttp
import pyatv
from pyatv.const import DeviceState, FeatureName, FeatureState, Protocol
from pyatv.exceptions import AuthenticationError, InvalidCredentialsError, NotSupportedError

import roomie_secrets


PRIVATE_NETWORKS = tuple(
    map(IPv4Network, ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"))
)
MAX_ARTWORK = 2 * 1024 * 1024
MAX_SECONDS = 2**32 - 1
NETWORK_TIMEOUT = 10
PIN_TIMEOUT = 120
REFRESH_SECONDS = 3

KEYRING_ERROR = "Make sure your desktop keyring is available and unlocked, then try again."
CONNECTION_ERROR = "Apple TV is unavailable. Check that it is awake and on your local network."
PAIRING_ERROR = "Pairing failed. Check Apple TV’s AirPlay settings and try pairing again."


class DeviceError(Exception):
    """A fixed, user-facing error for this device."""


class Keyring:
    def __init__(self, key):
        self.key = key

    def load(self):
        data = roomie_secrets.load(self.key)
        if data is None:
            return None
        if len(data) > 4096:
            raise ValueError("Invalid keyring entry")
        identifier, credentials = json.loads(data)
        if not all(isinstance(value, str) and value for value in (identifier, credentials)):
            raise ValueError("Invalid keyring entry")
        return identifier, credentials

    def save(self, identifier, credentials):
        roomie_secrets.save(self.key, json.dumps([identifier, credentials]))

    def forget(self):
        roomie_secrets.forget(self.key)


async def keyring_call(operation, *args):
    """Finish a keyring write before a following forget or cancellation."""
    task = asyncio.create_task(asyncio.to_thread(operation, *args))
    try:
        return await asyncio.shield(task)
    except asyncio.CancelledError:
        with suppress(Exception):
            await task
        raise


def local_address(host):
    address = IPv4Address(host)
    if not any(address in network for network in PRIVATE_NETWORKS):
        raise ValueError("Apple TV must have a private IPv4 address")
    return address


def seconds(value):
    if isinstance(value, (int, float)) and 0 <= value <= MAX_SECONDS:
        return int(value)
    return None


def clean_text(value):
    return value.strip()[:512] if isinstance(value, str) else ""


def supports(atv, name):
    return atv.features.in_state(FeatureState.Available, name)


def snapshot(atv, playing):
    duration = seconds(playing.total_time)
    position = seconds(playing.position)
    if position is not None and duration is not None:
        position = min(duration, position)
    app = atv.metadata.app if supports(atv, FeatureName.App) else None
    return {
        "app": clean_text(app.name) if app else "",
        "title": clean_text(playing.title),
        "series": clean_text(playing.series_name),
        "artist": clean_text(playing.artist),
        "season": seconds(playing.season_number),
        "episode": seconds(playing.episode_number),
        "live": getattr(playing, "is_live", False) is True,
        "playing": playing.device_state == DeviceState.Playing,
        "position": position,
        "duration": duration,
        "can_seek": bool(duration and supports(atv, FeatureName.SetPosition)),
    }


def encode_artwork(artwork):
    if artwork is None:
        return None
    data = artwork.bytes
    if 0 < len(data) <= MAX_ARTWORK and data.startswith((b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff")):
        return base64.b64encode(data).decode("ascii")
    return None


async def reject_http(request, handler):
    # MRP can advertise a third-party artwork URL. Reject aiohttp requests
    # before opening a socket so pyatv falls back to artwork over the MRP tunnel.
    raise aiohttp.ClientConnectionError("HTTP requests disabled")


def emit(phase, message="", **data):
    print(json.dumps({"phase": phase, "message": message, **data}), flush=True)


class PlaybackListener:
    def __init__(self):
        self.changed = asyncio.Event()
        self.disconnected = False

    def playstatus_update(self, updater, playstatus):
        self.changed.set()

    def playstatus_error(self, updater, exception):
        self.changed.set()

    def connection_lost(self, exception):
        self.connection_closed()

    def connection_closed(self):
        self.disconnected = True
        self.changed.set()


class Helper:
    def __init__(self, host, keyring, output=emit):
        self.address = local_address(host)
        self.keyring = keyring
        self.output = output
        self.task = None
        self.pending_pin = None
        self.listener = None
        self.seek_to = None

    async def discover(self, identifier=None):
        configs = await pyatv.scan(
            asyncio.get_running_loop(),
            timeout=4,
            protocol=Protocol.AirPlay,
            hosts=[str(self.address)],
        )
        for config in configs:
            if config.address != self.address:
                continue
            service = config.get_service(Protocol.AirPlay)
            if service is None or not service.identifier:
                continue
            if identifier is not None and service.identifier != identifier:
                raise DeviceError("The Apple TV at this address has changed. Pair it again.")
            return config, service
        raise ConnectionError("Apple TV not found")

    async def start_saved(self):
        try:
            saved = await keyring_call(self.keyring.load)
        except Exception:
            self.output("error", KEYRING_ERROR)
            return
        if saved is None:
            self.output("available")
            return
        await self.reconnect(*saved)

    async def start_pairing(self):
        failure = PAIRING_ERROR
        loop = asyncio.get_running_loop()
        self.output("pairing", "Requesting a PIN from Apple TV…")
        try:
            async with aiohttp.ClientSession(middlewares=(reject_http,)) as session:
                pairing = None
                try:
                    async with asyncio.timeout(NETWORK_TIMEOUT):
                        config, service = await self.discover()
                        pairing = await pyatv.pair(config, Protocol.AirPlay, loop, session=session)
                        await pairing.begin()
                    if not pairing.device_provides_pin:
                        raise DeviceError("This Apple TV does not provide an AirPlay PIN.")
                    self.pending_pin = loop.create_future()
                    self.output("pin", "Enter the four-digit PIN shown on Apple TV.")
                    try:
                        pin = await asyncio.wait_for(self.pending_pin, timeout=PIN_TIMEOUT)
                    except TimeoutError:
                        raise DeviceError("The PIN expired. Start pairing again.") from None
                    finally:
                        self.pending_pin = None
                    self.output("pairing", "Verifying the PIN…")
                    failure = "Could not verify the PIN. Request a new PIN and try again."
                    pairing.pin(int(pin))
                    await asyncio.wait_for(pairing.finish(), timeout=NETWORK_TIMEOUT)
                    credentials = pairing.service.credentials
                    if not pairing.has_paired or not credentials:
                        raise DeviceError(failure)
                finally:
                    if pairing is not None:
                        with suppress(Exception):
                            await asyncio.wait_for(pairing.close(), timeout=2)
        except DeviceError as error:
            self.output("error", str(error))
            return
        except Exception:
            self.output("error", failure)
            return

        try:
            await keyring_call(self.keyring.save, service.identifier, credentials)
        except Exception:
            self.output("error", KEYRING_ERROR)
            return
        await self.reconnect(service.identifier, credentials)

    async def reconnect(self, identifier, credentials):
        delay = 1
        while True:
            try:
                if await self.connect(identifier, credentials):
                    delay = 1
            except DeviceError as error:
                self.output("error", str(error))
                return
            except (AuthenticationError, InvalidCredentialsError):
                self.output("error", "Apple TV rejected the saved pairing. Pair it again.")
                return
            except NotSupportedError:
                self.output("error", "This Apple TV does not offer Now Playing over AirPlay.")
                return
            except Exception:
                pass
            self.output("error", CONNECTION_ERROR)
            await asyncio.sleep(delay)
            delay = min(30, delay * 2)

    async def connect(self, identifier, credentials):
        async with aiohttp.ClientSession(middlewares=(reject_http,)) as session:
            async with asyncio.timeout(NETWORK_TIMEOUT):
                config, service = await self.discover(identifier)
                service.credentials = credentials
                atv = await pyatv.connect(config, asyncio.get_running_loop(), session=session)
            listener = PlaybackListener()
            self.listener = listener
            try:
                atv.listener = listener
                atv.push_updater.listener = listener
                with suppress(NotSupportedError):
                    atv.push_updater.start()
                return await self.watch(atv, listener)
            finally:
                self.listener = None
                self.seek_to = None
                with suppress(Exception):
                    atv.push_updater.stop()
                tasks = atv.close()
                if tasks:
                    with suppress(Exception):
                        await asyncio.wait_for(asyncio.gather(*tasks, return_exceptions=True), 2)

    async def watch(self, atv, listener):
        last_artwork_id = object()
        last_artwork = None
        reported = False
        while not listener.disconnected:
            listener.changed.clear()
            playing = await asyncio.wait_for(atv.metadata.playing(), NETWORK_TIMEOUT)
            current = snapshot(atv, playing)
            seek_to, self.seek_to = self.seek_to, None
            if seek_to is not None and current["can_seek"]:
                with suppress(NotSupportedError):
                    await asyncio.wait_for(
                        atv.remote_control.set_position(min(seek_to, current["duration"])),
                        NETWORK_TIMEOUT,
                    )
                listener.changed.set()

            artwork_id = None
            with suppress(NotSupportedError):
                artwork_id = atv.metadata.artwork_id
            if artwork_id != last_artwork_id:
                artwork = None
                if artwork_id and supports(atv, FeatureName.Artwork):
                    with suppress(NotSupportedError, TimeoutError):
                        artwork = encode_artwork(await asyncio.wait_for(atv.metadata.artwork(384), 2))
                if artwork != last_artwork:
                    current["artwork"] = artwork
                    last_artwork = artwork
                last_artwork_id = artwork_id

            if not listener.disconnected:
                self.output("connected", **current)
                reported = True
                with suppress(TimeoutError):
                    await asyncio.wait_for(listener.changed.wait(), REFRESH_SECONDS)
        return reported

    async def stop(self):
        if self.task is not None:
            self.task.cancel()
            with suppress(asyncio.CancelledError):
                await self.task
            self.task = None

    async def handle(self, command):
        if not isinstance(command, dict):
            return
        match command.get("cmd"):
            case "pair":
                await self.stop()
                self.task = asyncio.create_task(self.start_pairing())
            case "pin":
                pin = command.get("pin")
                if (
                    self.pending_pin is not None
                    and not self.pending_pin.done()
                    and isinstance(pin, str)
                    and re.fullmatch(r"[0-9]{4}", pin)
                ):
                    self.pending_pin.set_result(pin)
            case "cancel":
                await self.stop()
                self.output("available")
            case "forget":
                await self.stop()
                try:
                    await keyring_call(self.keyring.forget)
                except Exception:
                    self.output("error", KEYRING_ERROR)
                else:
                    self.output("available")
            case "seek":
                position = command.get("seconds")
                if self.listener is not None and type(position) is int and seconds(position) is not None:
                    self.seek_to = position
                    self.listener.changed.set()

    async def run(self, reader):
        self.task = asyncio.create_task(self.start_saved())
        try:
            while line := await reader.readline():
                try:
                    command = json.loads(line)
                except (ValueError, RecursionError):
                    continue
                await self.handle(command)
        finally:
            await self.stop()


async def main(host, key):
    helper = Helper(host, Keyring(key))
    reader = asyncio.StreamReader(limit=4096)
    loop = asyncio.get_running_loop()
    transport, _ = await loop.connect_read_pipe(lambda: asyncio.StreamReaderProtocol(reader), sys.stdin.buffer)
    try:
        await helper.run(reader)
    finally:
        transport.close()


if __name__ == "__main__":
    # pyatv debug logs can contain the PIN and credentials.
    logging.disable(sys.maxsize)
    if len(sys.argv) != 3 or not re.fullmatch(r"[!-~]{1,512}", sys.argv[2]):
        emit("error", "Apple TV helper requires a private address and device key.")
        sys.exit(2)
    try:
        asyncio.run(main(sys.argv[1], sys.argv[2]))
    except BrokenPipeError:
        pass
    except Exception:
        emit("error", "The Apple TV helper could not continue.")
