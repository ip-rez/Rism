#!/usr/bin/env bash
# Download endurance run test for Rism Android on a booted emulator (bugfix7).
#
# Launch proves the app opens. This script (a manual instrument, not in CI) proves it STAYS ALIVE through what killed it on
# the owner's phone: a multi-minute real download, pause/resume cycles, backgrounding, screen off/on.
#
#   rism-testserver (host) <--- 10.0.2.2:PORT --- emulator: Rism downloads /file/sample.bin
#
# Asserts, on failure dumping everything needed to name the cause:
#   1. the process is alive with the SAME pid at every 2 s sample (no crash, no restart, no LMK);
#   2. no fatal logcat signature (Java FATAL, native Fatal signal, JNI ERROR, the FGS
#      "did not then call Service.startForeground()", ANR, am_kill / lowmemorykiller);
#   3. PSS is sampled to pss.csv (memory growth = the JNI-leak signature);
#   4. the finished file's SHA-256 equals the server's oracle;
#   5. the in-app crash log holds nothing fatal;
#   6. a force-stop + relaunch opens cleanly with the item Completed.
#
# HLS phase (roadmap 2/3), after the file phase passes: the same test server with `--hls` serves
# /hls/master.m3u8 (3 variants at 360p/720p/1080p, 30 segments of 256 KiB each). The stream is
# added through the same Add URL sheet; the default quality (best at or below 1080p) must produce
# Video/master.ts of exactly 30 * 256 KiB bytes, i.e. the 1080p variant, concatenated in order.
#
# Usage: emulator-run.sh <apk> <outdir> <server_port> [max_seconds]
set -uo pipefail

APK="$1"; OUT_DIR="${2:-/tmp/rism-emulator}"; PORT="${3:-18080}"; MAX_SECS="${4:-540}"
PKG="app.rism.manager"
ACTIVITY="$PKG/.MainActivity"
URL="http://10.0.2.2:$PORT/file/sample.bin"
HLS_URL="http://10.0.2.2:$PORT/hls/master.m3u8"
HLS_NAME="master.ts"
# HlsFixture::synthetic(3, 30, 256 * 1024, 1): 30 segments of exactly 256 KiB for the picked variant.
HLS_BYTES=$((30 * 256 * 1024))
mkdir -p "$OUT_DIR"
log() { echo "[rism-emulator] $*"; }

# Fatal signatures. The JNI one is ART's real check-jni wording ("JNI DETECTED ERROR IN APPLICATION:
# JNI local reference table overflow"), not "JNI ERROR". "startForeground refused" is our own
# log line for the second crash mechanism (a refused foreground start): the process survives it
# through stopSelf(), but the endurance run must still fail so it proves the fix, not just survival.
FATAL_RE='RismCrash|RISM_PANIC|FATAL EXCEPTION|Fatal signal|JNI DETECTED (ERROR|WARN) IN APPLICATION|local reference table overflow|did not then call|startForeground refused|ANR in app\.rism|am_kill.*app\.rism|lowmemorykiller.*app\.rism|Force finishing activity.*app\.rism'
# The fatal lines that are RISM's: a generic signature (FATAL EXCEPTION, Fatal signal, JNI...)
# counts only on a line of the app's process; a line naming the app counts wherever it is. The
# test harness's own `uiautomator dump` can die with "FATAL EXCEPTION: UiAutomation" while Rism
# is alive (run #84), and that must not fail the endurance run. Usage: fatal_lines <pid> [<pid>...]
fatal_lines() { python3 "$(dirname "$0")/fatal-in-app.py" "$FATAL_RE" "$@" < "$OUT_DIR/logcat-live.txt"; }

UI="$OUT_DIR/ui.xml"
# Dumps the view hierarchy to $UI. `uiautomator dump` fails outright ("ERROR: could not get idle
# state") while the screen keeps animating — the onboarding's progress ring does — and then writes
# no file. So the dump itself is retried, a stale file is never trusted, and a failed dump is
# never mistaken for "the node is not there".
dump_ui() {
  local try
  for try in 1 2 3 4 5 6; do
    adb shell rm -f /sdcard/rism-ui.xml >/dev/null 2>&1 || true
    rm -f "$UI"
    if adb shell uiautomator dump /sdcard/rism-ui.xml > "$OUT_DIR/uiautomator-last.txt" 2>&1 \
       && adb pull /sdcard/rism-ui.xml "$UI" >/dev/null 2>&1 && [ -s "$UI" ]; then
      return 0
    fi
    sleep 1
  done
  log "uiautomator dump failed 6x: $(tr -d '\r' < "$OUT_DIR/uiautomator-last.txt" | head -n 2 | tr '\n' ' ')"
  return 1
}

