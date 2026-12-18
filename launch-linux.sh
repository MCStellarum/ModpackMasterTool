#!/usr/bin/env bash
set -euo pipefail

# Launch KubeQuest on Linux (tested target: Arch).
# Builds the release binary when missing or out of date, then runs it.
# Any arguments are passed through to kubequest (see --help).
#
# Script options (consumed by this wrapper):
#   --rebuild      Force a release rebuild before launching
#   --build-only   Build the release binary but do not launch

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

BIN="$SCRIPT_DIR/target/release/kubequest"

need_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "Missing required command: $1" >&2
    echo "$2" >&2
    exit 1
  fi
}

need_cmd cargo "Install Rust (Arch): sudo pacman -S --needed rust"

# Basic runtime/build lib note (common on Arch for eframe/glow/winit).
missing_libs=()
for lib in libGL.so.1 libxkbcommon.so.0 libwayland-client.so.0; do
  if ! ldconfig -p 2>/dev/null | grep -q "$lib"; then
    missing_libs+=("$lib")
  fi
done
if [ "${#missing_libs[@]}" -gt 0 ]; then
  echo "Warning: some runtime libraries were not found (${missing_libs[*]})." >&2
  echo "If the app fails to start/build, install (Arch): sudo pacman -S --needed mesa libxkbcommon wayland libx11 pkgconf" >&2
  echo "" >&2
fi

needs_build=0
build_only=0
rebuild=0
passthru=()

while [ "$#" -gt 0 ]; do
  case "$1" in
    --rebuild)
      rebuild=1
      shift
      ;;
    --build-only)
      build_only=1
      shift
      ;;
    *)
      passthru+=("$1")
      shift
      ;;
  esac
done

if [ ! -x "$BIN" ]; then
  needs_build=1
elif [ "$rebuild" -eq 1 ]; then
  needs_build=1
else
  # Rebuild when sources/config changed since the binary was built.
  if [ "$BIN" -ot "$SCRIPT_DIR/Cargo.toml" ] || [ "$BIN" -ot "$SCRIPT_DIR/Cargo.lock" ] || find "$SCRIPT_DIR/src" -type f -newer "$BIN" -print -quit | grep -q .; then
    needs_build=1
  fi
fi

if [ "$needs_build" -eq 1 ]; then
  echo "Building kubequest (release)..."
  cargo build --release
fi

if [ "$build_only" -eq 1 ]; then
  echo "Built: $BIN"
  exit 0
fi

exec "$BIN" "${passthru[@]}"
