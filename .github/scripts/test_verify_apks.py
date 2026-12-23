#!/usr/bin/env python3
"""Unit tests for verify-apks.py: builds tiny fake APKs in a temp dir and checks what the
verifier accepts and rejects — including a hand-assembled dex for the JNI bridge gate.
Run: python3 .github/scripts/test_verify_apks.py"""
import struct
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
p = ok({**base, "lib/arm64-v8a/librism_app.so": b"\x7fELF" + b"0" * 100})
assert va.verify(p, "librism_app", "app.rism.manager", CAP, jni_bridge=False)[0] == "arm64-v8a", "valid arm64 APK"
# 1b. a differently named lib is rejected (the name is an exact match, not a suffix)
p = make(Path(tmp), "otherlib.apk", {**base, "lib/arm64-v8a/librism_app_extra.so": b"x"})
try:
    va.verify(p, "librism_app", "app.rism.manager", CAP, jni_bridge=False); raise AssertionError("wrong lib name accepted")
except SystemExit as e:
    assert "is missing" in str(e), e
# 2. two ABI dirs in one APK
p = make(Path(tmp), "two.apk", {**base, "lib/arm64-v8a/librism_app.so": b"x", "lib/x86_64/librism_app.so": b"x"})
try:
    va.verify(p, "librism_app", "app.rism.manager", CAP, jni_bridge=False); raise AssertionError("two ABIs accepted")
except SystemExit as e:
    assert "exactly one ABI" in str(e), e
# 3. missing native lib
p = make(Path(tmp), "nolib.apk", {**base, "lib/armeabi-v7a/other.so": b"x"})
try:
    va.verify(p, "librism_app", "app.rism.manager", CAP, jni_bridge=False); raise AssertionError("missing lib accepted")
except SystemExit as e:
    assert "librism_app.so is missing" in str(e), e
# 4. wrong package id
p = make(Path(tmp), "pkg.apk", {"AndroidManifest.xml": b"dev.rism.manager", "lib/x86_64/librism_app.so": b"x"})
try:
    va.verify(p, "librism_app", "app.rism.manager", CAP, jni_bridge=False); raise AssertionError("wrong package accepted")
except SystemExit as e:
    assert "package id" in str(e), e
# 5. over the size cap
p = make(Path(tmp), "big.apk", {**base, "lib/x86_64/librism_app.so": b"x" * 64})
try:
    va.verify(p, "librism_app", "app.rism.manager", 32, jni_bridge=False); raise AssertionError("oversize accepted")
except SystemExit as e:
    assert "over the" in str(e), e


# ---- the JNI bridge gate: a hand-assembled dex ------------------------------------------------
#
# One class, `Lapp/rism/manager/MainActivity;`, declaring exactly the methods a test wants, so
# the gate is checked against the real dex layout rather than a mock of it.

