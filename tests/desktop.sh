#!/bin/bash
# GUI test: headless Sway, the synthetic mock on 127.0.0.1 and the app, driven by a virtual keyboard
# and pointer. Run it in the dev or test container with no network (NET=none) and a writable
# /evidence; screenshots, the mock's requests and the app log land there.
# Covers: first-run connect, a keyboard and a pointer press reaching the mock, Back on Backspace
# (not Esc), holding a button on the device (keyboard and pointer), a second launch handing
# over to the running app, the volume level and mute from a controller that reports them,
# search, a bare digit
# not starting an activity, Alt+digit starting one (and not again, nor the running one), a held key
# acting once, a double-click on a search result not clicking through, hold-to-repeat (keyboard
# and pointer), tooltip timing, Mini, and the local-icon fallbacks.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin=${ROOMIE_BIN:-/app/roomie-linux}
log=/evidence/requests.txt
export XDG_RUNTIME_DIR=$(mktemp -d) WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
export POINTER_EXTENT=840x680

# Polls a command until it succeeds (10 s at most), so the test waits for state, not for time.
wait_for() {
  local what=$1; shift
  for _ in $(seq 100); do "$@" && return 0; sleep 0.1; done
  echo "timed out: $what"; cat /evidence/app.log; cat "$log"; exit 1
}
sent() { grep -q "$1" "$log"; }
count() { grep -c "$1" "$log" || true; }
at_least() { test "$(count "$1")" -ge "$2"; }
# Requests for button $1 by kind: taps, and holds (action press).
taps() { grep "'button': '$1'" "$log" | grep -c "'action': 'tap'" || true; }
holds() { grep "'button': '$1'" "$log" | grep -c "'action': 'press'" || true; }
taps_at_least() { test "$(taps "$1")" -ge "$2"; }
# True when the screen pixel at X,Y has the colour R,G,B.
pixel_is() {
  grim /tmp/probe.png
  python3 -c "from PIL import Image; import sys; a=list(map(int,sys.argv[1:]));
sys.exit(Image.open('/tmp/probe.png').convert('RGB').getpixel((a[0],a[1]))!=tuple(a[2:]))" "$@"
}
port_open() { python3 -c "import socket; socket.create_connection(('127.0.0.1', 47147), 1)" 2>/dev/null; }

printf 'output * mode 840x680\ndefault_border none\n' > "$XDG_RUNTIME_DIR/sway.conf"
sway -c "$XDG_RUNTIME_DIR/sway.conf" >/evidence/sway.log 2>&1 &
export WAYLAND_DISPLAY=wayland-1
wait_for "sway" test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
# What a Sway session tells its apps: the app treats it as a tiling compositor.
export XDG_CURRENT_DESKTOP=sway
wtype -s 600000 "" &  # a virtual keyboard keeps the seat's keyboard capability alive
python3 -u "$here/mock_controller.py" default >"$log" &
mock=$!
wait_for "mock" port_open
ROOMIE_HOST=127.0.0.1:47147 "$bin" --check

# A fresh home: no saved controller (first run), Inter as the desktop font (stable pixel positions),
# and two local icon overrides: a valid PNG for "ch-abc" and a corrupt one for "logo-netflix".
export HOME=$(mktemp -d)
export XDG_CONFIG_HOME=$HOME/.config
mkdir -p "$XDG_CONFIG_HOME/roomie-linux/icons" "$XDG_CONFIG_HOME/fontconfig"
echo '<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "fonts.dtd"><fontconfig><alias><family>sans-serif</family><prefer><family>Inter</family></prefer></alias></fontconfig>' \
  > "$XDG_CONFIG_HOME/fontconfig/fonts.conf"
python3 -c "from PIL import Image; Image.new('RGB', (32, 32), (19, 234, 97)).save('$XDG_CONFIG_HOME/roomie-linux/icons/ch-abc.png')"
echo broken > "$XDG_CONFIG_HOME/roomie-linux/icons/logo-netflix.png"

"$bin" >/evidence/app.log 2>&1 &
pid=$!
coproc PTR { python3 -u "$here/pointer.py" --stdin; }
pointer() { echo "$*" >&"${PTR[1]}"; read -r _ <&"${PTR[0]}"; }
pointer move 835 675

# First run: the setup page has the address field focused. Type the mock's address and connect.
wait_for "setup page" pixel_is 199 101 152 188 223  # the logo tile's mark
grim /evidence/setup.png
wtype "127.0.0.1:47147"
wtype -k Return
wait_for "saved controller" grep -sFxq 127.0.0.1:47147 "$XDG_CONFIG_HOME/roomie-linux/controller"
wait_for "remote panel" pixel_is 552 252 152 188 223  # the accent OK key
sleep 0.3
grim /evidence/full.png
"$bin" --check

