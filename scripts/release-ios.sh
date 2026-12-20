#!/usr/bin/env bash
# Archive the iPhone app (ios/) and upload it to TestFlight.
#
# Local use: add your Apple ID in Xcode → Settings → Accounts (team in
# ios/project.yml → DEVELOPMENT_TEAM). Export compliance and the App Store
# Connect app record must already be set up.
#
# CI use: set ASC_KEY_FILE, ASC_KEY_ID and ASC_ISSUER_ID to an App Store
# Connect API key; no Xcode account is needed. The release workflow's
# ios-testflight job does this (vars.IOS_TESTFLIGHT = true).
#
#   scripts/release-ios.sh                    # auto build number, upload
#   scripts/release-ios.sh --build 2          # explicit TestFlight build number
#   scripts/release-ios.sh --export-only      # make ios/build/export/*.ipa only
#
# Output: ios/build/TerminatorRemote.xcarchive, ios/build/export/TerminatorRemote.ipa
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."

BUILD_NUMBER=""
UPLOAD=1
while [ $# -gt 0 ]; do
    case "$1" in
        --build)
            shift
            [ $# -gt 0 ] || { echo "--build needs a number" >&2; exit 2; }
            BUILD_NUMBER="$1"
            ;;
        --build=*) BUILD_NUMBER="${1#--build=}" ;;
        --export-only) UPLOAD=0 ;;
        -h|--help)
            sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "usage: $0 [--build N] [--export-only]" >&2
            exit 2
            ;;
    esac
    shift
done

command -v xcodebuild >/dev/null || {
    echo "Xcode is required (xcodebuild not found)." >&2
    exit 1
}
command -v xcodegen >/dev/null || {
    echo "XcodeGen is required: brew install xcodegen" >&2
    exit 1
}

# Values from the XcodeGen spec (quotes optional).
setting() {
    sed -n "s/^[[:space:]]*$1:[[:space:]]*\"\{0,1\}\([^\"#]*\)\"\{0,1\}.*$/\1/p" ios/project.yml \
        | head -1 | sed 's/[[:space:]]*$//'
}
TEAM_ID="$(setting DEVELOPMENT_TEAM)"
VERSION="$(setting MARKETING_VERSION)"
if [ -z "$BUILD_NUMBER" ]; then
    # Timestamp build number: always higher than earlier uploads, no stored
    # counter to fall out of sync between machines.
    BUILD_NUMBER="$(date -u +%Y%m%d%H%M%S)"
fi
if [ -z "$TEAM_ID" ]; then
    echo "Set DEVELOPMENT_TEAM in ios/project.yml first." >&2
    exit 1
fi
if ! [[ "$BUILD_NUMBER" =~ ^[0-9]+$ ]]; then
    echo "Build number must be digits only: $BUILD_NUMBER" >&2
    exit 2
fi

APP_BUNDLE_ID="$(setting APP_BUNDLE_ID)"
APP_EXTENSION_ID="$APP_BUNDLE_ID.notifications"
WIDGETS_EXTENSION_ID="$APP_BUNDLE_ID.widgets"

AUTH=()
MANUAL_SIGNING=0
if [ -n "${ASC_KEY_FILE:-}${ASC_KEY_ID:-}${ASC_ISSUER_ID:-}" ]; then
    : "${ASC_KEY_FILE:?set ASC_KEY_FILE, ASC_KEY_ID and ASC_ISSUER_ID together}"
    : "${ASC_KEY_ID:?set ASC_KEY_FILE, ASC_KEY_ID and ASC_ISSUER_ID together}"
    : "${ASC_ISSUER_ID:?set ASC_KEY_FILE, ASC_KEY_ID and ASC_ISSUER_ID together}"
    [ -f "$ASC_KEY_FILE" ] || { echo "ASC_KEY_FILE not found: $ASC_KEY_FILE" >&2; exit 1; }
    AUTH=(
        -authenticationKeyPath "$ASC_KEY_FILE"
        -authenticationKeyID "$ASC_KEY_ID"
        -authenticationKeyIssuerID "$ASC_ISSUER_ID"
    )
    # An App Store Connect key cannot mint an Apple Distribution certificate,
    # so CI signs manually with an imported distribution identity and explicit
    # App Store profiles.
    MANUAL_SIGNING=1
    if ! security find-identity -v -p codesigning | grep -q '"Apple Distribution'; then
        echo "No Apple Distribution signing identity in the keychain (set IOS_DISTRIBUTION_P12 and IOS_DISTRIBUTION_PASSWORD in CI)." >&2
        exit 1
    fi
