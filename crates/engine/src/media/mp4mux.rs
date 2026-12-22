//! Muxes fragmented-MP4 tracks (the fMP4 renditions of an HLS or DASH stream) into one
//! progressive MP4, in Rust: no ffmpeg binary (there is none on Android), no dependency.
//!
//! A downloaded track is an init segment (`ftyp` + `moov` with `mvex`/`trex`) followed by
//! `moof` + `mdat` fragments. The fragments' sample tables (`tfhd`, `tfdt`, `trun`) are read
//! back here and turned into the classic tables (`stts`, `ctts`, `stss`, `stsc`, `stsz`,
//! `stco`/`co64`); the sample descriptions (`stsd`) and the media bytes are copied as they
//! are, so nothing is re-encoded. Subtitles are written as TTML `stpp` samples, which
//! Android's Media3, VLC and ffmpeg-based players all render.

/// Why a track could not be muxed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuxError {
    /// Not an ISO-BMFF file, or a box is cut off.
    Malformed,
    /// The samples are encrypted (DRM); they cannot be muxed as they are.
    Encrypted,
    /// Reading or writing the storage failed.
    Io,
}

impl From<std::io::Error> for MuxError {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            MuxError::Malformed
        } else {
            MuxError::Io
        }
    }
}

impl std::fmt::Display for MuxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            MuxError::Malformed => "malformed stream data",
            MuxError::Encrypted => "the stream is encrypted",
            MuxError::Io => "could not read or write the file",
        })
    }
}

impl From<MuxError> for crate::error::EngineError {
    fn from(e: MuxError) -> Self {
        crate::error::EngineError::Remux {
            message: e.to_string(),
        }
    }
}

/// A subtitle track to embed, in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleCue {
    pub begin: f64,
    pub end: f64,
    pub text: String,
}

/// One subtitle language: ISO 639 code (`"en"`, `"fa"`, `"pt-BR"`) and its cues.
#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleTrack {
    pub language: String,
    pub cues: Vec<SubtitleCue>,
}

// ---- byte reading --------------------------------------------------------------------------

type R<T> = Result<T, MuxError>;

fn u16_at(b: &[u8], o: usize) -> R<u16> {
    let s: [u8; 2] = b
        .get(o..o + 2)
        .ok_or(MuxError::Malformed)?
        .try_into()
        .unwrap();
    Ok(u16::from_be_bytes(s))
}

fn u8_at(b: &[u8], o: usize) -> R<u8> {
    b.get(o).copied().ok_or(MuxError::Malformed)
}

fn u32_at(b: &[u8], o: usize) -> R<u32> {
    let s: [u8; 4] = b
        .get(o..o + 4)
        .ok_or(MuxError::Malformed)?
        .try_into()
        .unwrap();
    Ok(u32::from_be_bytes(s))
}

fn u64_at(b: &[u8], o: usize) -> R<u64> {
    let s: [u8; 8] = b
        .get(o..o + 8)
        .ok_or(MuxError::Malformed)?
        .try_into()
        .unwrap();
    Ok(u64::from_be_bytes(s))
}

/// The direct children of a box payload: `(type, payload)`.
fn children(body: &[u8]) -> R<Vec<([u8; 4], &[u8])>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= body.len() {
        let mut size = u32_at(body, pos)? as u64;
        let mut header = 8usize;
        if size == 1 {
            size = u64_at(body, pos + 8)?;
            header = 16;
        }
        if size < header as u64 || pos as u64 + size > body.len() as u64 {
            return Err(MuxError::Malformed);
        }
        let end = pos + size as usize;
        let kind: [u8; 4] = body[pos + 4..pos + 8].try_into().unwrap();
        out.push((kind, &body[pos + header..end]));
        pos = end;
    }
    if pos != body.len() {
        return Err(MuxError::Malformed);
    }
    Ok(out)
}

fn child<'a>(body: &'a [u8], want: &[u8; 4]) -> R<Option<&'a [u8]>> {
    Ok(children(body)?
        .into_iter()
        .find(|(k, _)| k == want)
        .map(|(_, b)| b))
}

fn need<'a>(body: &'a [u8], want: &[u8; 4]) -> R<&'a [u8]> {
    child(body, want)?.ok_or(MuxError::Malformed)
}

/// `mdhd`'s language: three 5-bit letters after a leading zero bit (`"eng"` → 2007). Only a
/// three-letter code packs; anything else is "undetermined" (`"pt-BR"` is mapped earlier).
fn pack_lang(lang: &str) -> R<u16> {
    let bytes = lang.as_bytes();
    let pick = |c: u8| ((c.to_ascii_lowercase() - b'`') as u16) & 0x1F;
    let good = |c: u8| c.to_ascii_lowercase().is_ascii_lowercase();
    if bytes.len() != 3 || !bytes.iter().all(|&c| good(c)) {
        return Ok(pack_lang("und")?);
    }
    Ok((pick(bytes[0]) << 10) | (pick(bytes[1]) << 5) | pick(bytes[2]))
}

/// Where the track's own edit list starts its media (`elst.media_time`); 0 without one.
fn edit_start(trak: &[u8]) -> R<i64> {
    let Some(elst) = child(trak, b"edts")?.map(|e| need(e, b"elst")).transpose()? else {
        return Ok(0);
    };
    Ok(match u8_at(elst, 0)? {
        1 => u64_at(elst, 16)? as i64,
        _ => u32_at(elst, 12)? as i64,
    })
}

fn unpack_lang(packed: u16) -> [u8; 3] {
    let mut out = [b'u', b'n', b'd'];
    if packed == 0 {
        return out;
    }
    for (i, slot) in out.iter_mut().enumerate() {
        let c = ((packed >> (10 - 5 * i)) & 0x1F) as u8 + 0x60;
        if !c.is_ascii_lowercase() {
            return [b'u', b'n', b'd'];
        }
        *slot = c;
    }
    out
}

// ---- reading a track -------------------------------------------------------------------------

