#!/bin/sh
# Builds the portable Linux package on AlmaLinux 8 for glibc 2.17 and checks it on a clean CentOS 7 image.
set -eu
cd "$(dirname "$0")/.."
out="$PWD/target/portable-package"
mkdir -p "$out"
# CI builds both images with the Buildx layer cache first (#68).
if [ "${PORTABLE_IMAGES_BUILT:-0}" != 1 ]; then
    docker build -f scripts/portable-linux.Dockerfile --target toolchain -t terminator-portable-build scripts
    docker build -f scripts/portable-linux.Dockerfile --target runtime -t terminator-portable-run scripts
fi
# PORTABLE_CACHE_DIR keeps the Cargo target and registry on the host, so CI
# can save and restore them; local runs keep a named Docker volume.
if [ -n "${PORTABLE_CACHE_DIR:-}" ]; then
    mkdir -p "$PORTABLE_CACHE_DIR/target" "$PORTABLE_CACHE_DIR/registry" "$PORTABLE_CACHE_DIR/git" "$PORTABLE_CACHE_DIR/kache"
    # One mount for target and kache lets kache restore with reflinks or
    # hardlinks instead of copying across separate bind mounts.
    cache="-v $PORTABLE_CACHE_DIR:/portable-cache -v $PORTABLE_CACHE_DIR/registry:/root/.cargo/registry -v $PORTABLE_CACHE_DIR/git:/root/.cargo/git"
    target_dir=/portable-cache/target
    kache_store="$PORTABLE_CACHE_DIR/kache"
    kache_container_store=/portable-cache/kache
    kache_config="$PORTABLE_CACHE_DIR/kache-config.toml"
else
    cache="-v terminator-portable-target:/target"
    target_dir=/target
    kache_store="$PWD/target/portable-kache-store"
    kache_container_store=/kache
    kache_config="$PWD/target/portable-kache-config.toml"
fi
kache="$(sh scripts/kache-docker-args.sh "$kache_config" "$kache_store" "$kache_container_store")"
# shellcheck disable=SC2086 # $cache and $kache are docker arguments without spaces in paths.
docker run --rm -v "$PWD":/src -v "$out":/out $cache $kache \
    -e CARGO_TARGET_DIR="$target_dir" -e TERMINATOR_DATA_DIR=/tmp/terminator-data \
    terminator-portable-build sh -c '
        status=0; cargo run --locked -p xtask -- package --portable --output /out || status=$?
        # The container daemon stops with the container; save the manifest and
        # drain uploads here, then print the real cache stats.
        if command -v kache >/dev/null; then
            if [ -n "${KACHE_MANIFEST_KEY:-}" ]; then
                kache save-manifest --manifest-key "$KACHE_MANIFEST_KEY" \
                    --namespace "${KACHE_NAMESPACE:-$KACHE_MANIFEST_KEY}" || true
            fi
            kache sync --push || true
            kache daemon stop || true
            kache stats || true
        fi
        exit "$status"'
rm -rf "$out/verify"
mkdir -p "$out/verify"
tar -xzf "$out/terminator-linux.tar.gz" -C "$out/verify"
docker run --rm -v "$out/verify":/verify:ro -v "$PWD/scripts/verify-portable.sh":/verify.sh:ro \
    terminator-portable-run sh /verify.sh /verify/terminator
mkdir -p "$out/appdir"
# appimagetool runs as this user and writes into the AppDir, so root must not own it.
docker run --rm -e APPDIR_OWNER="$(id -u):$(id -g)" \
    -v "$out/verify":/verify:ro -v "$out/appdir":/appdir \
    -v "$PWD/scripts/make-appdir.sh":/make-appdir.sh:ro \
    -v "$PWD/packaging/linux/terminator-workspace.desktop.in":/desktop/terminator-workspace.desktop:ro \
    terminator-portable-run sh /make-appdir.sh /verify/terminator /appdir/AppDir \
    /desktop/terminator-workspace.desktop
if [ "$(uname -s)" = Linux ]; then
    version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
    target="${TARGET:-}"
    if [ -z "$target" ]; then
        case "$(uname -m)" in
            x86_64) target=x86_64-unknown-linux-gnu ;;
            arm64|aarch64) target=aarch64-unknown-linux-gnu ;;
            *) target="" ;;
        esac
    fi
    if [ -n "$target" ] && [ -n "$version" ]; then
        sh scripts/build-appimage.sh --appdir "$out/appdir/AppDir" \
            --tag "v$version" --target "$target" --output "$out"
    fi
fi
