#!/usr/bin/env bash
# Packs the yt-dlp runtime Rism ships inside its Android APKs, for every ABI.
#
# What it is made of (all permissive; no youtubedl-android / GPL code anywhere):
#   CPython 3.14 (PSF-2.0) and its support libraries — the Termux packages, built for Android;
#   yt-dlp (Unlicense) — the official zipimport release;
#   QuickJS-ng (MIT) — Termux's build for Android's bionic (the official release binary is a
#     static musl build that Android's seccomp kills with SIGSYS; proved on an emulator).
# Every download is checked against .github/scripts/media-runtime.lock.json (SHA-256), so a
# build is reproducible: change the lock to change the runtime.
#
# Why "jniLibs" files: Android 10+ only lets an app exec() files that live in its own
# nativeLibraryDir. So the three executables are shipped as plain files with .so names, which
# AGP extracts there (useLegacyPackaging = true); everything Python reads at run time (stdlib,
# extension modules, support libraries, CA bundle) goes into one archive the app unpacks once.
# Android's ZipEntry carries no file-type attributes, so symlinks are listed in a manifest.
#
#   usage: pack-media-runtime.sh <dest-jniLibs-dir> <work-dir> [x86_64 aarch64 arm]
set -euo pipefail

DEST="${1:?dest jniLibs dir}"; WORK="${2:?work dir}"; shift 2
if [ "$#" -gt 0 ]; then ARCHS=("$@"); else ARCHS=(x86_64 aarch64 arm); fi
HERE="$(cd "$(dirname "$0")" && pwd)"
LOCK="$HERE/media-runtime.lock.json"
PY=python3

abi_of() { case "$1" in x86_64) echo x86_64 ;; aarch64) echo arm64-v8a ;; arm) echo armeabi-v7a ;; *) echo "unknown arch $1" >&2; return 2 ;; esac; }

sha() { sha256sum "$1" | awk '{print $1}'; }

fetch() { # fetch <url> <sha256> <dest>
  local url="$1" want="$2" dest="$3"
  curl -fsSL --retry 4 --retry-delay 3 --retry-all-errors "$url" -o "$dest"
  local got; got="$(sha "$dest")"
  [ "$got" = "$want" ] || { echo "CHECKSUM MISMATCH for $url: wanted $want got $got" >&2; exit 4; }
}

for ARCH in "${ARCHS[@]}"; do
  ABI="$(abi_of "$ARCH")"
  W="$WORK/$ARCH"; rm -rf "$W"; mkdir -p "$W/debs" "$W/x" "$DEST/$ABI"
  echo "== $ARCH ($ABI) =="
  for pkg in $($PY -c "import json,sys; d=json.load(open(sys.argv[1])); print(' '.join(d['_packages']))" "$LOCK"); do
    read -r url want ver < <($PY -c "import json,sys; e=json.load(open(sys.argv[1]))['termux'][sys.argv[2]][sys.argv[3]]; print(e['url'], e['sha256'], e['version'])" "$LOCK" "$ARCH" "$pkg")
    deb="$W/debs/${pkg}_${ver}_${ARCH}.deb"
    fetch "$url" "$want" "$deb"
    dpkg-deb -x "$deb" "$W/x"
    echo "  $pkg $ver ok"
  done
  read -r yurl ywant yver < <($PY -c "import json,sys; e=json.load(open(sys.argv[1]))['yt-dlp']; print(e['url'], e['sha256'], e['version'])" "$LOCK")
  fetch "$yurl" "$ywant" "$W/yt-dlp"
  echo "  yt-dlp $yver ok"

  ROOT="$W/x/data/data/com.termux/files"
  PYLIB="$ROOT/usr/lib/python3.14"

  # Keep only what yt-dlp needs: no tests, no idle/tkinter, no TTY/curses/readline/gdbm/sqlite.
  # yt-dlp imports none of these; each would need a library the runtime does not ship.
  rm -f  "$PYLIB"/lib-dynload/_test*.so "$PYLIB"/lib-dynload/_ctypes_test.so "$PYLIB"/lib-dynload/_remote_debugging.so \
         "$PYLIB"/lib-dynload/_curses*.so "$PYLIB"/lib-dynload/_gdbm*.so "$PYLIB"/lib-dynload/_dbm*.so "$PYLIB"/lib-dynload/_sqlite3*.so \
         "$PYLIB"/lib-dynload/_zstd*.so "$PYLIB"/lib-dynload/readline*.so "$PYLIB"/lib-dynload/_tkinter*.so
  rm -rf "$PYLIB"/test "$PYLIB"/tests "$PYLIB"/idlelib "$PYLIB"/tkinter "$PYLIB"/ensurepip "$PYLIB"/lib2to3 "$PYLIB"/config-3.14-*
  find "$ROOT" -name '__pycache__' -type d -prune -exec rm -rf {} + 2>/dev/null || true
  find "$ROOT/usr/lib" -maxdepth 1 \( -name 'libncurses*' -o -name 'libtic*' -o -name 'libtinfo*' -o -name 'libtermcap*' \
     -o -name 'libform*' -o -name 'libmenu*' -o -name 'libpanel*' -o -name 'libreadline*' -o -name 'libhistory*' \
     -o -name 'libgdbm*' -o -name 'libsqlite3*' -o -name 'pkgconfig' -o -name 'cmake' \) -exec rm -rf {} + 2>/dev/null || true
  rm -rf "$ROOT/usr/share" "$ROOT/usr/include" "$ROOT/home" 2>/dev/null || true

  J="$DEST/$ABI"
  # The executables. The interpreter to exec is the small launcher `usr/bin/python3.14` (it has
  # PT_INTERP and a main() that calls Py_BytesMain); `usr/lib/libpython3.14.so` is a plain
  # shared object with NO entry point (exec'ing it SIGSEGVs) and stays in the data archive.
  cp "$ROOT/usr/bin/python3.14" "$J/librism_python.so"
  cp "$ROOT/usr/bin/qjs"        "$J/librism_qjs.so"
  cp "$W/yt-dlp"                "$J/librism_ytdlp.so"
  chmod 755 "$J"/librism_*.so

  # The data: one archive, symlinks by manifest. The launcher itself is left out.
  "$PY" - "$ROOT" "$J/librism_pydata.zip.so" <<'PY'
