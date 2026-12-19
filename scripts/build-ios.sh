#!/usr/bin/env bash
# Build the iPhone app (ios/) for the iOS Simulator without signing; no Apple
# account is needed. Same steps as .github/workflows/ios.yml: Swift bindings
# and RelayCore.xcframework (`cargo xtask ios-core --debug`), XcodeGen project,
# then one simulator build-for-testing (or build) step.
#
#   scripts/build-ios.sh            # build for the iOS Simulator (unsigned)
#   scripts/build-ios.sh --test     # build-for-testing and run the Swift tests
#
# The simulator has no Secure Enclave or Face ID, so pairing fails there. For
# TestFlight use scripts/release-ios.sh.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."

RUN_TESTS=0
for arg in "$@"; do
    case "$arg" in
        --test) RUN_TESTS=1 ;;
        -h|--help)
            sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "usage: $0 [--test]" >&2
            exit 2
            ;;
    esac
done

command -v xcodebuild >/dev/null || {
    echo "Xcode is required (xcodebuild not found)." >&2
    exit 1
}
command -v xcodegen >/dev/null || {
    echo "XcodeGen is required: brew install xcodegen" >&2
    exit 1
}

DERIVED="${IOS_DERIVED_DATA:-$PWD/ios/DerivedData}"
SWIFT_PM="${IOS_SWIFT_PM_CACHE:-$DERIVED/SourcePackages}"
mkdir -p "$DERIVED" "$SWIFT_PM"

UDID=""
if [ "$RUN_TESTS" = 1 ]; then
    UDID="$(xcrun simctl list devices available -j | python3 -c '
import json, sys
devices = json.load(sys.stdin)["devices"]
choices = []
for runtime, entries in devices.items():
    if "iOS" not in runtime:
        continue
    version = tuple(int(p) for p in runtime.split("iOS-")[-1].split("-") if p.isdigit())
    for entry in entries:
        if entry.get("name", "").startswith("iPhone"):
            choices.append((version, entry["udid"]))
if not choices:
    raise SystemExit(1)
choices.sort(reverse=True)
print(choices[0][1])
')" || {
        echo "No available iPhone simulator. Install an iOS simulator runtime in Xcode Settings → Components." >&2
        exit 1
    }
    echo "Simulator: $UDID"
    # Boot in the background while Rust and Swift build.
    xcrun simctl boot "$UDID" >/dev/null 2>&1 || true
fi

cargo xtask ios-core --debug

(cd ios && xcodegen generate)

# SwiftTerm 1.21.0 has a build tool plugin; trust its pinned fingerprint
# instead of skipping plugin validation for every package.
scripts/ios-trust-plugins.sh

COMMON=(
    -project TerminatorRemote.xcodeproj
    -scheme TerminatorRemote
    -configuration Debug
    -derivedDataPath "$DERIVED"
    -clonedSourcePackagesDirPath "$SWIFT_PM"
    ARCHS=arm64
    CODE_SIGNING_ALLOWED=NO
    CODE_SIGNING_REQUIRED=NO
    CODE_SIGN_IDENTITY=''
    COMPILER_INDEX_STORE_ENABLE=NO
)

if [ "$RUN_TESTS" = 1 ]; then
    (cd ios && xcodebuild build-for-testing "${COMMON[@]}" \
        -destination "platform=iOS Simulator,id=$UDID")
    xcrun simctl bootstatus "$UDID" -b
    shopt -s nullglob
    xctestruns=("$DERIVED"/Build/Products/*.xctestrun)
    if [ "${#xctestruns[@]}" -ne 1 ]; then
        echo "Expected one .xctestrun, found ${#xctestruns[@]}" >&2
        exit 1
    fi
    RESULTS="$DERIVED/TestResults.xcresult"
    rm -rf "$RESULTS"
    (cd ios && xcodebuild test-without-building \
        -xctestrun "${xctestruns[0]}" \
        -destination "platform=iOS Simulator,id=$UDID" \
        -resultBundlePath "$RESULTS")
else
    (cd ios && xcodebuild build "${COMMON[@]}" -destination 'generic/platform=iOS Simulator')
fi