# A keyboard press reaches the controller.
wtype -k Left
wait_for "Left from the keyboard" sent "'button': 'Left'"

# Tooltips wait 0.7 s, then stay until the pointer leaves. Hover Back without pressing it.
pointer move 421 381
sleep 0.2
grim /evidence/full-early.png
sleep 0.75
grim /evidence/full-hint.png
pointer move 835 675
sleep 0.3
grim /evidence/full-away.png
# A pointer press reaches the controller. The mock's Apple TV takes Back as its Menu command,
# which the capabilities resolve (as Roomie does), so the request names Menu.
pointer move 421 381
pointer click
wait_for "Back from the pointer" at_least "'button': 'Menu'" 1

# Search: "/" opens it, a button is found by its label, Enter presses it.
wtype -k slash
sleep 0.3
wtype "menu"
sleep 0.4
grim /evidence/search.png
wtype -k Return
wait_for "Menu from search" at_least "'button': 'Menu'" 2

# A bare digit never starts an activity (and this activity takes no digits). Mute follows as a
# marker: requests are sent in order, so anything the digit sent would already be logged.
wtype 2
wtype m
wait_for "Mute" sent "'button': 'VolumeMuteToggle'"
! sent "'au'" || { echo "a bare digit started an activity"; exit 1; }
! sent "Digit" || { echo "a digit went to an activity without digits"; exit 1; }

# Holding a key that does not repeat acts once, however long it is held.
before=$(count "'button': 'VolumeMuteToggle'")
wtype -P m -s 1500 -p m
wtype -k Left
wait_for "Left after held M" at_least "'button': 'Left'" 2
test "$(count "'button': 'VolumeMuteToggle'")" -eq $((before + 1)) || { echo "held M muted more than once"; exit 1; }

# Back is Backspace, and Esc is not a remote key. (Back is the mock Apple TV's Menu command.)
before=$(taps Menu)
wtype -k Escape
wtype -k BackSpace
wait_for "Back from Backspace" taps_at_least Menu $((before + 1))
wtype -k Left
wait_for "Left after Backspace" at_least "'button': 'Left'" 3
test "$(taps Menu)" -eq $((before + 1)) || { echo "Esc sent Back"; exit 1; }

# Holding Backspace holds the button on the controller until the key comes up: one press with
# an auto-release, then one release, and no tap. The same with the mouse button on the Back key.
taps=$(taps Menu)
wtype -P BackSpace -s 1200 -p BackSpace
wait_for "release after a keyboard hold" at_least "'action': 'release'" 1
test "$(holds Menu)" -eq 1 || { echo "keyboard hold sent $(holds Menu) presses"; exit 1; }
grep -q "'hold_ms': 8000" "$log" || { echo "hold without an auto-release"; exit 1; }
pointer move 421 381
pointer press
sleep 1.0
pointer release
wait_for "release after a pointer hold" at_least "'action': 'release'" 2
pointer move 835 675
sleep 0.3
test "$(holds Menu)" -eq 2 || { echo "pointer hold sent $(($(holds Menu) - 1)) presses"; exit 1; }
test "$(taps Menu)" -eq "$taps" || { echo "a hold also tapped"; exit 1; }

# A double-click on a search result runs it once; the second click must not land on the Up key
# under the closed dialog.
ups=$(count "'button': 'Up'")
mutes=$(count "'button': 'VolumeMuteToggle'")
wtype -k slash
sleep 0.3
wtype "mute"
sleep 0.4
pointer move 552 169
pointer dblclick
wtype -k Left
wait_for "Left after the double-click" at_least "'button': 'Left'" 4
test "$(count "'button': 'VolumeMuteToggle'")" -eq $((mutes + 1)) || { echo "search result not run once"; exit 1; }
test "$(count "'button': 'Up'")" -eq "$ups" || { echo "double-click clicked through"; exit 1; }
pointer move 835 675

# Hold to repeat: holding + (keyboard) and the + key (pointer) each send more than one tap.
before=$(count "'button': 'VolumeUp'")
wtype -P plus -s 1500 -p plus
wait_for "keyboard repeat" at_least "'button': 'VolumeUp'" $((before + 3))
before=$(count "'button': 'VolumeUp'")
pointer move 563 494
pointer press
sleep 1.2
pointer release
wait_for "pointer repeat" at_least "'button': 'VolumeUp'" $((before + 3))
sleep 0.5
after=$(count "'button': 'VolumeUp'")
sleep 0.5
test "$(count "'button': 'VolumeUp'")" -eq "$after" || { echo "taps after release"; exit 1; }
pointer move 835 675