/// A sample is a sync sample (a keyframe) unless `sample_flags` says it is not: bit 16 is
/// `sample_is_non_sync_sample`, and bits 25-24 (`sample_depends_on`) say 1 when it is
/// predicted from another sample.
fn is_sync(flags: u32) -> bool {
    flags & 0x0001_0000 == 0 && (flags >> 24) & 3 != 1
}

/// A sample as its fragment declares it.
#[derive(Debug, Clone, Copy)]
struct Sample {
    /// Where the sample's bytes are in the track file.
    offset: u64,
    size: u32,
    /// Duration and composition offset (presentation minus decode time), in media units.
    duration: u32,
    cts: i32,
    sync: bool,
}

/// What a track file says about itself.
#[derive(Debug)]
struct Track {
    timescale: u32,
    /// ISO 639-2/T, three lowercase letters (`und` when the file says nothing usable).
    language: [u8; 3],
    /// `vide`, `soun`, `subt` or `text`.
    handler: [u8; 4],
    width: u32,
    height: u32,
    /// The `stsd` entry the samples use, as bytes.
    entry: Vec<u8>,
    /// Where the stream's own edit list starts the media (`elst.media_time`, media units):
    /// an encoder's priming, trimmed so playback starts at the first real sample.
    edit_start: i64,
    samples: Vec<Sample>,
}

/// The `trex` defaults a track's fragments fall back on.
#[derive(Debug, Default, Clone, Copy)]
struct Trex {
    duration: u32,
    size: u32,
    flags: u32,
}

/// The track's `trak` (in the init `moov`) and its `trex`.
fn parse_init(init: &[u8]) -> R<Track> {
    let mut moov = None;
    for (kind, body) in children(init)? {
        if kind == *b"moov" {
            moov = Some(body);
        }
    }
    let moov = moov.ok_or(MuxError::Malformed)?;
    // A stream with several tracks in one init segment (a muxed rendition) keeps the first.
    parse_trak(need(moov, b"trak")?)
}

/// One `trak` of a `moov`: an init segment's, or a progressive file's.
fn parse_trak(trak: &[u8]) -> R<Track> {
    let mdia = need(trak, b"mdia")?;
    let mdhd = need(mdia, b"mdhd")?;
    // Version 0: creation(4)+modification(4) put the timescale at 12 and the language at 20.
    // Version 1: both are 8 bytes, so the timescale is at 20 and the language at 32.
    let (timescale, packed_language) = match u8_at(mdhd, 0)? {
        0 => (u32_at(mdhd, 12)?, u16_at(mdhd, 20)?),
        1 => (u32_at(mdhd, 20)?, u16_at(mdhd, 32)?),
        _ => return Err(MuxError::Malformed),
    };
    let language = unpack_lang(packed_language);
    let hdlr = need(mdia, b"hdlr")?;
    let handler: [u8; 4] = hdlr.get(8..12).ok_or(MuxError::Malformed)?.try_into().unwrap();
    let stsd = need(need(need(mdia, b"minf")?, b"stbl")?, b"stsd")?;
    let entry_type = stsd.get(12..16).ok_or(MuxError::Malformed)?;
    if matches!(entry_type, b"encv" | b"enca" | b"encs" | b"enst") || child(trak, b"sinf")?.is_some() {
        return Err(MuxError::Encrypted);
    }
    // Which entry a sample uses is declared per fragment; one entry is all this reads.
    if u32_at(stsd, 4)? != 1 {
        return Err(MuxError::Malformed);
    }
    let entry = stsd[8..].to_vec();
    let tkhd = need(trak, b"tkhd")?;
    let (width, height) = match u8_at(tkhd, 0)? {
        0 => (u32_at(tkhd, 76)? >> 16, u32_at(tkhd, 80)? >> 16),
        _ => (u32_at(tkhd, 88)? >> 16, u32_at(tkhd, 92)? >> 16),
    };
    Ok(Track {
        timescale,
        language,
        handler,
        width,
        height,
        entry,
        edit_start: edit_start(trak)?,
        samples: Vec::new(),
    })
}

/// The defaults `mvex` holds for the track (`trex`).
fn parse_trex(init: &[u8], track_id: u32) -> R<Trex> {
    let moov = need(init, b"moov")?;
    let mut trex = Trex::default();
    if let Some(mvex) = child(moov, b"mvex")? {
        for (kind, body) in children(mvex)? {
            if kind == *b"trex" && u32_at(body, 4)? == track_id {
                trex = Trex {
                    duration: u32_at(body, 12)?,
                    size: u32_at(body, 16)?,
                    flags: u32_at(body, 20)?,
                };
            }
        }
    }
    Ok(trex)
}

/// Largest `moof` read into memory (one holding thousands of samples is still KBs).
const MAX_MOOF: u64 = 64 << 20;

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The box at `pos` in `f`: `(type, payload offset, payload length)`, or `None` at a clean end.
fn next_box(f: &mut File, pos: u64) -> R<Option<([u8; 4], u64, u64)>> {
    f.seek(SeekFrom::Start(pos))?;
    let mut head = [0u8; 8];
    match f.read_exact(&mut head) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let mut size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
    let mut header = 8u64;
    if size == 1 {
        let mut ext = [0u8; 8];
        f.read_exact(&mut ext)?;
        size = u64::from_be_bytes(ext);
        header = 16;
    }
    let kind: [u8; 4] = head[4..8].try_into().unwrap();
    if size < header || pos.checked_add(size).is_none() {
        return Err(MuxError::Malformed);
    }
    Ok(Some((kind, pos + header, size - header)))
}

/// The payload of the box at `at`, bounded so a broken length can't ask for all the memory.
fn read_payload(f: &mut File, at: u64, len: u64) -> R<Vec<u8>> {
    if len > MAX_MOOF {
        return Err(MuxError::Malformed);
    }
    f.seek(SeekFrom::Start(at))?;
    let mut buf = vec![0u8; len as usize];
    f.read_exact(&mut buf)?;
    Ok(buf)
}

