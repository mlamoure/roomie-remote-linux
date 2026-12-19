#!/usr/bin/env bash
set -euo pipefail

arch=${1:-$(uname -m)}
case "$arch" in
  x86_64|aarch64) ;;
  *) echo "Unsupported Flatpak architecture: $arch" >&2; exit 2 ;;
esac
command -v docker >/dev/null || { echo 'Docker is required.' >&2; exit 1; }
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
image="roomie-linux-flatpak:$arch"

docker build --build-arg "ARCH=$arch" -t "$image" -f "$root/packaging/flatpak/Containerfile" "$root/packaging/flatpak"
mkdir -p "$root/target/flatpak"
docker run --rm --security-opt label=disable \
  --mount "type=bind,source=$root,target=/src,readonly" \
  --mount "type=bind,source=$root/target/flatpak,target=/out" \
  --mount "type=volume,source=roomie-linux-flatpak-$arch,target=/cache" \
  --env "ARCH=$arch" --env "OUTPUT_UID=$(id -u)" --env "OUTPUT_GID=$(id -g)" \
  "$image" bash /src/packaging/flatpak/in-container.sh
