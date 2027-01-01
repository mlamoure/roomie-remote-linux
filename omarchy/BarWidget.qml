pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls.Basic as Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import qs.Commons as Commons
import qs.Ui

BarWidget {
  id: root

  moduleName: "roomie.remote"
  implicitWidth: tray.implicitWidth
  // Align the slot with native widgets while keeping the larger press target.
  implicitHeight: tray.vertical ? tray.implicitHeight : tray.barSize

  readonly property bool demo: Quickshell.env("ROOMIE_TRAY_DEMO") === "1"
  // Omarchy instantiates the same bar entry on each monitor. Only the first
  // instance owns the helper; the others display its snapshots and relay input.
  readonly property var leader: {
    const widgets = bar && typeof bar.moduleWidgets === "function" ? bar.moduleWidgets(moduleName) : []
    return widgets.length ? widgets[0] : root
  }
  readonly property bool ready: leader === root ? (demo || bridge.running) : leader.ready
  readonly property bool isStopped: leader === root ? stopped : leader.isStopped
  property string lastSnapshot: ""
  readonly property string relayedSnapshot: leader === root ? "" : leader.lastSnapshot
  onRelayedSnapshotChanged: {
    if (relayedSnapshot) {
      accept(relayedSnapshot)
      artwork = leader.artwork
    }
  }
  onLeaderChanged: Qt.callLater(root.syncHelper)

  property var demoSnapshot: null

  property string view: ""
  readonly property bool opened: view !== ""
  // Read the host's settings before the first deferred syncHelper. Once started,
  // the helper belongs to this session, even if next login's preference changes.
  readonly property bool startWithBar: setting("startWithBar", true) !== false
  property bool stopped: !startWithBar
  property string startupError: ""
  property bool receivedSnapshot: false
  property bool online: false
  property string filter: "All"
  property string roomId: ""
  property var rooms: []
  property var buttons: []
  property var volume: null
  property string volumeText: ""
  property var muted: null
  property var media: null
  property string artwork: ""
  property var traySettings: ({scroll: false, mpris: false, background: true})
  property string notice: ""
  property bool navigation: false
  property bool confirmOff: false

  readonly property var matchingRooms: rooms.filter(matches)
  readonly property var selectedRoom: rooms.find(item => item.id === roomId) || null
  readonly property var room: selectedRoom && matches(selectedRoom) ? selectedRoom : null
  readonly property var activities: room ? room.activities : []
  readonly property bool activeRoom: room !== null && !!room.activity
  readonly property string playAction: media ? (media.playing ? "Pause" : "Play") : "Play"
  readonly property string playButton: buttons.includes("PlayPause") ? "PlayPause" : playAction
  readonly property string displayedVolume: muted === true ? "Muted" : volumeText ||
    (typeof volume === "number" ? volume + "%" : "Volume")

  readonly property color surface: "#1c222e"
  readonly property color foreground: "#e9edf5"
  readonly property color secondary: "#a8b6cc"
  readonly property color divider: "#384155"
  readonly property color raised: "#293243"
  readonly property color selected: "#354967"
  readonly property color accent: "#9cc7ed"
  readonly property color mint: "#9addcb"
  readonly property color amber: "#edc888"
  readonly property color danger: "#f0b1b5"

  // A single preview across mirrored bars. Only Done writes the widget setting.
  readonly property var styles: ["Remote", "TV", "Play", "Roomie"]
  readonly property var sizes: ["Automatic", "Small", "Medium", "Large"]
  readonly property var indicators: ["None", "Accent color", "Status dot"]
  readonly property var defaults: ({icon: "Remote", size: "Automatic", indicator: "Accent color"})
  property var preview: null
  property var demoAppearance: null
  property string appearanceError: ""
  readonly property var savedAppearance: validated(demo ? demoAppearance : setting("appearance", null))
  readonly property var appearance: leader.preview || savedAppearance
  readonly property real iconPixels: appearance.size === "Automatic" ? Commons.Style.bar.iconSize
    : Commons.Style.space(({Small: 10, Medium: 14, Large: 17})[appearance.size])

  function validated(value) {
    return {
      icon: styles.includes(value?.icon) ? value.icon : defaults.icon,
      size: sizes.includes(value?.size) ? value.size : defaults.size,
      indicator: indicators.includes(value?.indicator) ? value.indicator : defaults.indicator
    }
  }

  function choose(key, value) {
    const next = validated(appearance)
    next[key] = value
    leader.preview = validated(next)
    appearanceError = ""
  }

  function finishSettings() {
    if (!leader.preview || JSON.stringify(appearance) === JSON.stringify(savedAppearance)) {
      show("panel")
    } else if (demo) {
      demoAppearance = appearance
      show("panel")
    } else {
      saveAppearance.command = ["omarchy-shell", "shell", "setBarWidget", moduleName,
        "appearance", JSON.stringify(appearance), "{}"]
      saveAppearance.running = true
    }
  }

  Process {
    id: saveAppearance
    stdout: StdioCollector { id: saveResult }
    onExited: code => {
      if (code !== 0 || saveResult.text.trim() !== "ok") {
        root.appearanceError = "Could not save the bar appearance. Try again."
      } else if (root.view === "settings") {
        root.show("panel")
      }
    }
  }

  onViewChanged: {
    if (view !== "settings" && leader) leader.preview = null
    appearanceError = ""
  }

  function matches(item) {
    return filter === "All" || (filter === "Pinned" ? item.pinned : !!item.activity)
  }

  function activityName(item) {
    if (!item.activity) return "Off"
    const activity = item.activities.find(candidate => candidate.id === item.activity)
    return activity ? activity.name : "Active"
  }

  function receive(line) {
    accept(line)
    lastSnapshot = line
  }

  function clearConnection(message) {
    online = false
    media = null
    artwork = ""
    receivedSnapshot = false
    notice = message
  }

  // The widget starts its own helper. A portal login entry would launch
  // a second, generic tray and requires a portal absent on some desktops.
  function saveStartup(enabled) {
    startupError = ""
    if (demo) {
      settings = Object.assign({}, settings, {startWithBar: enabled})
      return
    }
    startupWriter.command = ["omarchy-shell", "shell", "setBarWidget", moduleName,
      "startWithBar", JSON.stringify(enabled), "{}"]
    startupWriter.running = true
  }

  Process {
    id: startupWriter
    stdout: StdioCollector { id: startupResult }
    onExited: code => {
      if (code !== 0 || startupResult.text.trim() !== "ok")
        root.startupError = "Omarchy could not save the startup setting. Try again."
    }
  }

  function syncHelper() {
    if (leader !== root) {
      reconnect.stop()
      bridge.running = false
    } else if (!stopped) {
      ensureHelper()
    }
  }

  function ensureHelper() {
    if (leader !== root) {
      leader.ensureHelper()
      return
    }
    if (stopped) clearConnection("")
    stopped = false
    if (demo) {
      if (!receivedSnapshot) loadDemo()
    } else if (!bridge.running) {
      reconnect.stop()
      bridge.running = true
    }
  }

  function accept(line) {
    try {
      const snapshot = JSON.parse(line)
      if (!Array.isArray(snapshot.rooms) || !Array.isArray(snapshot.buttons)) return
      const previous = rooms.find(item => item.id === roomId)
      const next = snapshot.rooms.find(item => item.id === snapshot.room)
      const changed = snapshot.room !== roomId || previous?.activity !== next?.activity
      if (changed) {
        navigation = false
        confirmOff = false
      }
      // Room lists rarely change. Keep keyboard focus and scroll position while playback reports come in.
      if (JSON.stringify(rooms) !== JSON.stringify(snapshot.rooms)) rooms = snapshot.rooms
      if (JSON.stringify(buttons) !== JSON.stringify(snapshot.buttons)) buttons = snapshot.buttons
      roomId = snapshot.room || ""
      online = snapshot.online === true
      volume = snapshot.volume
      volumeText = snapshot.volume_text || ""
      muted = snapshot.muted
      notice = snapshot.notice || ""
      traySettings = snapshot.settings || traySettings
      media = online ? snapshot.media || null : null
      if (changed || !media) artwork = ""
      if (media && "artwork" in media)
        artwork = media.artwork ? (demo ? media.artwork : "data:image/png;base64," + media.artwork) : ""
      receivedSnapshot = true
    } catch (error) {
      online = false
      media = null
      artwork = ""
      notice = "Roomie returned an unreadable update"
    }
  }

  function send(command) {
    if (leader !== root) {
      leader.send(command)
      return
    }
    if (!ready || stopped) return
    if (demo) {
      simulate(command)
      return
    }
    bridge.write(JSON.stringify(command) + "\n")
  }

  function selectRoom(id) {
    if (id === roomId) return
    send({op: "select", room: id})
  }

  function selectFilter(name) {
    filter = name
    if (!room && matchingRooms.length) selectRoom(matchingRooms[0].id)
  }

  function canPress(name) {
    return online && !!selectedRoom?.activity && buttons.includes(name)
  }

  function press(name) {
    if (canPress(name)) send({op: "press", room: roomId, button: name})
  }

  function start(activity) {
    if (online && room && room.activity !== activity)
      send({op: "start", room: roomId, activity})
  }

  function seek(seconds) {
    if (online && room && media?.can_seek)
      send({op: "seek", room: roomId, seconds: Math.round(seconds)})
  }

  function time(seconds) {
    if (typeof seconds !== "number") return "—"
    const whole = Math.max(0, Math.floor(seconds))
    return Math.floor(whole / 60) + ":" + String(whole % 60).padStart(2, "0")
  }

  function close() {
    view = ""
    confirmOff = false
  }

  // A mirrored strip can host a bar button but has no space for a popup.
  readonly property bool fitsPanel: (tray.QsWindow.window?.screen?.height || 0) >= 240

  function panelHost() {
    if (fitsPanel || !bar || typeof bar.moduleWidgets !== "function") return root
    return bar.moduleWidgets(moduleName).find(widget => widget.fitsPanel) || root
  }

  function geometry() {
    return JSON.stringify({screen: popup.screen?.name, left: popup.cardOrigin.x,
      top: popup.cardOrigin.y, width: popup.contentWidth, height: popup.contentHeight,
      online: online, rooms: rooms.length})
  }

  function show(next) {
    const host = panelHost()
    if (host !== root) {
      host.show(next)
      return
    }
    ensureHelper()
    view = next
    confirmOff = false
    Qt.callLater(() => {
      if (view === "panel") allTab.forceActiveFocus()
      if (view === "menu") quickControls.forceActiveFocus()
      if (view === "settings") done.forceActiveFocus()
    })
  }

  function open() {
    if (!opened) show("panel")
  }

  function toggle() {
    const host = panelHost()
    if (host !== root) {
      host.toggle()
      return
    }
    if (view === "panel") close()
    else show("panel")
  }

  function openRemote() {
    send({op: "open", room: room ? room.id : roomId})
    close()
  }

  function stopHelper() {
    if (leader !== root) {
      leader.stopHelper()
      return
    }
    send({op: "quit", room: roomId})
    stopped = true
    lastSnapshot = ""
    reconnect.stop()
    broadcast("discardSession")
  }

  function discardSession() {
    clearConnection("")
    close()
  }

  function quit() {
    stopHelper()
    close()
  }

  Loader {
    active: root.leader === root
    sourceComponent: Component {
      IpcHandler {
        target: root.moduleName
        function settings(): void { root.show("settings") }
        function toggle(): void {
          const widget = root.bar && typeof root.bar.findPanelWidget === "function"
            ? root.bar.findPanelWidget(root.moduleName) : root
          if (widget) widget.toggle()
        }
        function close(): void { root.broadcast("close") }
        function geometry(): string {
          const widgets = root.bar?.moduleWidgets(root.moduleName) || [root]
          return widgets.find(widget => widget.opened)?.geometry() || "closed"
        }
      }
    }
  }

  // This fixture is local to the widget. Demo actions never launch or contact Roomie.
  function loadDemo() {
    const demoActivities = [
      {id: "apple", name: "Apple TV"}, {id: "plex", name: "Plex"},
      {id: "movies", name: "Movies"}, {id: "games", name: "Xbox"}
    ]
    const art = '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80" viewBox="0 0 80 80">' +
      '<path fill="#ac796c" d="M0 0h80v80H0z"/><circle fill="#ffdb91" cx="51" cy="29" r="17"/>' +
      '<path fill="#565879" d="M0 15l33 29 29-17 18 11v42H0z"/>' +
      '<path fill="#203449" d="M0 35l21 5 24 16 35-22v46H0z"/>' +
      '<path fill="none" stroke="#f1ca88" d="m15 80 26-25 5-1 20-2m-30 28 7-23 3-2 20-3"/>' +
      '<rect fill="#131e2b" x="43" y="46" width="11" height="9" rx="2"/>' +
      '<path stroke="#ffda8d" d="M46 51h1m4 0h1"/></svg>'
    demoSnapshot = {
      online: true, room: "living", rooms: [
        {id: "living", name: "Living Room", pinned: true, activity: "apple", activities: demoActivities},
        {id: "bedroom", name: "Bedroom", pinned: true, activity: "plex", activities: demoActivities},
        {id: "basement", name: "Basement", pinned: false, activity: "games", activities: demoActivities},
        {id: "office", name: "Office", pinned: false, activity: null, activities: demoActivities}
      ],
      settings: {scroll: false, mpris: false, background: true},
      volume: 32, muted: false, volume_text: "", notice: ""
    }
    demoSnapshot.fixtureMedia = {
      title: "City Lights", series: "Night Trains", season: 2, episode: 4,
      playing: true, live: false, position: 1295, duration: 3000, can_seek: true,
      artwork: "data:image/svg+xml," + encodeURIComponent(art)
    }
    simulate({op: "select", room: "living"})
  }

  function simulate(command) {
    const state = demoSnapshot
    const target = state.rooms.find(item => item.id === command.room)
    state.notice = ""
    switch (command.op) {
      case "select": if (target) state.room = target.id; break
      case "pin": if (target) target.pinned = !target.pinned; break
      case "off": if (target) target.activity = null; break
      case "start": if (target) target.activity = command.activity; break
      case "seek": state.fixtureMedia.position = command.seconds; break
      case "setting": state.settings[command.name] = command.value; break
      case "press":
        switch (command.button) {
          case "PlayPause": state.fixtureMedia.playing = !state.fixtureMedia.playing; break
          case "VolumeUp": state.volume = Math.min(100, state.volume + 1); break
          case "VolumeDown": state.volume = Math.max(0, state.volume - 1); break
          case "VolumeMuteToggle": state.muted = !state.muted; break
          case "PreviousTrack": case "Rewind":
            state.fixtureMedia.position = Math.max(0, state.fixtureMedia.position - 15); break
          case "NextTrack": case "FastForward":
            state.fixtureMedia.position = Math.min(state.fixtureMedia.duration, state.fixtureMedia.position + 15); break
        }
        break
    }
    const activity = state.rooms.find(item => item.id === state.room).activity
    state.buttons = activity ? ["VolumeUp", "VolumeDown", "VolumeMuteToggle", "Back", "Up", "Home", "Left", "Select",
      "Right", "Menu", "Down"] : []
    const hasPlayback = activity === "apple" || activity === "plex"
    if (hasPlayback) state.buttons.push("PreviousTrack", "Rewind", "PlayPause", "FastForward", "NextTrack")
    state.media = hasPlayback ? state.fixtureMedia : null
    receive(JSON.stringify(state))
  }

  Component.onCompleted: Qt.callLater(root.syncHelper)

  Process {
    id: bridge
    command: ["flatpak", "run", "io.github.mlamoure.RoomieLinux", "--tray", "--omarchy"]
    stdinEnabled: true
    stdout: SplitParser { onRead: data => root.receive(data) }
    onExited: {
      if (root.leader !== root || root.stopped) return
      root.lastSnapshot = ""
      root.broadcast("helperExited")
      reconnect.restart()
    }
  }

  function helperExited() {
    clearConnection("Roomie is reconnecting…")
  }

  Timer {
    id: reconnect
    interval: 3000
    onTriggered: if (root.leader === root && !root.stopped) root.ensureHelper()
  }

  WidgetButton {
    id: tray
    anchors.centerIn: parent
    bar: root.bar
    text: "Roomie"
    labelVisible: false
    fixedWidth: Commons.Style.space(35)
    fixedHeight: Commons.Style.space(30)
    tooltipText: root.isStopped ? "Start Roomie" : "Roomie Quick Controls"
    activeFocusOnTab: true
    Accessible.role: Accessible.Button
    Accessible.name: tooltipText
    Accessible.onPressAction: root.toggle()
    Keys.onSpacePressed: root.toggle()
    Keys.onReturnPressed: root.toggle()
    Keys.onMenuPressed: root.show("menu")
    onPressed: mouseButton => {
      if (mouseButton === Qt.RightButton) {
        if (root.view === "menu") root.close()
        else root.show("menu")
      } else if (mouseButton === Qt.MiddleButton) {
        root.press(root.playButton)
      } else {
        root.toggle()
      }
    }
    onWheelMoved: delta => {
      if (root.traySettings.scroll && delta !== 0)
        root.press(delta > 0 ? "VolumeUp" : "VolumeDown")
    }

    Rectangle {
      anchors.centerIn: parent
      width: Commons.Style.space(28)
      height: Commons.Style.space(26)
      radius: Commons.Style.space(5)
      color: root.opened ? "#434c5e" : "transparent"
      border.color: root.accent
      border.width: tray.activeFocus ? 1 : 0
    }

    BarMark {
      anchors.centerIn: parent
      active: root.online && !!root.selectedRoom?.activity && !root.isStopped
      opacity: root.isStopped ? 0.55 : 1
      scale: tray.pressScale
    }
  }

  component BarMark: Item {
    id: mark
    required property bool active
    readonly property color ink: active && root.appearance.indicator === "Accent color"
      ? Commons.Color.accent : tray.foreground
    implicitWidth: root.iconPixels
    implicitHeight: implicitWidth
    OpticalGlyph {
      anchors.fill: parent
      visible: root.appearance.icon !== "Roomie"
      text: root.appearance.icon === "TV" ? "󰔂" : (root.appearance.icon === "Play" ? "󰐊" : "󰑔")
      fontFamily: tray.fontFamily
      fontSize: tray.fontSize
      paintedSize: root.iconPixels
      color: mark.ink
    }
    Symbol {
      anchors.fill: parent
      visible: root.appearance.icon === "Roomie"
      kind: "roomie"
      ink: mark.ink
    }
    Rectangle {
      visible: mark.active && root.appearance.indicator === "Status dot"
      width: Commons.Style.space(4)
      height: width
      radius: width / 2
      x: mark.width + Commons.Style.space(1)
      y: mark.height - height
      color: Commons.Color.accent
    }
  }

  component Label: Text {
    textFormat: Text.PlainText
    font.family: Commons.Style.font.family
    font.pixelSize: Commons.Style.font.body
    color: root.foreground
    elide: Text.ElideRight
  }

  component Action: Controls.Button {
    id: control
    property bool filled: true
    property bool selected: false
    property bool primary: false
    property bool leftAligned: false
    property string symbol: ""
    property color ink: primary ? "#152237" : (selected ? "#cce6ff" : root.foreground)
    implicitHeight: Commons.Style.space(34)
    leftPadding: Commons.Style.space(9)
    rightPadding: Commons.Style.space(9)
    hoverEnabled: true
    opacity: enabled ? 1 : 0.45
    Controls.ToolTip.visible: hovered && Accessible.name !== text && Accessible.name !== ""
    Controls.ToolTip.text: Accessible.name

    contentItem: RowLayout {
      spacing: Commons.Style.space(4)
      Symbol {
        visible: control.symbol !== ""
        kind: control.symbol
        ink: control.ink
        Layout.alignment: Qt.AlignCenter
      }
      Label {
        visible: control.text !== ""
        Layout.fillWidth: true
        text: control.text
        color: control.ink
        font.bold: control.primary
        horizontalAlignment: control.leftAligned ? Text.AlignLeft : Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
      }
    }

    background: Rectangle {
      radius: Commons.Style.space(7)
      color: control.primary ? (control.hovered ? "#b4d9fa" : root.accent)
        : (control.down ? "#445675" : (control.selected ? root.selected
          : (control.hovered ? "#3a465b" : (control.filled ? root.raised : "transparent"))))
      border.color: root.accent
      border.width: control.visualFocus ? 2 : 0
    }
  }

  component Command: Action {
    required property string commandName
    enabled: root.canPress(commandName)
    onClicked: root.press(commandName)
  }

  component Rule: Rectangle {
    color: root.divider
    Layout.fillWidth: true
    implicitHeight: 1
  }

  component Symbol: Canvas {
    id: glyph
    required property string kind
    required property color ink
    property bool filled: false
    implicitWidth: Commons.Style.space(19)
    implicitHeight: implicitWidth
    onKindChanged: requestPaint()
    onInkChanged: requestPaint()
    onFilledChanged: requestPaint()

    onPaint: {
      const pen = getContext("2d")
      pen.reset()
      pen.clearRect(0, 0, width, height)
      pen.scale(width / 24, height / 24)
      pen.strokeStyle = ink
      pen.fillStyle = ink
      pen.lineWidth = 1.8
      pen.lineCap = "round"
      pen.lineJoin = "round"

      function path(points, close) {
        pen.beginPath()
        pen.moveTo(points[0][0], points[0][1])
        for (const point of points.slice(1)) pen.lineTo(point[0], point[1])
        if (close) pen.closePath()
        if (close && filled) pen.fill()
        pen.stroke()
      }

      switch (kind) {
        case "roomie":
          // Monochrome house and wireless signal from the launcher icon.
          path([[2, 10], [12, 2], [22, 10], [22, 21], [2, 21]], true)
          for (const radius of [6, 3]) {
            pen.beginPath()
            pen.arc(12, 17, radius, -2.35, -0.79)
            pen.stroke()
          }
          pen.beginPath()
          pen.arc(12, 17, 1, 0, Math.PI * 2)
          pen.fill()
          break
        case "pin":
          path([[8, 3], [16, 3], [15, 9], [19, 14], [5, 14], [9, 9]], true)
          path([[12, 14], [12, 22]])
          break
        case "play":
          path([[7, 4], [20, 12], [7, 20]], true)
          break
        case "pause":
          path([[8, 5], [8, 19]])
          path([[16, 5], [16, 19]])
          break
        case "previous":
          path([[6, 5], [6, 19]])
          path([[18, 5], [7, 12], [18, 19]], true)
          break
        case "next":
          path([[18, 5], [18, 19]])
          path([[6, 5], [17, 12], [6, 19]], true)
          break
        case "rewind":
          path([[12, 5], [2, 12], [12, 19]], true)
          path([[22, 5], [12, 12], [22, 19]], true)
          break
        case "forward":
          path([[2, 5], [12, 12], [2, 19]], true)
          path([[12, 5], [22, 12], [12, 19]], true)
          break
        case "mute":
          path([[3, 9], [7, 9], [12, 5], [12, 19], [7, 15], [3, 15]], true)
          path([[16, 10], [21, 15]])
          path([[21, 10], [16, 15]])
          break
        case "power":
          path([[12, 2], [12, 11]])
          pen.beginPath()
          pen.arc(12, 12, 9, -Math.PI / 4, 5 * Math.PI / 4)
          pen.stroke()
          break
        case "external":
          path([[5, 19], [19, 5]])
          path([[8, 5], [19, 5], [19, 16]])
          break
        case "up": path([[5, 15], [12, 8], [19, 15]]); break
        case "down": path([[5, 9], [12, 16], [19, 9]]); break
        case "left": path([[15, 5], [8, 12], [15, 19]]); break
        case "right": path([[9, 5], [16, 12], [9, 19]]); break
      }
    }
  }

  component AppearanceRow: RowLayout {
    id: row
    required property string title
    required property string field
    required property var options
    Layout.fillWidth: true
    spacing: Commons.Style.space(6)
    Label {
      text: row.title
      Layout.preferredWidth: Commons.Style.space(104)
    }
    Repeater {
      model: row.options
      delegate: Action {
        required property string modelData
        Layout.fillWidth: true
        Layout.preferredWidth: 1
        text: modelData
        selected: root.appearance[row.field] === modelData
        Accessible.name: row.title + " " + text
        Accessible.checkable: true
        Accessible.checked: selected
        onClicked: root.choose(row.field, modelData)
      }
    }
  }

  component Preference: Controls.Switch {
    id: toggle
    required property string settingName
    readonly property bool startup: settingName === "startWithBar"
    readonly property bool saved: startup ? root.startWithBar : root.traySettings[settingName] === true
    checked: saved
    enabled: startup ? !startupWriter.running : root.receivedSnapshot && root.ready
    spacing: Commons.Style.space(10)
    onToggled: {
      if (startup) root.saveStartup(checked)
      else root.send({op: "setting", name: settingName, value: checked})
      checked = Qt.binding(() => toggle.saved)
    }
    contentItem: Label {
      text: toggle.text
      leftPadding: toggle.indicator.width + toggle.spacing
      verticalAlignment: Text.AlignVCenter
      wrapMode: Text.WordWrap
    }
    indicator: Rectangle {
      x: toggle.leftPadding
      y: (toggle.height - height) / 2
      implicitWidth: Commons.Style.space(37)
      implicitHeight: Commons.Style.space(21)
      radius: height / 2
      color: toggle.checked ? root.accent : root.raised
      border.color: toggle.visualFocus ? root.accent : root.divider
      border.width: toggle.visualFocus ? 2 : 1
      opacity: toggle.enabled ? 1 : 0.5
      Rectangle {
        width: parent.height - Commons.Style.space(6)
        height: width
        radius: width / 2
        y: (parent.height - height) / 2
        x: toggle.checked ? parent.width - width - y : y
        color: toggle.checked ? "#152237" : root.secondary
      }
    }
  }

  KeyboardPanel {
    id: popup
    anchorItem: tray
    bar: root.bar
    owner: root
    open: root.opened
    focusTarget: root.view === "menu" ? quickControls : (root.view === "settings" ? done : allTab)
    contentWidth: fittedContentWidth(Commons.Style.space(root.view === "menu" ? 235 : 675))
    contentHeight: fittedContentHeight(root.view === "menu"
      ? menu.implicitHeight + Commons.Style.space(12)
      : (root.view === "settings"
        ? preferences.implicitHeight + Commons.Style.space(36)
        : header.implicitHeight + footer.implicitHeight + Math.max(roomList.implicitHeight, controls.implicitHeight) + 2))

    Rectangle {
      anchors.fill: parent
      color: root.surface
      radius: Commons.Style.space(12)
      Keys.onEscapePressed: root.close()

      ColumnLayout {
        id: menu
        visible: root.view === "menu"
        anchors.fill: parent
        anchors.margins: Commons.Style.space(6)
        spacing: 0
        Action {
          id: quickControls
          Layout.fillWidth: true
          text: "Quick Controls"
          leftAligned: true
          filled: false
          onClicked: root.show("panel")
        }
        Action {
          Layout.fillWidth: true
          text: "Open remote"
          leftAligned: true
          filled: false
          enabled: root.ready
          onClicked: root.openRemote()
        }
        Action {
          Layout.fillWidth: true
          text: "Settings"
          leftAligned: true
          filled: false
          onClicked: root.show("settings")
        }
        Action {
          Layout.fillWidth: true
          text: "Quit Roomie"
          leftAligned: true
          filled: false
          ink: root.danger
          enabled: root.ready
          onClicked: root.quit()
        }
      }

      Controls.ScrollView {
        id: settingsScroll
        visible: root.view === "settings"
        anchors.fill: parent
        anchors.margins: Commons.Style.space(18)
        clip: true
        contentWidth: availableWidth
        Controls.ScrollBar.horizontal.policy: Controls.ScrollBar.AlwaysOff

        ColumnLayout {
          id: preferences
          width: settingsScroll.availableWidth
          spacing: Commons.Style.space(10)
          Label {
            text: "Settings"
            font.pixelSize: Commons.Style.space(20)
            font.bold: true
          }
          RowLayout {
            Layout.fillWidth: true
            Label {
              text: "Appearance"
              color: root.secondary
              Layout.fillWidth: true
            }
            Action {
              text: "Reset appearance"
              filled: false
              ink: root.accent
              enabled: !saveAppearance.running
              onClicked: root.leader.preview = root.defaults
            }
          }
          ColumnLayout {
            Layout.fillWidth: true
            enabled: !saveAppearance.running
            spacing: Commons.Style.space(6)
            AppearanceRow { title: "Icon"; field: "icon"; options: root.styles }
            AppearanceRow { title: "Size"; field: "size"; options: root.sizes }
            AppearanceRow { title: "Active room"; field: "indicator"; options: root.indicators }
          }
          RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: Commons.Style.space(34)
            spacing: Commons.Style.space(14)
            Label { text: "Preview"; Layout.preferredWidth: Commons.Style.space(96) }
            BarMark { active: false }
            Label { text: "Off"; color: root.secondary }
            BarMark { active: true; Layout.leftMargin: Commons.Style.space(16) }
            Label { text: "Active"; color: root.secondary }
          }
          Label {
            Layout.fillWidth: true
            visible: root.appearanceError !== ""
            text: root.appearanceError
            color: root.amber
          }
          Rule {}
          Label {
            text: "Desktop"
            color: root.secondary
          }
          Preference {
            Layout.fillWidth: true
            settingName: "background"
            text: "Keep running when the window closes"
          }
          Preference {
            Layout.fillWidth: true
            settingName: "scroll"
            text: "Scroll over the icon to change room volume"
          }
          Preference {
            Layout.fillWidth: true
            settingName: "mpris"
            text: "Enable desktop media controls"
          }
          Preference {
            Layout.fillWidth: true
            settingName: "startWithBar"
            text: "Start Quick Controls when the bar loads"
          }
          Label {
            Layout.fillWidth: true
            visible: root.startupError !== ""
            text: root.startupError
            color: root.amber
            wrapMode: Text.WordWrap
          }
          Label {
            Layout.fillWidth: true
            visible: root.notice !== ""
            text: root.notice
            color: root.amber
            wrapMode: Text.WordWrap
          }
          Action {
            id: done
            text: "Done"
            primary: true
            enabled: !saveAppearance.running && !startupWriter.running
            onClicked: root.finishSettings()
          }
        }
      }

      ColumnLayout {
        visible: root.view === "panel"
        anchors.fill: parent
        spacing: 0

        RowLayout {
          id: header
          Layout.fillWidth: true
          spacing: Commons.Style.space(5)
          Rectangle {
            Layout.preferredWidth: Commons.Style.space(3)
            color: "transparent"
          }
          Action {
            text: "Pinned"
            selected: root.filter === text
            Accessible.name: "Pinned rooms"
            onClicked: root.selectFilter(text)
            Layout.topMargin: Commons.Style.space(7)
            Layout.bottomMargin: Commons.Style.space(7)
          }
          Action {
            text: "Active"
            selected: root.filter === text
            Accessible.name: "Active rooms"
            onClicked: root.selectFilter(text)
          }
          Action {
            id: allTab
            text: "All"
            selected: root.filter === text
            Accessible.name: "All rooms"
            onClicked: root.selectFilter(text)
          }
          Item { Layout.fillWidth: true }
          Action {
            text: "×"
            filled: false
            Accessible.name: "Close quick controls"
            onClicked: root.close()
          }
        }

        Rule {}

        RowLayout {
          Layout.fillWidth: true
          Layout.fillHeight: true
          spacing: 0

          Controls.ScrollView {
            id: roomScroll
            Layout.preferredWidth: Math.round(popup.contentWidth * 0.29)
            Layout.fillHeight: true
            clip: true
            contentWidth: availableWidth
            Controls.ScrollBar.horizontal.policy: Controls.ScrollBar.AlwaysOff

            ColumnLayout {
              id: roomList
              width: roomScroll.availableWidth
              spacing: Commons.Style.space(3)

              Item { Layout.preferredHeight: Commons.Style.space(5) }

              Label {
                Layout.fillWidth: true
                Layout.margins: Commons.Style.space(10)
                visible: root.matchingRooms.length === 0
                color: root.secondary
                wrapMode: Text.WordWrap
                text: root.rooms.length ? "No matching rooms" : (root.online ? "No rooms" : "Waiting for Roomie")
              }

              Repeater {
                model: root.matchingRooms
                delegate: Rectangle {
                  id: entry
                  required property var modelData
                  Layout.fillWidth: true
                  Layout.leftMargin: Commons.Style.space(8)
                  Layout.rightMargin: Commons.Style.space(8)
                  implicitHeight: Commons.Style.space(54)
                  radius: Commons.Style.space(7)
                  color: modelData.id === root.roomId ? root.selected
                    : (roomButton.hovered || pin.hovered ? "#334054" : "transparent")
                  RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: Commons.Style.space(8)
                    anchors.rightMargin: Commons.Style.space(3)
                    spacing: Commons.Style.space(2)
                    Action {
                      id: roomButton
                      Layout.fillWidth: true
                      Layout.fillHeight: true
                      Layout.minimumWidth: 0
                      filled: false
                      padding: 0
                      Accessible.name: entry.modelData.name
                      Accessible.description: subtitle.text
                      onClicked: root.selectRoom(entry.modelData.id)
                      contentItem: ColumnLayout {
                        spacing: Commons.Style.space(4)
                        Item { Layout.fillHeight: true }
                        Label { Layout.fillWidth: true; text: entry.modelData.name }
                        Label {
                          id: subtitle
                          Layout.fillWidth: true
                          text: root.online ? root.activityName(entry.modelData) : "Unavailable"
                          font.pixelSize: Commons.Style.space(11)
                          color: root.secondary
                        }
                        Item { Layout.fillHeight: true }
                      }
                    }
                    Action {
                      id: pin
                      Layout.preferredWidth: Commons.Style.space(28)
                      padding: 0
                      filled: false
                      enabled: root.receivedSnapshot
                      Accessible.name: (entry.modelData.pinned ? "Unpin " : "Pin ") + entry.modelData.name
                      onClicked: root.send({op: "pin", room: entry.modelData.id})
                      contentItem: Item {
                        Symbol {
                          anchors.centerIn: parent
                          kind: "pin"
                          ink: entry.modelData.pinned ? root.amber : root.secondary
                          filled: entry.modelData.pinned
                          width: Commons.Style.space(15)
                          height: width
                        }
                      }
                    }
                  }
                }
              }

              Item { Layout.preferredHeight: Commons.Style.space(5) }
            }
          }

          Rectangle {
            Layout.fillHeight: true
            implicitWidth: 1
            color: root.divider
          }

          Controls.ScrollView {
            id: controlsScroll
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            contentWidth: availableWidth
            Controls.ScrollBar.horizontal.policy: Controls.ScrollBar.AlwaysOff

            Item {
              width: controlsScroll.availableWidth
              implicitHeight: controls.implicitHeight

              ColumnLayout {
                id: controls
                width: parent.width
                spacing: Commons.Style.space(9)

                RowLayout {
                  Layout.fillWidth: true
                  Layout.margins: Commons.Style.space(16)
                  Layout.bottomMargin: Commons.Style.space(4)
                  Label {
                    Layout.fillWidth: true
                    text: root.room?.name || "Quick Controls"
                    font.pixelSize: Commons.Style.space(20)
                    font.bold: true
                  }
                  Controls.ComboBox {
                    id: activityPicker
                    visible: root.room !== null && root.activities.length > 0
                    enabled: root.online
                    Layout.maximumWidth: controls.width * 0.46
                    implicitHeight: Commons.Style.space(34)
                    leftPadding: Commons.Style.space(9)
                    rightPadding: Commons.Style.space(24)
                    Accessible.name: "Activity"
                    textRole: "name"
                    valueRole: "id"
                    model: root.activities
                    currentIndex: root.activities.findIndex(item => item.id === root.room?.activity)
                    displayText: root.room ? root.activityName(root.room) : ""
                    onActivated: index => root.start(root.activities[index].id)
                    palette.text: root.foreground
                    palette.window: root.surface
                    palette.base: root.surface
                    palette.highlight: root.selected
                    palette.highlightedText: root.foreground
                    contentItem: Label {
                      text: activityPicker.displayText
                      verticalAlignment: Text.AlignVCenter
                    }
                    indicator: Symbol {
                      x: activityPicker.width - width - Commons.Style.space(4)
                      y: (activityPicker.height - height) / 2
                      kind: "down"
                      ink: root.secondary
                    }
                    background: Rectangle {
                      color: activityPicker.hovered ? "#3a465b" : root.raised
                      radius: Commons.Style.space(7)
                      border.width: activityPicker.visualFocus ? 2 : 0
                      border.color: root.accent
                    }
                  }
                }

                Label {
                  Layout.fillWidth: true
                  Layout.leftMargin: Commons.Style.space(16)
                  Layout.rightMargin: Commons.Style.space(16)
                  Layout.bottomMargin: Commons.Style.space(16)
                  visible: !root.online || root.room === null || !root.activeRoom
                  color: root.secondary
                  wrapMode: Text.WordWrap
                  text: !root.online ? (root.receivedSnapshot
                    ? "Controller unavailable. Controls will return when Roomie reconnects."
                    : "Connecting to Roomie…")
                    : (!root.room ? "Select a room to show its controls."
                      : (root.activities.length ? "This room is off. Choose an activity to start." : "This room has no available activities."))
                }

                Flow {
                  Layout.fillWidth: true
                  Layout.leftMargin: Commons.Style.space(16)
                  Layout.rightMargin: Commons.Style.space(16)
                  Layout.bottomMargin: Commons.Style.space(16)
                  visible: root.online && root.room !== null && !root.activeRoom && root.activities.length > 0
                  spacing: Commons.Style.space(6)
                  Repeater {
                    model: root.activities
                    delegate: Action {
                      required property var modelData
                      text: modelData.name
                      width: Math.min(implicitWidth, parent.width)
                      onClicked: root.start(modelData.id)
                    }
                  }
                }

                GridLayout {
                  Layout.fillWidth: true
                  Layout.leftMargin: Commons.Style.space(16)
                  Layout.rightMargin: Commons.Style.space(16)
                  visible: root.online && root.activeRoom
                  columns: 5
                  columnSpacing: Commons.Style.space(7)
                  Repeater {
                    model: [
                      {key: "PreviousTrack", icon: "previous", label: "Previous track"},
                      {key: "Rewind", icon: "rewind", label: "Rewind"},
                      {key: root.playButton, icon: root.playAction === "Pause" ? "pause" : "play",
                       label: root.media ? root.playAction : "Play or pause"},
                      {key: "FastForward", icon: "forward", label: "Fast forward"},
                      {key: "NextTrack", icon: "next", label: "Next track"}
                    ]
                    delegate: Command {
                      required property var modelData
                      required property int index
                      Layout.fillWidth: true
                      Layout.preferredWidth: 1
                      Layout.preferredHeight: Commons.Style.space(44)
                      commandName: modelData.key
                      symbol: modelData.icon
                      Accessible.name: modelData.label
                      primary: index === 2
                    }
                  }
                }

                RowLayout {
                  Layout.fillWidth: true
                  Layout.leftMargin: Commons.Style.space(16)
                  Layout.rightMargin: Commons.Style.space(16)
                  visible: root.online && root.activeRoom
                  spacing: Commons.Style.space(7)
                  Command {
                    Layout.fillWidth: true
                    Layout.preferredWidth: Commons.Style.space(80)
                    Layout.preferredHeight: Commons.Style.space(40)
                    commandName: "VolumeDown"
                    text: "−"
                    Accessible.name: "Volume down"
                  }
                  Label {
                    Layout.fillWidth: true
                    Layout.preferredWidth: Commons.Style.space(65)
                    text: root.displayedVolume
                    horizontalAlignment: Text.AlignHCenter
                  }
                  Command {
                    Layout.fillWidth: true
                    Layout.preferredWidth: Commons.Style.space(80)
                    Layout.preferredHeight: Commons.Style.space(40)
                    commandName: "VolumeUp"
                    text: "+"
                    Accessible.name: "Volume up"
                  }
                  Command {
                    Layout.fillWidth: true
                    Layout.preferredWidth: Commons.Style.space(80)
                    Layout.preferredHeight: Commons.Style.space(40)
                    commandName: "VolumeMuteToggle"
                    symbol: "mute"
                    selected: root.muted === true
                    Accessible.name: root.muted === true ? "Unmute" : "Mute"
                  }
                }

                RowLayout {
                  Layout.fillWidth: true
                  Layout.leftMargin: Commons.Style.space(16)
                  Layout.rightMargin: Commons.Style.space(16)
                  Layout.bottomMargin: Commons.Style.space(3)
                  visible: root.online && root.activeRoom
                  Action {
                    text: "Navigation"
                    symbol: root.navigation ? "up" : "down"
                    filled: false
                    Accessible.description: root.navigation ? "Expanded" : "Collapsed"
                    onClicked: root.navigation = !root.navigation
                  }
                  Item { Layout.fillWidth: true }
                  Action {
                    text: "Cancel"
                    visible: root.confirmOff
                    onClicked: root.confirmOff = false
                  }
                  Action {
                    text: root.confirmOff ? "Turn off" : "Off"
                    symbol: root.confirmOff ? "" : "power"
                    filled: root.confirmOff
                    ink: root.danger
                    Accessible.name: (root.confirmOff ? "Confirm turn off " : "Turn off ") + (root.room?.name || "room")
                    onClicked: {
                      if (root.confirmOff) root.send({op: "off", room: root.roomId})
                      root.confirmOff = !root.confirmOff
                    }
                  }
                }

                GridLayout {
                  Layout.alignment: Qt.AlignHCenter
                  Layout.preferredWidth: Commons.Style.space(260)
                  Layout.maximumWidth: controls.width - Commons.Style.space(32)
                  Layout.bottomMargin: Commons.Style.space(8)
                  columns: 3
                  visible: root.online && root.activeRoom && root.navigation
                  Repeater {
                    model: [
                      {key: "Back", label: "Back"}, {key: "Up", icon: "up", label: "Up"}, {key: "Home", label: "Home"},
                      {key: "Left", icon: "left", label: "Left"}, {key: "Select", label: "OK"}, {key: "Right", icon: "right", label: "Right"},
                      {key: "Menu", label: "Menu"}, {key: "Down", icon: "down", label: "Down"}, {key: "", label: "More"}
                    ]
                    delegate: Action {
                      required property var modelData
                      Layout.fillWidth: true
                      Layout.preferredWidth: 1
                      enabled: modelData.key === "" ? root.ready : root.canPress(modelData.key)
                      text: modelData.icon ? "" : modelData.label
                      symbol: modelData.icon || ""
                      selected: modelData.key === "Select"
                      Accessible.name: modelData.key === "" ? "Open full remote" : modelData.label
                      onClicked: {
                        if (modelData.key) root.press(modelData.key)
                        else root.openRemote()
                      }
                    }
                  }
                }

                Rule {
                  Layout.leftMargin: Commons.Style.space(16)
                  Layout.rightMargin: Commons.Style.space(16)
                  visible: nowPlaying.visible
                }

                RowLayout {
                  id: nowPlaying
                  readonly property var item: root.media || ({})
                  readonly property bool hasTimeline: typeof item.duration === "number" && item.duration > 0
                    && typeof item.position === "number" && !item.live
                  Layout.fillWidth: true
                  Layout.margins: Commons.Style.space(16)
                  Layout.topMargin: Commons.Style.space(4)
                  spacing: Commons.Style.space(13)
                  visible: root.online && root.activeRoom && root.media !== null
                  Rectangle {
                    Layout.preferredWidth: Commons.Style.space(76)
                    Layout.preferredHeight: width
                    color: "#293950"
                    radius: Commons.Style.space(7)
                    clip: true
                    Label {
                      anchors.centerIn: parent
                      visible: album.status !== Image.Ready
                      color: root.accent
                      text: nowPlaying.item.playing ? "▶" : "Ⅱ"
                      font.pixelSize: Commons.Style.space(22)
                    }
                    Image {
                      id: album
                      anchors.fill: parent
                      source: root.artwork
                      sourceSize.width: width * 2
                      sourceSize.height: height * 2
                      fillMode: Image.PreserveAspectCrop
                      asynchronous: true
                    }
                  }

                  ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Commons.Style.space(4)
                    Label {
                      Layout.fillWidth: true
                      text: nowPlaying.item.title || nowPlaying.item.app || "Now Playing"
                      font.bold: true
                      font.pixelSize: Commons.Style.space(15)
                    }
                    Label {
                      Layout.fillWidth: true
                      color: root.secondary
                      font.pixelSize: Commons.Style.space(11)
                      text: [
                        nowPlaying.item.series || nowPlaying.item.artist ||
                          (nowPlaying.item.title ? nowPlaying.item.app : ""),
                        [nowPlaying.item.season != null ? "S" + nowPlaying.item.season : "",
                         nowPlaying.item.episode != null ? "E" + nowPlaying.item.episode : ""].filter(Boolean).join(" "),
                        nowPlaying.item.live ? "Live" : (nowPlaying.item.playing ? "Playing" : "Paused")
                      ].filter(Boolean).join(" · ")
                    }
                    Controls.Slider {
                      id: timeline
                      visible: nowPlaying.hasTimeline
                      enabled: visible && nowPlaying.item.can_seek === true
                      Layout.fillWidth: true
                      implicitHeight: Commons.Style.space(18)
                      from: 0
                      to: nowPlaying.item.duration || 1
                      stepSize: 1
                      Accessible.name: "Seek playback"
                      property string dragRoom: ""
                      property var dragSeconds: null

                      Binding {
                        timeline.value: nowPlaying.item.position || 0
                        when: !timeline.pressed
                        restoreMode: Binding.RestoreNone
                      }

                      onPressedChanged: {
                        if (pressed) {
                          dragRoom = root.roomId
                          dragSeconds = null
                        } else if (dragRoom === root.roomId && dragSeconds !== null) {
                          root.seek(dragSeconds)
                        }
                      }
                      onMoved: {
                        if (pressed) dragSeconds = value
                        else root.seek(value)
                      }
                      background: Rectangle {
                        x: timeline.leftPadding
                        y: (timeline.height - height) / 2
                        width: timeline.availableWidth
                        height: Commons.Style.space(4)
                        radius: height / 2
                        color: root.divider
                        Rectangle {
                          width: parent.width * timeline.visualPosition
                          height: parent.height
                          radius: parent.radius
                          color: root.accent
                        }
                      }
                      handle: Rectangle {
                        visible: timeline.enabled
                        x: timeline.leftPadding + timeline.visualPosition * (timeline.availableWidth - width)
                        y: (timeline.height - height) / 2
                        implicitWidth: Commons.Style.space(10)
                        implicitHeight: width
                        radius: width / 2
                        color: root.accent
                        border.color: root.foreground
                        border.width: timeline.visualFocus ? 2 : 0
                      }
                    }
                    RowLayout {
                      Layout.fillWidth: true
                      visible: nowPlaying.hasTimeline
                      Label {
                        Layout.fillWidth: true
                        text: root.time(timeline.value)
                        color: root.secondary
                        font.pixelSize: Commons.Style.space(11)
                      }
                      Label {
                        text: "−" + root.time(timeline.to - timeline.value)
                        color: root.secondary
                        font.pixelSize: Commons.Style.space(11)
                      }
                    }
                  }
                }
              }
            }
          }
        }

        Rule {}

        RowLayout {
          id: footer
          Layout.fillWidth: true
          Label {
            Layout.fillWidth: true
            Layout.leftMargin: Commons.Style.space(15)
            text: root.notice || (root.online ? "● Connected" : (root.receivedSnapshot ? "Offline" : "Connecting…"))
            color: root.notice || !root.online ? root.amber : root.mint
            font.pixelSize: Commons.Style.space(12)
            Accessible.description: text
          }
          Action {
            text: "Settings"
            filled: false
            onClicked: root.show("settings")
          }
          Action {
            text: "Open remote"
            symbol: "external"
            filled: false
            enabled: root.ready
            onClicked: root.openRemote()
          }
        }
      }
    }
  }
}
