#!/usr/bin/env bash
# Add the pinned SwiftPM package plugin trust entries from
# ios/trusted-plugins.json to SwiftPM's security store. Existing entries
# stay; an entry with the same package identity and target name is updated.
# This lets xcodebuild keep package plugin validation on.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."

SOURCE="${IOS_TRUSTED_PLUGINS:-$PWD/ios/trusted-plugins.json}"
DEST_DIR="${SWIFTPM_SECURITY_DIR:-$HOME/Library/org.swift.swiftpm/security}"
DEST="$DEST_DIR/plugins.json"

[ -f "$SOURCE" ] || {
    echo "Trusted plugins file not found: $SOURCE" >&2
    exit 1
}

python3 - "$SOURCE" "$DEST" <<'PY'
import json
import os
import sys
import tempfile

source, dest = sys.argv[1], sys.argv[2]
with open(source, encoding="utf-8") as handle:
    trusted = json.load(handle)
if not isinstance(trusted, list):
    raise SystemExit(f"{source} must contain a JSON list")

existing = []
if os.path.lexists(dest):
    if os.path.islink(dest):
        raise SystemExit(f"Refusing symlink SwiftPM security file: {dest}")
    try:
        with open(dest, encoding="utf-8") as handle:
            existing = json.load(handle)
    except (OSError, ValueError) as error:
        raise SystemExit(f"Refusing malformed SwiftPM security file {dest}: {error}")
    if not isinstance(existing, list):
        raise SystemExit(f"Refusing malformed SwiftPM security file: {dest}")

def check_entry(entry):
    if not isinstance(entry, dict):
        raise SystemExit("Each trusted plugin entry must be an object")
    for key in ("fingerprint", "packageIdentity", "targetName"):
        value = entry.get(key)
        if not isinstance(value, str) or not value:
            raise SystemExit(f"Trusted plugin entry needs {key}")
    fingerprint = entry["fingerprint"]
    if len(fingerprint) != 40 or any(c not in "0123456789abcdefABCDEF" for c in fingerprint):
        raise SystemExit(f"Trusted plugin fingerprint is not a 40-character hex revision: {fingerprint}")
    return {
        "fingerprint": fingerprint.lower(),
        "packageIdentity": entry["packageIdentity"],
        "targetName": entry["targetName"],
    }

by_key = {}
for entry in existing:
    clean = check_entry(entry)
    by_key[(clean["packageIdentity"], clean["targetName"])] = clean
for entry in trusted:
    clean = check_entry(entry)
    by_key[(clean["packageIdentity"], clean["targetName"])] = clean

merged = list(by_key.values())
directory = os.path.dirname(dest) or "."
os.makedirs(directory, mode=0o700, exist_ok=True)
fd, temporary = tempfile.mkstemp(prefix=".plugins-", suffix=".tmp", dir=directory)
try:
    os.fchmod(fd, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as handle:
        json.dump(merged, handle, indent=2)
        handle.write("\n")
    os.replace(temporary, dest)
except BaseException:
    try:
        os.unlink(temporary)
    except OSError:
        pass
    raise
PY
