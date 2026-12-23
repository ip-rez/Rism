#!/usr/bin/env bash
# Proof spike (throwaway). Packs a Python runtime for Android from PERMISSIVE parts only:
#   Termux .deb packages (CPython = PSF-2.0, support libs MIT/Apache/BSD-style),
#   the official yt-dlp zipimport (Unlicense), the official QuickJS-ng qjs binary (MIT).
# No code from youtubedl-android (GPL-3.0) is used; only the packaging IDEA.
#
# Android 10+ refuses to exec() anything in an app's private data dir (W^X). Only files inside
# the APK's nativeLibraryDir may run. So the EXECUTABLES are shipped as plain jniLibs files
# with .so names (AGP extracts them to nativeLibraryDir), and only the DATA (stdlib, extension
# modules, support libraries, CA bundle) goes into one archive that the app extracts.
#   usage: pack.sh <x86_64|aarch64|arm> <outdir>
set -euo pipefail
ARCH="${1:?arch}"; OUT="${2:?outdir}"
case "$ARCH" in
  x86_64) JABI=x86_64 ;;
  aarch64) JABI=arm64-v8a ;;
  arm) JABI=armeabi-v7a ;;
  *) echo "unknown arch $ARCH" >&2; exit 2 ;;
esac
REPO=https://packages.termux.dev/apt/termux-main
PKGS="python quickjs-ng libandroid-support libandroid-posix-semaphore libandroid-execinfo libandroid-glob libandroid-shmem libffi openssl zlib libbz2 liblzma libexpat libcrypt ca-certificates"
W="$OUT/work-$ARCH"; rm -rf "$W"; mkdir -p "$W/debs" "$W/x" "$OUT/jniLibs/$JABI"

curl -fsSL "$REPO/dists/stable/main/binary-$ARCH/Packages" -o "$W/Packages"
for p in $PKGS; do
  fn=$(python3 - "$W/Packages" "$p" <<'PY'
import re,sys
for blk in open(sys.argv[1]).read().split('\n\n'):
    if re.search(r'^Package: '+re.escape(sys.argv[2])+r'$', blk, re.M):
        print(re.search(r'^Filename: (\S+)', blk, re.M).group(1)); break
PY
)
  [ -n "$fn" ] || { echo "no package $p" >&2; exit 3; }
  curl -fsSL "$REPO/$fn" -o "$W/debs/$(basename "$fn")"
  dpkg-deb -x "$W/debs/$(basename "$fn")" "$W/x"
done
ROOT="$W/x/data/data/com.termux/files"
PYLIB="$ROOT/usr/lib/python3.14"

# Keep only what yt-dlp needs.
rm -f  "$PYLIB"/lib-dynload/_test*.so "$PYLIB"/lib-dynload/_ctypes_test.so "$PYLIB"/lib-dynload/_remote_debugging.so \
       "$PYLIB"/lib-dynload/_curses*.so "$PYLIB"/lib-dynload/_gdbm*.so "$PYLIB"/lib-dynload/readline*.so "$PYLIB"/lib-dynload/_tkinter*.so
rm -rf "$PYLIB"/test "$PYLIB"/tests "$PYLIB"/idlelib "$PYLIB"/tkinter "$PYLIB"/ensurepip "$PYLIB"/lib2to3 "$PYLIB"/config-3.14-*
find "$ROOT" -name '__pycache__' -type d -prune -exec rm -rf {} + 2>/dev/null || true
find "$ROOT/usr/lib" -maxdepth 1 \( -name 'libncurses*' -o -name 'libtic*' -o -name 'libtinfo*' -o -name 'libtermcap*' \
   -o -name 'libform*' -o -name 'libmenu*' -o -name 'libpanel*' -o -name 'libreadline*' -o -name 'libhistory*' \
   -o -name 'libgdbm*' -o -name 'libsqlite3*' -o -name 'pkgconfig' \) -exec rm -rf {} + 2>/dev/null || true
rm -rf "$ROOT/usr/share" "$ROOT/usr/include" "$ROOT/home" 2>/dev/null || true

# yt-dlp (official zipimport): "latest" at pack time.
# QuickJS comes from the Termux `quickjs-ng` package unpacked above (MIT, built for Android's
# bionic): the official GitHub release binary is a static Alpine/musl build that Android's
# seccomp kills with SIGSYS (exit 159, "Bad system call", proved in run 9).
curl -fsSL https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp -o "$W/yt-dlp"

J="$OUT/jniLibs/$JABI"; rm -f "$J"/*
# 1. The executables: real files with .so names, so they land in nativeLibraryDir (exec allowed).
# CPython's EXECUTABLE is the small launcher `usr/bin/python3.14` (it has PT_INTERP and a
# main() that calls Py_BytesMain). `usr/lib/libpython3.14.so` is a plain shared object with
# NO entry point (e_entry = 0): exec'ing it jumps into the ELF header and dies with SIGSEGV.
cp "$ROOT/usr/bin/python3.14"            "$J/librism_python.so"      # the launcher; NEEDED libpython3.14.so (in the data)
cp "$ROOT/usr/bin/qjs"                   "$J/librism_qjs.so"         # Termux bionic qjs; NEEDED libqjs.so (in the data)
cp "$W/yt-dlp"                           "$J/librism_ytdlp.so"       # yt-dlp zipimport (a zip that is also a python script)
chmod 755 "$J"/*

# 2. The data: everything python reads at run time, in ONE archive the app extracts to filesDir.
python3 - "$ROOT" "$J/librism_pydata.zip.so" <<'PY'
import os,sys,zipfile
root,out=sys.argv[1],sys.argv[2]
links=[]
for d,_,fs in os.walk(root):
    for f in fs:
        p=os.path.join(d,f)
        if os.path.islink(p): links.append((os.path.relpath(p,root),os.readlink(p)))
n=0
# libpython3.14.so STAYS in the data: the launcher loads it through LD_LIBRARY_PATH. Only the
# 4 KB `libpython3.so` stub is left out (nothing NEEDS it).
skip={'usr/lib/libpython3.so'}
keep_out={'usr/bin/python3.14','usr/bin/python3','usr/bin/python','usr/bin/qjs','usr/bin/qjsc','usr/bin/pyvenv.cfg'}
with zipfile.ZipFile(out,'w',zipfile.ZIP_DEFLATED,compresslevel=9) as z:
    for d,_,fs in os.walk(root):
        for f in fs:
            p=os.path.join(d,f); rel=os.path.relpath(p,root)
            if os.path.islink(p) or rel in skip or rel in keep_out: continue
            z.write(p,rel); n+=1
    z.writestr("usr/.rism-links.txt","".join(f"{a}\t{b}\n" for a,b in sorted(links)))
print("data files:",n,"symlinks:",len(links))
PY
echo "== packed $ARCH =="
ls -la "$J"
