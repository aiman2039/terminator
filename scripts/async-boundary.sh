#!/bin/sh
# Reject disallowed blocking adapters in GUI and async-client sources.
set -eu
cd "$(dirname "$0")/.."
report=$(mktemp "${TMPDIR:-/tmp}/terminator-async-boundary.XXXXXX")
trap 'rm -f "$report"' EXIT
: > "$report"
for directory in crates/app/src crates/core/src; do
    find "$directory" -type f -name '*.rs' | sort | while IFS= read -r path; do
        compact=$(tr -d '[:space:]' < "$path")
        for forbidden in \
            spawn_blocking \
            block_in_place \
            tokio::fs \
            tokio::net::lookup_host \
            reqwest::blocking \
            SyncIoBridge
        do
            case "$compact" in
                *"$forbidden"*) printf '%s: %s\n' "$path" "$forbidden" >> "$report" ;;
            esac
        done
    done
done
if [ -s "$report" ]; then
    printf 'Disallowed async boundary:\n'
    cat "$report"
    exit 1
fi
echo 'Async boundary source check passed; transitive library paths require a separate audit.'
