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
flatpak install --user "./roomie-linux-0.1.0-$(uname -m).flatpak"
flatpak run io.github.mlamoure.RoomieLinux
```

### Find a controller

On first launch the app listens for Roomie announcements for five seconds. It checks the rooms API on each candidate. Select a controller with the arrow keys or mouse, check its address and room count, then press **Enter** or **Connect**. The app remembers the address after a successful connection.

Click the connection status or press **Ctrl+,** to change controllers. **Ctrl+R** searches again in the chooser. You can also enter a hostname or IP address, optionally followed by a port, such as `controller.local:47147`. Omit the URL scheme and path.

### If your controller is missing

Discovery listens on the default IPv4 network for multicast to `239.255.255.250:47148` from private or link-local addresses on UDP port 47148. Roomie also needs TCP port 47147 for control. VMs, VLANs, wireless isolation and firewalls can block multicast. If the list is empty, use the manual field. The app does not scan the subnet. Run `flatpak run io.github.mlamoure.RoomieLinux --discover` to list verified beacons without saving a choice.

### Runtime and configuration

The Flatpak uses the Freedesktop 26.08 runtime and needs a network connection, a display and graphics acceleration. It reads Omarchy theme settings from `~/.local/state/omarchy`.

For a native build, set `ROOMIE_HOST` for one run or save the address in `$XDG_CONFIG_HOME/roomie-linux/controller` (normally `~/.config/roomie-linux/controller`). The environment variable takes priority.

## Keyboard controls

| Keys | Action |
| --- | --- |
| Ctrl K | Search rooms and activities. Use the arrows and Enter to choose. Selecting an activity starts it. |
| Ctrl 1–9 | Select a room |
| 1–9 | Start an activity in this room |
| Arrow keys (← ↑ ↓ →) | Navigate the device |
| Enter, Esc | Select, back |
| Home, F | Home, menu |
| Space, M | Play or pause, toggle mute |
| + or − | Raise or lower volume |
| T | Switch between full and compact views |
| ? | Show keyboard help |

Shortcuts apply while the window has focus. In a tiled window, the compositor determines the final size. The app polls the controller for activity changes. Whether a particular key works depends on Roomie's mapping for that activity.

## Floating Mini on Omarchy and Hyprland

![Mini remote with playback and volume controls](screenshots/compact.png)

Press **T** or click **Mini** to switch layouts. On Wayland the compositor controls window size. To float Mini automatically with Hyprland 0.57 and its Lua configuration, copy [roomie-mini.lua](packaging/hyprland/roomie-mini.lua) to `~/.config/hypr/roomie-mini.lua`. Add this line once to `~/.config/hypr/hyprland.lua` and reload Hyprland.

```lua
dofile(os.getenv("HOME") .. "/.config/hypr/roomie-mini.lua")
```

Mini centers a 378 × 262 floating remote. **Full** returns a tiled window to the tiling layout. Hyprland determines its slot. A previously floating window returns to its original position and size. Leave fullscreen before switching. Without the rule, Wayland keeps the existing window geometry and switches the controls in place.

## Build from source

Use a recent stable Rust toolchain, a C/C++ toolchain, CMake, pkg-config and development libraries for Fontconfig, FreeType, Wayland, XKB, XCB and OpenSSL. GPUI requires a Vulkan driver and a Wayland or X11 session.

```sh
cargo test --locked
ROOMIE_HOST=controller.local cargo run --locked
```

The tests use a local mock server. To build an Arch package run `cd packaging/arch && makepkg` from a clean checkout. To build a Flatpak bundle with Docker, run `packaging/flatpak/build.sh aarch64` or `packaging/flatpak/build.sh x86_64`. Look in `target/flatpak/` for the result.

## Check connectivity without operating equipment

Run `flatpak run io.github.mlamoure.RoomieLinux --check` or `roomie-linux --check` for a native build. This reads room information and checks the available buttons for each activity. It prints counts and exits without starting an activity or pressing a button.