/// Adds the samples the `moof` at `moof_offset` declares for `track_id` to `out`.
fn parse_moof(
    moof: &[u8],
    moof_offset: u64,
    track_id: u32,
    trex: &Trex,
    out: &mut Vec<Sample>,
) -> R<()> {
    for (kind, traf) in children(moof)? {
        if kind != *b"traf" {
            continue;
        }
        for (k, _) in children(traf)? {
            if matches!(&k, b"senc" | b"saiz" | b"saio") {
                return Err(MuxError::Encrypted);
            }
        }
        let tfhd = need(traf, b"tfhd")?;
        let flags = u32_at(tfhd, 0)? & 0x00FF_FFFF;
        if u32_at(tfhd, 4)? != track_id {
            continue;
        }
        let mut p = 8usize;
        let mut base = None;
        if flags & 0x1 != 0 {
            base = Some(u64_at(tfhd, p)?);
            p += 8;
        }
        let mut description_index = 1u32;
        if flags & 0x2 != 0 {
            description_index = u32_at(tfhd, p)?;
            p += 4;
        }
        let mut defaults = *trex;
        if flags & 0x8 != 0 {
            defaults.duration = u32_at(tfhd, p)?;
            p += 4;
        }
        if flags & 0x10 != 0 {
            defaults.size = u32_at(tfhd, p)?;
            p += 4;
        }
        if flags & 0x20 != 0 {
            defaults.flags = u32_at(tfhd, p)?;
        }
        if description_index != 1 {
            // Which `stsd` entry a sample uses: this muxer copies one.
            return Err(MuxError::Malformed);
        }
        // Without an explicit base, the data starts at the `moof` itself
        // (`default-base-is-moof`, the form every HLS packager writes).
        let base = base.unwrap_or(moof_offset);
        // A `trun` without its own data offset goes on where the previous one ended.
        let mut cursor = base;
        for (kind, trun) in children(traf)? {
            if kind != *b"trun" {
                continue;
            }
            let version = u8_at(trun, 0)?;
            let tflags = u32_at(trun, 0)? & 0x00FF_FFFF;
            let count = u32_at(trun, 4)? as usize;
            let mut q = 8usize;
            let mut data_offset = 0i32;
            if tflags & 0x1 != 0 {
                data_offset = u32_at(trun, q)? as i32;
                q += 4;
            }
            let mut first_flags = None;
            if tflags & 0x4 != 0 {
                first_flags = Some(u32_at(trun, q)?);
                q += 4;
            }
            if tflags & 0x1 != 0 {
                cursor = base.wrapping_add(data_offset as i64 as u64);
            }
            for i in 0..count {
                let mut s = Sample {
                    offset: cursor,
                    size: defaults.size,
                    duration: defaults.duration,
                    cts: 0,
                    sync: is_sync(defaults.flags),
                };
                if tflags & 0x000_100 != 0 {
                    s.duration = u32_at(trun, q)?;
                    q += 4;
                }
                if tflags & 0x000_200 != 0 {
                    s.size = u32_at(trun, q)?;
                    q += 4;
                }
                if tflags & 0x000_400 != 0 {
                    s.sync = is_sync(u32_at(trun, q)?);
                    q += 4;
                }
                if tflags & 0x000_800 != 0 {
                    // Version 1 offsets are signed; a version 0 offset is read unsigned.
                    s.cts = if version == 0 {
                        u32_at(trun, q)? as i32
                    } else {
                        u32_at(trun, q)? as i32
                    };
                    q += 4;
                }
                if i == 0
                    && let Some(f0) = first_flags
                {
                    s.sync = is_sync(f0);
                }
                out.push(s);
                cursor = cursor.wrapping_add(s.size as u64);
            }
        }
    }
    Ok(())
}

/// The id the init's `trak` has, which its fragments repeat in `tfhd.track_ID`.
fn track_id(init: &[u8]) -> R<u32> {
    let tkhd = need(need(need(init, b"moov")?, b"trak")?, b"tkhd")?;
    match u8_at(tkhd, 0)? {
        0 => u32_at(tkhd, 12),
        _ => u32_at(tkhd, 20),
    }
}

/// Reads one track file: its init segment (everything before the first fragment), then
/// the samples of every `moof`. The `mdat`s are only stepped over: a track of many GB is
/// read in KBs.
fn read_track(path: &Path) -> R<Track> {
    let mut f = File::open(path)?;
    let file_len = f.metadata()?.len();
    let mut init: Vec<u8> = Vec::new();
    let mut track: Option<Track> = None;
    let mut trex = Trex::default();
    let mut id = 0u32;
    let mut pos = 0u64;
    while let Some((kind, at, len)) = next_box(&mut f, pos)? {
        if track.is_none() && matches!(&kind, b"moof" | b"mdat") {
            id = track_id(&init)?;
            trex = parse_trex(&init, id)?;
            track = Some(parse_init(&init)?);
        }
        match &kind {
            b"moof" => {
                let moof = read_payload(&mut f, at, len)?;
                let t = track.as_mut().ok_or(MuxError::Malformed)?;
                parse_moof(&moof, pos, id, &trex, &mut t.samples)?;
            }
            b"mdat" => {}
            _ if track.is_none() => {
                // The init segment keeps its boxes whole, header included.
                init.extend_from_slice(&read_payload(&mut f, pos, len + (at - pos))?);
            }
            _ => {}
        }
        pos = at + len;
    }
    let track = track.ok_or(MuxError::Malformed)?;
    for s in &track.samples {
        if s.offset.checked_add(s.size as u64).is_none_or(|end| end > file_len) {
            return Err(MuxError::Malformed);
        }
    }
    Ok(track)
}

// ---- writing --------------------------------------------------------------------------------

/// A box under construction: `start`, fields, `end` (which writes the size).
struct W(Vec<u8>, Vec<usize>);

/// The identity matrix of `tkhd`/`mvhd`, as fixed-point 16.16 and 2.30.
const MATRIX: [u8; 36] = [
    0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, //
    0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, //
    0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0, 0, 0,
];

