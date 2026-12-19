#!/usr/bin/env bash
# Bump all component versions, push master and dispatch the Release workflow.
# The workflow runs checks before publication and releases Terminator, the
# iPhone app and the phone relay.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."

if [ "${1-}" = "-h" ] || [ "${1-}" = "--help" ]; then
    sed -n '2,4p' "$0" | sed 's/^# \{0,1\}//'
    exit 0
fi
if [ "$#" -ne 0 ]; then
    echo "usage: $0" >&2
    exit 2
fi

branch="$(git symbolic-ref --quiet --short HEAD || true)"
if [ "$branch" != "master" ]; then
    echo "Release must run from master." >&2
    exit 1
fi
if [ -n "$(git status --porcelain)" ]; then
    echo "Working tree is not clean. Commit or stash your changes first." >&2
    exit 1
fi
if ! command -v gh >/dev/null; then
    echo "The GitHub CLI (gh) is required." >&2
    exit 1
fi
gh auth status >/dev/null || {
    echo "Log in to GitHub first: gh auth login" >&2
    exit 1
}

git fetch --no-tags origin master
head="$(git rev-parse HEAD)"
remote="$(git rev-parse refs/remotes/origin/master)"
if [ "$head" != "$remote" ]; then
    echo "Local master is not at origin/master. Sync master first." >&2
    exit 1
fi

restore_versions() {
    git checkout -- Cargo.toml Cargo.lock ios/project.yml
}

output="$(sh scripts/bump-version.sh)"
printf '%s\n' "$output"
version="${output##* }"
if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Could not read the bumped version." >&2
    restore_versions
    exit 1
fi

if ! git add Cargo.toml Cargo.lock ios/project.yml ||
   ! git commit -m "Release v${version}"; then
    restore_versions
    exit 1
fi
if ! git push origin master; then
    echo "Release v${version} is committed locally, but push failed. Retry: git push origin master" >&2
    exit 1
fi
if ! gh workflow run release.yaml --ref master; then
    echo "Pushed v${version}, but workflow dispatch failed. Retry: gh workflow run release.yaml --ref master" >&2
    exit 1
fi
echo "Dispatched Release for v${version}."