def uleb(n: int) -> bytes:
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def build_dex(methods: list[tuple[str, str, bool]]) -> bytes:
    """A dex with one class whose direct/virtual methods are `methods`
    `(name, proto, static)`. Every method has code (an offset of 1 is enough: it is only
    read, never followed)."""
    strings = ["MainActivity", "app/rism/manager/MainActivity"]  # sorted below with the rest
    class_desc = "Lapp/rism/manager/MainActivity;"
    strings += [class_desc, "Ljava/lang/String;", "Ljava/lang/Object;", "V"]
    for name, _p, _s in methods:
        strings.append(name)
    # The type list: the class, String, Object.
    types = [class_desc, "Ljava/lang/String;", "Ljava/lang/Object;"]
    # Protos: one per distinct proto among the methods, each over String / no-arg.
    protos = sorted({p for _n, p, _s in methods})

    # Header is 0x70 bytes; the tables follow in order: string_ids, type_ids, proto_ids,
    # method_ids, class_defs; then the data (string data, type lists, class_data).
    strings = sorted(set(strings))
    str_idx = {s: i for i, s in enumerate(strings)}
    type_idx = {t: i for i, t in enumerate(types)}

    def mutf8(s: str) -> bytes:
        b = s.encode("utf-8")
        return uleb(len(s)) + b + b"\x00"

    string_data = b""
    string_offs = []
    for s in strings:
        string_offs.append(len(string_data))
        string_data += mutf8(s)

    # Return types: a proto ending in `Ljava/lang/String;` returns String; one ending in `V`
    # returns void (only used to make a wrong-signature proto distinct).
    proto_return = {"Ljava/lang/String;": "Ljava/lang/String;", "V": "V"}

    def ret_of(proto: str) -> str:
        return proto.rsplit(")", 1)[1]

    # Parameter lists: `(Ljava/lang/String;)` = [String]; `()` = [].
    def params_of(proto: str) -> list[str]:
        inner = proto[1:proto.index(")")]
        return [inner] if inner else []

    type_lists = b""
    proto_params_off = []
    for p in protos:
        if params_of(p):
            proto_params_off.append(0x70 + 0)  # fixed below, once sizes are known
        else:
            proto_params_off.append(0)

    # Each method's proto index and parameter list.
    def proto_index(p: str) -> int:
        return protos.index(p)

    # Build the tables with placeholder offsets first, then patch the data offsets.
    n_str, n_typ, n_pr, n_m = len(strings), len(types), len(protos), len(methods)
    header_size = 0x70
    str_ids_size = 4 * n_str
    typ_ids_size = 4 * n_typ
    pr_ids_size = 12 * n_pr
    m_ids_size = 8 * n_m
    cls_def_size = 32
    tables_end = header_size + str_ids_size + typ_ids_size + pr_ids_size + m_ids_size + cls_def_size

    # Data layout: [string data][type lists][class_data].
    type_list_base = tables_end + len(string_data)
    type_list_size = 4 + 2 * len([1 for p in protos if params_of(p)])  # uint count + ushort per item
    tl_off = type_list_base
    for i, p in enumerate(protos):
        if params_of(p):
            proto_params_off[i] = tl_off
            tl_off += 4 + 2 * len(params_of(p))
    class_data_off = tl_off

    buf = bytearray(tables_end + len(string_data) + type_list_size + 64)
    # string_ids
    for i, off in enumerate(string_offs):
        struct.pack_into("<I", buf, header_size + 4 * i, tables_end + off)
    # type_ids
    for i, t in enumerate(types):
        struct.pack_into("<I", buf, header_size + str_ids_size + 4 * i, str_idx[t])
    # proto_ids (shorty_idx unused by the reader: 0), return type, params offset
    for i, p in enumerate(protos):
        struct.pack_into("<III", buf, header_size + str_ids_size + typ_ids_size + 12 * i, 0, type_idx[ret_of(p)], proto_params_off[i])
    # method_ids: (class, proto, name), sorted by (class, name, proto) as the format wants.
    ordered = sorted(range(len(methods)), key=lambda i: (0, methods[i][0], protos.index(methods[i][1])))
    for slot, i in enumerate(ordered):
        name, p, _s = methods[i]
        struct.pack_into("<HHI", buf, header_size + str_ids_size + typ_ids_size + pr_ids_size + 8 * slot, type_idx[class_desc], protos.index(p), str_idx[name])
    # class_def: class_idx, access, superclass, interfaces, source, annotations, class_data, static_values
    struct.pack_into("<8I", buf, header_size + str_ids_size + typ_ids_size + pr_ids_size + m_ids_size,
                     type_idx[class_desc], 0x1, type_idx["Ljava/lang/Object;"], 0, 0xFFFFFFFF, 0, class_data_off, 0)
    # string data
    buf[tables_end:tables_end + len(string_data)] = string_data
    # type lists
    for i, p in enumerate(protos):
        if params_of(p):
            ps = params_of(p)
            struct.pack_into("<I", buf, proto_params_off[i], len(ps))
            for k, t in enumerate(ps):
                struct.pack_into("<H", buf, proto_params_off[i] + 4 + 2 * k, type_idx[t])
    # class_data: sizes then fields (none) then methods, direct before virtual, each sorted by
    # method index, as deltas.
    statics = [i for i in ordered if methods[i][2]]
    virtuals = [i for i in ordered if not methods[i][2]]
    cd = bytearray()
    cd += uleb(0) + uleb(0) + uleb(len(statics)) + uleb(len(virtuals))
    for group in (statics, virtuals):
        prev = 0
        for i in group:
            idx = ordered.index(i)
            cd += uleb(idx - prev) + uleb(0x9 if methods[i][2] else 0x1) + uleb(1)
            prev = idx
    buf[class_data_off:class_data_off + len(cd)] = cd
    del buf[class_data_off + len(cd):]
    # header
    buf[0:8] = b"dex\n035\x00"
    struct.pack_into("<III", buf, 0x20, len(buf), 0x70, 0x12345678)
    # header, from 0x38: string_ids size/off · type_ids · proto_ids · field_ids · method_ids ·
    # class_defs · data size/off (the last two: the reader never follows them).
    struct.pack_into("<14I", buf, 0x38,
                     n_str, header_size,
                     n_typ, header_size + str_ids_size,
                     n_pr, header_size + str_ids_size + typ_ids_size,
                     0, 0,
                     n_m, header_size + str_ids_size + typ_ids_size + pr_ids_size,
                     1, header_size + str_ids_size + typ_ids_size + pr_ids_size + m_ids_size,
                     0, 0)
    return bytes(buf)