impl W {
    fn new() -> Self {
        Self(Vec::new(), Vec::new())
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn raw(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
    /// A full box's version and flags.
    fn full(&mut self, version: u8, flags: u32) {
        self.u8(version);
        self.u8((flags >> 16) as u8);
        self.u8((flags >> 8) as u8);
        self.u8(flags as u8);
    }
    fn start(&mut self, kind: &[u8; 4]) {
        self.1.push(self.0.len());
        self.u32(0);
        self.raw(kind);
    }
    fn end(&mut self) {
        let at = self.1.pop().expect("no box is open");
        let size = self.0.len() - at;
        self.0[at..at + 4].copy_from_slice(&(size as u32).to_be_bytes());
    }
    fn boxed(&mut self, kind: &[u8; 4], f: impl FnOnce(&mut W)) {
        self.start(kind);
        f(self);
        self.end();
    }
    fn done(self) -> Vec<u8> {
        self.0
    }
}

/// `stts`: sample durations, run-length encoded.
fn stts(samples: &[Sample]) -> Vec<u8> {
    let mut w = W::new();
    w.start(b"stts");
    w.full(0, 0);
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for s in samples {
        match runs.last_mut() {
            Some(last) if last.1 == s.duration => last.0 += 1,
            _ => runs.push((1, s.duration)),
        }
    }
    w.u32(runs.len() as u32);
    for (count, delta) in runs {
        w.u32(count);
        w.u32(delta);
    }
    w.end();
    w.done()
}

/// `stsc`: one chunk per fragment's worth of samples isn't tracked, so one chunk holds the
/// whole track (a track is written as one contiguous run).
fn stsc(samples: &[Sample]) -> Vec<u8> {
    let mut w = W::new();
    w.start(b"stsc");
    w.full(0, 0);
    w.u32(1);
    w.u32(1);
    w.u32(samples.len() as u32);
    w.u32(1);
    w.end();
    w.done()
}

/// `stsz`: every sample's size.
fn stsz(samples: &[Sample]) -> Vec<u8> {
    let mut w = W::new();
    w.start(b"stsz");
    w.full(0, 0);
    w.u32(0);
    w.u32(samples.len() as u32);
    for s in samples {
        w.u32(s.size);
    }
    w.end();
    w.done()
}

/// `stco` (or `co64` past 4 GiB): where each chunk starts.
fn stco(offset: u64) -> Vec<u8> {
    let mut w = W::new();
    let co64 = offset > u32::MAX as u64;
    w.start(if co64 { b"co64" } else { b"stco" });
    w.full(0, 0);
    w.u32(1);
    if co64 {
        w.u64(offset);
    } else {
        w.u32(offset as u32);
    }
    w.end();
    w.done()
}

/// `ctts`: the composition offsets as the stream declares them (decode → presentation).
/// Version 1 (signed) when one is negative, version 0 otherwise. Where presentation starts
/// is the edit list's job ([`edts`]).
fn ctts(samples: &[Sample]) -> Option<Vec<u8>> {
    if samples.iter().all(|s| s.cts == 0) {
        return None;
    }
    let signed = samples.iter().any(|s| s.cts < 0);
    // Run-length encoded, like `stts`: consecutive samples with one offset share an entry.
    let mut runs: Vec<(u32, i32)> = Vec::new();
    for s in samples {
        match runs.last_mut() {
            Some(last) if last.1 == s.cts => last.0 += 1,
            _ => runs.push((1, s.cts)),
        }
    }
    let mut w = W::new();
    w.start(b"ctts");
    w.full(u8::from(signed), 0);
    w.u32(runs.len() as u32);
    for (count, offset) in runs {
        w.u32(count);
        if signed {
            w.i32(offset);
        } else {
            w.u32(offset as u32);
        }
    }
    w.end();
    Some(w.done())
}

/// The earliest composition offset of the track.
fn min_cts(samples: &[Sample]) -> i32 {
    samples.iter().map(|s| s.cts).min().unwrap_or(0)
}

/// `edts`/`elst`: where presentation starts, so the first frame shows at time 0. With
/// B-frames the first sample decodes before it is shown (`start_cts`); a stream whose first
/// shown frame comes later than its first decoded one (negative offsets) starts with an
/// empty edit.
fn edts(
    samples: &[Sample],
    media_duration: u64,
    movie_timescale: u32,
    media_timescale: u32,
    source_start: i64,
) -> Option<Vec<u8>> {
    let min = min_cts(samples);
    let start = samples.first()?.cts;
    // Nothing to shift: every frame is shown when it decodes, and the stream trims nothing.
    if min == 0 && start == 0 && source_start <= 0 {
        return None;
    }
    // (segment_duration in movie units, media_time in media units): an optional empty
    // edit of `-min` first, then the media from `start - min`.
    // The stream's own start (an encoder's priming) is kept, and never less than the
    // composition delay of the first frame.
    let (empty, media_time) = if min < 0 {
        (-min as u64, start - min)
    } else {
        (0, start.max(source_start as i32))
    };
    let mut w = W::new();
    w.start(b"edts");
    w.boxed(b"elst", |w| {
        w.full(1, 0);
        w.u32(u32::from(empty > 0) + 1);
        if empty > 0 {
            w.u64(empty * movie_timescale as u64 / media_timescale as u64);
            w.i64(-1);
            w.u32(1 << 16);
        }
        w.u64(media_duration * movie_timescale as u64 / media_timescale as u64);
        w.i64(media_time as i64);
        w.u32(1 << 16);
    });
    w.end();
    Some(w.done())
}

/// `stss`: the sync samples (1-based). `None` when every sample is one.
fn stss(samples: &[Sample]) -> Option<Vec<u8>> {
    let sync: Vec<u32> = samples
        .iter()
        .enumerate()
        .filter(|(_, s)| s.sync)
        .map(|(i, _)| i as u32 + 1)
        .collect();
    if sync.len() == samples.len() {
        return None;
    }
    let mut w = W::new();
    w.start(b"stss");
    w.full(0, 0);
    w.u32(sync.len() as u32);
    for i in sync {
        w.u32(i);
    }
    w.end();
    Some(w.done())
}

/// One track of the output file: its metadata and where its samples landed in the `mdat`.
struct OutTrack {
    timescale: u32,
    language: [u8; 3],
    handler: [u8; 4],
    width: u32,
    height: u32,
    entry: Vec<u8>,
    edit_start: i64,
    samples: Vec<Sample>,
}

/// The `trak` of one track.
fn trak(t: &OutTrack, id: u32, movie_timescale: u32) -> Vec<u8> {
    let media_duration: u64 = t.samples.iter().map(|s| s.duration as u64).sum();
    let movie_duration = media_duration * movie_timescale as u64 / t.timescale.max(1) as u64;
    let mut w = W::new();
    w.start(b"trak");
    w.boxed(b"tkhd", |w| {
        // Flags 7: enabled, in the movie, in the preview.
        w.full(0, 7);
        w.u32(0);
        w.u32(0);
        w.u32(id);
        w.u32(0);
        w.u32(movie_duration as u32);
        w.raw(&[0; 8]);
        w.u16(0);
        w.u16(0);
        w.u16(0);
        w.u16(0);
        w.raw(&MATRIX);
        w.u32(t.width << 16);
        w.u32(t.height << 16);
    });
    if let Some(edts) = edts(&t.samples, media_duration, movie_timescale, t.timescale, t.edit_start) {
        w.raw(&edts);
    }
    w.boxed(b"mdia", |w| {
        w.boxed(b"mdhd", |w| {
            w.full(0, 0);
            w.u32(0);
            w.u32(0);
            w.u32(t.timescale);
            w.u32(media_duration as u32);
            w.u16(pack_lang(&String::from_utf8_lossy(&t.language)).unwrap_or(0));
            w.u16(0);
        });
        w.boxed(b"hdlr", |w| {
            w.full(0, 0);
            w.u32(0);
            w.raw(&t.handler);
            w.raw(&[0; 12]);
            w.raw(b"h\0");
        });
        w.boxed(b"minf", |w| {
            match &t.handler {
                b"vide" => w.boxed(b"vmhd", |w| {
                    w.full(0, 1);
                    w.raw(&[0; 8]);
                }),
                b"soun" => w.boxed(b"smhd", |w| {
                    w.full(0, 0);
                    w.u32(0);
                }),
                _ => w.boxed(b"nmhd", |w| {
                    w.full(0, 0);
                }),
            }
            w.boxed(b"dinf", |w| {
                w.boxed(b"dref", |w| {
                    w.full(0, 0);
                    w.u32(1);
                    w.boxed(b"url ", |w| {
                        w.full(0, 1);
                    });
                });
            });
            w.boxed(b"stbl", |w| {
                w.start(b"stsd");
                w.full(0, 0);
                w.u32(1);
                w.raw(&t.entry);
                w.end();
                w.raw(&stts(&t.samples));
                if let Some(c) = ctts(&t.samples) {
                    w.raw(&c);
                }
                if let Some(s) = stss(&t.samples) {
                    w.raw(&s);
                }
                w.raw(&stsc(&t.samples));
                w.raw(&stsz(&t.samples));
                w.raw(&stco(t.samples.first().map(|s| s.offset).unwrap_or(0)));
            });
        });
    });
    w.end();
    w.done()
}

/// The `moov` of every track.
fn moov(tracks: &[OutTrack]) -> Vec<u8> {
    let movie_timescale = 1000;
    let movie_duration = tracks
        .iter()
        .map(|t| {
            let d: u64 = t.samples.iter().map(|s| s.duration as u64).sum();
            d * movie_timescale as u64 / t.timescale.max(1) as u64
        })
        .max()
        .unwrap_or(0);
    let mut w = W::new();
    w.start(b"moov");
    // Version 0, 100 bytes: rate 1.0, volume 1.0, the identity matrix, next track id.
    w.boxed(b"mvhd", |w| {
        w.full(0, 0);
        w.u32(0);
        w.u32(0);
        w.u32(movie_timescale);
        w.u32(movie_duration as u32);
        w.u32(0x0001_0000);
        w.u16(0x0100);
        w.u16(0);
        w.raw(&MATRIX);
        w.raw(&[0; 24]);
        w.u32(tracks.len() as u32 + 1);
    });
    for (i, t) in tracks.iter().enumerate() {
        w.raw(&trak(t, i as u32 + 1, movie_timescale));
    }
    w.end();
    w.done()
}

/// The `stsd` entry of a TTML subtitle track.
fn stpp_entry(namespace: &str) -> Vec<u8> {
    let mut w = W::new();
    w.start(b"stpp");
    w.raw(&[0; 6]);
    w.u16(1);
    // Namespace, then an empty schema and an empty auxiliary MIME type: each ends in NUL.
    w.raw(namespace.as_bytes());
    w.u8(0);
    w.u8(0);
    w.end();
    w.done()
}

/// `TTML` of one cue, as one sample. The clock time form is what every player's TTML parser
/// reads (`HH:MM:SS.mmm`); text is escaped and line breaks become `<br/>`.
fn ttml_sample(cue: &SubtitleCue) -> Vec<u8> {
    fn clock(t: f64) -> String {
        let ms = (t.max(0.0) * 1000.0).round() as u64;
        format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    }
    fn esc(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }
    let text: String = cue.text.split('\n').map(esc).collect::<Vec<_>>().join("<br/>");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><tt xmlns=\"http://www.w3.org/ns/ttml\"><body><div><p begin=\"{}\" end=\"{}\">{}</p></div></body></tt>",
        clock(cue.begin),
        clock(cue.end),
        text
    )
    .into_bytes()
}

/// ISO 639-1 → 639-2/T for the languages streams and subtitles come in.
fn iso639_2(code: &str) -> [u8; 3] {
    const M: &[(&str, &str)] = &[
        ("en", "eng"), ("fa", "fas"), ("de", "deu"), ("fr", "fra"), ("es", "spa"), ("it", "ita"),
        ("el", "ell"), ("ar", "ara"), ("pt", "por"), ("ru", "rus"), ("tr", "tur"), ("zh", "zho"),
        ("ja", "jpn"), ("ko", "kor"), ("hi", "hin"), ("nl", "nld"), ("pl", "pol"), ("sv", "swe"),
        ("uk", "ukr"), ("he", "heb"), ("cs", "ces"), ("da", "dan"), ("fi", "fin"), ("no", "nor"),
        ("id", "ind"), ("ms", "msa"), ("vi", "vie"), ("th", "tha"), ("ur", "urd"), ("bn", "ben"),
        ("ta", "tam"), ("te", "tel"), ("mr", "mar"), ("gu", "guj"), ("kn", "kan"), ("ml", "mal"),
        ("sw", "swa"), ("hu", "hun"), ("ro", "ron"), ("bg", "bul"), ("sr", "srp"), ("hr", "hrv"),
        ("sk", "slk"), ("sl", "slv"), ("lt", "lit"), ("lv", "lav"), ("et", "est"), ("ca", "cat"),
        ("eu", "eus"), ("gl", "glg"), ("is", "isl"), ("af", "afr"), ("sq", "sqi"), ("hy", "hye"),
        ("az", "aze"), ("kk", "kaz"), ("uz", "uzb"), ("ne", "nep"), ("si", "sin"), ("my", "mya"),
        ("km", "khm"), ("lo", "lao"), ("ka", "kat"), ("mk", "mkd"), ("bs", "bos"), ("tl", "tgl"),
    ];
    let c = code.split('-').next().unwrap_or("").to_ascii_lowercase();
    if c.len() == 3 && c.bytes().all(|b| b.is_ascii_lowercase()) {
        return *c.as_bytes().first_chunk::<3>().unwrap();
    }
    M.iter()
        .find(|(a, _)| *a == c)
        .map(|(_, b)| *b.as_bytes().first_chunk::<3>().unwrap())
        .unwrap_or(*b"und")
}

/// The tracks of a progressive MP4 (an ordinary `.mp4` file): its `moov` tables read back
/// into the same shape a fragmented track is read into.
fn read_progressive(path: &Path) -> R<Vec<Track>> {
    let mut f = File::open(path)?;
    let file_len = f.metadata()?.len();
    let mut pos = 0u64;
    let mut moov = None;
    while let Some((kind, at, len)) = next_box(&mut f, pos)? {
        if kind == *b"moof" {
            return Err(MuxError::Malformed);
        }
        if kind == *b"moov" {
            moov = Some(read_payload(&mut f, at, len)?);
        }
        pos = at + len;
    }
    let moov = moov.ok_or(MuxError::Malformed)?;
    let mut out = Vec::new();
    for (kind, trak) in children(&moov)? {
        if kind != *b"trak" {
            continue;
        }
        let mut track = parse_trak(trak)?;
            let stbl = need(need(need(trak, b"mdia")?, b"minf")?, b"stbl")?;
            // Sample sizes.
            let stsz = need(stbl, b"stsz")?;
            let n = u32_at(stsz, 8)? as usize;
            let fixed = u32_at(stsz, 4)?;
            let size_of = |i: usize| -> R<u32> {
                if fixed != 0 {
                    Ok(fixed)
                } else {
                    u32_at(stsz, 12 + i * 4)
                }
            };
            // Durations, expanded from their runs.
            let stts = need(stbl, b"stts")?;
            let mut durs = Vec::with_capacity(n);
            for i in 0..u32_at(stts, 4)? as usize {
                let o = 8 + i * 8;
                let (count, delta) = (u32_at(stts, o)? as usize, u32_at(stts, o + 4)?);
                durs.extend(std::iter::repeat_n(delta, count));
            }
            if durs.len() != n {
                return Err(MuxError::Malformed);
            }
            // Composition offsets (absent: all zero).
            let cts: Vec<i32> = match child(stbl, b"ctts")? {
                Some(ctts) => {
                    let signed = u8_at(ctts, 0)? == 1;
                    let mut v = Vec::with_capacity(n);
                    for i in 0..u32_at(ctts, 4)? as usize {
                        let o = 8 + i * 8;
                        let (count, raw) = (u32_at(ctts, o)? as usize, u32_at(ctts, o + 4)?);
                        let raw = if signed { raw as i32 } else { raw as i32 };
                        v.extend(std::iter::repeat_n(raw, count));
                    }
                    v
                }
                None => vec![0; n],
            };
            if cts.len() != n {
                return Err(MuxError::Malformed);
            }
            // Sync samples (absent: every sample is one).
            let sync: Vec<bool> = match child(stbl, b"stss")? {
                Some(stss) => {
                    let list: Vec<u32> =
                        (0..u32_at(stss, 4)? as usize).map(|i| u32_at(stss, 8 + i * 4)).collect::<R<_>>()?;
                    (1..=n as u32).map(|i| list.contains(&i)).collect()
                }
                None => vec![true; n],
            };
            // Chunks → sample offsets.
            let stsc = need(stbl, b"stsc")?;
            let (chunk_tab, co64) = match child(stbl, b"stco")? {
                Some(t) => (t, false),
                None => (need(stbl, b"co64")?, true),
            };
            let chunk_offset = |i: usize| -> R<u64> {
                if co64 {
                    u64_at(chunk_tab, 8 + i * 8)
                } else {
                    Ok(u32_at(chunk_tab, 8 + i * 4)? as u64)
                }
            };
            let entries = u32_at(stsc, 4)? as usize;
            let mut samples = Vec::with_capacity(n);
            let mut chunk = 0usize;
            for e in 0..entries {
                let o = 8 + e * 12;
                let per_chunk = u32_at(stsc, o + 4)? as usize;
                let until = if e + 1 < entries {
                    (u32_at(stsc, o + 12)? as usize).saturating_sub(1)
                } else {
                    usize::MAX
                };
                while chunk < until && samples.len() < n {
                    let mut offset = chunk_offset(chunk)?;
                    for _ in 0..per_chunk {
                        let i = samples.len();
                        if i >= n {
                            break;
                        }
                        let size = size_of(i)?;
                        samples.push(Sample { offset, size, duration: durs[i], cts: cts[i], sync: sync[i] });
                        offset += size as u64;
                    }
                    chunk += 1;
                }
            }
            if samples.len() != n {
                return Err(MuxError::Malformed);
            }
            for s in &samples {
                if s.offset.checked_add(s.size as u64).is_none_or(|end| end > file_len) {
                    return Err(MuxError::Malformed);
                }
            }
            track.samples = samples;
            out.push(track);
    }
    if out.is_empty() {
        return Err(MuxError::Malformed);
    }
    Ok(out)
}

/// Writes `video` out again with the `subs` embedded: its own tracks byte for byte.
pub fn embed_subtitles(video: &Path, subs: &[SubtitleTrack], out: &Path) -> Result<(), MuxError> {
    let tracks = read_progressive(video)?;
    let sources: Vec<File> = tracks.iter().map(|_| File::open(video)).collect::<std::io::Result<_>>()?;
    let mut out_tracks: Vec<OutTrack> = tracks
        .into_iter()
        .map(|t| OutTrack {
            timescale: t.timescale,
            language: t.language,
            handler: t.handler,
            width: t.width,
            height: t.height,
            entry: t.entry,
            edit_start: t.edit_start,
            samples: t.samples,
        })
        .collect();
    let n_media = out_tracks.len();
    let mut texts: Vec<Vec<Vec<u8>>> = Vec::new();
    for s in subs {
        let docs: Vec<Vec<u8>> = s.cues.iter().map(ttml_sample).collect();
        if docs.is_empty() {
            continue;
        }
        texts.push(docs.clone());
        out_tracks.push(OutTrack {
            timescale: 1000,
            language: iso639_2(&s.language),
            handler: *b"subt",
            width: 0,
            height: 0,
            entry: stpp_entry("http://www.w3.org/ns/ttml"),
            edit_start: 0,
            samples: s
                .cues
                .iter()
                .zip(&docs)
                .map(|(c, doc)| Sample {
                    offset: 0,
                    size: doc.len() as u32,
                    duration: ((c.end - c.begin).max(0.0) * 1000.0).round() as u32,
                    cts: 0,
                    sync: true,
                })
                .collect(),
        });
    }
    let mut sources = sources;
    let mut tmp = out.as_os_str().to_os_string();
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    let mut f = File::create(&tmp)?;
    let result = write_file(&mut f, &mut out_tracks, &mut sources, &texts);
    drop(f);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    let _ = n_media;
    std::fs::rename(&tmp, out)?;
    Ok(())
}

/// Writes `out` as one progressive MP4 of the `tracks` files and the `subs` subtitle tracks.
/// Writes `out` as one progressive MP4 of the `tracks` files and the `subs` subtitle tracks.
/// The media bytes are copied as they are; nothing is decoded. A failure leaves no `out`.
pub fn mux(tracks: &[PathBuf], subs: &[SubtitleTrack], out: &Path) -> Result<(), MuxError> {
    let mut out_tracks: Vec<OutTrack> = Vec::new();
    let mut sources: Vec<File> = Vec::new();
    for path in tracks {
        let t = read_track(path)?;
        if t.samples.is_empty() {
            return Err(MuxError::Malformed);
        }
        sources.push(File::open(path)?);
        out_tracks.push(OutTrack {
            timescale: t.timescale,
            language: t.language,
            handler: t.handler,
            width: t.width,
            height: t.height,
            entry: t.entry,
            edit_start: t.edit_start,
            samples: t.samples,
        });
    }
    // A subtitle track's samples are TTML documents, written in place of file bytes.
    let mut texts: Vec<Vec<Vec<u8>>> = Vec::new();
    for s in subs {
        let docs: Vec<Vec<u8>> = s.cues.iter().map(ttml_sample).collect();
        if docs.is_empty() {
            continue;
        }
        texts.push(docs.clone());
        out_tracks.push(OutTrack {
            timescale: 1000,
            language: iso639_2(&s.language),
            handler: *b"subt",
            width: 0,
            height: 0,
            entry: stpp_entry("http://www.w3.org/ns/ttml"),
            edit_start: 0,
            samples: s
                .cues
                .iter()
                .zip(&docs)
                .map(|(c, doc)| Sample {
                    offset: 0,
                    size: doc.len() as u32,
                    duration: ((c.end - c.begin).max(0.0) * 1000.0).round() as u32,
                    cts: 0,
                    sync: true,
                })
                .collect(),
        });
    }
    if out_tracks.is_empty() {
        return Err(MuxError::Malformed);
    }
    // Written beside `out` and renamed into place whole: no half file is ever the result.
    let mut tmp = out.as_os_str().to_os_string();
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    let mut f = File::create(&tmp)?;
    let result = write_file(&mut f, &mut out_tracks, &mut sources, &texts);
    drop(f);
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, out)?;
    Ok(())
}