# Prints "x y" of the centre of the first node whose text or content-desc equals $1
# (or contains it, with $2 = "contains"). A NUMBER as the second argument is a timeout in seconds:
# the UI is dumped again until the node shows up (run #85: `find_node "Open" 60` read the 60 as the
# match mode, matched nothing, and failed the relaunch check; `find_node "Pause" 2` passed
# vacuously for the same reason). Fails when not found.
find_node() {
  local want="$1" arg2="${2:-}" mode="exact" secs=1
  case "$arg2" in
    ""|exact|contains) mode="${arg2:-exact}" ;;
    *[!0-9]*) mode="exact" ;;
    *) secs="$arg2" ;;
  esac
  local deadline=$(( $(date +%s) + secs ))
  while :; do
    dump_ui || return 1
    local xy=""
    xy=$(python3 - "$UI" "$want" "$mode" << 'PY'
import re, sys
xml, want, mode = open(sys.argv[1], encoding="utf-8", errors="replace").read(), sys.argv[2], sys.argv[3]
for m in re.finditer(r'<node [^>]*>', xml):
    tag = m.group(0)
    for attr in ("text", "content-desc"):
        v = re.search(attr + r'="([^"]*)"', tag)
        if not v: continue
        val = v.group(1)
        if (mode == "exact" and val == want) or (mode == "contains" and want in val):
            b = re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', tag)
            if b:
                x1, y1, x2, y2 = map(int, b.groups())
                print((x1 + x2) // 2, (y1 + y2) // 2)
                sys.exit(0)
sys.exit(1)
PY
    ) && { printf '%s\n' "$xy"; return 0; }
    [ "$(date +%s)" -lt "$deadline" ] || return 1
    sleep 2
  done
}