GOOD = [
    ("installApk", "(Ljava/lang/String;)Ljava/lang/String;", True),
    ("installOutcome", "()Ljava/lang/String;", True),
    ("verifyApk", "(Ljava/lang/String;)Ljava/lang/String;", True),
    ("updaterInfo", "()Ljava/lang/String;", True),
]


def apk_with_dex(methods) -> Path:
    return make(Path(tmp), "dex.apk", {**base, "lib/arm64-v8a/librism_app.so": b"x", "classes.dex": build_dex(methods)})


# 6. the real contract passes
p = apk_with_dex(GOOD)
assert va.verify(p, "librism_app", "app.rism.manager", CAP)[0] == "arm64-v8a", "the real bridge passes the gate"
# 7. a method R8 renamed or removed fails, and the gate says which
p = apk_with_dex([m for m in GOOD if m[0] != "installApk"])
try:
    va.verify(p, "librism_app", "app.rism.manager", CAP); raise AssertionError("a missing bridge method accepted")
except SystemExit as e:
    assert "installApk" in str(e) and "R8 removed or renamed" in str(e), e
# 8. the right name with the wrong signature fails, and says what it found instead
p = apk_with_dex([("installApk", "()Ljava/lang/String;", True)] + GOOD[1:])
try:
    va.verify(p, "librism_app", "app.rism.manager", CAP); raise AssertionError("a wrong signature accepted")
except SystemExit as e:
    assert "found with signature" in str(e), e
# 9. the right signature but not static fails
p = apk_with_dex([GOOD[0], GOOD[1], GOOD[2], ("updaterInfo", "()Ljava/lang/String;", False)])
try:
    va.verify(p, "librism_app", "app.rism.manager", CAP); raise AssertionError("a non-static bridge accepted")
except SystemExit as e:
    assert "is not static" in str(e), e
# 10. no such class at all fails
p = make(Path(tmp), "noclass.apk", {**base, "lib/arm64-v8a/librism_app.so": b"x", "classes.dex": b""})
try:
    va.verify(p, "librism_app", "app.rism.manager", CAP); raise AssertionError("no dex accepted")
except SystemExit as e:
    assert "cannot be read" in str(e), e
print("OK verify-apks: 10/10 cases")