fi

# Release RelayCore.xcframework and Swift bindings unless the workflow
# restored them from the same cache key as the iOS CI workflow.
if [ "${TERMINATOR_SKIP_IOS_CORE:-0}" = 1 ]; then
    test -d ios/RelayCore.xcframework && test -d ios/RelayCoreGenerated || {
        echo "TERMINATOR_SKIP_IOS_CORE=1 but RelayCore artifacts are missing." >&2
        exit 1
    }
else
    cargo xtask ios-core
fi

DERIVED="${IOS_DERIVED_DATA:-$PWD/ios/DerivedData}"
SWIFT_PM="${IOS_SWIFT_PM_CACHE:-$DERIVED/SourcePackages}"
OUT="$PWD/ios/build"
ARCHIVE="$OUT/TerminatorRemote.xcarchive"
EXPORT="$OUT/export"
OPTIONS="$OUT/ExportOptions.plist"
rm -rf "$ARCHIVE" "$EXPORT"
mkdir -p "$DERIVED" "$SWIFT_PM" "$OUT"
(cd ios && xcodegen generate)

# Trust only the pinned SwiftTerm build plugin fingerprint, so xcodebuild
# keeps package plugin validation on for the release archive.
scripts/ios-trust-plugins.sh

if [ "$UPLOAD" = 1 ] && [ "$MANUAL_SIGNING" = 0 ]; then
    DESTINATION="upload"
else
    DESTINATION="export"
fi

if [ "$MANUAL_SIGNING" = 1 ]; then
    DIST_IDENTITY="$(security find-identity -v -p codesigning \
        | grep '"Apple Distribution' | head -1 | sed -E 's/.*"([^"]+)".*/\1/')"
    PROFILE_CERT_SERIAL="$(security find-certificate -c "Apple Distribution" -p \
        | openssl x509 -noout -serial | sed 's/^serial=//')"
    PROFILES_JSON="$OUT/profiles.json"
    python3 scripts/ios-provision.py \
        --bundle "$APP_BUNDLE_ID" \
        --bundle "$APP_EXTENSION_ID" \
        --bundle "$WIDGETS_EXTENSION_ID" \
        --key-file "$ASC_KEY_FILE" \
        --key-id "$ASC_KEY_ID" \
        --issuer-id "$ASC_ISSUER_ID" \
        --cert-serial "$PROFILE_CERT_SERIAL" \
        --profiles-dir "$HOME/Library/MobileDevice/Provisioning Profiles" \
        > "$PROFILES_JSON"
    APP_PROFILE_UUID="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))[sys.argv[2]]["uuid"])' \
        "$PROFILES_JSON" "$APP_BUNDLE_ID")"
    EXTENSION_PROFILE_UUID="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))[sys.argv[2]]["uuid"])' \
        "$PROFILES_JSON" "$APP_EXTENSION_ID")"
    WIDGETS_PROFILE_UUID="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))[sys.argv[2]]["uuid"])' \
        "$PROFILES_JSON" "$WIDGETS_EXTENSION_ID")"

    echo "Archiving Terminator Remote ${VERSION} (build ${BUILD_NUMBER}), team ${TEAM_ID} (unsigned, manual export signing)..."
    (cd ios && xcodebuild archive \
        -project TerminatorRemote.xcodeproj \
        -scheme TerminatorRemote \
        -configuration Release \
        -destination 'generic/platform=iOS' \
        -archivePath "$ARCHIVE" \
        -derivedDataPath "$DERIVED" \
        -clonedSourcePackagesDirPath "$SWIFT_PM" \
        ARCHS=arm64 \
        CURRENT_PROJECT_VERSION="$BUILD_NUMBER" \
        COMPILER_INDEX_STORE_ENABLE=NO \
        CODE_SIGNING_ALLOWED=NO \
        CODE_SIGNING_REQUIRED=NO)

    cat > "$OPTIONS" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>destination</key>
	<string>$DESTINATION</string>
	<key>manageAppVersionAndBuildNumber</key>
	<false/>
	<key>method</key>
	<string>app-store-connect</string>
	<key>provisioningProfiles</key>
	<dict>
		<key>$APP_BUNDLE_ID</key>
		<string>$APP_PROFILE_UUID</string>
		<key>$APP_EXTENSION_ID</key>
		<string>$EXTENSION_PROFILE_UUID</string>
		<key>$WIDGETS_EXTENSION_ID</key>
		<string>$WIDGETS_PROFILE_UUID</string>
	</dict>
	<key>signingStyle</key>
	<string>manual</string>
	<key>teamID</key>
	<string>$TEAM_ID</string>
	<key>uploadSymbols</key>
	<true/>
