#!/usr/bin/env python3
"""fatal-in-app.py against the real device log of CI run #84, whose soak failed on the harness's
own `uiautomator` crash while Rism stayed alive. The log is committed under
.github/scripts/fixtures/ so this test needs no network. Run: python3 .github/scripts/test_fatal_in_app.py"""
import importlib.util
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
LOG = HERE / "fixtures" / "logcat-run84-harness-crash.txt"
FATAL_RE = (
    "RismCrash|RISM_PANIC|FATAL EXCEPTION|Fatal signal|JNI DETECTED (ERROR|WARN) IN APPLICATION|"
    "local reference table overflow|did not then call|startForeground refused|ANR in app\\.rism|"
    "am_kill.*app\\.rism|lowmemorykiller.*app\\.rism|Force finishing activity.*app\\.rism"
)
APP_PID = "2367"  # Rism's pid in that run


def run(log: str, *pids: str) -> str:
    return subprocess.run(
        [sys.executable, str(HERE / "fatal-in-app.py"), FATAL_RE, *pids],
        input=log, text=True, capture_output=True, check=True,
    ).stdout


def main() -> int:
    log = LOG.read_text(encoding="utf-8")
    assert "FATAL EXCEPTION: UiAutomation" in log, "fixture must contain the harness crash"
    # 1. The harness's crash is not Rism's: nothing is reported.
    out = run(log, APP_PID)
    assert "UiAutomation" not in out, "the harness crash must be dropped"
    assert out == "", f"Rism never crashed in run #84; got: {out!r}"
    # 2. The same signature on Rism's pid IS reported.
    rism_fatal = f"12-21 04:12:04.019  {APP_PID}  {APP_PID} E AndroidRuntime: FATAL EXCEPTION: main\n"
    out = run(log + rism_fatal, APP_PID)
    assert rism_fatal in out, "a FATAL on the app's pid must be kept"
    # 3. Rism-specific signatures count wherever they are logged (system pid).
    anr = "12-21 04:12:04.019  1000  1200 E ActivityManager: ANR in app.rism.manager (app.rism.manager/.MainActivity)\n"
    assert anr in run(log + anr, APP_PID), "an app-naming line must be kept under any pid"
    # 4. After a relaunch the pid changes: both pids are passed.
    out = run(log + rism_fatal, "9999", APP_PID)
    assert rism_fatal in out
    # 5. A native crash of the app (Fatal signal) on its pid is kept; of another app is not.
    sig = f"12-21 04:12:05.000  {APP_PID}  {APP_PID} F DEBUG   : Fatal signal 11 (SIGSEGV)\n"
    assert sig in run(log + sig, APP_PID)
    other = "12-21 04:12:05.000  4242  4242 F DEBUG   : Fatal signal 11 (SIGSEGV)\n"
    assert other not in run(log + other, APP_PID)
    print("OK fatal-in-app: 5/5 cases (real run #84 log)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
