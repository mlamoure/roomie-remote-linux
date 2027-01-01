# Roomie Remote for Linux

Control your TV and music from your Linux desktop using the rooms and activities you’ve already set up in [Roomie Remote](https://roomieremote.com/).

![Roomie Linux showing Watch Plex in the living room, with the rooms and activities on the left and navigation, playback and volume keys on the right](screenshots/remote.png)

- Pick a room and an activity on the left. Keys the activity doesn't support are dimmed, and **More** lists the other buttons it supports: numbers, colour keys, DVR and other extras.
- Use the keyboard: **arrow keys** to navigate, **Space** to play or pause, **+** and **−** for volume (hold to repeat). Hold **Enter**, **Backspace** or the other navigation keys for a long press. **Alt+1**–**9** starts an activity and **Ctrl+1**–**9** switches rooms. Press **?** to see every shortcut.
- Press **/** or **Ctrl+K** to search rooms, activities and buttons.
- Open **Quick Controls** from the Omarchy bar, or use the tray menu on desktops such as KDE Plasma. Start activities and control playback or volume while the full remote is closed.
- Light and dark follow your desktop. On **Omarchy**, the remote uses your theme's colours and font.
- If the controller stops answering, the remote says so and reconnects by itself. Presses are never kept for later: while it is offline nothing is sent, and a press held up more than 2 seconds behind a slow answer is dropped, and the remote tells you.

![Search listing rooms, then activities with Start or Show](screenshots/search.png)

## Get started

You’ll need a **dedicated, always-on Roomie Primary Controller** running Roomie X 10.3 or newer with **Local Network Control** enabled. Activity changes, remote buttons and volume go through Roomie. The optional Apple TV integration connects directly for media details and seeking.

[Download Roomie Linux](https://github.com/mlamoure/roomie-remote-linux/releases/latest) · [Installation guide](GUIDE.md#install-and-connect)

On first launch, choose a controller found on your network or enter its address. The app remembers your choice.

[Keyboard shortcuts](GUIDE.md#keyboard-controls) · [Quick Controls](GUIDE.md#quick-controls) · [What's new in 0.6.0](GUIDE.md#whats-new-in-060)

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

Roomie Linux is an independent project unaffiliated with Roomie Remote. Licensed under the [MIT License](LICENSE).
