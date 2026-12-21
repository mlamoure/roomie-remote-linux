"""Keep one virtual pointer attached for the whole click on a headless Sway seat."""
import os
import socket
import struct
import subprocess
import sys
import time

sock = socket.socket(socket.AF_UNIX)
sock.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))


def send(obj, opcode, payload=b""):
    sock.sendall(struct.pack("IHH", obj, opcode, len(payload) + 8) + payload)


def words(*values):
    return struct.pack(f"{len(values)}I", *values)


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


def move(x, y):
    send(5, 1, words(int(time.monotonic() * 1000) % 2**32, x, y, 820, 700))
    send(5, 4)


def capture(name, delay):
    time.sleep(delay)
    subprocess.run(["grim", f"/evidence/{name}.png"], check=True)


mini = sys.argv[1:] == ["mini"]
mode = "mini" if mini else "full"
# Hover Back in Full and Play/Pause in Mini without sending a command.
x, y = (410, 150) if mini else (425, 400)
move(x, y)
capture(mode + "-early", 0.2)
capture(mode + "-hint", 0.75)
move(315, 530)
capture(mode + "-away", 0.3)
if mini:
    sys.exit(0)

move(x, y)
for state in (1, 0):
    time.sleep(0.15)
    send(5, 2, words(int(time.monotonic() * 1000) % 2**32, 0x110, state))  # BTN_LEFT
    send(5, 4)
time.sleep(0.2)
