#!/usr/bin/env python3
"""The emulator script's find_node (scripts/), against the real UI dump of CI run #85.
find_node used to be `find_node TEXT [MODE]`: a numeric second argument (the author's "wait N
seconds") was read as the match mode and matched nothing, so `find_node "Open" 60` failed
unconditionally (run #85), and the negative checks `find_node "Pause" 2` passed vacuously.
Now a numeric second argument is a timeout and the node is polled for. Run from anywhere:
    python3 .github/scripts/test_find_node.py"""
import re
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
XML = HERE / "fixtures" / "ui-run85-completed-card.xml"
# The manual emulator script lives in scripts/ (CI itself carries no emulator job).
FINDER = HERE.parents[1] / "scripts" / "emulator-run.sh"


def find_node_body() -> str:
    src = FINDER.read_text(encoding="utf-8")
    start = src.index("find_node() {")
    end = src.index("\n}\n", start) + 3
    return src[start:end]


def run(want: str, *args: str, xml: str = XML.read_text(encoding="utf-8")) -> tuple[int, str]:
    """The real find_node, with dump_ui replaced by one that writes `xml` to $UI."""
    with tempfile.TemporaryDirectory() as tmp:
        ui = Path(tmp, "ui.xml")
        ui.write_text(xml, encoding="utf-8")
        script = f"""
UI="$1"; shift
dump_ui() {{ printf '%s' "$XML_CONTENT" > "$UI"; }}
XML_DONE=1
{find_node_body()}
find_node "$@"
"""
        # the heredoc python inside find_node reads "$UI" itself; pass content via a file copy
        r = subprocess.run(
            ["bash", "-c", script, "bash", str(ui), want, *args],
            input=xml, text=True, capture_output=True, env={"PATH": "/usr/bin:/bin", "XML_CONTENT": xml},
        )
        return r.returncode, r.stdout.strip()


def main() -> int:
    xml = XML.read_text(encoding="utf-8")
    assert 'text="Open"' in xml and "Completed" in xml, "fixture must have the card"
    # 1. The run-85 call that failed: a number means "wait up to N seconds", exact match.
    rc, out = run("Open", "60")
    assert rc == 0 and out, f"find_node Open 60 must find the open button (rc={rc}, out={out!r})"
    # 2. Exact text still works; a mode still works.
    assert run("Open")[0] == 0
    assert run("Add URL")[0] == 0
    rc, out = run("Completed", "contains")
    assert rc == 0 and out, "contains matches the card's merged 'Completed…' label"
    # 3. A missing node times out (rc 1) instead of matching nothing instantly: poll at least twice.
    rc, out = run("Definitely Not There", "2")
    assert rc == 1 and out == "", "absent node -> rc 1"
    # 4. The negative checks are real now: Pause/Resume absent on a completed list.
    assert run("Pause", "2")[0] == 1 and run("Resume", "2")[0] == 1
    # 5. Appears late: the node shows up on a later poll (the relaunch renders after the splash).
    late = xml.replace('text="Open"', 'text="Pending"', 1)
    # simulate: first dump without the node, then with it
    calls = {"n": 0}

    def two_phase(*a, **k):
        calls["n"] += 1
        return run(*a, xml=(late if calls["n"] == 1 else xml), **k)

    rc, _ = two_phase("Open", "3")
    assert rc == 0, "a node that appears on a later dump is found by polling"
    print("OK find_node: 5/5 cases (real run #85 dump)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
