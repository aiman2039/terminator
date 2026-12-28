#!/bin/sh
# Build an AppDir from the verified portable tree inside the CentOS 7 runtime
# image. Bundled libraries are excluded only when the host must provide them
# (glibc and GPU/driver libraries).
set -eu
src="$1"
dest="$2"
desktop="$3"
[ -x "$src/terminator" ]
rm -rf "$dest"
mkdir -p "$dest/usr/lib/terminator-workspace" "$dest/usr/bin" \
    "$dest/usr/share/applications" \
    "$dest/usr/share/icons/hicolor/512x512/apps"
cp -a "$src/." "$dest/usr/lib/terminator-workspace/"
for name in terminator terminator-daemon terminator-hook; do
    [ -x "$src/$name" ]
done
ln -s ../lib/terminator-workspace/terminator "$dest/usr/bin/terminator-workspace"
ln -s ../lib/terminator-workspace/terminator-hook "$dest/usr/bin/terminator-workspace-hook"

is_host_library() {
    case "${1##*/}" in
        ld-linux*|libc.so.*|libpthread.so.*|libdl.so.*|librt.so.*|libm.so.*|libresolv.so.*|libutil.so.*|libnsl.so.*|libcrypt.so.*) return 0 ;;
        libGL.so.*|libGLX*.so.*|libEGL.so.*|libGLdispatch.so.*|libOpenGL.so.*|libdrm.so.*|libgbm.so.*|libvulkan.so.*|libnvidia*|libcuda*) return 0 ;;
    esac
    return 1
}

unresolved="$(for name in terminator terminator-daemon terminator-hook; do
    ldd "$src/$name" | awk '$2 == "=>" && $3 == "not" && $4 == "found" { print $1 }'
done | sed '/^$/d' | sort -u)"
for lib in $unresolved; do
    if is_host_library "$lib"; then
        continue
    fi
    echo "make-appdir: required library not found: $lib" >&2
    exit 1
done

libs="$(for name in terminator terminator-daemon terminator-hook; do
    ldd "$src/$name" | awk '{ if ($2 == "=>" && $3 ~ /^\//) { print $3 } else if ($1 ~ /^\//) { print $1 } }'
done | sed '/^$/d' | sort -u)"
for lib in $libs; do
    if is_host_library "$lib"; then
        continue
    fi
    base="${lib##*/}"
    cp -L "$lib" "$dest/usr/lib/$base"
done
cp -p "$src/terminator.png" "$dest/terminator-workspace.png"
cp -p "$src/terminator.png" "$dest/usr/share/icons/hicolor/512x512/apps/terminator-workspace.png"
cp -p "$desktop" "$dest/terminator-workspace.desktop"
cp -p "$desktop" "$dest/usr/share/applications/terminator-workspace.desktop"
cat > "$dest/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PATH="$HERE/usr/lib/terminator-workspace:$HERE/usr/bin:$PATH"
exec "$HERE/usr/lib/terminator-workspace/terminator" "$@"
APPRUN
chmod 0755 "$dest/AppRun"
if [ -n "${APPDIR_OWNER:-}" ]; then
    chown -R "$APPDIR_OWNER" "$dest"
fi