/// `ftyp`, then the `mdat` with every sample, then the `moov` that points into it. Each
/// track's samples sit in one run, so each track has one chunk.
fn write_file(
    f: &mut File,
    tracks: &mut [OutTrack],
    sources: &mut [File],
    texts: &[Vec<Vec<u8>>],
) -> R<()> {
    let mut w = W::new();
    w.boxed(b"ftyp", |w| {
        w.raw(b"isom");
        w.u32(512);
        w.raw(b"isomiso2avc1mp41");
    });
    let total: u64 = tracks
        .iter()
        .map(|t| t.samples.iter().map(|s| s.size as u64).sum::<u64>())
        .sum();
    // An `mdat` over 4 GiB needs a 64-bit size. The size is known before the payload
    // streams out, so the header is written whole.
    let largesize = total > u32::MAX as u64 - 16;
    if largesize {
        w.u32(1);
        w.raw(b"mdat");
        w.u64(total + 16);
    } else {
        w.u32(total as u32 + 8);
        w.raw(b"mdat");
    }
    let mut pos = w.0.len() as u64;
    f.write_all(&w.0)?;
    let mut buf = vec![0u8; 1 << 20];
    for (ti, t) in tracks.iter_mut().enumerate() {
        let is_text = t.handler == *b"subt";
        for (si, s) in t.samples.iter_mut().enumerate() {
            let (from, len) = (s.offset, s.size as u64);
            s.offset = pos;
            pos += len;
            if is_text {
                f.write_all(&texts[ti - sources.len()][si])?;
            } else {
                let src = &mut sources[ti];
                src.seek(SeekFrom::Start(from))?;
                copy_range(src, len, f, &mut buf)?;
            }
        }
    }
    f.write_all(&moov(tracks))?;
    Ok(())
}