</dict>
</plist>
PLIST

    echo "Exporting ($DESTINATION)…"
    (cd ios && xcodebuild -exportArchive \
        -archivePath "$ARCHIVE" \
        -exportOptionsPlist "$OPTIONS" \
        -exportPath "$EXPORT" \
        ${AUTH[@]+"${AUTH[@]}"})
    # The unsigned archive export keeps the profile but drops the project's
    # CODE_SIGN_ENTITLEMENTS (aps-environment and keychain groups). Restore
    # them before upload.
    python3 scripts/ios-sign-entitlements.py \
        --ipa "$EXPORT/TerminatorRemote.ipa" \
        --app-entitlements "ios/TerminatorRemote/TerminatorRemote.entitlements" \
        --extension "NotificationService.appex=ios/NotificationService/NotificationService.entitlements" \
        --extension "TerminatorRemoteWidgets.appex=" \
        --team-id "$TEAM_ID" \
        --app-bundle "$APP_BUNDLE_ID" \
        --identity "$DIST_IDENTITY"
    if [ "$UPLOAD" = 1 ]; then
        echo "Uploading to TestFlight…"
        xcrun altool --upload-app -f "$EXPORT/TerminatorRemote.ipa" \
            --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID" --p8-file-path "$ASC_KEY_FILE"
    fi
else
    echo "Archiving Terminator Remote ${VERSION} (build ${BUILD_NUMBER}), team ${TEAM_ID}..."
    (cd ios && xcodebuild archive \
        -project TerminatorRemote.xcodeproj \
        -scheme TerminatorRemote \
        -configuration Release \
        -destination 'generic/platform=iOS' \
        -archivePath "$ARCHIVE" \
        -derivedDataPath "$DERIVED" \
        -clonedSourcePackagesDirPath "$SWIFT_PM" \
        -allowProvisioningUpdates \
        ARCHS=arm64 \
        CURRENT_PROJECT_VERSION="$BUILD_NUMBER" \
        COMPILER_INDEX_STORE_ENABLE=NO \
        ${AUTH[@]+"${AUTH[@]}"})

    cat > "$OPTIONS" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>destination</key>
	<string>$DESTINATION</string>
	<key>manageAppVersionAndBuildNumber</key>
	<false/>
	<key>method</key>
	<string>app-store-connect</string>
	<key>signingStyle</key>
	<string>automatic</string>
	<key>teamID</key>
	<string>$TEAM_ID</string>
	<key>uploadSymbols</key>
	<true/>
</dict>
</plist>
PLIST

    echo "Exporting ($DESTINATION)…"
    (cd ios && xcodebuild -exportArchive \
        -archivePath "$ARCHIVE" \
        -exportOptionsPlist "$OPTIONS" \
        -exportPath "$EXPORT" \
        -allowProvisioningUpdates \
        ${AUTH[@]+"${AUTH[@]}"})
fi

if [ "$UPLOAD" = 1 ]; then
    echo "Uploaded build $BUILD_NUMBER ($VERSION). It shows in App Store Connect → TestFlight after processing."
else
    echo "App Store Connect build: $EXPORT/TerminatorRemote.ipa"
fi
