#!/usr/bin/env python3
"""Fill the package-manager templates in packaging/ from SHA256SUMS.txt.

Mirrors `cargo xtask package-manifests` for release jobs that do not build
Rust. Writes local files only. Exit 1 on a missing checksum or placeholder.
"""
import argparse
import pathlib
import re
import sys

PACKAGE = "terminator-workspace"
REPO = "aiman2039/terminator"
HOMEPAGE = f"https://github.com/{REPO}"
WINGET_ID = "aiman2039.Terminator"
WINGET_PARTS = WINGET_ID.split(".", 1)
WINGET_DIR = (
    f"winget/manifests/{WINGET_PARTS[0][0].lower()}/"
    f"{WINGET_PARTS[0]}/{WINGET_PARTS[1]}"
)
TEMPLATES = [
    ("homebrew/terminator-workspace.rb.in", "terminator-workspace.rb", False),
    ("homebrew/terminator-workspace-linux.rb.in", "terminator-workspace-linux.rb", False),
    ("aur/PKGBUILD.in", "PKGBUILD", False),
    ("aur/.SRCINFO.in", ".SRCINFO", False),
    ("winget/aiman2039.Terminator.version.yaml.in",
     WINGET_DIR + "/{version}/" + WINGET_ID + ".yaml", True),
    ("winget/aiman2039.Terminator.installer.yaml.in",
     WINGET_DIR + "/{version}/" + WINGET_ID + ".installer.yaml", True),
    ("winget/aiman2039.Terminator.locale.en-US.yaml.in",
     WINGET_DIR + "/{version}/" + WINGET_ID + ".locale.en-US.yaml", True),
    ("scoop/terminator-workspace.json.in", "scoop/terminator-workspace.json", True),
    ("chocolatey/terminator-workspace.nuspec.in",
     "chocolatey/terminator-workspace.nuspec", True),
    ("chocolatey/tools/chocolateyinstall.ps1.in",
     "chocolatey/tools/chocolateyinstall.ps1", True),
    ("chocolatey/tools/chocolateyuninstall.ps1.in",
     "chocolatey/tools/chocolateyuninstall.ps1", True),
    ("apt/terminator-workspace.list.in", "apt/terminator-workspace.list", False),
    ("apt/terminator-workspace-portable.list.in",
     "apt/terminator-workspace-portable.list", False),
    ("rpm/terminator-workspace.repo.in", "rpm/terminator-workspace.repo", False),
    ("rpm/terminator-workspace-portable.repo.in",
     "rpm/terminator-workspace-portable.repo", False),
    ("snap/snapcraft.yaml.in", "snap/snapcraft.yaml", False),
]


def assets(version):
    return [
        ("MACOS", f"terminator-v{version}-macos.dmg", False),
        ("LINUX_X86_64", f"terminator-v{version}-x86_64-unknown-linux-gnu.tar.gz", False),
        ("LINUX_AARCH64", f"terminator-v{version}-aarch64-unknown-linux-gnu.tar.gz", False),
        ("WINDOWS_SETUP", f"terminator-v{version}-x86_64-pc-windows-msvc-setup.exe", True),
        ("WINDOWS_ZIP", f"terminator-v{version}-x86_64-pc-windows-msvc.zip", True),
        ("LINUX_X86_64_PORTABLE", f"terminator-v{version}-x86_64-unknown-linux-gnu-portable.tar.gz", False),
        ("LINUX_AARCH64_PORTABLE", f"terminator-v{version}-aarch64-unknown-linux-gnu-portable.tar.gz", False),
    ]


def checksums(path):
    sums = {}
    for line in pathlib.Path(path).read_text().splitlines():
        parts = line.split()
        if len(parts) == 2 and re.fullmatch(r"[0-9a-fA-F]{64}", parts[0]):
            name = parts[1].lstrip("*").removeprefix("./")
            sums[name] = parts[0].lower()
    return sums


def values(version, sums, repo_url):
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise SystemExit(f"Version must be a stable MAJOR.MINOR.PATCH: {version}")
    assets_list = assets(version)
    windows_present = any(
        (asset in sums) for _, asset, windows in assets_list if windows
    )
    result = {
        "PACKAGE": PACKAGE,
        "VERSION": version,
        "WINGET_ID": WINGET_ID,
        "HOMEPAGE": HOMEPAGE,
        "REPO_URL": repo_url.rstrip("/"),
    }
    for key, asset, windows in assets_list:
        if windows and not windows_present:
            continue
        if asset not in sums:
            raise SystemExit(f"SHA256SUMS lacks {asset}")
        result[f"{key}_URL"] = f"{HOMEPAGE}/releases/download/v{version}/{asset}"
        result[f"{key}_SHA256"] = sums[asset]
    return result, windows_present


def fill(text, values_map):
    for key, value in values_map.items():
        text = text.replace(f"@{key}@", value)
    left = re.search(r"@[A-Z0-9_]+@", text)
    if left:
        raise SystemExit(f"Template placeholder {left.group(0)} has no value")
    return text


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--version", required=True)
    parser.add_argument("--sums", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--repo-url",
                        default=f"https://{REPO.split('/')[0]}.github.io/{REPO.split('/')[1]}")
    args = parser.parse_args()
    root = pathlib.Path(__file__).resolve().parent.parent
    values_map, windows = values(args.version, checksums(args.sums), args.repo_url)
    output = pathlib.Path(args.output)
    output.mkdir(parents=True, exist_ok=True)
    for source, target, needs_windows in TEMPLATES:
        if needs_windows and not windows:
            continue
        text = fill((root / "packaging" / source).read_text(), values_map)
        if not text.strip():
            raise SystemExit(f"Empty template {source}")
        dest = output / target.format(version=args.version)
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(text)
        print(dest)


if __name__ == "__main__":
    main()
