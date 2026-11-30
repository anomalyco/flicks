#!/bin/sh
# Builds the web app into a folder for `flicks serve --web <folder>` (default target/web); the
# folder is plain static files and works from any web server too. Needs Bun (https://bun.sh).
set -eu
cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
out=${1:-target/web}
case $out in /*) ;; *) out="$root/$out" ;; esac
bun install --frozen-lockfile
bunx tsc --noEmit
bunx vite build --outDir "$out" --emptyOutDir --logLevel warn
echo "Built $out ($(du -sk "$out" | cut -f1) KiB)"
