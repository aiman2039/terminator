#!/bin/sh
# Prints `docker run` arguments that route rustc in a container through the
# host's kache and kache-engine binaries (.github/actions/kache) and its R2
# settings. $1 is the host path of the generated container config, $2 the
# local store directory, and $3 an optional container path when the caller
# already bind-mounts a parent of the store. Prints nothing when kache is off.
set -eu
[ -n "${KACHE_S3_BUCKET:-}" ] || exit 0
[ -n "${AWS_ACCESS_KEY_ID:-}" ] || exit 0
command -v kache >/dev/null 2>&1 || exit 0
command -v kache-engine >/dev/null 2>&1 || exit 0
config="$1"
cache_dir="$2"
container_cache="${3:-/kache}"
bin="$(command -v kache)"
engine="$(command -v kache-engine)"
for path in "$bin" "$engine" "$config" "$cache_dir" "$container_cache"; do
    case "$path" in
        *' '*) echo 'kache docker args: paths must not contain spaces' >&2; exit 1 ;;
    esac
done
mkdir -p "$cache_dir" "$(dirname "$config")"
toml_string() {
    printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'
}
{
    echo '[cache.remote]'
    echo 'type = "s3"'
    printf 'bucket = "%s"\n' "$(toml_string "$KACHE_S3_BUCKET")"
    if [ -n "${KACHE_S3_ENDPOINT:-}" ]; then
        printf 'endpoint = "%s"\n' "$(toml_string "$KACHE_S3_ENDPOINT")"
    fi
    printf 'region = "%s"\n' "$(toml_string "${KACHE_S3_REGION:-auto}")"
    printf 'prefix = "%s"\n' "$(toml_string "${KACHE_S3_PREFIX:-artifacts}")"
} > "$config"
mount_cache=""
if [ "$container_cache" = "/kache" ]; then
    mount_cache="-v $cache_dir:/kache"
fi
printf '%s\n' "-v $bin:/usr/local/bin/kache:ro -v $engine:/usr/local/bin/kache-engine:ro -v $config:/tmp/kache-config.toml:ro $mount_cache -e RUSTC_WRAPPER=/usr/local/bin/kache -e CARGO_INCREMENTAL=0 -e KACHE_CONFIG=/tmp/kache-config.toml -e KACHE_CACHE_DIR=$container_cache -e KACHE_MANIFEST_KEY -e KACHE_NAMESPACE -e KACHE_S3_BUCKET -e KACHE_S3_ENDPOINT -e KACHE_S3_REGION -e KACHE_S3_PREFIX -e AWS_ACCESS_KEY_ID -e AWS_SECRET_ACCESS_KEY"
