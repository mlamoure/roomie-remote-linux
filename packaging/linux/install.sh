#!/usr/bin/env bash
set -euo pipefail

binary=${1:?Pass the release binary}
prefix=${2:?Pass the installation directory}
assets=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
app_id=io.github.mlamoure.RoomieLinux

install -Dm755 "$binary" "$prefix/bin/roomie-linux"
install -Dm644 "$assets/$app_id.desktop" "$prefix/share/applications/$app_id.desktop"
install -Dm644 "$assets/$app_id.svg" "$prefix/share/icons/hicolor/scalable/apps/$app_id.svg"
install -Dm644 "$assets/../../LICENSE" "$prefix/share/licenses/roomie-linux/LICENSE"
