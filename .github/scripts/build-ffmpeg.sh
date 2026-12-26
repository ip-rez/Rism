#!/usr/bin/env bash
# Builds the 0.7 phone-side audio converter: one minimal, audio-only ffmpeg per ABI,
# shipped in the APK as jniLibs/<abi>/librism_ffmpeg.so (a plain ELF file with an .so
# name — Android 10+ lets the app exec() only its own nativeLibraryDir).
#
# What it can do (the app's real inputs → the picker's four chips):
#   AAC (.m4a) and Opus (.webm/.opus/.ogg)  →  MP3 (libmp3lame, 320 kbps), FLAC (libflac),
#   Opus (libopus), M4A/AAC (the built-in aac encoder).
#
# The configure set below is the CONTRACT and is shared, verbatim, between the Android
# builds and the host argv-proof build at the end of this script: ffmpeg's own CLI always
# passes `-progress pipe:1` (the pipe protocol), reads the app's `.rismmeta.txt` through
# the ffmetadata demuxer, and builds an abuffer→…→abuffersink graph that auto-inserts
# aformat/aresample — all five must be enabled or EVERY conversion dies at option
# parsing, on a binary that looks perfectly fine in `file(1)`. The argv proof proves
# that set by running all four conversions with the app's exact argv on the builder
# (the Android binaries themselves cannot exec on a glibc host); the ELF checks below
# prove the cross-linking.
#
# Everything is built from the sources pinned in media-runtime.lock.json (`_audio-convert`),
# each checksum verified before use. Configure/build flags are fixed, so the same source
# and toolchain produce the same binary (reproducible in CI). LGPL licensing: the built-in
# aac encoder is Expat-licensed, libmp3lame LGPL-2.0+, libopus BSD-3, libogg/libvorbis
# BSD-style, libflac BSD — no GPL component is linked (see THIRD_PARTY.md, updated for 0.7).
#
#   usage: build-ffmpeg.sh <work-dir> <dest-jniLibs-dir> [x86_64 aarch64 arm]
set -euo pipefail

WORK="${1:?work dir}"; DEST="${2:?dest jniLibs dir}"; shift 2
# Both are resolved ABSOLUTE: the build subshells `cd` into each source tree, and a
# relative DEST would then be resolved from inside it (CI #48's copy failure — the
# mkdir had run from the caller's cwd, the cp from ffmpeg's own source dir).
WORK="$(mkdir -p "$WORK" && cd "$WORK" && pwd)"
DEST="$(mkdir -p "$DEST" && cd "$DEST" && pwd)"
if [ "$#" -gt 0 ]; then ARCHS=("$@"); else ARCHS=(x86_64 aarch64 arm); fi
HERE="$(cd "$(dirname "$0")" && pwd)"
LOCK="$HERE/media-runtime.lock.json"
PY=python3
# Pinned toolchain versions the CI runner image provides; fixed here so a rebuild of the
# same lock produces the same output.
NDK="${ANDROID_NDK_HOME:?ANDROID_NDK_HOME must point at the NDK (27.x)}"

abi_of() { case "$1" in x86_64) echo x86_64 ;; aarch64) echo arm64-v8a ;; arm) echo armeabi-v7a ;; *) return 2 ;; esac; }
triple_of() { case "$1" in x86_64) echo x86_64-linux-android ;; aarch64) echo aarch64-linux-android ;; arm) echo armv7a-linux-androideabi ;; *) return 2 ;; esac; }
# The app's minSdk is 24: one API floor for all three ABIs (armv7's libc needs ≥21;
# 24 covers it and matches the app's own floor).
api_of() { echo 24; }

src_of() { # src_of <name> -> prints "url sha256"
  $PY -c "import json,sys; e=json.load(open(sys.argv[1]))['_audio-convert']['sources'][sys.argv[2]]; print(e['url'], e['sha256'])" "$LOCK" "$1"
}

ext_of() { # ext_of <url> -> the tarball's real extension (.tar.xz / .tar.gz)
  case "$1" in
    *.tar.xz) echo ".tar.xz" ;;
    *.tar.gz) echo ".tar.gz" ;;
    *) echo "" ;;
  esac
}

fetch_src() { # fetch_src <name> <dest-tarball>
  local name="$1" dest="$2"
  read -r url want < <(src_of "$name")
  [ -f "$dest" ] || curl -fsSL --retry 4 --retry-delay 3 --retry-all-errors "$url" -o "$dest"
  local got; got="$(sha256sum "$dest" | awk '{print $1}')"
  [ "$got" = "$want" ] || { echo "CHECKSUM MISMATCH for $url: wanted $want got $got" >&2; exit 4; }
}

