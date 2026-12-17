#!/usr/bin/env bash
set -euo pipefail

# Launch KubeQuest on Linux (tested target: Arch).
# Builds the release binary if it is missing, then runs it.
# Any arguments are passed through to kubequest (see --help).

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

# Basic runtime/build libs note (common on Arch for eframe/glow).
# We don't hard-fail here because package names vary by setup, but we warn if common libs are missing.
missing_libs=()
for lib in libGL.so.1 libxkbcommon.so.0; do
  if ! ldconfig -p 2>/dev/null | grep -q "$lib"; then
    missing_libs+=("$lib")
  fi
done
if [ "${#missing_libs[@]}" -gt 0 ]; then
  echo "Warning: some runtime libraries were not found (${missing_libs[*]})." >&2
  echo "If the app fails to start, install (Arch): sudo pacman -S --needed mesa libxkbcommon" >&2
  echo "" >&2
fi

if [ ! -x "$BIN" ] || [ "${1:-}" = "--rebuild" ]; then
  if [ "${1:-}" = "--rebuild" ]; then
    shift
  fi
  echo "Building kubequest (release)..."
  cargo build --release
fi

exec "$BIN" "$@"
