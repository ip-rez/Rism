#!/usr/bin/env bash
# Launch smoke test for Rism Android on a booted Android emulator:
#   Path A: Fresh install + 10/10 consecutive launches alive (5s check, zero RismCrash/FATAL/InflateException)
#   Path B: Upgrade over seeded run-52-style state (legacy trashed item, completed APK, 32 conns, SharedPreferences)
#   Path C: Corrupt old prism.db -> safe-mode quarantine & clean UI boot (zero crash-loop)
set -uo pipefail

PKG="app.rism.manager"
ACTIVITY="$PKG/.MainActivity"
APK_DEBUG="$1"
OUT_DIR="${2:-/tmp/rism-smoke}"
APK_ANDROID_TEST="${3:-}"
mkdir -p "$OUT_DIR"

log() { echo "[rism-smoke] $*"; }

wait_boot() {
  log "Waiting for emulator boot (adb devices)..."
  adb devices
  if [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d "\r")" = "1" ]; then
    log "Emulator already booted: Android $(adb shell getprop ro.build.version.release | tr -d "\r") (API $(adb shell getprop ro.build.version.sdk | tr -d "\r"))"
    return 0
  fi
  timeout 180 adb wait-for-device || {
    log "FAIL: adb wait-for-device timed out after 180s"
    [ -f "$OUT_DIR/emulator.log" ] && tail -n 40 "$OUT_DIR/emulator.log"
    return 3
  }
  for _ in $(seq 1 60); do
    if [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d "\r")" = "1" ]; then
      break
    fi
    sleep 3
  done
  [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d "\r")" = "1" ] || {
    log "FAIL: emulator sys.boot_completed never reached 1"
    [ -f "$OUT_DIR/emulator.log" ] && tail -n 40 "$OUT_DIR/emulator.log"
    return 3
  }
  adb shell settings put global window_animation_scale 0 >/dev/null 2>&1 || true
  adb shell settings put global transition_animation_scale 0 >/dev/null 2>&1 || true
  adb shell settings put global animator_duration_scale 0 >/dev/null 2>&1 || true
  adb shell input keyevent 82 >/dev/null 2>&1 || true
  log "Emulator booted: Android $(adb shell getprop ro.build.version.release | tr -d "\r") (API $(adb shell getprop ro.build.version.sdk | tr -d "\r"))"
}

launch_and_verify() {
  local label="$1"
  local wait_secs="${2:-5}"
  adb shell am force-stop "$PKG" >/dev/null 2>&1 || true
  adb logcat -c >/dev/null 2>&1 || true
  adb shell am start -W -n "$ACTIVITY" >"$OUT_DIR/am-$label.txt" 2>&1 || true
  sleep "$wait_secs"
  local pid
  pid=$(adb shell pidof "$PKG" 2>/dev/null | tr -d "\r" | awk "{print \$1}")
  adb logcat -d -v time > "$OUT_DIR/logcat-$label.txt" 2>/dev/null || true
  local crashes
  crashes=$(grep -E "RismCrash|RISM_PANIC|FATAL EXCEPTION|InflateException|Resources\$NotFoundException" "$OUT_DIR/logcat-$label.txt" | head -n 30 || true)
  if [ -z "$pid" ]; then
    log "FAIL [$label]: process $PKG died within ${wait_secs}s!"
    [ -n "$crashes" ] && echo "$crashes"
    tail -n 60 "$OUT_DIR/logcat-$label.txt"
    return 1
  fi
  if [ -n "$crashes" ]; then
    log "FAIL [$label]: fatal/crash log signature detected (pid=$pid):"
    echo "$crashes"
    return 1
  fi
  log "PASS [$label]: $PKG alive (pid=$pid) after ${wait_secs}s, zero crash signatures"
  return 0
}