extract_src() { # extract_src <name> <tarball> <dest-dir>
  local name="$1" tb="$2" out="$3"
  rm -rf "$out"; mkdir -p "$out"
  case "$tb" in
    *.tar.xz) tar -xJf "$tb" -C "$out" --strip-components=1 ;;
    *.tar.gz) tar -xzf "$tb" -C "$out" --strip-components=1 ;;
    *) echo "unknown tarball: $tb" >&2; return 2 ;;
  esac
}

# Reproducible build hygiene: fixed timestamps on everything installed.
mkrepro() { find "$1" -exec touch -h -d "@1262304000" {} + 2>/dev/null || true; }

# The configure set both builds share (see the header): the app's argv needs the pipe
# protocol (`-progress pipe:1`), the ffmetadata demuxer (title/artist tags), the WAV
# demuxer + pcm decoder (the argv proof's input and a useful plain-file fallback), the
# aac/mp3/flac/ogg/matroska demuxers and their parsers, the four chips' encoders, and
# the filtergraph the CLI always builds (abuffer/abuffersink/aformat/aresample).
ffmpeg_enable_set() {
  printf '%s\n' \
    --enable-protocol=file,pipe \
    --enable-demuxer=aac,mp3,flac,ogg,mov,wav,ffmetadata,webm_dash_manifest,matroska \
    --enable-muxer=mp3,flac,ogg,ipod,adts \
    --enable-decoder=aac,aac_latm,mp3,mp3float,flac,opus,vorbis,libvorbis,pcm_s16le \
    --enable-encoder=aac,flac,libmp3lame,libopus,libvorbis \
    --enable-parser=aac,mp3,vorbis,opus,flac \
    --enable-filter=abuffer,abuffersink,aformat,aresample,anull
}

# The optimisation the ENCODER libraries are compiled with (1.3). 1.2 built LAME, Opus, FLAC,
# Vorbis and Ogg with `-Os` (size), the same as ffmpeg's own core — but these are DSP-heavy
# number crunchers, and `-Os` gives up the vectorisation and inlining they live on. 1.2's phone:
# "MP3 is slower than FLAC". The encoders are compiled `-O2` and ffmpeg's core stays `-Os` with
# `--enable-small` (it is the bigger part of the binary). CI measures both on the same runner
# (`1.3 profile` lines: the `-Os` proof build and the `-O2` one); the APK size is compared with
# 1.2's in the report.
CODEC_OPT="${RISM_CODEC_OPT:--O2}"

# A small static library: configure with the Android clang toolchain, fixed flags.
build_lib() { # build_lib <name> <srcdir> <prefix> <arch> <extra-configure-args...>
  local name="$1" src="$2" prefix="$3" arch="$4"; shift 4
  local triple; triple="$(triple_of "$arch")"
  local api; api="$(api_of "$arch")"
  local bin="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
  (
    export CC="$bin/${triple}${api}-clang"
    # The NDK ships no <triple>-g++; without an explicit CXX autoconf can fall back to
    # the HOST g++ and build a host-arch library that silently corrupts the link.
    export CXX="$bin/${triple}${api}-clang++"
    export AR="$bin/llvm-ar" RANLIB="$bin/llvm-ranlib"
    export CFLAGS="$CODEC_OPT -ffunction-sections -fdata-sections -fPIC"
    export LDFLAGS="-Wl,--gc-sections"
    cd "$src"
    ./configure --host="$triple" --prefix="$prefix" --disable-shared --enable-static \
      --disable-programs --disable-docs "$@" >/dev/null
    make -j"$(nproc)" >/dev/null
    make install >/dev/null
    mkrepro "$prefix"
  )
}

