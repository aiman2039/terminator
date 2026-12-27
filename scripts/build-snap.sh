#!/bin/sh
# Build a classic snap from one release's portable Linux tarball.
# Usage: build-snap.sh VERSION TARBALL OUTPUT_DIR
set -eu
version="$1"
tarball="$2"
output="$3"
root="$(cd "$(dirname "$0")/.." && pwd)"
command -v snapcraft >/dev/null 2>&1 || {
    echo "snapcraft is required (sudo snap install snapcraft --classic)" >&2
    exit 1
}
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
tar -xzf "$tarball" -C "$work"
[ -x "$work/terminator/terminator" ]
mkdir -p "$work/snap/gui" "$output"
cp "$work/terminator/terminator.png" "$work/snap/gui/terminator-workspace.png"
output="$(cd "$output" && pwd)"
sed -e "s|@PACKAGE@|terminator-workspace|g" -e "s|@VERSION@|$version|g" \
    "$root/packaging/snap/snapcraft.yaml.in" > "$work/snap/snapcraft.yaml"
(
    cd "$work"
    ${SNAP_SUDO:+$SNAP_SUDO }snapcraft pack --destructive-mode --output "$output" .
)
snap="$(find "$output" -maxdepth 1 -name '*.snap' -print | head -n 1)"
[ -n "$snap" ] || { echo "snapcraft did not produce a .snap" >&2; exit 1; }
echo "$snap"
