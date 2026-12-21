#!/usr/bin/env python3
"""Local gate for `.github/workflows/android-ci.yml` (multi-ABI release).

Runs before every push. It parses the workflow and checks the release job's contract, so a
mistake in the YAML is caught here instead of in a 20-minute CI run:

  1. the file is valid YAML with a `build` job;
  2. the toolchain step installs the three Android Rust targets (full triples);
  3. the build step passes all three targets and `--split-per-abi --apk`;
  4. the native-lib verification step runs for every APK and checks `lib/<abi>/` contents;
  5. every APK is size-checked against the 50 MB cap;
  6. each APK is uploaded and published under a name that carries its ABI.

Usage: python3 .github/scripts/check-workflow.py
Exit:   0 when every check passes, 1 otherwise (each failed check prints one line).
"""
import re
import subprocess
import tempfile
import sys
from pathlib import Path

import yaml

EXPECTED_TARGETS = {"aarch64", "armv7", "x86_64"}
# What dtolnay/rust-toolchain@stable expects for the same three targets.
EXPECTED_TOOLCHAIN_TARGETS = {"aarch64-linux-android", "armv7-linux-androideabi", "x86_64-linux-android"}
EXPECTED_ABIS = {"arm64-v8a", "armeabi-v7a", "x86_64"}
MAX_APK_BYTES = 50 * 1024 * 1024


def step_text(step: dict) -> str:
    """Everything a step runs or sets, as one lower-cased string."""
    parts = [str(step.get("run", "")), str(step.get("uses", "")), str(step.get("with", ""))]
    return "\n".join(parts).lower()


def find_step(job: dict, needle: str) -> dict | None:
    for step in job.get("steps", []):
        if needle in step_text(step):
            return step
    return None


