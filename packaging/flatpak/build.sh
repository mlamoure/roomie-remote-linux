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

# Resolve wheels for the Flatpak runtime, even when cross-building from x86.
command -v uv >/dev/null || { echo "uv is required to package Apple TV support." >&2; exit 1; }
wheels=$(mktemp -d)
trap 'rm -rf -- "$wheels"' EXIT
uv pip install --no-config --target "$wheels" --only-binary :all: \
  --python-version 3.14 --python-platform "${arch}-manylinux_2_34" \
  -r "$root/helper/requirements.txt"

docker build --build-arg "ARCH=$arch" -t "$image" -f "$root/packaging/flatpak/Containerfile" "$root/packaging/flatpak"
mkdir -p "$root/target/flatpak"
docker run --rm --security-opt label=disable \
  --mount "type=bind,source=$root,target=/src,readonly" \
  --mount "type=bind,source=$wheels,target=/wheels,readonly" \
  --mount "type=bind,source=$root/target/flatpak,target=/out" \
  --mount "type=volume,source=roomie-linux-flatpak-$arch,target=/cache" \
  --env "ARCH=$arch" --env "OUTPUT_UID=$(id -u)" --env "OUTPUT_GID=$(id -g)" \
  "$image" bash /src/packaging/flatpak/in-container.sh
