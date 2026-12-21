# Roomie Remote for Linux

Control your TV and music from your Linux desktop using the rooms and activities you’ve already set up in [Roomie Remote](https://roomieremote.com/).

![Roomie Linux showing Watch TV in the living room, with room selection, navigation, playback and volume controls](screenshots/remote.png)

- Hover over a button for 0.7 seconds to see its action and keyboard shortcut. “Click only” means there’s no keyboard shortcut.
- Press **Ctrl+K** to search across rooms and **Enter** to start an activity.
- Navigate with the **arrow keys**, play or pause with **Space**, and mute with **M**.
- Press **T** for a compact Mini remote with playback and volume controls.
- On **Omarchy**, the remote matches your desktop theme.

## Get started

You’ll need a **dedicated, always-on Roomie Primary Controller** running Roomie X 10.3 or newer with **Local Network Control** enabled. All commands go through Roomie.

[Download Roomie Linux](https://github.com/mlamoure/roomie-remote-linux/releases/latest) · [Installation guide](GUIDE.md#install-and-connect)

On first launch, choose a controller from the list or enter its address. The app remembers your choice.

[Keyboard shortcuts](GUIDE.md#keyboard-controls) · [Floating Mini on Omarchy](GUIDE.md#floating-mini-on-omarchy-and-hyprland)

## Activity icons

The activity list and active header use the icon ID from Roomie, so renaming an activity keeps its icon. The app includes six symbols and 380 short text badges. A play symbol covers unknown or missing IDs.

To override a symbol or add a new one, place a PNG named after the exact icon ID (for example, `logo-appletv.png`) in the appropriate folder and restart the app. Roomie reports this ID in the activity’s `ic` field under `/rooms`.

- Flatpak uses `~/.var/app/io.github.mlamoure.RoomieLinux/config/roomie-linux/icons/`.
- Native installations use `$XDG_CONFIG_HOME/roomie-linux/icons/`, normally `~/.config/roomie-linux/icons/`.

Use a square PNG at least 88 pixels wide for sharp results. Icons load locally and require no extra network requests.

Roomie Linux is an independent project unaffiliated with Roomie Remote. Licensed under the [MIT License](LICENSE).
