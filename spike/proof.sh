#!/usr/bin/env bash
# Runs on the GitHub runner with an emulator already booted (android-emulator-runner). The
# action executes its `script` input line by line, so the real logic lives in this one file.
# Nothing here aborts the evidence: every step reports, and the report is always collected.
set -u
PKG=app.rism.spike
APK=spike/app/build/outputs/apk/release/app-release.apk
OUT=spike/proof
mkdir -p "$OUT"

echo "== device =="
adb shell getprop ro.build.version.release
adb shell getprop ro.product.cpu.abi
adb shell getprop ro.build.version.sdk

echo "== install =="
if ! adb install -r "$APK" 2>&1; then
  echo "INSTALL FAILED"
  adb shell pm list packages 2>&1 | grep -i rism || true
fi
adb shell pm path "$PKG" 2>&1 || true

echo "== start =="
adb logcat -c 2>/dev/null || true
adb shell am start -W -n "$PKG/.MainActivity" 2>&1 || echo "START FAILED"

echo "== wait for DONE (bounded) =="
seen=0
for i in $(seq 1 180); do
  if adb shell "cat /sdcard/Android/data/$PKG/files/proof.log 2>/dev/null | grep -q '^DONE$'" 2>/dev/null; then
    echo "DONE seen after ~$((i*5))s"
    seen=1
    break
  fi
  # The app died before writing anything: stop waiting on the first fatal line.
  if adb logcat -d 2>/dev/null | grep -qE "^.*Fatal signal .* \(app\.rism\.spike\)|Process: app\.rism\.spike"; then
    echo "the app crashed (fatal line in logcat)"
    break
  fi
  sleep 5
done
[ "$seen" = 1 ] || echo "NO DONE within the wait"

echo "== collect =="
adb shell cat "/sdcard/Android/data/$PKG/files/proof.log" > "$OUT/proof.log" 2>/dev/null || true
[ -s "$OUT/proof.log" ] || echo "(no proof.log was written)" > "$OUT/proof.log"
adb shell ls -la "/sdcard/Android/data/$PKG/files/proof/" > "$OUT/files.txt" 2>&1 || true
adb shell ls -la "/sdcard/Android/data/$PKG/files/" >> "$OUT/files.txt" 2>&1 || true
adb logcat -d > "$OUT/logcat-full.txt" 2>&1 || true
adb logcat -d -s RismSpike:I AndroidRuntime:E libc:F DEBUG:F > "$OUT/logcat.txt" 2>&1 || true

echo "===== proof.log ====="
cat "$OUT/proof.log"
echo "===== files ====="
cat "$OUT/files.txt"
echo "===== fatal / interesting lines ====="
grep -E "FATAL|Fatal signal|RismSpike|CANNOT LINK|dlopen|not found|Permission denied|ModuleNotFound|Traceback|ERROR" "$OUT/logcat.txt" 2>/dev/null | head -n 80 || true
