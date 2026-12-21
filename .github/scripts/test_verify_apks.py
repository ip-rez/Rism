#!/usr/bin/env python3
"""Unit tests for verify-apks.py: builds tiny fake APKs in a temp dir and checks what the
verifier accepts and rejects. Run: python3 .github/scripts/test_verify_apks.py"""
import sys
import tempfile
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import importlib.util

spec = importlib.util.spec_from_file_location("verify_apks", Path(__file__).resolve().parent / "verify-apks.py")
va = importlib.util.module_from_spec(spec)
spec.loader.exec_module(va)

PKG = "app.rism.manager".encode()
CAP = 50 * 1024 * 1024


def make(root: Path, name: str, entries: dict[str, bytes]) -> Path:
    p = root / name
    with zipfile.ZipFile(p, "w") as z:
        for k, v in entries.items():
            z.writestr(k, v)
    return p


def ok(entries: dict[str, bytes]) -> Path:
    return make(Path(tmp), "ok.apk", entries)


tmp = tempfile.mkdtemp()
base = {"AndroidManifest.xml": PKG}

cases = []
# 1. a valid single-ABI APK passes and reports its ABI
p = ok({**base, "lib/arm64-v8a/libprism_app.so": b"\x7fELF" + b"0" * 100})
assert va.verify(p, "libprism_app", "app.rism.manager", CAP)[0] == "arm64-v8a", "valid arm64 APK"
# 1b. a differently named lib is rejected (the name is an exact match, not a suffix)
p = make(Path(tmp), "otherlib.apk", {**base, "lib/arm64-v8a/libprism_app_extra.so": b"x"})
try:
    va.verify(p, "libprism_app", "app.rism.manager", CAP); raise AssertionError("wrong lib name accepted")
except SystemExit as e:
    assert "is missing" in str(e), e
# 2. two ABI dirs in one APK
p = make(Path(tmp), "two.apk", {**base, "lib/arm64-v8a/libprism_app.so": b"x", "lib/x86_64/libprism_app.so": b"x"})
try:
    va.verify(p, "libprism_app", "app.rism.manager", CAP); raise AssertionError("two ABIs accepted")
except SystemExit as e:
    assert "exactly one ABI" in str(e), e
# 3. missing native lib
p = make(Path(tmp), "nolib.apk", {**base, "lib/armeabi-v7a/other.so": b"x"})
try:
    va.verify(p, "libprism_app", "app.rism.manager", CAP); raise AssertionError("missing lib accepted")
except SystemExit as e:
    assert "libprism_app.so is missing" in str(e), e
# 4. wrong package id
p = make(Path(tmp), "pkg.apk", {"AndroidManifest.xml": b"dev.prism.manager", "lib/x86_64/libprism_app.so": b"x"})
try:
    va.verify(p, "libprism_app", "app.rism.manager", CAP); raise AssertionError("wrong package accepted")
except SystemExit as e:
    assert "package id" in str(e), e
# 5. over the size cap
p = make(Path(tmp), "big.apk", {**base, "lib/x86_64/libprism_app.so": b"x" * 64})
try:
    va.verify(p, "libprism_app", "app.rism.manager", 32); raise AssertionError("oversize accepted")
except SystemExit as e:
    assert "over the" in str(e), e
print("OK verify-apks: 6/6 cases")
