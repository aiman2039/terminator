#!/usr/bin/env python3
"""Fetch or create App Store distribution provisioning profiles.

Registers a missing bundle id (iOS, no capabilities) first; enable any
capability it needs in the Apple Developer portal afterwards.

Uses an App Store Connect API key (ES256 JWT) and the Apple Distribution
certificate already imported in the keychain. Writes each profile under
~/Library/MobileDevice/Provisioning Profiles and prints a JSON map of
bundle id -> {"uuid", "name"} for manual signing.
"""
import argparse
import base64
import json
import pathlib
import subprocess
import sys
import time
import urllib.parse
import urllib.request

API = "https://api.appstoreconnect.apple.com"


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def der_ecdsa_to_raw(der: bytes) -> bytes:
    if der[0] != 0x30:
        raise ValueError("bad DER signature")
    index = 2
    if der[1] & 0x80:
        index += der[1] & 0x7F

    def read_int() -> int:
        nonlocal index
        if der[index] != 0x02:
            raise ValueError("bad DER integer")
        length = der[index + 1]
        index += 2
        value = der[index : index + length]
        index += length
        return int.from_bytes(value, "big")

    r = read_int().to_bytes(32, "big")
    s = read_int().to_bytes(32, "big")
    return r + s


def make_token(key_file: str, key_id: str, issuer_id: str) -> str:
    now = int(time.time())
    header = b64url(json.dumps({"alg": "ES256", "kid": key_id, "typ": "JWT"}, separators=(",", ":")).encode())
    payload = b64url(
        json.dumps(
            {"iss": issuer_id, "iat": now, "exp": now + 900, "aud": "appstoreconnect-v1"},
            separators=(",", ":"),
        ).encode()
    )
    signing_input = f"{header}.{payload}".encode()
    der = subprocess.run(
        ["openssl", "dgst", "-sha256", "-sign", key_file],
        input=signing_input,
        check=True,
        capture_output=True,
    ).stdout
    return f"{header}.{payload}.{b64url(der_ecdsa_to_raw(der))}"


def request(token: str, method: str, path: str, body=None):
    url = path if path.startswith("https://") else f"{API}{path}"
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Authorization", f"Bearer {token}")
    req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=30) as response:
            return json.loads(response.read().decode())
    except urllib.error.HTTPError as error:
        detail = error.read().decode(errors="replace")
        raise SystemExit(f"App Store Connect {method} {path} failed: {error.code} {detail}") from error


def get_all(token: str, path: str) -> list:
    items = []
    page = path
    while page:
        payload = request(token, "GET", page)
        items.extend(payload.get("data", []))
        page = payload.get("links", {}).get("next")
    return items


def bundle_resource_id(token: str, bundle: str) -> str:
    """The resource id of `bundle`, registering it when missing. The filter
    can also match other identifiers, so only an exact match counts."""
    found = get_all(token, f"/v1/bundleIds?filter[identifier]={urllib.parse.quote(bundle)}&limit=200")
    for candidate in found:
        if candidate.get("attributes", {}).get("identifier") == bundle:
            return candidate["id"]
    # Names allow letters, digits and spaces only.
    name = " ".join(part.capitalize() for part in bundle.split(".")[2:] if part.isalnum()) or "Terminator Remote"
    created = request(
        token,
        "POST",
        "/v1/bundleIds",
        {"data": {"type": "bundleIds", "attributes": {"identifier": bundle, "name": name, "platform": "IOS"}}},
    )
    print(f"registered bundle id {bundle} (no capabilities enabled)", file=sys.stderr)
    return created["data"]["id"]


def normalize_serial(serial: str) -> str:
    return serial.strip().lstrip("0").upper()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--bundle", action="append", required=True)
    parser.add_argument("--key-file", required=True)
    parser.add_argument("--key-id", required=True)
    parser.add_argument("--issuer-id", required=True)
    parser.add_argument("--cert-serial", required=True)
    parser.add_argument("--profiles-dir", required=True)
    args = parser.parse_args()

    token = make_token(args.key_file, args.key_id, args.issuer_id)
    wanted_serial = normalize_serial(args.cert_serial)

    cert_id = None
    certs = request(token, "GET", "/v1/certificates?limit=200&fields[certificates]=serialNumber")
    for cert in certs.get("data", []):
        attrs = cert["attributes"]
        if normalize_serial(str(attrs.get("serialNumber", ""))) == wanted_serial:
            cert_id = cert["id"]
            break
    if not cert_id:
        raise SystemExit("no App Store distribution certificate matches the imported identity")

    profiles_dir = pathlib.Path(args.profiles_dir)
    profiles_dir.mkdir(parents=True, exist_ok=True)
    result = {}
    for bundle in args.bundle:
        query = urllib.parse.urlencode(
            {
                "filter[profileType]": "IOS_APP_STORE",
                "include": "bundleId,certificates",
                "limit": 200,
            }
        )
        bundle_id = bundle_resource_id(token, bundle)

        profiles = get_all(token, f"/v1/profiles?{query}")
        profile = None
        for candidate in profiles:
            relationships = candidate.get("relationships", {})
            linked_bundle = relationships.get("bundleId", {}).get("data", {}).get("id")
            if linked_bundle != bundle_id:
                continue
            cert_ids = [c.get("id") for c in relationships.get("certificates", {}).get("data", [])]
            if cert_id in cert_ids:
                profile = candidate
                break
        if profile is None:
            name = f"Terminator Remote App Store {bundle.split('.')[-1]} {wanted_serial[-8:]}"
            created = request(
                token,
                "POST",
                "/v1/profiles",
                {
                    "data": {
                        "type": "profiles",
                        "attributes": {"name": name, "profileType": "IOS_APP_STORE"},
                        "relationships": {
                            "bundleId": {"data": {"type": "bundleIds", "id": bundle_id}},
                            "certificates": {"data": [{"type": "certificates", "id": cert_id}]},
                        },
                    }
                },
            )
            profile = created["data"]

        attrs = profile["attributes"]
        if "profileContent" not in attrs:
            profile = request(token, "GET", f"/v1/profiles/{profile['id']}")["data"]
            attrs = profile["attributes"]
        content = base64.b64decode(attrs["profileContent"])
        uuid = attrs["uuid"]
        target = profiles_dir / f"{uuid}.mobileprovision"
        target.write_bytes(content)
        result[bundle] = {"uuid": uuid, "name": attrs["name"], "path": str(target)}

    print(json.dumps(result))
    return 0


if __name__ == "__main__":
    sys.exit(main())
