#!/usr/bin/env python3
"""Verifies every release APK of a multi-ABI build, from the APK's own contents.

The flavor name Tauri/Gradle picks is an implementation detail; the APK's `lib/<abi>/` entries
are the truth. For each APK under an outputs directory this checks:

  * exactly one ABI directory, and it is one of the expected ones;
  * that directory holds the app's native library (`<lib-name>.so`, e.g. `librism_app`);
  * no other ABI slipped in;
  * the binary AndroidManifest names the expected package (and not a stale one);
  * the dex carries every JNI bridge method Rust looks up by name and signature — static,
    exact — so the updater can never die of a NoSuchMethodError on the phone;
  * the size is under the cap.

Prints one line per APK, `<abi>\t<bytes>\t<path>` on success, and exits non-zero with the
reason on the first failure, so a wrong build never reaches the release step.

Usage: verify-apks.py <outputs-dir> <lib-name> <package-id> <max-bytes>
"""
import sys
import zipfile
from pathlib import Path

import importlib.util
import struct

sys.path.insert(0, str(Path(__file__).resolve().parent))
_spec = importlib.util.spec_from_file_location(
    "dex_methods", Path(__file__).resolve().parent / "dex-methods.py")
dex_methods = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(dex_methods)

EXPECTED_ABIS = ("arm64-v8a", "armeabi-v7a", "x86_64")

## The JNI bridge contract: Rust (app/src-tauri/src/mobile/commands.rs, `android_jni`) calls
## these as `MainActivity.<name>` with exactly this signature; Kotlin declares them
## `@JvmStatic` in the companion; proguard-rules.pro keeps them by this same list. All three
## must agree, and this is the check that they do — on the shipped dex, not on the source.
## The same list lives in InstallContractTest (Kotlin) as the codes' counterpart.
JNI_BRIDGE_CLASS = "app.rism.manager.MainActivity"
JNI_BRIDGE_METHODS = {
    # (name, proto): every one is `public static` (flags & 0x8), with code.
    ("installApk", "(Ljava/lang/String;)Ljava/lang/String;"),
    ("installOutcome", "()Ljava/lang/String;"),
    ("verifyApk", "(Ljava/lang/String;)Ljava/lang/String;"),
    ("updaterInfo", "()Ljava/lang/String;"),
}


def verify_jni_bridge(apk: Path) -> None:
    """Fails unless every bridge method is in the APK's dex, static, with the exact signature."""
    try:
        found = dex_methods.apk_class_methods(str(apk), JNI_BRIDGE_CLASS)
    except (ValueError, struct.error) as e:
        raise SystemExit(f"FAIL {apk.name}: its dex cannot be read ({e})")
    if not found:
        raise SystemExit(f"FAIL {apk.name}: class {JNI_BRIDGE_CLASS} is not in the dex")
    for name, proto in sorted(JNI_BRIDGE_METHODS):
        flags = found.get((name, proto))
        if flags is None:
            have = sorted(p for (n, p) in found if n == name)
            raise SystemExit(
                f"FAIL {apk.name}: JNI bridge method {JNI_BRIDGE_CLASS}.{name}{proto} is not in the dex"
                + (f" (found with signature(s) {have})" if have else " (method absent: R8 removed or renamed it)"))
        if not flags & dex_methods.STATIC:
            raise SystemExit(f"FAIL {apk.name}: {JNI_BRIDGE_CLASS}.{name}{proto} is not static")


def verify(apk: Path, lib_name: str, package_id: str, max_bytes: int, jni_bridge: bool = True) -> tuple[str, int]:
    """Checks one APK; returns `(abi, size)`, raises `SystemExit` with the reason on failure."""
    if jni_bridge:
        verify_jni_bridge(apk)
    size = apk.stat().st_size
    if size >= max_bytes:
        raise SystemExit(f"FAIL {apk.name}: {size} bytes is over the {max_bytes}-byte cap")
    with zipfile.ZipFile(apk) as z:
        names = z.namelist()
        abis = sorted({n.split("/")[1] for n in names if n.startswith("lib/") and n.count("/") >= 2})
        if len(abis) != 1:
            raise SystemExit(f"FAIL {apk.name}: expected exactly one ABI directory, found {abis or 'none'}")
        abi = abis[0]
        if abi not in EXPECTED_ABIS:
            raise SystemExit(f"FAIL {apk.name}: unexpected ABI {abi!r}")
        if not any(n == f"lib/{abi}/{lib_name}.so" for n in names):
            raise SystemExit(f"FAIL {apk.name}: lib/{abi}/{lib_name}.so is missing")
        manifest = z.read("AndroidManifest.xml")
        if package_id.encode() not in manifest and package_id.encode("utf-16-le") not in manifest:
            raise SystemExit(f"FAIL {apk.name}: package id {package_id} not found in AndroidManifest.xml")
    return abi, size


def main() -> int:
    if len(sys.argv) != 5:
        print(__doc__)
        return 2
    root, lib_name, package_id, max_bytes = Path(sys.argv[1]), sys.argv[2], sys.argv[3], int(sys.argv[4])
    apks = sorted(p for p in root.rglob("*.apk") if "androidTest" not in p.parts)
    if not apks:
        print(f"FAIL no APK found under {root}")
        return 1
    seen: set[str] = set()
    for apk in apks:
        abi, size = verify(apk, lib_name, package_id, max_bytes)
        if abi in seen:
            raise SystemExit(f"FAIL two APKs for {abi}: {apk}")
        seen.add(abi)
        print(f"{abi}\t{size}\t{apk}")
        print(f"::group::APK size breakdown ({abi}, {size / 1048576:.2f} MB)")
        with zipfile.ZipFile(apk) as z:
            totals = {"native .so": 0, "dex": 0, "assets": 0, "res": 0}
            for info in z.infolist():
                n = info.filename
                if n.startswith("lib/") and n.endswith(".so"):
                    totals["native .so"] += info.file_size
                    print(f"  native .so: {info.file_size / 1048576:8.2f} MB  {n}")
                elif n.startswith("classes") and n.endswith(".dex"):
                    totals["dex"] += info.file_size
                elif n.startswith("assets/"):
                    totals["assets"] += info.file_size
                elif n.startswith("res/"):
                    totals["res"] += info.file_size
        for k, v in totals.items():
            print(f"  TOTAL {k:<11}: {v / 1048576:8.2f} MB")
        print("::endgroup::")
    missing = [a for a in EXPECTED_ABIS if a not in seen]
    if missing:
        raise SystemExit(f"FAIL no APK for {missing}")
    print(f"OK {len(seen)} APKs verified: {', '.join(sorted(seen))}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
