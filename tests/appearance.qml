// Copy beside BarWidget.qml as shell.qml with Omarchy's Commons, services
// and Ui directories linked in. Run with ROOMIE_TRAY_DEMO=1 qs -p <dir>.
import QtQuick
import Quickshell
import qs.Commons as Commons

ShellRoot {
  Loader {
    active: Quickshell.env("ROOMIE_TRAY_DEMO") === "1"
    sourceComponent: PanelWindow {
      implicitWidth: 100
      implicitHeight: 40
      screen: Quickshell.screens.find(s => s.height >= 500) || Quickshell.screens[0]
      BarWidget {
        id: manual
        visible: false
        settings: ({startWithBar: false})
      }
      BarWidget {
        id: widget
        anchors.centerIn: parent
        function check(ok, message) {
          if (!ok) throw new Error(message)
        }
        Component.onCompleted: Qt.callLater(() => {
          check(startWithBar, "bar startup default")
          check(manual.stopped && !manual.receivedSnapshot, "disabled startup")
          manual.syncHelper()
          check(!manual.receivedSnapshot, "disabled helper started")
          manual.ensureHelper()
          check(!manual.stopped && manual.receivedSnapshot, "manual launch")
          manual.saveStartup(true)
          check(manual.startWithBar, "enable startup")
          manual.saveStartup(false)
          check(!manual.startWithBar && !manual.stopped, "changing startup ended current session")
          const hitWidth = implicitWidth
          check(iconPixels === Commons.Style.bar.iconSize, "automatic size")
          check(validated({icon: "Unknown"}).icon === "Remote", "fallback")
          show("settings")
          choose("icon", "Roomie")
          choose("size", "Large")
          choose("indicator", "Status dot")
          check(appearance.icon === "Roomie" && iconPixels > Commons.Style.bar.iconSize, "preview")
          check(hitWidth === implicitWidth, "click area changed")
          close()
          check(appearance.icon === "Remote", "dismissal")
          show("settings")
          choose("icon", "TV")
          finishSettings()
          check(savedAppearance.icon === "TV", "save")
          show("settings")
          preview = defaults
          finishSettings()
          check(savedAppearance.icon === "Remote", "reset")
          show("settings")
          console.log("Appearance checks passed")
        })
      }
    }
  }
}
