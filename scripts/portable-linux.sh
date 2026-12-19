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
    mkdir -p "$PORTABLE_CACHE_DIR/target" "$PORTABLE_CACHE_DIR/registry" "$PORTABLE_CACHE_DIR/git"
    cache="-v $PORTABLE_CACHE_DIR/target:/target -v $PORTABLE_CACHE_DIR/registry:/root/.cargo/registry -v $PORTABLE_CACHE_DIR/git:/root/.cargo/git"
    kache_store="$PORTABLE_CACHE_DIR/kache"
    kache_config="$PORTABLE_CACHE_DIR/kache-config.toml"
else
    cache="-v terminator-portable-target:/target"
    kache_store="$PWD/target/portable-kache-store"
    kache_config="$PWD/target/portable-kache-config.toml"
fi
kache="$(sh scripts/kache-docker-args.sh "$kache_config" "$kache_store")"
# shellcheck disable=SC2086 # $cache and $kache are docker arguments without spaces in paths.
docker run --rm -v "$PWD":/src -v "$out":/out $cache $kache \
    -e CARGO_TARGET_DIR=/target -e TERMINATOR_DATA_DIR=/tmp/terminator-data \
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
