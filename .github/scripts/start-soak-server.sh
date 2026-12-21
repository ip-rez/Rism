#!/usr/bin/env bash
# Starts prism-testserver on 127.0.0.1:$PORT for the Android emulator soak (the emulator reaches
# the host loopback as 10.0.2.2) and writes the oracle (size + sha256) to $OUT/oracle.env.
#
# Usage: start-soak-server.sh <port> <outdir> [size=64M] [throttle=250K] [seed=7] [extra testserver args...]
#   e.g. ... 7 --hls   also serves /hls/master.m3u8 for the soak's stream phase.
set -euo pipefail
PORT="${1:-18080}"; OUT="${2:-/tmp/rism-soak}"
SIZE="${3:-64M}"; THROTTLE="${4:-250K}"; SEED="${5:-7}"
shift "$(( $# < 5 ? $# : 5 ))"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="$ROOT/target/release/prism-testserver"
[ -x "$BIN" ] || { echo "missing $BIN (build with: cargo build --release -p prism-testserver)" >&2; exit 2; }
mkdir -p "$OUT"

# The oracle is in the server's startup banner, not in an HTTP endpoint (GET / is the file itself):
#   prism-testserver listening on http://127.0.0.1:18080
#     file:   http://127.0.0.1:18080/file/test.bin  (67108864 bytes, seed 7)
#     sha256: <64 hex>
"$BIN" --port "$PORT" --bind 127.0.0.1 --size "$SIZE" --throttle "$THROTTLE" --seed "$SEED" "$@" > "$OUT/server.log" 2>&1 &
PID=$!
echo "$PID" > "$OUT/server.pid"

for _ in $(seq 1 40); do
  if grep -q '^  sha256: ' "$OUT/server.log" 2>/dev/null; then
    SHA=$(awk '/^  sha256: /{print $2}' "$OUT/server.log" | tr -d '\r')
    BYTES=$(grep -oE '\([0-9]+ bytes' "$OUT/server.log" | head -n 1 | tr -d '(' | awk '{print $1}')
    if [ -n "$SHA" ] && [ -n "$BYTES" ]; then
      printf 'EXPECTED_SHA=%s\nSERVER_SIZE=%s\n' "$SHA" "$BYTES" > "$OUT/oracle.env"
      # Reachable check (it serves the file head).
      curl -sf -r 0-3 "http://127.0.0.1:$PORT/file/soak.bin" -o /dev/null || { echo "[soak-server] not reachable" >&2; exit 4; }
      # With --hls the stream fixture must be there too; say so now, not 10 minutes later in the soak.
      for a in "$@"; do
        [ "$a" = "--hls" ] || continue
        curl -sf "http://127.0.0.1:$PORT/hls/master.m3u8" -o /dev/null || { echo "[soak-server] --hls given but /hls/master.m3u8 is not served" >&2; exit 5; }
        echo "[soak-server] HLS fixture served at /hls/master.m3u8"
      done
      echo "[soak-server] pid=$PID port=$PORT size=$BYTES sha256=$SHA"
      exit 0
    fi
  fi
  sleep 0.5
done
echo "[soak-server] did not become ready; log:" >&2
cat "$OUT/server.log" >&2
exit 3