seed_run52_upgrade_state() {
  local tmp_dir="$OUT_DIR/seed"
  mkdir -p "$tmp_dir"
  cat > "$tmp_dir/rism_android_prefs.xml" << "XML"
<?xml version="1.0" encoding="utf-8" standalone="yes" ?>
<map>
    <boolean name="storage_granted" value="true" />
    <string name="custom_download_dir">/storage/emulated/0/Download/Rism</string>
</map>
XML
  python3 - "$tmp_dir/prism.db" << "PY"
import sqlite3, sys, time
db = sqlite3.connect(sys.argv[1])
db.executescript("""
  PRAGMA journal_mode=WAL;
  CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
  INSERT OR REPLACE INTO meta VALUES ("schema_version", "3");
  CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
  INSERT OR REPLACE INTO settings VALUES ("downloads", '{"defaultDir":"/storage/emulated/0/Download/Rism","useCategoryFolders":true,"defaultConnections":32,"maxConnections":32}');
  INSERT OR REPLACE INTO settings VALUES ("general", '{"useTrash":true,"showCaptureDialog":true,"notifications":true}');
  CREATE TABLE IF NOT EXISTS categories (id TEXT PRIMARY KEY, name TEXT NOT NULL, icon TEXT NOT NULL, extensions TEXT NOT NULL, save_dir TEXT, builtin INTEGER NOT NULL, position INTEGER NOT NULL);
  INSERT OR REPLACE INTO categories VALUES ("apk","APK","cat-apk","["apk"]",NULL,1,0);
  CREATE TABLE IF NOT EXISTS queues (id TEXT PRIMARY KEY, name TEXT NOT NULL, max_concurrent INTEGER NOT NULL, speed_limit INTEGER NOT NULL, position INTEGER NOT NULL, builtin INTEGER NOT NULL, schedule TEXT NOT NULL, running INTEGER NOT NULL DEFAULT 0);
  INSERT OR REPLACE INTO queues VALUES ("main","Main queue",3,0,0,1,"{"enabled":false,"days":[],"retryFailed":true,"onComplete":{"type":"none"},"wake":false}",0);
  CREATE TABLE IF NOT EXISTS downloads (id TEXT PRIMARY KEY, kind TEXT NOT NULL, url TEXT NOT NULL, final_url TEXT, file_name TEXT NOT NULL, save_dir TEXT NOT NULL, size INTEGER, downloaded INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL, error TEXT, category TEXT NOT NULL, queue_id TEXT, description TEXT NOT NULL DEFAULT "", referer TEXT, added_at INTEGER NOT NULL, last_try_at INTEGER, finished_at INTEGER, resumable INTEGER, connections INTEGER NOT NULL, speed_limit INTEGER NOT NULL DEFAULT 0, checksum TEXT, trashed INTEGER NOT NULL DEFAULT 0, position INTEGER NOT NULL DEFAULT 0, mirrors TEXT NOT NULL DEFAULT "[]", grabber_project TEXT, request TEXT, resume TEXT, media TEXT, pinned INTEGER NOT NULL DEFAULT 0);
  CREATE TABLE IF NOT EXISTS grabber_projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, config TEXT NOT NULL, results TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
  CREATE TABLE IF NOT EXISTS stats (day TEXT NOT NULL, host TEXT NOT NULL, category TEXT NOT NULL, files INTEGER NOT NULL, bytes INTEGER NOT NULL, PRIMARY KEY (day, host, category));
""")
now = int(time.time() * 1000)
db.execute("INSERT OR REPLACE INTO downloads(id,kind,url,file_name,save_dir,size,downloaded,status,category,added_at,finished_at,connections,trashed,position,mirrors,pinned) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
  ("run52-done","http","https://github.com/2dust/v2rayNG/releases/download/2.4.6/v2rayNG_2.4.6.apk","v2rayNG_2.4.6.apk","/storage/emulated/0/Download/Rism/APK",26351219,26351219,"completed","apk",now-60000,now-30000,32,0,0,"[]",0))
db.execute("INSERT OR REPLACE INTO downloads(id,kind,url,file_name,save_dir,size,downloaded,status,category,added_at,connections,trashed,position,mirrors,pinned) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
  ("run52-trashed","http","https://example.com/old.zip","old.zip","/storage/emulated/0/Download/Rism/Compressed",1024,0,"paused","compressed",now-120000,8,1,1,"[]",0))
db.commit()
db.close()
PY
  adb push "$tmp_dir/rism_android_prefs.xml" /data/local/tmp/rism_android_prefs.xml >/dev/null
  adb push "$tmp_dir/prism.db" /data/local/tmp/prism.db >/dev/null
  adb shell "run-as $PKG sh -c 'mkdir -p shared_prefs && cp /data/local/tmp/rism_android_prefs.xml shared_prefs/rism_android_prefs.xml && cp /data/local/tmp/prism.db prism.db'"
  log "Seeded run-52 upgrade state (legacy SharedPreferences + trashed/completed items + 32 conns)"
}

