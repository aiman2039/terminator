#!/usr/bin/env python3
"""Re-apply the app entitlements to an exported IPA after manual export signing.

`xcodebuild -exportArchive` with an unsigned archive (used by the CI manual
signing path) signs with the provisioning profiles but drops the project's
`CODE_SIGN_ENTITLEMENTS` (notably `aps-environment`). This merges the profile
entitlements with the .entitlements files and re-signs the app and each
app extension inside the IPA (`--extension NAME.appex=PATH`; an empty PATH
keeps the profile entitlements only).
"""
import argparse
import pathlib
import plistlib
import shutil
import subprocess
import sys
import tempfile
import zipfile
from typing import Optional


def profile_entitlements(path: pathlib.Path) -> dict:
    if not path.is_file():
        raise SystemExit(f"missing embedded profile: {path}")
    result = subprocess.run(
        ["security", "cms", "-D", "-i", str(path)],
        check=True,
        capture_output=True,
    )
    data = plistlib.loads(result.stdout)
    return data.get("Entitlements", {})


def resolve(value, team_id: str, app_bundle: str):
    if isinstance(value, str):
        return (
            value.replace("$(AppIdentifierPrefix)", team_id + ".")
            .replace("$(APP_BUNDLE_ID)", app_bundle)
            .replace("${APP_BUNDLE_ID}", app_bundle)
        )
    if isinstance(value, list):
        return [resolve(item, team_id, app_bundle) for item in value]
    if isinstance(value, dict):
        return {key: resolve(item, team_id, app_bundle) for key, item in value.items()}
    return value


def merged_entitlements(
    profile_path: pathlib.Path,
    template_path: Optional[pathlib.Path],
    team_id: str,
    app_bundle: str,
) -> dict:
    profile = profile_entitlements(profile_path)
    template = (
        resolve(plistlib.loads(template_path.read_bytes()), team_id, app_bundle)
        if template_path is not None
        else {}
    )
    merged = dict(profile)
    merged.update(template)
    if "aps-environment" in template:
        if "aps-environment" not in profile:
            raise SystemExit(
                "The App Store provisioning profile has no aps-environment. "
                "Enable Push Notifications for the App ID and regenerate the profile."
            )
        merged["aps-environment"] = profile["aps-environment"]
    return merged


def sign(path: pathlib.Path, entitlements: pathlib.Path, identity: str) -> None:
    subprocess.run(
        [
            "codesign",
            "--force",
            "--sign",
            identity,
            "--entitlements",
            str(entitlements),
            "--timestamp",
            "--generate-entitlement-der",
            str(path),
        ],
        check=True,
    )


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--ipa", required=True, type=pathlib.Path)
    parser.add_argument("--app-entitlements", required=True, type=pathlib.Path)
    parser.add_argument(
        "--extension",
        action="append",
        required=True,
        help="NAME.appex=ENTITLEMENTS; repeat for every app extension",
    )
    parser.add_argument("--team-id", required=True)
    parser.add_argument("--app-bundle", required=True)
    parser.add_argument("--identity", required=True)
    args = parser.parse_args()

    if not args.ipa.is_file():
        raise SystemExit(f"missing IPA: {args.ipa}")
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        with zipfile.ZipFile(args.ipa) as bundle:
            bundle.extractall(work)
        payload = work / "Payload"
        apps = list(payload.glob("*.app"))
        if len(apps) != 1:
            raise SystemExit(f"expected one app in {args.ipa}, found {len(apps)}")
        app = apps[0]
        wanted = {}
        for spec in args.extension:
            name, _, path = spec.partition("=")
            wanted[name] = pathlib.Path(path) if path else None
        found = {path.name: path for path in (app / "PlugIns").glob("*.appex")}
        if set(found) != set(wanted):
            raise SystemExit(
                f"app extensions in {app} are {sorted(found)}, expected {sorted(wanted)}"
            )

        app_entitlements = merged_entitlements(
            app / "embedded.mobileprovision",
            args.app_entitlements,
            args.team_id,
            args.app_bundle,
        )
        app_plist = work / "app-entitlements.plist"
        app_plist.write_bytes(plistlib.dumps(app_entitlements))

        for name, template in sorted(wanted.items()):
            extension = found[name]
            ext_plist = work / f"{extension.stem}-entitlements.plist"
            ext_plist.write_bytes(
                plistlib.dumps(
                    merged_entitlements(
                        extension / "embedded.mobileprovision",
                        template,
                        args.team_id,
                        args.app_bundle,
                    )
                )
            )
            sign(extension, ext_plist, args.identity)
        sign(app, app_plist, args.identity)

        temp_ipa = work / "signed.ipa"
        with zipfile.ZipFile(temp_ipa, "w", compression=zipfile.ZIP_DEFLATED) as bundle:
            for path in sorted(payload.rglob("*")):
                arcname = str(path.relative_to(work))
                if path.is_dir():
                    continue
                info = zipfile.ZipInfo(arcname)
                info.external_attr = path.stat().st_mode << 16
                info.compress_type = zipfile.ZIP_DEFLATED
                bundle.writestr(info, path.read_bytes())
        shutil.move(str(temp_ipa), args.ipa)
    return 0


if __name__ == "__main__":
    sys.exit(main())