for ARCH in "${ARCHS[@]}"; do
  ABI="$(abi_of "$ARCH")"
  W="$WORK/$ARCH"; rm -rf "$W"; mkdir -p "$W/src" "$W/out" "$DEST/$ABI"
  echo "== ffmpeg audio converter: $ARCH ($ABI) =="
  local_prefix="$W/prefix"; mkdir -p "$local_prefix"

  for name in ogg vorbis opus lame flac; do
    read -r url _ < <(src_of "$name")
    tb="$W/$name$(ext_of "$url")"; fetch_src "$name" "$tb"
    src="$W/src/$name"; extract_src "$name" "$tb" "$src"
    case "$name" in
      ogg)    build_lib "$name" "$src" "$local_prefix" "$ARCH" --disable-curl ;;
      vorbis) build_lib "$name" "$src" "$local_prefix" "$ARCH" \
                OGG_CFLAGS="-I$local_prefix/include" OGG_LIBS="-L$local_prefix/lib -logg" ;;
      opus)   build_lib "$name" "$src" "$local_prefix" "$ARCH" --disable-extra-programs --disable-doc ;;
      lame)   build_lib "$name" "$src" "$local_prefix" "$ARCH" --disable-decoder --disable-gtktest --disable-frontend \
                --disable-analyzer-hooks ;;
      flac)   build_lib "$name" "$src" "$local_prefix" "$ARCH" --disable-oggtest --disable-vorbistest \
                --disable-programs --disable-doxygen-docs --with-ogg="$local_prefix" ;;
    esac
    echo "  $name ok"
  done

  read -r url _ < <(src_of ffmpeg)
  tb="$W/ffmpeg$(ext_of "$url")"; fetch_src ffmpeg "$tb"
  fsrc="$W/src/ffmpeg"; extract_src ffmpeg "$tb" "$fsrc"
  triple="$(triple_of "$ARCH")"; api="$(api_of "$ARCH")"
  bin="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
  cc="$bin/${triple}${api}-clang"
  strip_bin="$bin/llvm-strip"
  (
    export CC="$cc"
    export PKG_CONFIG_PATH="$local_prefix/lib/pkgconfig"
    cd "$fsrc"
    ./configure \
      --enable-cross-compile --target-os=android --arch="$ARCH" \
      --cc="$cc" --cxx="${cc}++" --strip="$strip_bin" --pkg-config=pkg-config \
      --prefix="$W/install" \
      --enable-static --disable-shared --enable-small --disable-debug --disable-doc \
      --disable-ffprobe --disable-ffplay --disable-everything --disable-autodetect \
      --disable-x86asm \
      $(ffmpeg_enable_set) \
      --enable-libmp3lame --enable-libopus --enable-libvorbis \
      --extra-cflags="-Os -ffunction-sections -fdata-sections -fPIC -I$local_prefix/include" \
      --extra-ldflags="-L$local_prefix/lib -Wl,--gc-sections -Wl,-z,max-page-size=16384" \
      --extra-libs="-lmp3lame -lopus -lvorbis -logg -lFLAC -lm" \
      >/dev/null
    make -j"$(nproc)" >/dev/null
    make install >/dev/null
    # The one artifact the app ships: a single ELF with an entry point, named like a lib.
    mkdir -p "$W/install/bin"
    cp "$W/install/bin/ffmpeg" "$DEST/$ABI/librism_ffmpeg.so" 2>/dev/null \
      || cp "$fsrc/ffmpeg" "$DEST/$ABI/librism_ffmpeg.so"
    "$strip_bin" --strip-all "$DEST/$ABI/librism_ffmpeg.so"
    mkrepro "$DEST/$ABI"
  )
  # The payload must be what it claims: an ELF with an entry point (it is exec'd directly).
  python3 - "$DEST/$ABI/librism_ffmpeg.so" <<'PY'
import struct, sys
b = open(sys.argv[1], "rb").read(64)
assert b[:4] == b"\x7fELF", "librism_ffmpeg.so is not an ELF"
e = struct.unpack("<Q" if b[4] == 2 else "<I", b[24:24 + (8 if b[4] == 2 else 4)])[0]
assert e != 0, "librism_ffmpeg.so has no entry point (cannot be exec'd)"
print("  payload verified")
PY
  chmod 755 "$DEST/$ABI/librism_ffmpeg.so"
  du -h "$DEST/$ABI/librism_ffmpeg.so" | awk -v a="$ABI" '{printf "  %-12s %s\n", a, $1}'
done