import os,sys,zipfile
root,out=sys.argv[1],sys.argv[2]
links=[]
for d,_,fs in os.walk(root):
    for f in fs:
        p=os.path.join(d,f)
        if os.path.islink(p): links.append((os.path.relpath(p,root),os.readlink(p)))
keep_out={'usr/lib/libpython3.so','usr/bin/python3.14','usr/bin/python3','usr/bin/python','usr/bin/qjs','usr/bin/qjsc'}
n=0
with zipfile.ZipFile(out,'w',zipfile.ZIP_DEFLATED,compresslevel=9) as z:
    for d,_,fs in os.walk(root):
        for f in fs:
            p=os.path.join(d,f); rel=os.path.relpath(p,root)
            if os.path.islink(p) or rel in keep_out: continue
            z.write(p,rel); n+=1
    z.writestr("usr/.rism-links.txt","".join(f"{a}\t{b}\n" for a,b in sorted(links)))
print("  data files:",n,"symlinks:",len(links))
PY

  # The payload must be what it claims: two executables with an entry point, one script.
  "$PY" - "$J" <<'PY'
import struct,sys,os
j=sys.argv[1]
for f in ("librism_python.so","librism_qjs.so"):
    b=open(os.path.join(j,f),"rb").read(64)
    assert b[:4]==b"\x7fELF", f+" is not an ELF"
    e=struct.unpack("<Q" if b[4]==2 else "<I", b[24:24+(8 if b[4]==2 else 4)])[0]
    assert e!=0, f+" has no entry point (cannot be exec'd)"
y=open(os.path.join(j,"librism_ytdlp.so"),"rb").read()
assert y.startswith(b"#!/usr/bin/env python") and b"PK\x03\x04" in y[:4096], "yt-dlp payload is not a zipimport"
d=open(os.path.join(j,"librism_pydata.zip.so"),"rb").read(4)
assert d==b"PK\x03\x04", "data payload is not a zip"
print("  payload verified")
PY
  ls -la "$J"
done

echo "== payload sizes (stored uncompressed in the APK; the APK deflates them) =="
du -cb "$DEST"/*/librism_*.so | tail -n 1 | awk '{printf "  all ABIs: %d bytes (%.2f MB)\n", $1, $1/1048576}'
for d in "$DEST"/*; do
  [ -d "$d" ] || continue
  du -cb "$d"/librism_*.so | tail -n 1 | awk -v a="$(basename "$d")" '{printf "  %-12s %8.2f MB\n", a, $1/1048576}'
done
