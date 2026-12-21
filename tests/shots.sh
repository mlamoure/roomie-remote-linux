#!/bin/bash
# shots.sh: drive the app in headless Sway and take screenshots. Run it inside the dev container
# with no network, for example from the host:
#   NET=none EVIDENCE=/tmp/ev $DEV $WORKTREE $NAME bash tests/shots.sh SCENARIO=large shot:main key:Down shot:after
#
# Settings: environment variables, or NAME=value arguments before the steps (dev.sh does not pass
# the host environment into the container, so use the arguments there):
#   SIZE=840x680        Sway output size; the app window fills it (tiling, no borders)
#   COMPOSITOR=sway     or labwc: stacking, client-side decorations (the header is the title bar),
#                       a 1280x720 output with the window floating on it; or x11: Xvfb with
#                       openbox, keys and pointer through xdotool, the X server's own key repeat
#                       (GPUI reports every X11 repeat as a fresh press)
#   SCENARIO=default    mock scenario: default or large (see tests/mock_controller.py)
#   CONTROLLER=127.0.0.1:47147   saved controller address; CONTROLLER= starts with none (first run)
#   OMARCHY=path        copy this colors.toml in as the active Omarchy theme (default: none)
#   PREPARE='command'   run after the fixture HOME exists, before the app starts ($HOME is set)
#   XDG_CURRENT_DESKTOP=sway  what the app is told about the desktop; sway (default) is tiling,
#                       GNOME or KDE exercise the stacking-desktop paths (Mini resizes the window)
#   ROOMIE_THEME=light|dark  force a colour theme (default: no portal here, so dark)
#   UI_FONT=Inter       the desktop's sans-serif font (fontconfig alias in the fixture HOME);
#   MONO_FONT='JetBrains Mono'  and its monospace font (Omarchy); empty = the image's defaults
#   MOCK_*              passed to the mock (MOCK_DELAY, MOCK_FAIL, MOCK_START_DELAY, ...)
#   ROOMIE_BIN          the app binary (the dev container sets it)
# HOME is a fresh empty directory (XDG_CONFIG_HOME=$HOME/.config), so nothing leaks between runs.
#
# Steps (arguments, or -f FILE with one step per line, # comments allowed), run in order:
#   shot:NAME          screenshot to /evidence/NAME.png
#   wait:SECONDS       sleep (default 0.4 s settle after every key, type and pointer step)
#   key:NAME           press a key (xkb name: Return, Escape, Left, Page_Down, slash, 1, ...)
#   key:ctrl+k         with modifiers: ctrl, alt, shift, logo (alt+1, ctrl+comma, shift+Escape;
#                      write + as plus)
#   type:TEXT          type text (the rest of the step, spaces allowed)
#   hold:KEY:SECONDS   hold a key down for SECONDS (key repeat tests)
#   move:X,Y           move the pointer; click:X,Y moves and clicks; dblclick:X,Y double-clicks,
#                      rclick:X,Y right-clicks
#   down:X,Y / up      press at X,Y / release the left button (pointer hold tests)
#   scroll:X,Y,N       turn the wheel N notches over X,Y (negative = up)
#   ctl:LINE           append LINE to the mock's control file (offline, hang, delay 2, fail Guide)
#   ctl:               empty the control file (the mock answers normally again)
#   sh:COMMAND         run a shell command (e.g. sh:grep -c Guide /evidence/requests.txt)
# The mock's POST bodies go to /evidence/requests.txt; app output to /evidence/app.log, the
# compositor's to /evidence/compositor.log.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
while [[ ${1:-} =~ ^[A-Z_]+= ]]; do export "$1"; shift; done
steps=()
if [[ ${1:-} == -f ]]; then
  while IFS= read -r line; do
    [[ -z ${line// } || $line == \#* ]] || steps+=("$line")
  done < "$2"
else
  steps=("$@")
fi
# labwc's headless output is always 1280x720; the app opens as a normal 840x680 window on it.
[[ ${COMPOSITOR:-sway} == labwc ]] && SIZE=1280x720
size=${SIZE:-840x680}
export POINTER_EXTENT=$size
export XDG_RUNTIME_DIR=$(mktemp -d) WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
export HOME=$(mktemp -d) MOCK_CONTROL=$(mktemp)
export XDG_CONFIG_HOME=$HOME/.config XDG_STATE_HOME=$HOME/.local/state XDG_DATA_HOME=$HOME/.local/share
mkdir -p "$XDG_CONFIG_HOME/roomie-linux"
if [[ -n ${CONTROLLER-127.0.0.1:47147} ]]; then
  echo "${CONTROLLER-127.0.0.1:47147}" > "$XDG_CONFIG_HOME/roomie-linux/controller"
fi
if [[ -n ${OMARCHY:-} ]]; then
  mkdir -p "$HOME/.local/state/omarchy/current/theme"
  cp "$OMARCHY" "$HOME/.local/state/omarchy/current/theme/colors.toml"
fi
if [[ -n ${UI_FONT-Inter}${MONO_FONT-JetBrains Mono} ]]; then
  mkdir -p "$XDG_CONFIG_HOME/fontconfig"
  {
    echo '<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "fonts.dtd"><fontconfig>'
    [[ -z ${UI_FONT-Inter} ]] ||
      echo "<alias><family>sans-serif</family><prefer><family>${UI_FONT-Inter}</family></prefer></alias>"
    [[ -z ${MONO_FONT-JetBrains Mono} ]] ||
      echo "<alias><family>monospace</family><prefer><family>${MONO_FONT-JetBrains Mono}</family></prefer></alias>"
    echo '</fontconfig>'
  } > "$XDG_CONFIG_HOME/fontconfig/fonts.conf"
fi
[[ -z ${PREPARE:-} ]] || bash -c "$PREPARE"

x11=false
if [[ ${COMPOSITOR:-sway} == x11 ]]; then
  x11=true
  Xvfb :99 -screen 0 "${size}x24" -ac >/evidence/compositor.log 2>&1 &
  export DISPLAY=:99
  sleep 1
  openbox >>/evidence/compositor.log 2>&1 &
  xset r rate 300 30  # a typical desktop's repeat: 300 ms delay, 30 a second
  unset WAYLAND_DISPLAY
  export XDG_CURRENT_DESKTOP=${XDG_CURRENT_DESKTOP-openbox}
elif [[ ${COMPOSITOR:-sway} == labwc ]]; then
  # Stacking, and it leaves decorations to the client (as GNOME does on Wayland).
  mkdir -p "$XDG_CONFIG_HOME/labwc"
  echo '<labwc_config><core><decoration>client</decoration></core></labwc_config>' \
    > "$XDG_CONFIG_HOME/labwc/rc.xml"
  WLR_HEADLESS_OUTPUTS=1 labwc -C "$XDG_CONFIG_HOME/labwc" >/evidence/compositor.log 2>&1 &
  desktop=labwc
  # labwc grants whatever the client asks for, so ask for client-side decorations: GPUI then
  # takes the same path as on GNOME, which offers no server-side decorations at all.
  export ROOMIE_DECORATIONS=${ROOMIE_DECORATIONS-client}
else
  printf 'output * mode %s\ndefault_border none\n' "$size" > "$HOME/sway.conf"
  sway -c "$HOME/sway.conf" >/evidence/compositor.log 2>&1 &
  desktop=sway
fi
if ! $x11; then
  sleep 1
  WAYLAND_DISPLAY=$(cd "$XDG_RUNTIME_DIR" && ls wayland-? 2>/dev/null | head -1)
  export WAYLAND_DISPLAY XDG_CURRENT_DESKTOP=${XDG_CURRENT_DESKTOP-$desktop}
  [[ -S $XDG_RUNTIME_DIR/$WAYLAND_DISPLAY ]] || { cat /evidence/compositor.log; exit 1; }
  wtype -s 600000 "" &  # a virtual keyboard keeps the seat's keyboard capability alive
fi
python3 -u "$here/mock_controller.py" "${SCENARIO:-default}" >/evidence/requests.txt &
mock=$!
sleep 0.5
"${ROOMIE_BIN:-/app/roomie-linux}" >/evidence/app.log 2>&1 &
app=$!
if $x11; then
  # The same verbs as pointer.py, through xdotool.
  pointer() {
    case $1 in
      move) xdotool mousemove "$2" "$3" ;;
      click) xdotool click 1 ;;
      dblclick) xdotool click --repeat 2 --delay 100 1 ;;
      rclick) xdotool click 3 ;;
      press) xdotool mousedown 1 ;;
      release) xdotool mouseup 1 ;;
      scroll) local n=$2 b=5; ((n < 0)) && { n=$((-n)); b=4; }; xdotool click --repeat "$n" "$b" ;;
    esac
  }
