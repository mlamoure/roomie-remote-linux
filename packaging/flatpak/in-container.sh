#!/usr/bin/env bash
set -euo pipefail

arch=${ARCH:?}
target="$arch-unknown-linux-gnu"
app_id=io.github.mlamoure.RoomieLinux
branch=26.08
flathub=https://dl.flathub.org/repo/flathub.flatpakrepo
export CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target
cd /src

if [ "$arch" != "$(uname -m)" ]; then
  target_key=${target^^}
  target_key=${target_key//-/_}
  export "CARGO_TARGET_${target_key}_LINKER=$arch-linux-gnu-gcc"
  export "CC_${target//-/_}=$arch-linux-gnu-gcc"
  export "CXX_${target//-/_}=$arch-linux-gnu-g++"
  export "PKG_CONFIG_ALLOW_CROSS=1"
  export "PKG_CONFIG_LIBDIR_${target//-/_}=/usr/lib/$arch-linux-gnu/pkgconfig:/usr/share/pkgconfig"
fi

desktop-file-validate "packaging/linux/$app_id.desktop"
cargo build --release --locked --target "$target"
binary="$CARGO_TARGET_DIR/$target/release/roomie-linux"
case "$arch" in
  aarch64) machine=AArch64 ;;
  x86_64) machine='Advanced Micro Devices X86-64' ;;
esac
readelf -h "$binary" | grep -F -- "$machine"

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/app/files"
cat > "$work/app/metadata" <<EOF
[Application]
name=$app_id
runtime=org.freedesktop.Platform/$arch/$branch
sdk=org.freedesktop.Sdk/$arch/$branch
EOF
packaging/linux/install.sh "$binary" "$work/app/files"
# The Freedesktop 26.08 runtime supplies Python 3.14 and libsecret.
files="$work/app/files"
mkdir -p "$files/lib/python3.14/site-packages"
cp -a /wheels/. "$files/lib/python3.14/site-packages/"
install -Dm755 packaging/flatpak/roomie-atv "$files/bin/roomie-atv"
install -Dm644 -t "$files/lib/roomie-atv" helper/roomie_atv.py helper/roomie_secrets.py helper/desktop.py
flatpak build-finish --command=roomie-linux \
  --own-name=org.mpris.MediaPlayer2.RoomieLinux --own-name=io.github.mlamoure.RoomieLinux.Tray \
  --talk-name=org.kde.StatusNotifierWatcher \
  --socket=wayland --socket=fallback-x11 --share=ipc --device=dri \
  --share=network --filesystem='~/.local/state/omarchy:ro' "$work/app"
# Docker isolates the local icon validator. Nested bubblewrap needs extra host privileges.
flatpak build-export --disable-sandbox --arch="$arch" "$work/repo" "$work/app" stable
# The package version is the first `version =` line of Cargo.toml ([package] comes first).
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
bundle="$work/roomie-linux-$version-$arch.flatpak"
flatpak build-bundle --arch="$arch" --runtime-repo="$flathub" "$work/repo" "$bundle" "$app_id" stable
install -m644 -o "${OUTPUT_UID:?}" -g "${OUTPUT_GID:?}" "$bundle" /out/
printf '%s\n' "target/flatpak/$(basename "$bundle")"
