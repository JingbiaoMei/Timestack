#!/usr/bin/env bash
# Puts the showcase page (site/) and the web app (scripts/build_web.sh, run first) together into
# site/dist/, with the app in app/. That folder is what https://timestack-app.github.io/ serves.
#
#   scripts/build_site.sh [--serve [PORT]]      (default port: 8080)
set -euo pipefail
cd "$(dirname "$0")/.."

[ -f web/dist/engine.wasm ] || { echo "Build the web app first: scripts/build_web.sh" >&2; exit 1; }
dist=site/dist
rm -rf "$dist"
mkdir -p "$dist"
cp -r site/index.html site/site.css site/site.js site/icon.svg site/fonts site/media "$dist/"
cp -r web/dist "$dist/app"
touch "$dist/.nojekyll"
du -sh "$dist" | cut -f1 | sed "s|^|$dist: |"

if [ "${1:-}" = --serve ]; then
  echo "http://localhost:${2:-8080}"
  exec python3 -m http.server "${2:-8080}" --bind 127.0.0.1 --directory "$dist"
fi
