# Roomie Linux guide

[Back to Roomie Linux](README.md)

## Before you start

**You need a dedicated, always-on Roomie Primary Controller with Local Network Control enabled.** The Linux app cannot replace the controller. Use Roomie X 10.3 or newer with the Universal Remote API. Keep Roomie running in the foreground on the primary device. For an iPad, use continuous power and Guided Access to keep the app awake. Give the controller a stable LAN address.

1. In Roomie, configure the devices, rooms and activities and designate the dedicated device as the Primary Controller.
2. Enable **Local Network Control** in Roomie settings on that controller.
3. Connect your Linux desktop to a network that can reach the controller.

The [Roomie API](https://roomieremote.com/support) uses plain HTTP. Keep it on a trusted network. Do not forward port 47147 to the internet. If the controller sleeps, loses its primary role or goes offline, control stops.

## Install and connect

[Download the latest Flatpak](https://github.com/mlamoure/roomie-remote-linux/releases/latest). Choose `x86_64` for most Intel and AMD computers or `aarch64` for ARM64. If you’re unsure, run `uname -m` to check.

Open the downloaded file in your software center, or run these commands in the download folder with Flatpak installed.

```sh
flatpak install --user "./roomie-linux-0.6.0-$(uname -m).flatpak"
flatpak run io.github.mlamoure.RoomieLinux
```

### Update

Quit Roomie and download the new Flatpak. In the download folder, run

```sh
flatpak install --user --reinstall "./roomie-linux-0.6.0-$(uname -m).flatpak"
```

If you use the Omarchy bar widget, [install its new archive](#omarchy-bar) too.

### Find a controller

On first launch the app opens a setup page and listens for Roomie announcements. Controllers appear under **Found on this network** as Roomie confirms them, each with its address and rooms. Choose one with the arrow keys or the mouse and press **Enter** or **Connect**. If yours isn't listed, type its hostname or IP address in **Or enter its address**, optionally followed by a port, such as `controller.local:47147` (no `http://` and no path). The app remembers the controller after a successful connection.

To change controllers later, click the connection status in the header or press **Ctrl+,**. **Ctrl+R** listens again, and **Esc** returns to the remote.

### If your controller is missing

Discovery listens on the default IPv4 network for multicast to `239.255.255.250:47148` from private or link-local addresses on UDP port 47148. Roomie also needs TCP port 47147 for control. VMs, VLANs, wireless isolation and firewalls can block multicast. If the list is empty, use the manual field. The app does not scan the subnet. Run `flatpak run io.github.mlamoure.RoomieLinux --discover` to list verified beacons without saving a choice.

### Runtime and configuration

The Flatpak uses the Freedesktop 26.08 runtime and needs a network connection, a display and graphics acceleration. It reads Omarchy theme settings from `~/.local/state/omarchy`.

For a native build, set `ROOMIE_HOST` for one run or save the address in `$XDG_CONFIG_HOME/roomie-linux/controller` (normally `~/.config/roomie-linux/controller`). The environment variable takes priority.

### Themes and window

With an active Omarchy theme the app uses its colours and your monospace font, and follows theme changes live. Otherwise it follows your desktop's light or dark setting (through the XDG desktop portal, switching live) and uses your interface font. Without a portal that reports a preference it uses the dark theme. Set `ROOMIE_THEME=light` or `ROOMIE_THEME=dark` to choose one yourself.

When the desktop leaves window decorations to the app (GNOME on Wayland), the header is the title bar: drag it to move the window, double-click it to maximize or restore, right-click it for the window menu, drag an edge to resize, and use the round close button on the right. Elsewhere the desktop draws its own title bar. Set `ROOMIE_DECORATIONS=client` to use the app's header everywhere.

## Using the remote

One Roomie window runs per login. Launching the app again brings the open window forward instead of opening another. How far forward is up to your desktop: Hyprland focuses it when `misc:focus_on_activate` is on (Omarchy's default), X11 window managers raise and restore it, and GNOME or KDE on Wayland may only mark it as wanting attention.

The left side lists your **rooms** (a filled dot means the room is on, with the running activity on the right) and the selected room's **activities**. On narrow windows the list is hidden: press **/**, or click the room or activity name above the keys, to switch rooms or start activities. **Ctrl+1**–**9** switches rooms directly.

- **Start an activity** by clicking it, with **Alt+1**–**9**, or from search. Starting powers its equipment on. While Roomie starts it, the remote shows **Starting** and its keys wait; they return when Roomie reports the activity running. If Roomie hasn't reported it after 45 seconds, the remote says so and the keys return. While a start is under way, no other activity starts in that room.
- Starting the activity that is already on (a click, **Alt+1**–**9**) only tells you it is on, so a stray click or key doesn't restart it. **Shift+click** it in the list to run it again.
- **Off** (top right) turns the room off, also while an activity is starting. It has no keyboard shortcut, on purpose.
- When a room is off, the remote shows its activities as large tiles. A room without activities says so; set them up in Roomie. Click the room name to switch to another room.
- **Hold OK, Back, Home, Menu, Rewind or Fast forward** (the key or the mouse button) for a long press: after 0.4 seconds Roomie holds that button on the device until you let go, for 8 seconds at most. A shorter press is one press, sent as you let go. What a long press does is up to the device and Roomie's mapping for it.
- Keys the running activity doesn't support are dimmed and do nothing. Back, Home, Menu, the playback keys and Mute show their keyboard shortcut in their corner; the arrows, OK, the volume keys and the row of extras don't. In **More**, the channel, Guide and Info keys show theirs. Hovering over a key for 0.7 seconds shows a tooltip with its shortcut.
- The row under the main keys holds up to four extras the activity supports (such as channel, Guide and Info). **More** opens every other button the activity supports, in the groups Channel, Volume, Playback, Navigation, Numbers, Color and More (a group with nothing in it is left out). **Remote** or **Esc** returns.
- **Volume and mute.** When the controller's Roomie reports the room's volume, the level shows between **−** and **+**, written as Roomie's own remote writes it (dB where the receiver counts in dB), and **Mute** lights up and reads **Muted** while the room is muted. The app looks for this each time it connects or reconnects, so there is nothing to set up, and it follows the controller's event stream to show a change at once. With a Roomie that doesn't report volume, or until the device has reported a level, the row is just the three keys. This part was written from Roomie's description of the feature, before Roomie shipped it: if your Roomie has volume feedback and no level appears, run [the check](#check-connectivity-without-operating-equipment) and report what it prints.
- After the controller accepts a press, the bottom line shows **Sent to** the room. If a press fails, the bottom line turns red and says why, until you dismiss it, the next press succeeds, or 10 seconds pass. When the controller couldn't be reached or answered with an error, it says the press **wasn't sent**; when it didn't answer within 5 seconds, it says the press **may not have been sent**, because the controller may still have acted on it.
- Presses go out one at a time. If the controller is slow, up to four wait their turn; a press that waited more than 2 seconds is dropped instead of being sent late, and the bottom line says how many weren't sent.

### When the controller is offline

If the controller stops answering, or isn't reachable when the app starts (a laptop may start before its Wi-Fi), the remote shows **Can't reach the controller** with the time it stopped answering. It tries again every 5 seconds and counts down; **Retry now** tries at once and **Change controller** opens the setup page. The keys are paused and nothing waits to be sent: a press or start made as the connection drops is reported as not sent, and nothing is sent when the controller comes back. When the controller answers again, the remote returns by itself.

## Apple TV Now Playing

In the Flatpak, select a room with a running Apple TV activity and choose **Pair Apple TV** in the full remote. Enter the four digits shown on the Apple TV. The app uses the playback button mapping to find the right player, even when another room shares it. Pair each player once per desktop and controller. Your desktop keyring protects the pairing.

Choose **×** to hide the pairing prompt until you quit the app, or **Don’t show again** to keep it hidden for this Apple TV across activities and restarts. Open the **Integrations** gear in the full remote (**Ctrl+I**) and choose **Enable** next to a hidden player to restore its prompt. You can pair or manage the current player here. Turn **Apple TV Now Playing** off to stop all Apple TV connections without removing pairings or changing prompt preferences.

When the streaming app supplies them, the remote shows artwork, title, episode information, elapsed time and time left. Click the progress bar to jump when seeking is available. Live streams and some apps omit timing or artwork. Regular controls work without pairing. Choose **Disconnect**, then **Forget pairing** to remove a saved pairing.

The desktop needs network access to the player and a working Secret portal. If pairing fails, check AirPlay access, unlock your keyring and retry. The Flatpak includes [pyatv](https://pyatv.dev/). Native installs without a helper keep the standard remote.

## Activity icons

The activity list, the remote's title and search use the icon ID from Roomie, so renaming an activity keeps its icon. The app includes six symbols and 380 short text badges. A play symbol covers unknown or missing IDs.

To override a symbol or add a new one, place a PNG named after the exact icon ID (for example, `logo-appletv.png`) in the appropriate folder and restart the app. Roomie reports this ID in the activity’s `ic` field under `/rooms`.

- Flatpak uses `~/.var/app/io.github.mlamoure.RoomieLinux/config/roomie-linux/icons/`.
- Native installations use `$XDG_CONFIG_HOME/roomie-linux/icons/`, normally `~/.config/roomie-linux/icons/`.

Use a square PNG at least 88 pixels wide for sharp results. Icons load locally and require no extra network requests.

## Keyboard controls

Press **?** in the app to see this table. Hover over a button for 0.7 seconds to see its action and shortcut.

| Action | Keys |
| --- | --- |
| Move | Arrow keys, or H J K L |
| Select | Enter; hold for a long press |
| Back | Backspace (**Bksp** on the key); hold for a long press |
| Home | Home, or Shift+Esc; hold for a long press |
| Menu | C, or the keyboard's Menu key; hold for a long press |
| Play or pause | Space |
| Rewind, fast forward | R, F; hold to keep going |
| Previous, next track | P, N |
| Volume down, up | − and + (also =); hold to repeat |
| Mute | M |
| Channel up, down | Page Up, Page Down; hold to repeat |
| Guide, Info | G, I |
| Channel digits | 0–9, when the activity supports them |
| Switch room | Ctrl+1 to Ctrl+9 |
| Start an activity | Alt+1 to Alt+9 |
| Search rooms, activities and buttons | / or Ctrl+K |
| Integrations in the full remote | Ctrl+I |
| Choose controller | Ctrl+, |
| Keyboard shortcuts | ? |
| Quit | Ctrl+Q |

**Changed in 0.4.0:** **Esc** no longer sends Back (use **Backspace**), and a short press of Select, Back, Home, Menu, Rewind or Fast forward is sent as you let go of the key, because holding it now means a long press.

**Changed in 0.3.0:** the bare digits **1**–**9** no longer start activities (they send channel digits when the activity supports them; use **Alt+1**–**9** to start an activity), and **Menu** moved from **F** to **C** (**F** is now fast forward).

Turning a room off has no key, on purpose: use the **Off** button. Shortcuts apply while the window has focus and no dialog or text field is active. Held arrows, volume and channel keys, on the keyboard or with the mouse, send one press at once, then repeat about five times a second after a short delay, on X11 and Wayland alike; a repeat is skipped while the controller is still answering the previous one, so presses never pile up. Repeating stops for good after 8 seconds, and when the room or its activity changes, the controller goes offline, a dialog opens or the window loses focus; press again to continue. Select, Back, Home, Menu, Rewind and Fast forward are held on the device while you hold them (see [Using the remote](#using-the-remote)); the same things end that hold. Every other key acts once per press, however long you hold it. **Esc** is not a remote key: it closes the More panel, search and dialogs. Whether a key works depends on Roomie's mapping for the running activity: keys it does not support are dimmed.

### Search

Press **/** or **Ctrl+K**, or click the search field, the activity title, or the name of a room that is off. Rooms are listed first, so when a room matches, **Enter** on the top result only switches rooms. When no room matches, the top result can be an activity, and **Enter** starts it. Activities show **Start**, or **Show** when already on (it switches to that room without restarting it). Once you type, the buttons of the selected room's running activity are listed too, and **Enter** presses one. **Up** and **Down** choose, **Esc** closes.

## Quick Controls

Quick Controls are included in the Flatpak. Set up the controller in the full remote first.

### Omarchy bar

Download the Omarchy widget archive alongside the Flatpak from [GitHub Releases](https://github.com/mlamoure/roomie-remote-linux/releases/latest). In your download folder, run

```sh
mkdir -p ~/.config/omarchy/plugins
tar -xzf roomie-linux-0.6.0-omarchy.tar.gz -C ~/.config/omarchy/plugins
```

If you have a source checkout, you can install the same widget from the repository root.

```sh
mkdir -p ~/.config/omarchy/plugins/roomie.remote
cp omarchy/manifest.json omarchy/BarWidget.qml ~/.config/omarchy/plugins/roomie.remote/
```

Add `roomie.remote` to the bar layout in Omarchy's bar settings. Click the Roomie icon to open Quick Controls. Right-click for the app menu. Middle-click to play or pause. Use the room picker to switch rooms and pin the rooms you use most. The panel shows activities, playback keys and volume for the selected room. Paired Apple TVs can also show Now Playing and allow seeking. Use **Open remote** to bring up the full remote for the selected room.

Right-click the Roomie icon and choose **Settings**. Under **Appearance**, choose Remote, TV, Play or the monochrome Roomie logo. **Automatic** follows the bar’s icon size. Small, Medium and Large change the artwork while keeping the same click area. When the selected room has an activity running, the icon can use the theme accent, show a status dot or stay unchanged.

The bar previews changes as you choose. **Done** saves them in the Omarchy widget settings. Close the panel to cancel appearance changes. **Reset appearance** restores Remote, Automatic and Accent color without changing desktop preferences.

### Other desktops

Launch the tray from a terminal.

```sh
flatpak run io.github.mlamoure.RoomieLinux --tray
```

On desktops with a StatusNotifier tray, such as KDE Plasma, click the Roomie icon to open the full remote. Use its context menu to select and pin rooms, start activities, turn a room off, control playback and set preferences. GNOME may need a tray extension to show the icon.

### Desktop settings

Open **Settings** from the Roomie bar or **Desktop settings** from the tray.

- **Scroll to adjust volume** lets you scroll over the icon to change the selected room's volume.
- **System media controls** lets the desktop's media keys and media widget control the selected room through MPRIS. When a paired Apple TV supplies Now Playing, the desktop can also show playback details and seek when supported. This option is off by default.
- **Keep quick controls active** lets the tray continue controlling the room after you close the full remote. Use **Quit Roomie** in the Omarchy bar or **Quit Roomie Remote** in the tray to close both.
- On Omarchy, **Start Quick Controls when the bar loads** is on by default. Turn it off to start Quick Controls only when you click the bar icon. Changes take effect the next time the bar loads. The full remote opens only on request.
- On other desktops, **Start at login** requests autostart through the desktop's Background portal. It requires portal support and approval.

## What's new in 0.6.0

- Quick Controls replace the Mini window. Use the Omarchy bar widget or the standard Linux tray menu for room, activity, playback and volume controls.
- Desktop media controls are optional. They follow the selected room and show Apple TV Now Playing when available.
- Quick Controls can stay available after the full window closes, and supported desktops can start the tray at login.

## What's new in 0.5.0

- **Apple TV Now Playing** is optional in the Flatpak. In the full remote, select a room with a running Apple TV activity. Choose **Pair Apple TV** and enter the PIN shown on that player. The desktop Secret portal protects the pairing. Roomie still handles ordinary buttons, activities and volume.
- **Playback details** can include artwork, title, episode, elapsed time and time left. Click the progress bar to seek when supported. The streaming app determines which details and controls are available.
- **Integrations** opens from the gear or **Ctrl+I**. Use **×** on a pairing prompt to hide it until you quit or **Don’t show again** to remember your choice for that Apple TV. Select **Enable** in Integrations to restore a hidden prompt. Turning Apple TV Now Playing off keeps saved pairings.
- **Network access** is needed from the desktop to the Apple TV for direct playback details and seeking. The app follows the playback device assigned in Roomie, including a player shared across rooms. If pairing fails, check AirPlay access and unlock your desktop keyring. The standard remote works without pairing.


## What's new in 0.4.0

- **Long press.** Hold OK, Back, Home, Menu, Rewind or Fast forward, with the key or the mouse, and Roomie holds that button on the device until you let go.
- **Back is Backspace.** Esc now only closes the More panel, search and dialogs.
- **Switching rooms in a narrow window.** The name of a room that is off opens search, like the title of a running room, and the bottom line shows **/ Rooms**.
- **One window.** Launching the app again brings the open window forward instead of opening a second one.
- **Volume and mute**, once your Roomie reports them: the level between **−** and **+**, and a lit **Muted** key. The app notices by itself when the controller's Roomie gains this.

## What's new in 0.3.0

- A redesigned window: one header with search, connection status and the Mini switch; rooms and activities side by side; keycap-style keys with their shortcuts; light and dark themes that follow your desktop.
- **More** lists every other button the running activity supports, and search finds buttons too.
- A setup page lists controllers as they are found. An unreachable controller no longer sends you back to setup: the remote waits and reconnects by itself.
- Hold arrows, volume and channel keys to repeat. Starting an activity shows its progress.
- Keyboard: **Alt+1**–**9** start activities (bare digits send channel digits), **C** is Menu, **Ctrl+Q** quits. See [Keyboard controls](#keyboard-controls).
- Mini is 380 × 208 and resizes the window itself on stacking desktops.

## Build from source

Use a recent stable Rust toolchain, a C/C++ toolchain, CMake, pkg-config and development libraries for Fontconfig, FreeType, Wayland, XKB, XCB and OpenSSL. GPUI requires a Vulkan driver and a Wayland or X11 session.

```sh
cargo test --locked
ROOMIE_HOST=controller.local cargo run --locked
```

The tests use a local mock server. To build an Arch package run `cd packaging/arch && makepkg` from a clean checkout. To build a Flatpak bundle with Docker and uv, run `packaging/flatpak/build.sh aarch64` or `packaging/flatpak/build.sh x86_64`. Look in `target/flatpak/` for the result.

The GUI tests run in a container with a headless compositor and no network. Build the Flatpak image once with `packaging/flatpak/build.sh x86_64`, then the test image with `docker build -t roomie-dev:x86_64 -f tests/Containerfile tests`. Build in it, then run the tests with no network:

```sh
docker run --rm -v "$PWD:/src" -w /src roomie-dev:x86_64 cargo build --locked
mkdir -p target/evidence
docker run --rm --network none -v "$PWD:/src" -v "$PWD/target/evidence:/evidence" -w /src \
  -e ROOMIE_BIN=/src/target/debug/roomie-linux roomie-dev:x86_64 bash tests/desktop.sh
```

`tests/desktop.sh` drives the app in headless Sway against `tests/mock_controller.py` with a virtual keyboard and pointer, and leaves screenshots in `target/evidence/`. `tests/shots.sh` takes screenshots from a list of steps described at the top of the script; give settings as arguments before the steps, for example `bash tests/shots.sh SCENARIO=large ROOMIE_THEME=light shot:main`. `COMPOSITOR=labwc` runs a stacking desktop with client-side decorations instead of Sway.

## Check connectivity without operating equipment

Run `flatpak run io.github.mlamoure.RoomieLinux --check` or `roomie-linux --check` for a native build. This reads room information and checks the available buttons for each activity. It prints counts and exits without starting an activity or pressing a button.

It also says whether the controller reports volume: not offered (your Roomie doesn't have it), reported for a number of rooms, or offered but not understood. In the last case it prints the controller's answer, which names your rooms; that answer is what to send with a report.

If the remote misbehaves on a Roomie that has volume feedback, start it with `ROOMIE_EVENTS=off` to leave the controller's event stream closed. The level is then read every 3 seconds and right after a volume key.