else
  coproc PTR { python3 -u "$here/pointer.py" --stdin; }
  pointer() { echo "$*" >&"${PTR[1]}"; read -r _ <&"${PTR[0]}"; }
fi
sleep 3
kill -0 "$app"
if $x11; then
  xdotool windowactivate --sync "$(xdotool search --name '^Roomie' | head -1)"
fi

for step in "${steps[@]}"; do
  verb=${step%%:*} arg=${step#*:}
  case $verb in
    shot)
      if $x11; then import -window root "/evidence/$arg.png"; else grim "/evidence/$arg.png"; fi
      echo "saved /evidence/$arg.png" ;;
    wait) sleep "$arg" ;;
    key) if $x11; then xdotool key "$arg"; sleep 0.4; continue; fi
      IFS=+ read -ra parts <<< "$arg"
      down=() up=()
      for m in "${parts[@]:0:${#parts[@]}-1}"; do down+=(-M "$m"); up+=(-m "$m"); done
      wtype "${down[@]}" -k "${parts[-1]}" "${up[@]}"; sleep 0.4 ;;
    type) if $x11; then xdotool type "$arg"; else wtype "$arg"; fi; sleep 0.4 ;;
    hold)
      if $x11; then
        xdotool keydown "${arg%%:*}"; sleep "${arg##*:}"; xdotool keyup "${arg%%:*}"
      else
        wtype -P "${arg%%:*}" -s "$(awk "BEGIN{print int(${arg##*:} * 1000)}")" -p "${arg%%:*}"
      fi
      sleep 0.4 ;;
    move) pointer move "${arg/,/ }"; sleep 0.4 ;;
    click) pointer move "${arg/,/ }"; pointer click; sleep 0.4 ;;
    dblclick) pointer move "${arg/,/ }"; pointer dblclick; sleep 0.6 ;;
    rclick) pointer move "${arg/,/ }"; pointer rclick; sleep 0.4 ;;
    down) pointer move "${arg/,/ }"; pointer press ;;
    up) pointer release; sleep 0.4 ;;
    scroll) IFS=, read -r x y n <<< "$arg"; pointer move "$x" "$y"; pointer scroll "$n"; sleep 0.4 ;;
    ctl) if [[ -z $arg ]]; then : > "$MOCK_CONTROL"; else echo "$arg" >> "$MOCK_CONTROL"; fi ;;
    sh) bash -c "$arg" ;;
    *) echo "unknown step: $step" >&2; exit 2 ;;
  esac
done
kill -0 "$app" || { echo "app exited"; cat /evidence/app.log; exit 1; }
kill "$app" "$mock"
