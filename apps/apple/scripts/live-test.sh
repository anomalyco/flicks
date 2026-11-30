#!/bin/sh
# Runs FlicksKit's tests against a real `flicks serve`: a temporary HOME serving one folder, an
# admin pairing window, and the Swift client pairing, fetching items, artwork, a file range, an HLS
# grant and playlist, writing progress and editing an item through the Rust server.
#
#   apps/apple/scripts/live-test.sh <media folder> [flicks binary]
#
# The binary defaults to target/debug/flicks (cargo build -p flicks-server). Port 7686 must be free.
set -eu
media=${1:?usage: live-test.sh <media folder> [flicks binary]}
apple=$(cd "$(dirname "$0")/.." && pwd)
bin=${2:-$apple/../../target/debug/flicks}
home=$(mktemp -d)
HOME=$home "$bin" serve --name "Flicks Test" >"$home/serve.log" 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null; wait $pid 2>/dev/null; rm -rf "$home"' EXIT INT TERM
sleep 2
HOME=$home "$bin" folder add "$media"
# Let the first scan catalog the folder.
sleep 8
link=$(HOME=$home "$bin" pair --user test --admin --addr 127.0.0.1:7686 | grep -o "flicks://pair?[^' ]*" | head -1)
cd "$apple/FlicksKit"
FLICKS_PAIR_LINK=$link swift test
