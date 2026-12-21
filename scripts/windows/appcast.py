"""Sign the final Windows installer with Sparkle's established signing tool."""
import argparse
import base64
import os
from pathlib import Path
import re
import subprocess
import xml.etree.ElementTree as ET

SPARKLE = "http://www.andymatuschak.org/xml-namespaces/sparkle"


def appcast(installer, tag, repo, signature):
    if not re.fullmatch(r"v\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?", tag):
        raise ValueError("Invalid release tag")
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo):
        raise ValueError("Invalid release repository")
    attributes = ET.fromstring(f'<enclosure xmlns:sparkle="{SPARKLE}" {signature}/>').attrib
    signed = attributes.get(f"{{{SPARKLE}}}edSignature", "")
    if not signed or int(attributes.get("length", "0")) != installer.stat().st_size:
        raise ValueError("The signer did not return a signature for the final installer")
    if len(base64.b64decode(signed, validate=True)) != 64:
        raise ValueError("The signer did not return a 64-byte Ed25519 signature")
    ET.register_namespace("sparkle", SPARKLE)
    root = ET.Element("rss", version="2.0")
    channel = ET.SubElement(root, "channel")
    ET.SubElement(channel, "title").text = "Terminator for Windows"
    item = ET.SubElement(channel, "item")
    ET.SubElement(item, "title").text = f"Terminator {tag}"
    ET.SubElement(item, "link").text = f"https://github.com/{repo}/releases/tag/{tag}"
    ET.SubElement(item, "enclosure", {
        "url": f"https://github.com/{repo}/releases/download/{tag}/{installer.name}",
        "length": str(installer.stat().st_size),
        "type": "application/octet-stream",
        f"{{{SPARKLE}}}version": tag.removeprefix("v"),
        f"{{{SPARKLE}}}shortVersionString": tag.removeprefix("v"),
        f"{{{SPARKLE}}}os": "windows-x64",
        f"{{{SPARKLE}}}edSignature": signed,
        f"{{{SPARKLE}}}installerArguments": "/SILENT /SP- /NOICONS /NORESTART /RELAUNCH=1",
    })
    return ET.ElementTree(root)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--installer", required=True, type=Path)
    parser.add_argument("--sign-tool", required=True, type=Path)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--repo", required=True)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    key = os.environ["SPARKLE_PRIVATE_ED_KEY"].strip()
    if not key:
        raise ValueError("SPARKLE_PRIVATE_ED_KEY is required")
    # Private material is passed on stdin only, never in argv or a file.
    result = subprocess.run(
        [str(args.sign_tool), "--ed-key-file", "-", str(args.installer)],
        input=key, text=True, capture_output=True, check=True,
    )
    tree = appcast(args.installer, args.tag, args.repo, result.stdout.strip())
    ET.indent(tree)
    tree.write(args.output, encoding="utf-8", xml_declaration=True)


if __name__ == "__main__":
    main()