# ---- Host argv proof: prove the configure set with the APP'S OWN ARGV --------------------
# The Android binaries cannot exec on this builder (bionic libc), so the risky half —
# the configure set — is proved by a host build with the IDENTICAL enable set, then all
# four chips are converted with exactly the flags the app passes (including
# `-progress pipe:1` and an ffmetadata input). A set that breaks one chip fails HERE,
# before the APK is packed.
#
# 1.3: the encoder libraries come from the SAME pinned sources as the APK's, built with the
# same optimisation (`host_proof <opt> <dir>`), so the proof measures the phone's converter
# and not the runner's distro packages. Two proofs: `-Os` (the 1.2 converter = the baseline)
# and `-O2` (what the APK ships now); CI times both on the same runner and file.
host_proof() { # host_proof <codec-opt> <dir>
  local opt="$1" PROOF="$2"
  rm -rf "$PROOF"; mkdir -p "$PROOF/src" "$PROOF/prefix" "$PROOF/logs"
  local prefix; prefix="$PROOF/prefix"
  # Every step's output goes to a log file, and a failed step says WHICH step it was and prints
  # the tail of that log. (The first 1.3 run on this script died with "exit code 1" after a wall
  # of compiler warnings: configure and make print their real errors on stdout, which was
  # /dev/null.) Same commands as before — only the output is kept.
  local proof_step="?"
  _proof_fail() {
    echo "FAIL: host proof ($opt), step '$proof_step' — last lines of its log:"
    tail -n 60 "$PROOF/logs/last.log" 2>/dev/null
    if [ -f "$PROOF/src/ffmpeg/ffbuild/config.log" ] && [ "$PROOF_NAME" = ffmpeg ]; then
      echo "---- ffbuild/config.log: the last failed check ----"
      grep -n -B2 -A14 'BEGIN /tmp/ffconf' "$PROOF/src/ffmpeg/ffbuild/config.log" | tail -n 40
    fi
    exit 1
  }
  # run_step <label> <command…>: output → $PROOF/logs/<lib>-<label>.log (and last.log)
  run_step() { local label="$1"; shift; proof_step="$PROOF_NAME $label"; "$@" > "$PROOF/logs/$PROOF_NAME-$label.log" 2>&1 || { cp "$PROOF/logs/$PROOF_NAME-$label.log" "$PROOF/logs/last.log"; _proof_fail; }; }
  # Reported once: a failure inside a subshell is reported by the subshell's own trap, which
  # copies the step's log to logs/last.log first; the parent's trap stays quiet when that file
  # exists and only speaks for a failure in the parent itself (fetch/extract).
  trap '[ -f "$PROOF/logs/last.log" ] && exit 1; _proof_fail' ERR
  for name in ogg vorbis opus lame flac; do
    read -r url _ < <(src_of "$name")
    PROOF_NAME="$name"; proof_step="fetch $name"
    tb="$PROOF/$name$(ext_of "$url")"; fetch_src "$name" "$tb"
    proof_step="extract $name"
    src="$PROOF/src/$name"; extract_src "$name" "$tb" "$src"
    (
      export CFLAGS="$opt -ffunction-sections -fdata-sections -fPIC"
      export LDFLAGS="-Wl,--gc-sections"
      export PKG_CONFIG_PATH="$prefix/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
      cd "$src"
      case "$name" in
        ogg)    run_step configure ./configure --prefix="$prefix" --disable-shared --enable-static --disable-programs --disable-docs --disable-curl ;;
        vorbis) OGG_CFLAGS="-I$prefix/include" OGG_LIBS="-L$prefix/lib -logg" \
                  run_step configure ./configure --prefix="$prefix" --disable-shared --enable-static --disable-programs --disable-docs ;;
        opus)   run_step configure ./configure --prefix="$prefix" --disable-shared --enable-static --disable-extra-programs --disable-doc ;;
        lame)   run_step configure ./configure --prefix="$prefix" --disable-shared --enable-static --disable-decoder --disable-gtktest --disable-frontend --disable-analyzer-hooks ;;
        flac)   run_step configure ./configure --prefix="$prefix" --disable-shared --enable-static --disable-oggtest --disable-vorbistest --disable-programs --disable-doxygen-docs --with-ogg="$prefix" ;;
      esac
      run_step make make -j"$(nproc)"
      run_step install make install
    )
    echo "  host proof ($opt): $name ok"
  done
  read -r url _ < <(src_of ffmpeg)
  PROOF_NAME="ffmpeg"; proof_step="fetch ffmpeg"
  tb="$PROOF/ffmpeg$(ext_of "$url")"; fetch_src ffmpeg "$tb"
  proof_step="extract ffmpeg"
  extract_src ffmpeg "$tb" "$PROOF/src/ffmpeg"
  # What ffmpeg's configure will see — printed, never fatal (run 51892237648: this probe asked
  # pkg-config for libmp3lame, which ships no .pc file, and with `set -e` the probe itself killed
  # the script before ffmpeg's configure ran). LAME is linked by name (--extra-libs), not by .pc.
  echo "  host proof ($opt): $prefix/lib/pkgconfig:"; ls -l "$prefix/lib/pkgconfig" 2>&1 | sed 's/^/    /'
  { PKG_CONFIG_PATH="$prefix/lib/pkgconfig" pkg-config --cflags --libs vorbisenc || echo "(pkg-config could not resolve vorbisenc)"; } 2>&1 | sed 's/^/    pkg-config vorbisenc: /'
  (
    cd "$PROOF/src/ffmpeg"
    export PKG_CONFIG_PATH="$prefix/lib/pkgconfig"
    run_step configure ./configure \
      --target-os=linux --arch=x86_64 \
      --prefix="$PROOF/install" \
      --enable-static --disable-shared --enable-small --disable-debug --disable-doc \
      --disable-ffprobe --disable-ffplay --disable-everything --disable-autodetect \
      --disable-x86asm \
      $(ffmpeg_enable_set) \
      --enable-libmp3lame --enable-libopus --enable-libvorbis \
      --extra-cflags="-Os -I$prefix/include" \
      --extra-ldflags="-L$prefix/lib -Wl,--gc-sections" \
      --extra-libs="-lmp3lame -lopus -lvorbis -logg -lm"
    run_step make make -j"$(nproc)"
    run_step install make install
  )
  trap - ERR
  echo "  host proof ($opt): ffmpeg ok ($(du -h "$PROOF/install/bin/ffmpeg" | cut -f1))"
}

