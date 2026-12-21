"""Drive one virtual pointer on a headless Sway seat (zwlr_virtual_pointer_v1).

Commands come from the arguments, or one per line on stdin with --stdin (each answered with "ok",
so a shell coprocess can wait for it). The pointer stays attached for the whole run, so a press and
its release, or a hover, reach the app as one continuous pointer.

  move X Y     put the pointer at output pixel X,Y
  press        hold the left button        release   let it go
  click        press and release (0.15 s apart)
  dblclick     two clicks 0.1 s apart
  rclick       a right-button click
  scroll N     turn the wheel N notches (positive = down)
  sleep S      wait S seconds
  shot NAME    save a grim screenshot to /evidence/NAME.png

The output size comes from POINTER_EXTENT (default 820x700): it must match the Sway output mode.
"""
import os
import socket
import struct
import subprocess
import sys
import time

WIDTH, HEIGHT = map(int, os.environ.get("POINTER_EXTENT", "820x700").split("x"))
sock = socket.socket(socket.AF_UNIX)
sock.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))


def send(obj, opcode, payload=b""):
    sock.sendall(struct.pack("IHH", obj, opcode, len(payload) + 8) + payload)


def words(*values):
    return struct.pack(f"{len(values)}I", *values)


def now():
    return int(time.monotonic() * 1000) % 2**32


send(1, 1, words(2))  # wl_display.get_registry
send(1, 0, words(3))  # wl_display.sync
interface = b"zwlr_virtual_pointer_manager_v1\0"
manager = None
while True:
    obj, opcode, size = struct.unpack("IHH", sock.recv(8, socket.MSG_WAITALL))
    data = sock.recv(size - 8, socket.MSG_WAITALL)
    if obj == 3:
        break
    if obj == 2 and opcode == 0 and data[8:].startswith(interface):
        manager = data[:8] + interface.ljust((len(interface) + 3) & ~3, b"\0")
assert manager, "Compositor lacks virtual pointer support"
send(2, 0, manager + words(1, 4))  # wl_registry.bind
send(4, 0, words(0, 5))  # create_virtual_pointer
time.sleep(0.3)


def button(state, code=0x110):  # BTN_LEFT
    send(5, 2, words(now(), code, state))
    send(5, 4)  # frame


def run(command):
    name, *args = command.split()
    if name == "move":
        send(5, 1, words(now(), int(args[0]), int(args[1]), WIDTH, HEIGHT))  # motion_absolute
        send(5, 4)
    elif name in ("press", "release"):
        button(int(name == "press"))
    elif name == "click":
        button(1)
        time.sleep(0.15)
        button(0)
    elif name == "rclick":
        button(1, 0x111)  # BTN_RIGHT
        time.sleep(0.15)
        button(0, 0x111)
    elif name == "dblclick":
        for _ in range(2):
            button(1)
            time.sleep(0.05)
            button(0)
            time.sleep(0.1)
    elif name == "scroll":
        notches = int(args[0])
        send(5, 5, words(0))  # axis_source: wheel
        # axis_discrete: vertical axis, 15 px a notch as 24.8 fixed point, then the notch count.
        value = (15 * notches * 256) & 0xFFFFFFFF
        send(5, 7, words(now(), 0, value, notches & 0xFFFFFFFF))
        send(5, 4)
    elif name == "sleep":
        time.sleep(float(args[0]))
    elif name == "shot":
        subprocess.run(["grim", f"/evidence/{args[0]}.png"], check=True)
    else:
        raise SystemExit(f"unknown pointer command: {command}")


if sys.argv[1:] == ["--stdin"]:
    for line in sys.stdin:
        if line.strip():
            run(line)
        print("ok", flush=True)
else:
    for command in sys.argv[1:]:
        run(command)
    time.sleep(0.2)
