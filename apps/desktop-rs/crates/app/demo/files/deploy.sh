#!/usr/bin/env bash
# Builds the back office and restarts the API.
set -euo pipefail

APP_DIR="${HOME}/projects/shop"
KEEP=5

cd "$APP_DIR"
git pull --ff-only

if [[ -f package.json ]]; then
  npm ci && npm run build
fi

for old in $(ls -1t releases | tail -n +$((KEEP + 1))); do
  rm -rf "releases/$old"
done

systemctl --user restart shop-api.service
echo "deployed $(git rev-parse --short HEAD) at $(date -Is)"