def main() -> int:
    path = Path(__file__).resolve().parents[1] / "workflows" / "android-ci.yml"
    failures: list[str] = []

    try:
        doc = yaml.safe_load(path.read_text(encoding="utf-8"))
    except yaml.YAMLError as e:
        print(f"FAIL invalid YAML: {e}")
        return 1
    jobs = (doc or {}).get("jobs") or {}
    build = jobs.get("build")
    if not build:
        print("FAIL no `build` job")
        return 1

    # 2. toolchain targets (`with:` is a mapping: a space-separated string in the YAML)
    toolchain = find_step(build, "dtolnay/rust-toolchain")
    targets: set[str] = set()
    if toolchain:
        with_cfg = toolchain.get("with") or {}
        raw = with_cfg.get("targets", "") if isinstance(with_cfg, dict) else ""
        targets = {t for t in re.split(r"[,\s]+", str(raw)) if t}
    if targets != EXPECTED_TOOLCHAIN_TARGETS:
        failures.append(f"toolchain targets are {sorted(targets)}, expected {sorted(EXPECTED_TOOLCHAIN_TARGETS)}")

    # 3. build step
    build_step = find_step(build, "tauri android build")
    if not build_step:
        failures.append("no step runs `tauri android build`")
    else:
        run = str(build_step.get("run", ""))
        if "--split-per-abi" not in run:
            failures.append("build step lacks --split-per-abi")
        if "--apk" not in run:
            failures.append("build step lacks --apk")
        for t in sorted(EXPECTED_TARGETS):
            if not re.search(rf"--target\s+(?:\S+\s+)*{re.escape(t)}\b", run):
                failures.append(f"build step does not pass --target {t}")

    # 4 + 5. verification and size gate per APK
    verify = find_step(build, "verify-apks")
    if not verify:
        failures.append("no step runs verify-apks.py (per-ABI native lib check + size gate)")
    else:
        if str(MAX_APK_BYTES) not in str(verify.get("run", "")):
            failures.append(f"verification step does not pass the {MAX_APK_BYTES}-byte cap")

    # 9. the soak's fatal-line filter is tested in the gate (a harness crash is not an app crash).
    gate = find_step(build, "check-workflow.py")
    if not gate or "test_fatal_in_app.py" not in str(gate.get("run", "")):
        failures.append("the local gate does not run test_fatal_in_app.py (the soak's crash filter)")
    if not gate or "test_find_node.py" not in str(gate.get("run", "")):
        failures.append("the local gate does not run test_find_node.py (the soak's node lookup)")

    # 7. every repo script a step calls must exist, resolved from that step's working directory
    #    (the job default is app/; run #81 failed on `app/.github/scripts/verify-apks.py`).
    repo = Path(__file__).resolve().parents[2]
    job_default = ((build.get("defaults") or {}).get("run") or {}).get("working-directory", ".")
    for step in build.get("steps", []):
        wd = Path(repo, (step.get("working-directory") or job_default))
        for script in re.findall(r"python3 (\S+\.py)", str(step.get("run", ""))):
            if not (wd / script).is_file():
                failures.append(
                    f"step `{step.get('name', '?')}` runs `python3 {script}` from {wd.relative_to(repo)}, "
                    f"but {wd / script} does not exist"
                )

    # 6. publish names carry the ABI: the release step must loop over the verified APK list
    #    (app/apks.tsv, written by the verification step) and name each asset with its ABI.
    publish = find_step(build, "gh release")
    if not publish:
        failures.append("no step publishes a GitHub release")
    else:
        run = str(publish.get("run", ""))
        if "apks.tsv" not in run:
            failures.append("release step does not read the verified APK list (apks.tsv)")
        if "Rism-${TAG}-${abi}-release.apk" not in run:
            failures.append("release asset names do not include the ABI")
        # The artifact upload must carry the APK paths the verify step emitted, and fail
        # loudly when one is missing.
        upload = find_step(build, "actions/upload-artifact")
        if not upload:
            failures.append("no artifact upload step")
        else:
            with_cfg = upload.get("with") or {}
            path_value = str(with_cfg.get("path", "")) if isinstance(with_cfg, dict) else ""
            if "steps.apk.outputs.paths" not in path_value:
                failures.append("artifact upload does not use the verified APK paths")
            if not isinstance(with_cfg, dict) or with_cfg.get("if-no-files-found") != "error":
                failures.append("artifact upload would not fail on a missing APK")

    # 8. run the verify step's real `paths` pipeline on a sample apks.tsv line and check what the
    #    upload receives (run #82: a prefix added to the whole line was cut away again, so the
    #    upload got a path relative to app/ and found nothing).
    verify = find_step(build, "verify-apks")
    if verify:
        run_text = str(verify.get("run", ""))
        m_paths = re.search(r'echo "paths<<EOF"\n\s*(.+?)\n\s*echo "EOF"', run_text, re.S)
        sample = "arm64-v8a\t100\tsrc-tauri/gen/android/app/build/outputs/apk/arm64/release/app-arm64-release.apk\n"
        expected = "app/src-tauri/gen/android/app/build/outputs/apk/arm64/release/app-arm64-release.apk\n"
        if m_paths:
            # The pipeline reads apks.tsv from its working directory, as it does on the runner.
            with tempfile.TemporaryDirectory() as tmp:
                Path(tmp, "apks.tsv").write_text(sample, encoding="utf-8")
                out = subprocess.run(
                    ["bash", "-c", m_paths.group(1)],
                    cwd=tmp,
                    text=True,
                    capture_output=True,
                    check=False,
                ).stdout
            if out != expected:
                failures.append(
                    "the upload `paths` pipeline must print workspace-root-relative APK paths "
                    f"(expected `{expected.strip()}`; the step prints `{out.strip()}`)"
                )
        else:
            failures.append("verify step does not emit a `paths<<EOF` output for the upload")

    if failures:
        for f in failures:
            print(f"FAIL {f}")
        return 1
    print("OK android-ci.yml: 3 targets, split-per-abi, per-APK native-lib verification, 50 MB cap, ABI-named release assets")
    return 0


if __name__ == "__main__":
    sys.exit(main())
