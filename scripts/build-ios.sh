#!/usr/bin/env bash
# Build the iPhone app (ios/) for the iOS Simulator without signing; no Apple
# account is needed. Same steps as .github/workflows/ios.yml: Swift bindings
# and RelayCore.xcframework (`cargo xtask ios-core --debug`), XcodeGen project,
# then the simulator build.
#
#   scripts/build-ios.sh            # build for the iOS Simulator (unsigned)
#   scripts/build-ios.sh --test     # also run the Swift unit tests on a simulator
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

cargo xtask ios-core --debug

DERIVED="${IOS_DERIVED_DATA:-$PWD/ios/DerivedData}"
mkdir -p "$DERIVED"
(cd ios && xcodegen generate)

# SwiftTerm 1.21.0 has a build tool plugin; skip the interactive trust prompt.
COMMON=(
    -project TerminatorRemote.xcodeproj
    -scheme TerminatorRemote
    -configuration Debug
    -derivedDataPath "$DERIVED"
    -skipPackagePluginValidation
    ARCHS=arm64
    CODE_SIGNING_ALLOWED=NO
    CODE_SIGNING_REQUIRED=NO
    CODE_SIGN_IDENTITY=''
)

(cd ios && xcodebuild build "${COMMON[@]}" -destination 'generic/platform=iOS Simulator')

if [ "$RUN_TESTS" = 1 ]; then
    UDID="$(xcrun simctl list devices available -j | python3 -c '
import json, sys
d = json.load(sys.stdin)["devices"]
devices = [
    x["udid"]
    for k in sorted(d, reverse=True)
    if "iOS" in k
    for x in d[k]
    if x["name"].startswith("iPhone")
]
if not devices:
    raise SystemExit(1)
print(devices[0])
')" || {
        echo "No available iPhone simulator. Install an iOS simulator runtime in Xcode Settings → Components." >&2
        exit 1
    }
    echo "Simulator: $UDID"
    RESULTS="$DERIVED/TestResults.xcresult"
    rm -rf "$RESULTS"
    (cd ios && xcodebuild test "${COMMON[@]}" \
        -destination "platform=iOS Simulator,id=$UDID" \
        -resultBundlePath "$RESULTS")
fi