main() {
  [ -f "$APK_DEBUG" ] || { log "APK not found: $APK_DEBUG"; exit 2; }
  wait_boot || exit 3

  # Path A: Fresh install + 10/10 consecutive launches alive
  adb uninstall "$PKG" >/dev/null 2>&1 || true
  adb install -r "$APK_DEBUG" || { log "FAIL: fresh install failed"; exit 4; }
  launch_and_verify "fresh-1" 6 || exit 10
  local ok=0
  for i in $(seq 2 10); do
    if launch_and_verify "fresh-$i" 5; then ok=$((ok+1)); fi
  done
  [ "$ok" -eq 9 ] || { log "FAIL: fresh 10x launch loop had failures ($((ok+1))/10)"; exit 11; }
  log "PASS: Path A fresh install 10/10 launches alive!"

  # Path A2: bugfix8 instrumentation tests (completed APK -> resolvable ACTION_VIEW install intent)
  # A missing test APK must fail the job: skipping it would leave CI green with the test never run.
  [ -n "$APK_ANDROID_TEST" ] && [ -f "$APK_ANDROID_TEST" ] || { log "FAIL: androidTest APK not found (arg 3 was '$APK_ANDROID_TEST')"; exit 16; }
  log "Running Android instrumentation tests ($APK_ANDROID_TEST)..."
  adb install -r "$APK_ANDROID_TEST" || { log "FAIL: androidTest APK install failed"; exit 16; }
  adb shell am instrument -w -e class app.rism.manager.OpenFileTest "$PKG.test/androidx.test.runner.AndroidJUnitRunner" >"$OUT_DIR/openfile-instrument.txt" 2>&1 || true
  cat "$OUT_DIR/openfile-instrument.txt"
  grep -q "OK (" "$OUT_DIR/openfile-instrument.txt" || { log "FAIL: OpenFileTest instrumentation failed!"; exit 17; }
  log "PASS: Path A2 OpenFileTest instrumentation passed!"

  # Path B: Upgrade install over seeded run-52 state
  seed_run52_upgrade_state || { log "FAIL: could not seed run-52 state"; exit 5; }
  launch_and_verify "upgrade-run52" 6 || exit 12
  log "PASS: Path B upgrade over run-52 state alive!"

  # Path C: Corrupt prism.db quarantine recovery (remove old WAL/SHM so SQLite sees real corruption, must never crash-loop)
  printf "CORRUPT_NOT_SQLITE_BYTES_0123456789" > "$OUT_DIR/corrupt.db"
  adb push "$OUT_DIR/corrupt.db" /data/local/tmp/corrupt.db >/dev/null
  adb shell "run-as $PKG sh -c 'rm -f prism.db prism.db-wal prism.db-shm prism.db.corrupt.* && cp /data/local/tmp/corrupt.db prism.db'"
  launch_and_verify "corrupt-db-recovery" 6 || exit 13
  adb shell "run-as $PKG ls -1" | grep -q "prism.db.corrupt." || { log "FAIL: corrupt DB was not quarantined!"; adb shell "run-as $PKG ls -la"; exit 14; }
  adb shell "run-as $PKG ls -1" | grep -qx "prism.db" || { log "FAIL: rebuilt prism.db missing!"; exit 15; }
  log "PASS: Path C corrupt DB quarantined, rebuilt cleanly, and app booted without crashing!"
}

main "$@"