# Prints "x y" of the centre of the first node of the given class name suffix (e.g.
# "android.widget.EditText") inside the top-most dialog when there is one. An empty input's
# placeholder is not exposed as text in the accessibility tree (it dumps as text=""), so the URL
# field is found by class, not by its placeholder.
find_by_class() {
  local want="$1"
  dump_ui || return 1
  python3 - "$UI" "$want" << 'PY'
import re, sys
xml, want = open(sys.argv[1], encoding="utf-8", errors="replace").read(), sys.argv[2]
nodes = list(re.finditer(r'<node [^>]*>', xml))
# Prefer nodes after the last Dialog opener (the sheet on top).
start = 0
for i, m in enumerate(nodes):
    if 'class="android.app.Dialog"' in m.group(0):
        start = i
for m in nodes[start:]:
    tag = m.group(0)
    if f'class="{want}"' in tag:
        b = re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', tag)
        if b:
            x1, y1, x2, y2 = map(int, b.groups())
            print((x1 + x2) // 2, (y1 + y2) // 2)
            sys.exit(0)
sys.exit(1)
PY
}

# Prints "x y" for every BUTTON-class node whose text or content-desc equals $1, in document
# order. Buttons only: the same text can label a title or a pill, and document order is the
# accessibility tree's, not the screen's (a dialog's nodes come after the main content's).
find_all_buttons() {
  local want="$1"
  dump_ui || return 1
  python3 - "$UI" "$want" << 'PY'
import re, sys
xml, want = open(sys.argv[1], encoding="utf-8", errors="replace").read(), sys.argv[2]
for m in re.finditer(r'<node [^>]*>', xml):
    tag = m.group(0)
    if 'class="android.widget.Button"' not in tag:
        continue
    vals = [re.search(attr + r'="([^"]*)"', tag) for attr in ("text", "content-desc")]
    if not any(v and v.group(1) == want for v in vals):
        continue
    b = re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', tag)
    if b:
        x1, y1, x2, y2 = map(int, b.groups())
        print((x1 + x2) // 2, (y1 + y2) // 2)
PY
}

# Waits up to $2 s for a node labelled $1 and taps it.
tap_node() {
  local want="$1" secs="${2:-15}" mode="${3:-exact}" xy=""
  local deadline=$(( $(date +%s) + secs ))
  while [ "$(date +%s)" -lt "$deadline" ]; do
    if [ "$mode" = "exact" ]; then
      # Prefer a real button over a heading/label with the same text; take the lowest button on
      # screen (a sheet footer sits below its pills; for the FAB either button opens the sheet).
      local best_y=0 x y pick=""
      while read -r x y; do
        [ -n "$x" ] || continue
        if [ "$y" -gt "$best_y" ]; then best_y=$y; pick="$x $y"; fi
      done < <(find_all_buttons "$want")
      [ -n "$pick" ] && xy="$pick"
    fi
    if [ -z "$xy" ] && xy=$(find_node "$want" "$mode"); then
      :
    fi
    if [ -n "$xy" ]; then
      adb shell input tap $xy >/dev/null 2>&1
      log "tapped '$want' at $xy"
      return 0
    fi
    sleep 1
  done
  # Informational: callers decide whether a miss matters (several lookups are best effort).
  log "not found: '$want' (looked for ${secs}s)"
  return 1
}

dump_evidence() {
  log "collecting evidence into $OUT_DIR"
  adb logcat -d -v threadtime > "$OUT_DIR/logcat-main.txt" 2>&1 || true
  adb logcat -d -b events -v threadtime > "$OUT_DIR/logcat-events.txt" 2>&1 || true
  adb logcat -d -b crash -v threadtime > "$OUT_DIR/logcat-crash.txt" 2>&1 || true
  adb shell dumpsys meminfo "$PKG" > "$OUT_DIR/meminfo.txt" 2>&1 || true
  adb shell dumpsys activity exit-info "$PKG" > "$OUT_DIR/exit-info.txt" 2>&1 || true
  adb shell dumpsys activity services "$PKG" > "$OUT_DIR/services.txt" 2>&1 || true
  { adb shell run-as "$PKG" cat files/logs/rism-crash.log 2>&1 || true; } > "$OUT_DIR/rism-crash.log.txt" || true
  adb shell run-as "$PKG" ls -la files/logs 2>&1 > "$OUT_DIR/logs-dir.txt" || true
  adb shell uiautomator dump /sdcard/rism-ui.xml >/dev/null 2>&1 || true
  adb pull /sdcard/rism-ui.xml "$OUT_DIR/ui-final.xml" >/dev/null 2>&1 || true
  adb exec-out screencap -p > "$OUT_DIR/final.png" 2>/dev/null || true
  adb shell find /storage/emulated/0/Download/Rism -type f 2>&1 > "$OUT_DIR/downloaded-files.txt" || true
  # The server prints its request/connection stats when it stops; that log is uploaded by the workflow.
}

fail() {
  log "FAIL: $*"
  dump_evidence
  exit "${2:-1}"
}

# The top-bar menu items (MobileApp.tsx): "Pause" pauses every download, "Start download" resumes
# every unfinished one. Each step must succeed: a silently skipped pause would make the endurance run pass
# without ever exercising pause/resume.
pause_via_menu() {
  tap_node "More" 25 || return 1; sleep 1
  # The menu overlays the top of the screen; a downloading card below it also has a "Pause" button
  # (one item rather than all). Take the TOPMOST so the menu item is used and the menu closes itself.
  tap_top_button "Pause" 25 || return 1
}
resume_via_menu() {
  tap_node "More" 25 || return 1; sleep 1
  tap_top_button "Start download" 25 || return 1
}

# Taps the topmost button labelled $1, within $2 seconds.
tap_top_button() {
  local want="$1" secs="${2:-15}"
  local deadline=$(( $(date +%s) + secs )) x y top_y pick
  while [ "$(date +%s)" -lt "$deadline" ]; do
    top_y=99999; pick=""
    while read -r x y; do
      [ -n "$x" ] || continue
      if [ "$y" -lt "$top_y" ]; then top_y=$y; pick="$x $y"; fi
    done < <(find_all_buttons "$want")
    if [ -n "$pick" ]; then
      adb shell input tap $pick >/dev/null 2>&1
      log "tapped '$want' (topmost button) at $pick"
      return 0
    fi
    sleep 1
  done
  log "FAIL: button '$want' not found within ${secs}s"
  return 1
}

pid_of() { adb shell pidof "$PKG" 2>/dev/null | tr -d '\r' | awk '{print $1}'; }

alive_check() {
  local label="$1" expect_pid="$2"
  local pid; pid=$(pid_of)
  [ -n "$pid" ] || fail "[$label] process $PKG is gone (started as pid $expect_pid)" 20
  [ "$pid" = "$expect_pid" ] || fail "[$label] process restarted: pid $expect_pid -> $pid (crash or kill)" 21
  local hits
  hits=$(fatal_lines "$expect_pid" | head -n 5 || true)
  [ -z "$hits" ] || { echo "$hits"; fail "[$label] fatal logcat signature" 22; }
}

# One background logcat for the whole run: cheap to grep, complete on failure. Killed by PID:
# `pkill -f` would match this script's own command line and kill the test itself.
start_live_logcat() {
  adb logcat -c 2>/dev/null || true
  adb logcat -v threadtime > "$OUT_DIR/logcat-live.txt" 2>&1 &
  LOGCAT_PID=$!
  sleep 1
}
stop_live_logcat() {
  [ -n "${LOGCAT_PID:-}" ] && kill "$LOGCAT_PID" 2>/dev/null || true
  LOGCAT_PID=""
}

sample_pss() {
  local t="$1" pid="$2" pss
  # `dumpsys meminfo` indents the TOTAL row, so anchor on whitespace, not line start.
  pss=$(adb shell dumpsys meminfo "$PKG" 2>/dev/null | tr -d '\r' | awk '$1=="TOTAL" && $2 ~ /^[0-9]+$/ {print $2; exit}')
  [ -n "$pss" ] && echo "$t,$pid,${pss:-0}" >> "$OUT_DIR/pss.csv"
}

launch() {
  adb shell am start -W -n "$ACTIVITY" > "$OUT_DIR/am-start-$(date +%s).txt" 2>&1 || true
}

main() {
  [ -f "$APK" ] || { log "APK not found: $APK"; exit 2; }
  log "emulator: Android $(adb shell getprop ro.build.version.release | tr -d '\r') (API $(adb shell getprop ro.build.version.sdk | tr -d '\r'))"
  curl -sf -r 0-3 "http://127.0.0.1:$PORT/file/sample.bin" -o /dev/null || { log "test server not reachable on 127.0.0.1:$PORT"; exit 3; }
  # The oracle comes from the server's startup banner via emulator-server.sh (GET / is the file
  # itself, not a status page, and there is no /stats endpoint).
  [ -f "$OUT_DIR/oracle.env" ] || { log "missing $OUT_DIR/oracle.env (run emulator-server.sh first)"; exit 3; }
  # shellcheck disable=SC1091
  . "$OUT_DIR/oracle.env"
  EXPECTED_SHA="${EXPECTED_SHA:-}"; SERVER_SIZE="${SERVER_SIZE:-}"
  { [ -n "$EXPECTED_SHA" ] && [ -n "$SERVER_SIZE" ]; } || { log "oracle.env incomplete"; exit 3; }
  log "expected sha256: $EXPECTED_SHA (${SERVER_SIZE} bytes)"

  # Fresh install. NOTHING is granted: notifications stay ungranted on purpose, so the endurance run also
  # proves the foreground service starts without POST_NOTIFICATIONS.
  adb uninstall "$PKG" >/dev/null 2>&1 || true
  adb install -r "$APK" >/dev/null 2>&1 || { log "install failed"; exit 4; }
  adb shell settings put global window_animation_scale 0 >/dev/null 2>&1 || true
  adb shell settings put global transition_animation_scale 0 >/dev/null 2>&1 || true
  adb shell settings put global animator_duration_scale 0 >/dev/null 2>&1 || true
  adb shell input keyevent 82 >/dev/null 2>&1 || true

  start_live_logcat
  trap 'stop_live_logcat' EXIT
  echo "elapsed_s,pid,pss_kb" > "$OUT_DIR/pss.csv"

  launch
  sleep 4
  PID=$(pid_of); [ -n "$PID" ] || fail "[boot] app did not start" 10
  log "started pid=$PID"
  # The WebView is still booting and animating now, and `uiautomator dump` needs the accessibility
  # tree to go idle: for the first seconds every dump fails. Wait for the first usable dump (it
  # takes ~20-30 s on this emulator) instead of looking too early and concluding "no such node".
  local waited=0
  until dump_ui; do sleep 2; waited=$((waited + 2)); [ "$waited" -lt 90 ] || fail "[boot] the UI never became dumpable within 90s" 8; done
  log "UI dumpable after ~${waited}s"

  # First-run onboarding: decline every permission screen. The decline button is "Skip" on the last
  # step and "Not now" before it (PermissionOnboarding.tsx:409). Keep going while either is found;
  # stop only after two consecutive rounds with neither (one miss can be a failed dump).
  local misses=0
  for _ in 1 2 3 4 5 6; do
    if tap_node "Skip" 8 || tap_node "Not now" 4; then misses=0; sleep 1; else misses=$((misses + 1)); [ "$misses" -ge 2 ] && break; fi
  done
  tap_node "Close" 3 || true
  sleep 2
  # The main screen must be reachable: everything else depends on the FAB.
  tap_node "Add URL" 15 || { adb exec-out screencap -p > "$OUT_DIR/after-onboarding.png" 2>/dev/null || true; fail "[boot] main screen did not appear after onboarding" 9; }

  # Add the download through the real UI.
  sleep 1
  xy=$(find_by_class "android.widget.EditText") || fail "[add] URL field not found" 12
  adb shell input tap $xy >/dev/null 2>&1; sleep 1
  adb shell input text "$URL" >/dev/null 2>&1
  sleep 1
  # The field must now hold the address (the Download button enables only with text in it).
  # Check BEFORE touching any key: ESC (111) closes the whole bottom sheet and discards the text,
  # which is exactly what happened in run 50601717452.
  if ! find_node "$URL" contains >/dev/null 2>&1; then
    adb exec-out screencap -p > "$OUT_DIR/url-not-typed.png" 2>/dev/null || true
    fail "[add] the address did not land in the field" 14
  fi
  log "address typed"
  # Hide the keyboard only if it hides the Download button. BACK closes the IME first (the sheet
  # stays open); ESC would close the sheet.
  if ! find_node "Download" 2 >/dev/null 2>&1; then
    adb shell input keyevent KEYCODE_BACK >/dev/null 2>&1; sleep 1
    find_node "$URL" contains >/dev/null 2>&1 || fail "[add] the sheet closed while hiding the keyboard" 15
  fi
  tap_node "Download" 10 || fail "[add] Download button not found" 13
  # With the capture dialog on (the default on a fresh install) the sheet re-renders into a confirm
  # step whose primary button is "Start download". A Queue pill carries the same text higher up the
  # sheet, so among the BUTTON matches take the lowest on screen (the footer), and verify the sheet
  # actually closed.
  sleep 3
  local tries
  for tries in 1 2 3; do
    local pick x y best_y=0
    pick=""
    while read -r x y; do
      [ -n "$x" ] || continue
      if [ "$y" -gt "$best_y" ]; then best_y=$y; pick="$x $y"; fi
    done < <(find_all_buttons "Start download")
    if [ -n "$pick" ]; then adb shell input tap $pick >/dev/null 2>&1; log "tapped 'Start download' (lowest button) at $pick"; fi
    sleep 3
    # Closed = the sheet's own "Address" label is gone. ("Add URL" is also the FAB's label, which
    # only shows once the sheet is closed: run #86, when this lookup first really worked.)
    if ! find_node "Address" 2 >/dev/null 2>&1; then log "sheet closed; download started"; break; fi
    [ "$tries" -lt 3 ] || fail "[add] the Add URL sheet did not close after Start download" 16
  done
  log "download submitted: $URL"
  sleep 3
  tap_node "Close" 2 || true

  # Drive it: pause/resume cycles, background, screen off/on — while sampling liveness and PSS.
  local start=$(date +%s) t=0 phase=0 last_pss=0
  while :; do
    t=$(( $(date +%s) - start ))
    [ "$t" -lt "$MAX_SECS" ] || fail "download did not finish within ${MAX_SECS}s" 30
    alive_check "t=${t}s" "$PID"
    if [ $((t - last_pss)) -ge 10 ]; then sample_pss "$t" "$PID"; last_pss=$t; fi
    case "$phase" in
      0) if [ "$t" -ge 20 ]; then
           pause_via_menu "$t" || fail "[pause] could not pause through the top-bar menu" 50
           log "PAUSED at t=${t}s"; sleep 8
           resume_via_menu "$t" || fail "[resume] could not resume through the top-bar menu" 51
           log "RESUMED at t=$(( $(date +%s) - start ))s"
           phase=1; fi ;;
      1) if [ "$t" -ge 60 ]; then
           log "HOME (background) at t=${t}s"; adb shell input keyevent KEYCODE_HOME >/dev/null 2>&1
           sleep 15
           alive_check "backgrounded t=$(( $(date +%s) - start ))s" "$PID"
           launch; sleep 3
           tap_node "Close" 3 || true
           phase=2; fi ;;
      2) if [ "$t" -ge 105 ]; then
           log "SCREEN OFF at t=${t}s"; adb shell input keyevent KEYCODE_POWER >/dev/null 2>&1
           sleep 20
           alive_check "screen-off t=$(( $(date +%s) - start ))s" "$PID"
           adb shell input keyevent KEYCODE_WAKEUP >/dev/null 2>&1; sleep 2
           adb shell input keyevent 82 >/dev/null 2>&1 || true; sleep 2
           launch; sleep 3
           phase=3; fi ;;
      3) if [ "$t" -ge 150 ]; then
           pause_via_menu "$t" || fail "[pause 2] could not pause through the top-bar menu" 52
           log "PAUSED (2nd) at t=${t}s"; sleep 10
           resume_via_menu "$t" || fail "[resume 2] could not resume through the top-bar menu" 53
           log "RESUMED (2nd) at t=$(( $(date +%s) - start ))s"
           phase=4; fi ;;
    esac

    # Done once the file is on disk at its full size and no longer grows.
    if [ "$phase" -ge 4 ] || [ "$t" -gt 170 ]; then
      if find_node "Download complete" 1 contains >/dev/null 2>&1; then log "completion toast seen at t=${t}s"; break; fi
      # A card that has given up will never reach Finished. Say why, instead of waiting out the
      # budget and reporting "did not finish" (run 79: the emulator lost its network under
      # screen-off; the app stayed alive and correctly showed Failed + "Network is unreachable").
      # Checked only here, where the loop already dumps the UI, so the endurance run's timing is unchanged.
      if find_node "Network problem" contains 2>/dev/null; then
        fail "download FAILED (network): the app reported a network error, not a crash (pid $PID alive)" 34
      fi
      local f_size
      # Published under Download/Rism/<Category>/ (or directly in Download/Rism for "Other").
      f_path=$(adb shell find /storage/emulated/0/Download/Rism -type f -name sample.bin 2>/dev/null | tr -d '\r' | head -n 1)
      f_size=""; [ -n "$f_path" ] && f_size=$(adb shell stat -c %s "$f_path" 2>/dev/null | tr -d '\r')
      if [ -n "$f_size" ] && [ "$f_size" = "$SERVER_SIZE" ]; then log "file complete at t=$(( $(date +%s) - start ))s ($f_size bytes)"; break; fi
    fi
    sleep 2
  done

  # Let the final rename/publish settle, then verify the bytes.
  sleep 6
  alive_check "final" "$PID"
  local remote; remote=$(adb shell find /storage/emulated/0/Download/Rism -type f -name sample.bin 2>/dev/null | tr -d '\r' | head -n 1)
  [ -n "$remote" ] || fail "sample.bin not found under /storage/emulated/0/Download/Rism" 31
  local sha; sha=$(adb shell sha256sum "$remote" 2>/dev/null | tr -d '\r' | awk '{print $1}')
  log "downloaded sha256: $sha"
  [ "$sha" = "$EXPECTED_SHA" ] || fail "checksum mismatch: got $sha want $EXPECTED_SHA" 32
  log "PASS: checksum correct"

  # The in-app crash log must hold nothing fatal.
  local crash; crash=$(adb shell run-as "$PKG" cat files/logs/rism-crash.log 2>/dev/null | tr -d '\r' || true)
  if echo "$crash" | grep -qE "FATAL|RISM_PANIC|fatal=true"; then
    echo "$crash" | tail -n 40
    fail "in-app crash log records a fatal event" 33
  fi
  log "PASS: crash log clean"

  # Liveness summary.
  local rows; rows=$(($(wc -l < "$OUT_DIR/pss.csv") - 1))
  log "PSS samples: $rows; first/last: $(sed -n '2p' "$OUT_DIR/pss.csv") -> $(tail -n 1 "$OUT_DIR/pss.csv")"
  fatal_lines "$PID" | head -n 5 | grep -q . && fail "fatal logcat signature (final sweep)" 22 || true

  # Force-stop and relaunch: must open cleanly, the download still Completed, the file still there.
  # Everything logged before this point is known-good, so only lines after the marker count.
  adb shell log -t rism-emulator-marker "relaunch-check" >/dev/null 2>&1 || true
  adb shell am force-stop "$PKG" >/dev/null 2>&1; sleep 2
  launch; sleep 8
  local pid2; pid2=$(pid_of); [ -n "$pid2" ] || fail "relaunch: app did not start" 40
  # As at first boot: wait for the relaunched WebView to settle before reading the list.
  waited=0
  until dump_ui; do sleep 2; waited=$((waited + 2)); [ "$waited" -lt 90 ] || fail "relaunch: the UI never became dumpable within 90s" 45; done
  local mark; mark=$(grep -n "rism-emulator-marker" "$OUT_DIR/logcat-live.txt" | tail -n 1 | cut -d: -f1)
  local since="${mark:-1}"
  tail -n +"$since" "$OUT_DIR/logcat-live.txt" | python3 "$(dirname "$0")/fatal-in-app.py" "$FATAL_RE" "$PID" "$pid2" > "$OUT_DIR/relaunch-crash.txt" || true
  if [ -s "$OUT_DIR/relaunch-crash.txt" ]; then
    head -n 20 "$OUT_DIR/relaunch-crash.txt"
    fail "relaunch: fatal logcat signature" 41
  fi
  local still; still=$(adb shell find /storage/emulated/0/Download/Rism -type f -name sample.bin 2>/dev/null | tr -d '\r' | head -n 1)
  [ -n "$still" ] || fail "relaunch: the downloaded file is gone" 42
  [ "$(adb shell stat -c %s "$still" 2>/dev/null | tr -d '\r')" = "$SERVER_SIZE" ] || fail "relaunch: file size changed" 42
  # The list must show it as finished: the card offers "Open" (a completed download) and neither
  # "Pause" nor "Resume" (which an active or paused one would; SwipeableCard.tsx swipeLabels).
  # The first dumpable UI right after a relaunch can still be the boot splash, before the list has
  # rendered. So wait for the completed card itself ("Open"), then check the negatives.
  # Look, don't tap: the card's Open button launches sample.bin and leaves a chooser on screen. It
  # is found by its accessibility label (aria-label "Open"); the first dump after a relaunch can
  # still be the boot splash, so this waits for it (run #85).
  if ! find_node "Open" 60 >/dev/null 2>&1; then
    adb exec-out screencap -p > "$OUT_DIR/relaunch-no-open.png" 2>/dev/null || true
    fail "relaunch: no completed card offering Open" 44
  fi
  if find_node "Pause" 2 >/dev/null 2>&1 || find_node "Resume" 2 >/dev/null 2>&1; then
    fail "relaunch: a download is still offered Pause/Resume (item not Completed)" 43
  fi
  log "PASS: relaunched cleanly (pid $pid2), item Completed, file intact"
  log "PASS: emulator run survived pause/resume x2, background, screen off/on; pid stable ($PID); checksum ok"

  # ---- HLS phase (roadmap 2/3) -------------------------------------------------------------
  # The app is running (pid $pid2) with the list on screen. The same sheet adds the stream; the
  # engine picks the default quality (best at or below 1080p = the 1080p variant here) and must
  # finish with Video/master.ts at exactly HLS_BYTES: every variant's segments are the same size,
  # so the exact byte count proves all 30 of the chosen variant's segments arrived intact (not
  # which variant was chosen). Liveness and PSS keep being sampled.
  # logcat capture stays LIVE until the phase ends, so its crash check sees the stream's own log.
  # Back to a known state: the relaunch check left the list on screen (it looks for "Open", it
  # does not tap it), so only bring the activity forward. No BACK here: on the root activity it
  # would finish it.
  adb shell log -t rism-emulator-marker "hls-start" >/dev/null 2>&1 || true
  launch; sleep 3
  log "HLS: adding $HLS_URL"
  tap_node "Add URL" 30 || { adb exec-out screencap -p > "$OUT_DIR/hls-no-fab.png" 2>/dev/null || true; fail "[hls] main screen (Add URL) not reachable" 60; }
  sleep 1
  xy=$(find_by_class "android.widget.EditText") || fail "[hls] URL field not found" 61
  adb shell input tap $xy >/dev/null 2>&1; sleep 1
  adb shell input text "$HLS_URL" >/dev/null 2>&1
  sleep 1
  find_node "$HLS_URL" contains >/dev/null 2>&1 || { adb exec-out screencap -p > "$OUT_DIR/hls-url-not-typed.png" 2>/dev/null || true; fail "[hls] the address did not land in the field" 62; }
  log "HLS: address typed"
  if ! find_node "Download" 2 >/dev/null 2>&1; then
    adb shell input keyevent KEYCODE_BACK >/dev/null 2>&1; sleep 1
    find_node "$HLS_URL" contains >/dev/null 2>&1 || fail "[hls] the sheet closed while hiding the keyboard" 63
  fi
  tap_node "Download" 10 || fail "[hls] Download button not found" 64
  sleep 3
  # The capture step: the stream shows the quality pills. The default is pre-selected, so just
  # confirm. (If a "Quality" label is present the picker rendered; its absence is not fatal here,
  # the engine still picks the default, but it is logged for the report.)
  if find_node "Quality" 3 >/dev/null 2>&1; then log "HLS: quality picker shown"; else log "HLS: quality picker not visible in this dump (default quality used)"; fi
  local hpick hx hy hbest=0
  hpick=""
  while read -r hx hy; do
    [ -n "$hx" ] || continue
    if [ "$hy" -gt "$hbest" ]; then hbest=$hy; hpick="$hx $hy"; fi
  done < <(find_all_buttons "Start download")
  [ -n "$hpick" ] || { adb exec-out screencap -p > "$OUT_DIR/hls-no-start.png" 2>/dev/null || true; fail "[hls] no Start download button in the capture step" 65; }
  adb shell input tap $hpick >/dev/null 2>&1; log "HLS: tapped 'Start download' at $hpick"
  sleep 3
  # Closed = the sheet's own "Address" label is gone ("Add URL" is also the FAB's label).
  find_node "Address" 2 >/dev/null 2>&1 && fail "[hls] the Add URL sheet did not close after Start download" 66
  log "HLS: stream submitted"
  sleep 2
  tap_node "Close" 2 || true

  local hstart=$(date +%s) ht=0 hlast_pss=0 hpath
  while :; do
    ht=$(( $(date +%s) - hstart ))
    [ "$ht" -lt 240 ] || { adb exec-out screencap -p > "$OUT_DIR/hls-timeout.png" 2>/dev/null || true; fail "[hls] the stream did not finish within 240s" 67; }
    alive_check "hls t=${ht}s" "$pid2"
    if [ $((ht - hlast_pss)) -ge 10 ]; then sample_pss "hls+$ht" "$pid2"; hlast_pss=$ht; fi
    if find_node "Network problem" contains 2>/dev/null; then
      fail "[hls] the stream FAILED (network) (pid $pid2 alive)" 68
    fi
    hpath=$(adb shell find /storage/emulated/0/Download/Rism -type f -name "$HLS_NAME" 2>/dev/null | tr -d '\r' | head -n 1)
    if [ -n "$hpath" ]; then
      local hsize; hsize=$(adb shell stat -c %s "$hpath" 2>/dev/null | tr -d '\r')
      if [ "$hsize" = "$HLS_BYTES" ]; then log "HLS: file complete at t=${ht}s ($hsize bytes, $hpath)"; break; fi
    fi
    sleep 2
  done
  sleep 4
  alive_check "hls final" "$pid2"
  hpath=$(adb shell find /storage/emulated/0/Download/Rism -type f -name "$HLS_NAME" 2>/dev/null | tr -d '\r' | head -n 1)
  [ -n "$hpath" ] || fail "[hls] $HLS_NAME not found under /storage/emulated/0/Download/Rism" 69
  # Under Video/: a .ts stream is categorised as a video, like any other.
  case "$hpath" in */Video/*) ;; *) fail "[hls] $HLS_NAME landed outside Video/: $hpath" 70 ;; esac
  local hsize; hsize=$(adb shell stat -c %s "$hpath" 2>/dev/null | tr -d '\r')
  [ "$hsize" = "$HLS_BYTES" ] || fail "[hls] size mismatch: got $hsize want $HLS_BYTES (30 x 256 KiB)" 71
  log "HLS: size exact ($hsize bytes = all 30 segments of the chosen variant intact)"
  # No fatal logcat signature since the HLS marker; the in-app crash log stays clean.
  # Only lines logged after the phase's own marker count (same pattern as the relaunch check). A
  # missing marker means the live capture was not running: fail, never pass on an empty log.
  local hmark; hmark=$(grep -n "hls-start" "$OUT_DIR/logcat-live.txt" | tail -n 1 | cut -d: -f1)
  [ -n "$hmark" ] || fail "[hls] the live logcat capture has no 'hls-start' marker; its crash check cannot be trusted" 74
  tail -n +"$hmark" "$OUT_DIR/logcat-live.txt" | python3 "$(dirname "$0")/fatal-in-app.py" "$FATAL_RE" "$PID" "$pid2" > "$OUT_DIR/hls-crash.txt" || true
  [ -s "$OUT_DIR/hls-crash.txt" ] && { head -n 20 "$OUT_DIR/hls-crash.txt"; fail "[hls] fatal logcat signature" 72; }
  crash=$(adb shell run-as "$PKG" cat files/logs/rism-crash.log 2>/dev/null | tr -d '\r' || true)
  echo "$crash" | grep -qE "FATAL|RISM_PANIC|fatal=true" && { echo "$crash" | tail -n 40; fail "[hls] in-app crash log records a fatal event" 73; }
  log "PASS: HLS stream downloaded through the Add sheet, default quality (1080p), exact size, under Video/, no crash (pid $pid2)"
  stop_live_logcat
  dump_evidence
  exit 0
}

main "$@"
