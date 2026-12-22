#!/usr/bin/env bash
# Proof spike (throwaway). Packs a Python runtime for Android from PERMISSIVE parts only:
#   Termux .deb packages (CPython = PSF-2.0, support libs MIT/Apache/BSD-style),
#   the official yt-dlp zipimport (Unlicense), the official QuickJS-ng qjs binary (MIT).
# No code from youtubedl-android (GPL-3.0) is used; only the packaging IDEA (a zip in jniLibs
# named *.so so AGP stores it uncompressed and it can be mmap-ed/extracted by the app).
#   usage: pack.sh <x86_64|aarch64|arm> <outdir>
set -euo pipefail
ARCH="${1:?arch}"; OUT="${2:?outdir}"
case "$ARCH" in
  x86_64) QJS=qjs-linux-x86_64; JABI=x86_64 ;;
  aarch64) QJS=qjs-linux-aarch64; JABI=arm64-v8a ;;
  arm) QJS=qjs-linux-armv7; JABI=armeabi-v7a ;;
  *) echo "unknown arch $ARCH" >&2; exit 2 ;;
esac
REPO=https://packages.termux.dev/apt/termux-main
PKGS="python libandroid-support libandroid-posix-semaphore libandroid-execinfo libandroid-glob libandroid-shmem libffi openssl zlib libbz2 liblzma libexpat libcrypt ca-certificates"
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
# No TTY libs, no gdbm, no sqlite (cookies come as cookies.txt on Android), no readline.
find "$ROOT/usr/lib" -maxdepth 1 \( -name 'libncurses*' -o -name 'libtic*' -o -name 'libtinfo*' -o -name 'libtermcap*' \
   -o -name 'libform*' -o -name 'libmenu*' -o -name 'libpanel*' -o -name 'libreadline*' -o -name 'libhistory*' \
   -o -name 'libgdbm*' -o -name 'libsqlite3*' -o -name 'pkgconfig' \) -exec rm -rf {} + 2>/dev/null || true
rm -rf "$ROOT/usr/share" "$ROOT/usr/include" "$ROOT/usr/bin" "$ROOT/home" 2>/dev/null || true
mkdir -p "$ROOT/usr/bin"

# yt-dlp (official zipimport) and qjs (official binary). No version pin: the proof uses "latest".
curl -fsSL https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp -o "$ROOT/usr/bin/yt-dlp"
curl -fsSL "https://github.com/quickjs-ng/quickjs/releases/latest/download/$QJS" -o "$ROOT/usr/bin/qjs"
chmod 755 "$ROOT/usr/bin/yt-dlp" "$ROOT/usr/bin/qjs"

# One archive, stored under jniLibs as a *.so (AGP keeps it uncompressed; the app extracts it).
rm -f "$OUT/jniLibs/$JABI/librism_python.zip.so"
python3 - "$ROOT" "$OUT/jniLibs/$JABI/librism_python.zip.so" <<'PY'
import os,sys,zipfile,stat
root,out=sys.argv[1],sys.argv[2]
n=s=0
with zipfile.ZipFile(out,'w',zipfile.ZIP_DEFLATED,compresslevel=9) as z:
    for d,_,fs in os.walk(root):
        for f in fs:
            p=os.path.join(d,f); rel=os.path.relpath(p,root)
            if os.path.islink(p):
                # Store a real symlink entry (not a copy of its target): mode 0o777|S_IFLNK,
                # body = the link text. The app recreates it with os.symlink.
                zi=zipfile.ZipInfo.from_file(p,rel)
                zi.external_attr=(0o120777 << 16)
                zi.compress_type=zipfile.ZIP_STORED
                z.writestr(zi,os.readlink(p)); s+=1
            else:
                zi=zipfile.ZipInfo.from_file(p,rel); zi.compress_type=zipfile.ZIP_DEFLATED
                with open(p,'rb') as fh: z.writestr(zi,fh.read(),compress_type=zipfile.ZIP_DEFLATED,compresslevel=9)
                n+=1
print("files:",n,"symlinks:",s)
PY
echo "== packed $ARCH =="; du -sh "$OUT/jniLibs/$JABI/librism_python.zip.so"; ls -la "$OUT/jniLibs/$JABI/"
