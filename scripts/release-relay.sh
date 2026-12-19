#!/usr/bin/env bash
# Test and deploy the Cloudflare phone relay (relay/).
#
# Needs Node.js and Cloudflare access. Log in once with `cd relay && npx wrangler
# login`, or set CLOUDFLARE_API_TOKEN and CLOUDFLARE_ACCOUNT_ID. Set the APNs
# secrets once; see relay/README.md.
#
#   scripts/release-relay.sh                # install, test, typecheck, deploy
#   scripts/release-relay.sh --skip-checks  # deploy without tests
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."

SKIP_CHECKS=0
while [ $# -gt 0 ]; do
    case "$1" in
        --skip-checks) SKIP_CHECKS=1 ;;
        -h|--help)
            sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "usage: $0 [--skip-checks]" >&2
            exit 2
            ;;
    esac
    shift
done

command -v npm >/dev/null || {
    echo "Node.js and npm are required." >&2
    exit 1
}

cd relay
# Always install the exact lockfile dependencies; an old node_modules may be
# stale or modified.
npm ci
if [ "$SKIP_CHECKS" = 0 ]; then
    npm test
    npm run typecheck
fi
npm run deploy