/// Copies `len` bytes from `src` to `dst` through `buf`.
fn copy_range(src: &mut File, len: u64, dst: &mut File, buf: &mut [u8]) -> R<()> {
    let mut left = len;
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        src.read_exact(&mut buf[..n])?;
        dst.write_all(&buf[..n])?;
        left -= n as u64;
    }
    Ok(())
}
/// The text of a subtitle file: UTF-8, or UTF-16 with a byte-order mark.
fn decode_text(bytes: &[u8]) -> R<String> {
    let strip = |s: String| s.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(s);
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let big = bytes[0] == 0xFE;
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
            .collect();
        return Ok(strip(
            String::from_utf16(&units).map_err(|_| MuxError::Malformed)?,
        ));
    }
    let text = String::from_utf8_lossy(bytes).into_owned();
    Ok(strip(text.trim_start_matches('\u{feff}').to_string()))
}

/// `00:01:02,345`, `00:01:02.345` or `01:02.345` (WebVTT's short form) in seconds.
fn stamp(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    // Read from the right: seconds are last, the minutes and hours come before them.
    let mut parts = s.split(':').map(|p| p.trim().parse::<f64>().ok()).collect::<Vec<_>>();
    let secs = parts.pop()??;
    let mins = parts.pop().unwrap_or(Some(0.0))?;
    let hours = parts.pop().unwrap_or(Some(0.0))?;
    Some(hours * 3600.0 + mins * 60.0 + secs)
}