# Mini fills the tile it was given (Sway tiles) with the controls centred; hover Play/Pause.
wtype t
wait_for "Mini" pixel_is 380 359 152 188 223  # the accent Play/Pause pill
sleep 0.3
grim /evidence/mini.png
pointer move 420 359
sleep 0.2
grim /evidence/mini-early.png
sleep 0.75
grim /evidence/mini-hint.png
pointer move 835 675
sleep 0.3
grim /evidence/mini-away.png
wtype t
wait_for "Full" pixel_is 552 252 152 188 223

# Alt+1 does not re-run the activity that is already on. Alt+2 starts the second activity, once:
# the mock never reports it running, so a second Alt+2 (or any start) waits for the first.
wtype -M alt -k 1 -m alt
wtype -M alt -k 2 -m alt
wait_for "Alt+2 start" sent "'au': '1'"
wtype -M alt -k 2 -m alt
wtype -M alt -k 3 -m alt
sleep 0.5
test "$(count "'au'")" -eq 1 || { echo "a second start went out"; exit 1; }

python3 - <<'PYTEST'
from PIL import Image, ImageChops
full = Image.open("/evidence/full.png").convert("RGB")
mini = Image.open("/evidence/mini.png").convert("RGB")

# The tooltip appears below and right of the pointer, over the gap under the key row.
for mode, baseline, bounds in [("full", full, (490, 404, 590, 416)),
                               ("mini", mini, (440, 381, 540, 389))]:
    def difference(stage):
        frame = Image.open(f"/evidence/{mode}-{stage}.png").convert("RGB")
        delta = ImageChops.difference(frame.crop(bounds), baseline.crop(bounds))
        return sum(max(pixel) > 30 for pixel in delta.getdata())

    assert difference("early") < 50, f"{mode} tooltip appeared immediately"
    assert difference("hint") > 300, f"{mode} tooltip missing after hover"
    assert difference("away") < 50, f"{mode} tooltip stayed after leaving"

def contains(image, bounds, color):
    return any(pixel == color for pixel in image.crop(bounds).getdata())

# The mock names the Apple TV activity "Watch Plex": its embedded artwork shows in the title, the
# sidebar and Mini. "Watch Netflix" falls back from the corrupt PNG; "Watch TV" uses the local PNG.
for image, bounds in [(full, (292, 66, 336, 110)), (full, (14, 203, 46, 235)),
                      (mini, (158, 286, 202, 330))]:
    assert contains(image, bounds, (25, 31, 48)), "missing embedded Apple TV icon"
assert contains(full, (14, 245, 46, 277), (172, 23, 48)), "missing corrupt PNG fallback"
assert contains(full, (14, 287, 46, 319), (19, 234, 97)), "missing local PNG"
assert full.size == mini.size and full.tobytes() != mini.tobytes()
PYTEST

# A second launch asks the running app to come forward and exits by itself: no second window.
timeout 5 "$bin" || { echo "a second launch did not hand over to the running app"; exit 1; }
kill -0 "$pid"
cat "$log"
kill "$pid" "$mock"
wait "$mock" 2>/dev/null || true

# Volume feedback, from a mock that reports it (the run above had a controller without it, and
# its volume row looked as it always did): the level shows between the volume keys, follows a
# volume key, and Mute lights up.
bash "$here/shots.sh" MOCK_VOLUME=40 wait:0.8 shot:volume key:plus wait:0.8 shot:volume-up \
  key:m wait:0.8 shot:volume-muted
python3 - <<'PYTEST'
from PIL import Image, ImageChops

def crop(name, box):
    return Image.open(f"/evidence/{name}.png").convert("RGB").crop(box)

def changed(before, after, box):
    delta = ImageChops.difference(crop(before, box), crop(after, box))
    return sum(max(pixel) > 30 for pixel in delta.getdata())

level = (462, 478, 528, 510)  # between the volume keys
assert changed("full", "volume", level) > 40, "no volume level shown"
assert changed("volume", "volume-up", level) > 5, "the level did not follow the volume key"
mute = (646, 478, 656, 486)  # the Mute key's face, clear of its icon and legend
assert set(crop("volume-up", mute).getdata()) != {(152, 188, 223)}, "Mute lit while not muted"
assert set(crop("volume-muted", mute).getdata()) == {(152, 188, 223)}, "Mute did not light up"
PYTEST
echo "desktop.sh: volume checks passed"

