#!/usr/bin/env bash
# Dump the exact CDP protocol spoken by the local Chrome into crates/sable-cdp/protocol/protocol.json.
# Usage: scripts/update-protocol.sh [path-to-chrome]
set -euo pipefail
CHROME="${1:-${SABLE_CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}}"
PORT=9339
PROFILE="$(mktemp -d)"
"$CHROME" --headless=new --remote-debugging-port=$PORT --user-data-dir="$PROFILE" --no-first-run about:blank >/dev/null 2>&1 &
PID=$!
trap 'kill $PID 2>/dev/null || true; rm -rf "$PROFILE"' EXIT
for _ in $(seq 1 50); do
  curl -sf "http://127.0.0.1:$PORT/json/version" >/dev/null && break
  sleep 0.1
done
OUT="$(dirname "$0")/../crates/sable-cdp/protocol"
mkdir -p "$OUT"
curl -sf "http://127.0.0.1:$PORT/json/protocol" > "$OUT/protocol.json"
curl -sf "http://127.0.0.1:$PORT/json/version" > "$OUT/version.json"
echo "wrote $OUT/protocol.json ($(wc -c < "$OUT/protocol.json") bytes)"
cat "$OUT/version.json"
