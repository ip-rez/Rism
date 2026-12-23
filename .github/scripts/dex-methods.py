#!/usr/bin/env python3
"""Reads the method table of one class out of an APK's dex files.

Rust looks `app.rism.manager.MainActivity`'s bridge methods up by NAME and SIGNATURE at
runtime (`GetStaticMethodID`). Neither the Kotlin compiler nor ProGuard reports a mismatch:
the only place the truth lives is the dex inside the shipped APK. This reads it — the dex
header, the string / type / proto tables and the class data — with no SDK, so the CI can
assert the contract on the release build itself.

Usage: dex-methods.py <apk> <class, dot or slash separated>
"""
import struct
import sys
import zipfile

STATIC = 0x8

# Header offsets (dalvik format): each table's size and offset, in uints after the 0x38 magic
# block. `header[i]` is the uint at `0x38 + 4*i`.
#   0,1 string_ids size/off · 2,3 type_ids · 4,5 proto_ids · 6,7 field_ids ·
#   8,9 method_ids · 10,11 class_defs
HDR = 0x38
STR_IDS, TYPE_IDS, PROTO_IDS, FIELD_IDS, METHOD_IDS, CLASS_DEFS = 0, 2, 4, 6, 8, 10


def _uleb128(buf: bytes, off: int) -> tuple[int, int]:
    result = 0
    shift = 0
    while True:
        b = buf[off]
        off += 1
        result |= (b & 0x7F) << shift
        if not b & 0x80:
            return result, off
        shift += 7


def _table(dex: bytes, which: int) -> tuple[int, int]:
    """`(size, offset)` of one dex table."""
    return struct.unpack_from("<II", dex, HDR + 4 * which)


def _uleb_at(dex: bytes, off: int) -> tuple[int, int]:
    return _uleb128(dex, off)


class Dex:
    """One dex file's lookup tables (string / type / proto / method), by index."""

    def __init__(self, buf: bytes):
        if len(buf) < 0x70 or not buf.startswith(b"dex\n"):
            raise ValueError("not a dex file (empty or no dex magic)")
        self.buf = buf
        self._strings = _table(buf, STR_IDS)
        self._types = _table(buf, TYPE_IDS)
        self._protos = _table(buf, PROTO_IDS)
        self._methods = _table(buf, METHOD_IDS)

    def string(self, i: int) -> str:
        (data_off,) = struct.unpack_from("<I", self.buf, self._strings[1] + 4 * i)
        _utf16_len, p = _uleb_at(self.buf, data_off)
        return self.buf[p:self.buf.index(b"\x00", p)].decode("utf-8", "replace")

    def type_(self, i: int) -> str:
        (string_idx,) = struct.unpack_from("<I", self.buf, self._types[1] + 4 * i)
        return self.string(string_idx)

    def proto(self, i: int) -> str:
        _shorty, return_idx, params_off = struct.unpack_from("<III", self.buf, self._protos[1] + 12 * i)
        params = []
        if params_off:
            (count,) = struct.unpack_from("<I", self.buf, params_off)
            params = [self.type_(struct.unpack_from("<H", self.buf, params_off + 4 + 2 * k)[0]) for k in range(count)]
        return "(" + "".join(params) + ")" + self.type_(return_idx)

    def method(self, i: int) -> tuple[str, str, str]:
        """`(owner class descriptor, proto, name)` of method index `i`."""
        class_idx, proto_idx, name_idx = struct.unpack_from("<HHI", self.buf, self._methods[1] + 8 * i)
        return self.type_(class_idx), self.proto(proto_idx), self.string(name_idx)

    def class_methods(self, class_desc: str) -> dict[tuple[str, str], int]:
        """`(name, proto) -> access_flags` for every method `class_desc` declares here."""
        size, off = _table(self.buf, CLASS_DEFS)
        out: dict[tuple[str, str], int] = {}
        for c in range(size):
            # class_def_item: class_idx, access_flags, superclass_idx, interfaces_off,
            # source_file_idx, annotations_off, class_data_off, static_values_off (8 × uint).
            fields = struct.unpack_from("<8I", self.buf, off + 32 * c)
            if self.type_(fields[0]) != class_desc:
                continue
            data_off = fields[6]
            if not data_off:
                continue
            pos = data_off
            static_fields, pos = _uleb_at(self.buf, pos)
            instance_fields, pos = _uleb_at(self.buf, pos)
            direct_methods, pos = _uleb_at(self.buf, pos)
            virtual_methods, pos = _uleb_at(self.buf, pos)
            for _ in range(static_fields + instance_fields):
                _idx, pos = _uleb_at(self.buf, pos)
                _acc, pos = _uleb_at(self.buf, pos)
            for count in (direct_methods, virtual_methods):
                method_idx = 0
                for _ in range(count):
                    diff, pos = _uleb_at(self.buf, pos)
                    method_idx += diff
                    access, pos = _uleb_at(self.buf, pos)
                    _code_off, pos = _uleb_at(self.buf, pos)
                    owner, proto, name = self.method(method_idx)
                    if owner == class_desc:
                        out[(name, proto)] = access
        return out


def apk_class_methods(apk: str, dot_name: str) -> dict[tuple[str, str], int]:
    """The methods of `dot_name` across every `classes*.dex` of the APK (later files win)."""
    class_desc = "L" + dot_name.replace(".", "/") + ";"
    found: dict[tuple[str, str], int] = {}
    with zipfile.ZipFile(apk) as z:
        for name in sorted(n for n in z.namelist() if n.startswith("classes") and n.endswith(".dex")):
            found.update(Dex(z.read(name)).class_methods(class_desc))
    return found


if __name__ == "__main__":
    if len(sys.argv) != 3:
        print(__doc__)
        sys.exit(2)
    for (n, p), flags in sorted(apk_class_methods(sys.argv[1], sys.argv[2]).items()):
        print(f"{'static ' if flags & STATIC else '       '} {p}  {n}")