# X11: GPUI reports every auto-repeat there as a fresh key press (often as a release and press
# pair). Held keys must still act once, and only the repeatable ones repeat. A second launch
# restores the minimized window. Needs Xvfb, openbox
# and xdotool (tests/Containerfile).
if command -v Xvfb >/dev/null; then
  c() { grep -c "$1" /evidence/requests.txt || true; }
  export -f c
  bash "$here/shots.sh" COMPOSITOR=x11 SIZE=840x680 \
    hold:m:1.5 sh:'test "$(c VolumeMuteToggle)" -eq 1 || { echo "X11: held M muted $(c VolumeMuteToggle) times"; exit 1; }' \
    key:m key:m sh:'test "$(c VolumeMuteToggle)" -eq 3 || { echo "X11: separate M taps lost"; exit 1; }' \
    hold:plus:1.5 sh:'test "$(c VolumeUp)" -ge 4 || { echo "X11: held + did not repeat"; exit 1; }' \
    wait:0.8 sh:'n=$(c VolumeUp); sleep 0.6; test "$(c VolumeUp)" -eq "$n" || { echo "X11: taps after release"; exit 1; }' \
    hold:t:1.5 shot:x11-mini sh:'xdotool search --name "Roomie.*Mini" >/dev/null || { echo "X11: held T did not end in Mini"; exit 1; }' \
    hold:BackSpace:1.2 wait:0.5 sh:'test "$(c "action.: .press")" -eq 1 -a "$(c "action.: .release")" -eq 1 || { echo "X11: held Backspace sent $(c "action.: .press") holds, $(c "action.: .release") releases"; exit 1; }' \
    key:BackSpace sh:'test "$(c "action.: .press")" -eq 1 || { echo "X11: a Backspace tap became a hold"; exit 1; }' \
    sh:'xdotool windowminimize "$(xdotool search --onlyvisible --name "^Roomie" | head -1)"; sleep 0.6; ! xdotool search --onlyvisible --name "^Roomie" >/dev/null || { echo "X11: the window did not minimize"; exit 1; }' \
    sh:'timeout 5 "${ROOMIE_BIN:-/app/roomie-linux}" || { echo "X11: a second launch did not hand over"; exit 1; }' \
    wait:0.8 sh:'xdotool search --onlyvisible --name "^Roomie" >/dev/null || { echo "X11: a second launch did not restore the minimized window"; exit 1; }' \
    hold:alt+2:1.5 sh:'test "$(c ".au.:")" -eq 1 || { echo "X11: held Alt+2 started $(c ".au.:") times"; exit 1; }'
  echo "desktop.sh: X11 checks passed"
else
  echo "desktop.sh: X11 checks skipped (no Xvfb in this image)"
fi

# Exercise pairing against a synthetic helper, including a leading zero.
# A PIN or Return escaping the dialog would press a button on the controller.
bash "$here/shots.sh" MOCK_APPLE_TV=1 ROOMIE_ATV_HELPER="$here/mock_atv.py" \
  click:755,150 wait:1 type:0123 key:Return wait:1 shot:playing \
  click:675,216 wait:1 shot:seek click:87,134 wait:1 shot:switched
test ! -s /evidence/requests.txt
python3 - <<'PYTEST'
from PIL import Image

def frame(name):
    return Image.open(f"/evidence/{name}.png").convert("RGB")

playing, seek, switched = map(frame, ("playing", "seek", "switched"))
art = (21, 213, 141)
assert playing.getpixel((330, 190)) == art, "missing artwork"
assert playing.getpixel((625, 216)) != seek.getpixel((625, 216)), "seek did not advance"
assert switched.getpixel((330, 190)) != art, "artwork survived a room switch"
PYTEST
echo "desktop.sh: Apple TV checks passed"

# Dismiss temporarily, restore through the keyboard-opened dialog, then
# dismiss persistently. The gear and global switch must not send remote keys.
bash "$here/shots.sh" MOCK_APPLE_TV=1 ROOMIE_ATV_HELPER="$here/mock_atv.py" \
  shot:offer click:787,183 shot:temporary \
  sh:'test ! -e "$XDG_CONFIG_HOME/roomie-linux/apple-tv.json"' \
  key:ctrl+i click:610,370 key:Escape wait:0.5 shot:restored \
  click:710,182 shot:permanent \
  sh:'grep -q "Test player" "$XDG_CONFIG_HOME/roomie-linux/apple-tv.json"' \
  click:750,22 click:610,370 wait:0.5 click:620,305 key:Escape shot:disabled \
  sh:'grep -q "\"disabled\":true" "$XDG_CONFIG_HOME/roomie-linux/apple-tv.json"'
test ! -s /evidence/requests.txt
python3 - <<'PYTEST'
from PIL import Image

def offered(name):
    image = Image.open(f"/evidence/{name}.png").convert("RGB")
    return image.getpixel((715, 148)) == (152, 188, 223)

assert offered("offer") and offered("restored")
assert not any(map(offered, ["temporary", "permanent", "disabled"]))
PYTEST
echo "desktop.sh: all checks passed"
