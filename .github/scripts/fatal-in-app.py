#!/usr/bin/env python3
"""Keeps the logcat lines that mean RISM crashed, and drops the test harness's own crashes.

This script greps a device log for fatal signatures. `uiautomator dump` (the harness, uid 2000)
can itself die with `FATAL EXCEPTION: UiAutomation` when a dump races an activity recreate, and
that line matched the generic `FATAL EXCEPTION` (run #84: Rism was alive, checksum ok, in-app
crash log empty). A generic signature now counts only on a line of Rism's own process; a line
that names the app (its package, `RismCrash`, `RISM_PANIC`, `ANR in app.rism`, `am_kill`) counts
wherever it is, since the system logs those under its own pid.

Usage: fatal-in-app.py <regex> <pid> [<pid> ...]   (stdin: logcat -v time lines; exit 0 always)
"""
import re
import sys

APP_WHEREVER = re.compile(r"RismCrash|RISM_PANIC|app\.rism\.manager|Force finishing activity.*app\.rism")


def main() -> int:
    fatal = re.compile(sys.argv[1])
    pids = {p for p in sys.argv[2:] if p}
    for line in sys.stdin:
        if not fatal.search(line):
            continue
        if APP_WHEREVER.search(line):
            print(line, end="")
            continue
        fields = line.split(None, 4)
        # `DATE TIME PID TID LEVEL TAG: msg`: the pid is the third field.
        if len(fields) >= 3 and fields[2] in pids:
            print(line, end="")
    return 0


if __name__ == "__main__":
    sys.exit(main())