/// `<i>`, `<font ...>` and `{\\an8}` styling are dropped; the words stay.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in line.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            '{' => in_tag = true,
            '}' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.trim().to_string()
}

/// SRT or WebVTT text as cues (one language, `und`: the file doesn't say).
pub fn parse_srt_vtt(bytes: &[u8]) -> Result<Vec<SubtitleCue>, MuxError> {
    let text = decode_text(bytes)?;
    let mut cues = Vec::new();
    // The cue being collected: its times, and its lines.
    let mut open: Option<(f64, f64, Vec<String>)> = None;
    let flush = |open: &mut Option<(f64, f64, Vec<String>)>, cues: &mut Vec<SubtitleCue>| {
        if let Some((begin, end, lines)) = open.take()
            && !lines.is_empty()
        {
            cues.push(SubtitleCue { begin, end: if end > begin { end } else { begin }, text: lines.join("\n") });
        }
    };
    for raw in text.lines() {
        let line = raw.trim();
        if let Some((a, b)) = line.split_once("-->") {
            flush(&mut open, &mut cues);
            // WebVTT puts cue settings after the end time; SRT ends the line there.
            let end_str = b.split_whitespace().next().unwrap_or("");
            open = Some((stamp(a).unwrap_or(0.0), stamp(end_str).unwrap_or(0.0), Vec::new()));
            continue;
        }
        if line.is_empty() {
            flush(&mut open, &mut cues);
            continue;
        }
        let words = plain(line);
        if !words.is_empty()
            && let Some((_, _, lines)) = open.as_mut()
        {
            lines.push(words);
        }
    }
    flush(&mut open, &mut cues);
    Ok(cues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn children_walks_a_box_payload() {
        // [ftyp: 8 bytes][moov: 12 bytes] and a trailing byte is malformed.
        let body = [
            0, 0, 0, 8, b'f', b't', b'y', b'p', //
            0, 0, 0, 12, b'm', b'o', b'o', b'v', 1, 2, 3, 4,
        ];
        let kids = children(&body).unwrap();
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[0].0, *b"ftyp");
        assert_eq!(kids[1].1, &[1, 2, 3, 4]);
        assert!(children(&body[..body.len() - 1]).is_err());
    }

    #[test]
    fn language_packs_three_lowercase_letters() {
        assert_eq!(pack_lang("eng").unwrap(), ((b'e' - 0x60) as u16) << 10 | ((b'n' - 0x60) as u16) << 5 | (b'g' - 0x60) as u16);
        // Upper case is folded; only a three-letter code packs, nothing is padded.
        assert_eq!(pack_lang("ENG").unwrap(), pack_lang("eng").unwrap());
        assert_eq!(pack_lang("fa").unwrap(), pack_lang("und").unwrap(), "two letters: not packable");
        assert_eq!(pack_lang("pt-BR").unwrap(), pack_lang("und").unwrap(), "a region tag: not packable");
        assert_eq!(unpack_lang(pack_lang("fas").unwrap()), *b"fas");
        assert_eq!(unpack_lang(0), *b"und");
    }

    #[test]
    fn a_sample_is_sync_unless_flagged_non_sync_or_dependent() {
        assert!(is_sync(0x0200_0000), "a keyframe: depends on nothing");
        assert!(is_sync(0), "no flags (audio): sync");
        assert!(!is_sync(0x0001_0000), "non-sync bit");
        assert!(!is_sync(0x0100_0000), "depends on another sample");
    }

    #[test]
    fn a_ttml_sample_is_a_whole_document() {
        let doc = ttml_sample(&SubtitleCue { begin: 1.5, end: 3.25, text: "a <b> & \"c\"\nline 2".into() });
        let s = String::from_utf8(doc).unwrap();
        assert!(s.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?><tt xmlns=\"http://www.w3.org/ns/ttml\">"), "{s}");
        assert!(s.contains("begin=\"00:00:01.500\" end=\"00:00:03.250\""), "{s}");
        assert!(s.contains("a &lt;b&gt; &amp; \"c\"<br/>line 2"), "{s}");
        assert!(s.ends_with("</p></div></body></tt>"), "{s}");
    }

    #[test]
    fn language_codes_map_to_three_letters() {
        assert_eq!(iso639_2("en"), *b"eng");
        assert_eq!(iso639_2("fa"), *b"fas");
        assert_eq!(iso639_2("pt-BR"), *b"por");
        assert_eq!(iso639_2("deu"), *b"deu");
        assert_eq!(iso639_2(""), *b"und");
        assert_eq!(iso639_2("xx"), *b"und");
    }
}