echo "== host argv proof: the app's argv against all four chips =="
PROOF="$WORK/host-argv-proof"
host_proof -Os "$PROOF/os"
host_proof "$CODEC_OPT" "$PROOF/o2"
FF="$PROOF/o2/install/bin/ffmpeg"
T="$PROOF/run"; mkdir -p "$T"; cd "$T"
# A real 2 s WAV from python's stdlib — no runner-tooling dependency.
python3 - <<'PY'
import math, struct, wave
with wave.open("in.wav", "w") as w:
    w.setnchannels(1); w.setsampwidth(2); w.setframerate(44100)
    frames = bytearray()
    for i in range(44100 * 2):
        frames += struct.pack("<h", int(12000 * math.sin(2 * math.pi * 440 * i / 44100)))
    w.writeframes(bytes(frames))
PY
printf ';FFMETADATA1\ntitle=Argv Proof\nartist=Rism CI\n' > m.txt
# The app's argv shape: -progress pipe:1, the ffmetadata input, mapped metadata.
A="-hide_banner -nostdin -y -loglevel error -nostats -progress pipe:1 -i in.wav -f ffmetadata -i m.txt -map 0:a:0 -map_metadata 1"
"$FF" $A -c:a libmp3lame -b:a 320k -id3v2_version 3 -f mp3 out.mp3 >progress.log 2>&1 \
  || { echo "FAIL: the converter cannot run the app's argv (MP3)"; cat progress.log; exit 1; }
head -c 3 out.mp3 | grep -q "ID3" || { echo "FAIL: MP3 output has no ID3"; exit 1; }
"$FF" $A -c:a flac -f flac out.flac >progress.log 2>&1 \
  || { echo "FAIL: the converter cannot run the app's argv (FLAC)"; cat progress.log; exit 1; }
[ "$(head -c 4 out.flac)" = "fLaC" ] || { echo "FAIL: FLAC output is not a FLAC"; exit 1; }
"$FF" $A -c:a libopus -b:a 160k -f ogg out.opus >progress.log 2>&1 \
  || { echo "FAIL: the converter cannot run the app's argv (Opus)"; cat progress.log; exit 1; }
[ "$(head -c 4 out.opus)" = "OggS" ] || { echo "FAIL: Opus output is not an Ogg"; exit 1; }
"$FF" $A -c:a aac -b:a 256k -movflags +faststart -f ipod out.m4a >progress.log 2>&1 \
  || { echo "FAIL: the converter cannot run the app's argv (M4A)"; cat progress.log; exit 1; }
head -c 12 out.m4a | od -An -c | grep -q "f   t   y   p" || { echo "FAIL: M4A output is not an MP4"; exit 1; }
# The -progress pipe:1 blocks really arrive on stdout (run_ffmpeg parses them for the UI).
grep -q "progress=" progress.log || { echo "FAIL: no -progress blocks on stdout"; exit 1; }
echo "  argv proof ok: mp3 flac opus m4a, all with the app's argv, progress blocks seen"

echo "== audio converter sizes =="
for d in "$DEST"/*; do
  [ -f "$d/librism_ffmpeg.so" ] || continue
  du -h "$d/librism_ffmpeg.so" | awk -v a="$(basename "$d")" '{printf "  %-12s %s\n", a, $1}'
done
