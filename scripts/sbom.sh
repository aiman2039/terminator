#!/usr/bin/env bash
# Generate and check CycloneDX 1.5 SBOMs for the workspace with cargo-cyclonedx.
# Writes the files to target/sbom (or the --output folder) and keeps crate
# folders clean. Install the tool once: cargo install cargo-cyclonedx --locked
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
exec cargo xtask sbom "$@"
