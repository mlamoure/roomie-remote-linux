# Roomie Remote for Linux

Control your TV and music from your Linux desktop using the rooms and activities you’ve already set up in [Roomie Remote](https://roomieremote.com/).

![Roomie Linux showing Watch Plex in the living room, with the rooms and activities on the left and navigation, playback and volume keys on the right](screenshots/remote.png)

- Pick a room and an activity on the left. Keys the activity doesn't support are dimmed, and **More** lists the other buttons it supports: numbers, colour keys, DVR and other extras.
- Use the keyboard: **arrow keys** to navigate, **Space** to play or pause, **+** and **−** for volume (hold to repeat). Hold **Enter**, **Backspace** or the other navigation keys for a long press. **Alt+1**–**9** starts an activity and **Ctrl+1**–**9** switches rooms. Press **?** to see every shortcut.
- Press **/** or **Ctrl+K** to search rooms, activities and buttons.
- Press **T** for a small Mini remote with playback and volume controls.
- Light and dark follow your desktop. On **Omarchy**, the remote uses your theme's colours and font.
- If the controller stops answering, the remote says so and reconnects by itself. Presses are never kept for later: while it is offline nothing is sent, and a press held up more than 2 seconds behind a slow answer is dropped, and the remote tells you.

![Search listing rooms, then activities with Start or Show](screenshots/search.png)

## Get started

You’ll need a **dedicated, always-on Roomie Primary Controller** running Roomie X 10.3 or newer with **Local Network Control** enabled. All commands go through Roomie.

[Download Roomie Linux](https://github.com/mlamoure/roomie-remote-linux/releases/latest) · [Installation guide](GUIDE.md#install-and-connect)

On first launch, choose a controller found on your network or enter its address. The app remembers your choice.

[Keyboard shortcuts](GUIDE.md#keyboard-controls) · [Mini remote](GUIDE.md#mini-remote) · [What's new in 0.4.0](GUIDE.md#whats-new-in-040)

## Activity icons

The activity list, the remote's title and search use the icon ID from Roomie, so renaming an activity keeps its icon. The app includes six symbols and 380 short text badges. A play symbol covers unknown or missing IDs.

To override a symbol or add a new one, place a PNG named after the exact icon ID (for example, `logo-appletv.png`) in the appropriate folder and restart the app. Roomie reports this ID in the activity’s `ic` field under `/rooms`.

- Flatpak uses `~/.var/app/io.github.mlamoure.RoomieLinux/config/roomie-linux/icons/`.
- Native installations use `$XDG_CONFIG_HOME/roomie-linux/icons/`, normally `~/.config/roomie-linux/icons/`.

Use a square PNG at least 88 pixels wide for sharp results. Icons load locally and require no extra network requests.

Roomie Linux is an independent project unaffiliated with Roomie Remote. Licensed under the [MIT License](LICENSE).
