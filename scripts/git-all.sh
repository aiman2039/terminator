#!/bin/bash
set -euo pipefail
set -x
./scripts/bump-version.sh && \
  git add . && \
  git commit -m "Bump" && \
  git push && \
  ./scripts/release-all.sh

