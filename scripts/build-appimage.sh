#!/bin/sh
# Pack an AppDir with a pinned appimagetool and generate its zsync file.
# Usage: build-appimage.sh --appdir DIR --tag vVERSION --target TARGET --output DIR
set -eu

appdir=""
tag=""
target=""
outdir=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --appdir) appdir="$2"; shift 2 ;;
        --tag) tag="$2"; shift 2 ;;
        --target) target="$2"; shift 2 ;;
        --output) outdir="$2"; shift 2 ;;
        *) echo "usage: $0 --appdir DIR --tag vVERSION --target TARGET --output DIR" >&2; exit 2 ;;
    esac
done
if [ -z "$appdir" ] || [ -z "$tag" ] || [ -z "$target" ] || [ -z "$outdir" ]; then
    echo "usage: $0 --appdir DIR --tag vVERSION --target TARGET --output DIR" >&2
    exit 2
fi
[ -x "$appdir/AppRun" ]
case "$target" in
    x86_64-*)
        arch=x86_64
        sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
        ;;
    aarch64-*)
        arch=aarch64
        sha=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158
        ;;
    *)
        echo "Unsupported AppImage target: $target" >&2
        exit 2
        ;;
esac

sha_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}
command -v zsyncmake >/dev/null 2>&1 || {
    echo "zsyncmake is required to write the AppImage zsync file (package zsync)" >&2
    exit 1
}
command -v mksquashfs >/dev/null 2>&1 || {
    echo "mksquashfs is required (package squashfs-tools)" >&2
    exit 1
}

tool_dir="$(mktemp -d "${TMPDIR:-/tmp}/terminator-appimagetool.XXXXXX")"
trap 'rm -rf "$tool_dir"' EXIT
tool="$tool_dir/appimagetool-$arch.AppImage"
curl --fail --location --retry 3 \
    "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage" \
    -o "$tool"
if [ "$(sha_file "$tool")" != "$sha" ]; then
    echo "appimagetool checksum mismatch" >&2
    exit 1
fi
chmod 0755 "$tool"
# Extract the tool so packing works without FUSE on CI and containers.
rm -rf "$tool_dir/squashfs-root"
(cd "$tool_dir" && "$tool" --appimage-extract >/dev/null)
runner="$tool_dir/squashfs-root/AppRun"

name="terminator-${tag}-${target}.AppImage"
out="$outdir/$name"
rm -f "$out" "$out.zsync"
update="gh-releases-zsync|aiman2039|terminator|latest|terminator-*-${target}.AppImage.zsync"
ARCH="$arch" "$runner" -n -u "$update" "$appdir" "$out"
[ -f "$out" ] || { echo "appimagetool did not produce $out" >&2; exit 1; }
if [ ! -f "$out.zsync" ]; then
    zsyncmake -u "https://github.com/aiman2039/terminator/releases/latest/download/$name" \
        -o "$out.zsync" "$out"
fi
[ -f "$out.zsync" ]
echo "$out"
