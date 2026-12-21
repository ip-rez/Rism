//! The in-engine muxer (`prism_engine::media::mp4mux`): fragmented-MP4 tracks in, one
//! progressive MP4 out. The inputs are built here byte by byte, so the test knows exactly
//! which sample tables the output must carry.

use std::path::{Path, PathBuf};

use prism_engine::mp4mux::{self, MuxError, SubtitleCue, SubtitleTrack};

/// A box under construction.
struct B {
    out: Vec<u8>,
    at: Vec<usize>,
}

impl B {
    fn new() -> Self {
        Self { out: Vec::new(), at: Vec::new() }
    }
    fn u8(&mut self, v: u8) {
        self.out.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.out.extend_from_slice(&v.to_be_bytes());
    }
    fn raw(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
    }
    fn full(&mut self, v: u8, flags: u32) {
        self.u8(v);
        self.u8((flags >> 16) as u8);
        self.u8((flags >> 8) as u8);
        self.u8(flags as u8);
    }
    fn start(&mut self, kind: &[u8; 4]) {
        self.at.push(self.out.len());
        self.u32(0);
        self.raw(kind);
    }
    fn end(&mut self) {
        let at = self.at.pop().expect("no open box");
        let size = (self.out.len() - at) as u32;
        self.out[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
    fn boxed(&mut self, kind: &[u8; 4], f: impl FnOnce(&mut B)) {
        self.start(kind);
        f(self);
        self.end();
    }
    fn done(self) -> Vec<u8> {
        assert!(self.at.is_empty(), "a box was left open");
        self.out
    }
}

const TIMESCALE_VIDEO: u32 = 30000;
const TIMESCALE_AUDIO: u32 = 48000;

/// `tkhd`'s identity matrix: 36 bytes of fixed-point (1, 0, 0, 0, 1, 0, 0, 0, 0x40000000).
const MATRIX: [u8; 36] = [
    0x00, 0x01, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, //
    0, 0, 0, 0, 0x00, 0x01, 0x00, 0x00, 0, 0, 0, 0, //
    0, 0, 0, 0, 0, 0, 0, 0, 0x40, 0x00, 0x00, 0x00,
];

fn pack_lang(s: &str) -> u16 {
    let s = s.as_bytes();
    assert_eq!(s.len(), 3);
    (((s[0] - 0x60) as u16) << 10) | (((s[1] - 0x60) as u16) << 5) | ((s[2] - 0x60) as u16)
}

fn init_segment(
    track_id: u32,
    timescale: u32,
    handler: &[u8; 4],
    language: &str,
    sample_entry: &[u8],
    width: u16,
    height: u16,
    trex_default_dur: u32,
    trex_default_size: u32,
) -> Vec<u8> {
    let mut b = B::new();
    b.boxed(b"ftyp", |b| {
        b.raw(b"isom");
        b.u32(512);
        b.raw(b"isomiso2avc1mp41");
    });
    b.boxed(b"moov", |b| {
        b.boxed(b"mvhd", |b| {
            b.full(0, 0);
            b.u32(0);
            b.u32(0);
            b.u32(1000);
            b.u32(0);
            b.u32(0x0001_0000);
            b.u16(0x0100);
            b.raw(&[0; 10]);
            b.raw(&[0x00, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0]);
            b.raw(&[0; 24]);
            b.u32(2);
        });
        b.boxed(b"trak", |b| {
            b.boxed(b"tkhd", |b| {
                b.full(0, 7);
                b.u32(0);
                b.u32(0);
                b.u32(track_id);
                b.u32(0);
                b.u32(0);
                b.raw(&[0; 8]);
                b.u16(0);
                b.u16(0);
                b.u16(0);
                b.u16(0);
                b.raw(&MATRIX);
                b.u32((width as u32) << 16);
                b.u32((height as u32) << 16);
            });
            b.boxed(b"mdia", |b| {
                b.boxed(b"mdhd", |b| {
                    b.full(0, 0);
                    b.u32(0);
                    b.u32(0);
                    b.u32(timescale);
                    b.u32(0);
                    b.u16(pack_lang(language));
                    b.u16(0);
                });
                b.boxed(b"hdlr", |b| {
                    b.full(0, 0);
                    b.u32(0);
                    b.raw(handler);
                    b.raw(&[0; 12]);
                    b.raw(b"h\0");
                });
                b.boxed(b"minf", |b| {
                    match handler {
                        b"vide" => b.boxed(b"vmhd", |b| {
                            b.full(0, 1);
                            b.raw(&[0; 8]);
                        }),
                        b"soun" => b.boxed(b"smhd", |b| {
                            b.full(0, 0);
                            b.u16(0);
                            b.u16(0);
                        }),
                        _ => b.boxed(b"nmhd", |b| {
                            b.full(0, 0);
                        }),
                    }
                    b.boxed(b"dinf", |b| {
                        b.boxed(b"dref", |b| {
                            b.full(0, 0);
                            b.u32(1);
                            b.boxed(b"url ", |b| {
                                b.full(0, 1);
                            });
                        });
                    });
                    b.boxed(b"stbl", |b| {
                        b.boxed(b"stsd", |b| {
                            b.full(0, 0);
                            b.u32(1);
                            b.raw(sample_entry);
                        });
                        b.boxed(b"stts", |b| {
                            b.full(0, 0);
                            b.u32(0);
                        });
                        b.boxed(b"stsc", |b| {
                            b.full(0, 0);
                            b.u32(0);
                        });
                        b.boxed(b"stsz", |b| {
                            b.full(0, 0);
                            b.u32(0);
                            b.u32(0);
                        });
                        b.boxed(b"stco", |b| {
                            b.full(0, 0);
                            b.u32(0);
                        });
                    });
                });
            });
        });
        b.boxed(b"mvex", |b| {
            b.boxed(b"trex", |b| {
                b.full(0, 0);
                b.u32(track_id);
                b.u32(1);
                b.u32(trex_default_dur);
                b.u32(trex_default_size);
                b.u32(0);
            });
        });
    });
    b.done()
}

struct S {
    size: u32,
    duration: Option<u32>,
    cts: i32,
    sync: bool,
}

/// Builds one `moof` + `mdat` pair with accurate `trun.data_offset` pointing into `mdat`.
fn fragment(
    track_id: u32,
    seq: u32,
    samples: &[S],
    base_is_moof: bool,
    with_senc: bool,
    fill: u8,
) -> Vec<u8> {
    // A field is present only when every sample of the fragment carries it: audio with no
    // durations leaves the flag off, so the muxer has to fall back on `trex`.
    let has_duration = samples.iter().all(|s| s.duration.is_some());
    let trun_flags: u32 = 0x000_001 // data_offset_present
        | if has_duration { 0x000_100 } else { 0 } // sample_duration_present
        | 0x000_200 // sample_size_present
        | 0x000_400 // sample_flags_present
        | 0x000_800; // sample_composition_time_offsets_present

    let make_trun = |data_offset: i32| -> Vec<u8> {
        let mut t = B::new();
        t.boxed(b"trun", |b| {
            b.full(1, trun_flags); // version 1: signed composition offsets
            b.u32(samples.len() as u32);
            b.i32(data_offset);
            for s in samples {
                if has_duration {
                    b.u32(s.duration.unwrap());
                }
                b.u32(s.size);
                b.u32(if s.sync { 0x0200_0000 } else { 0x0001_0000 });
                b.i32(s.cts);
            }
        });
        t.done()
    };

    let make_moof = |data_offset: i32, explicit_base: Option<u64>| -> Vec<u8> {
        let mut m = B::new();
        m.boxed(b"moof", |b| {
            b.boxed(b"mfhd", |b| {
                b.full(0, 0);
                b.u32(seq);
            });
            b.boxed(b"traf", |b| {
                b.boxed(b"tfhd", |b| {
                    let flags = if base_is_moof { 0x020_000 } else { 0x000_001 };
                    b.full(0, flags);
                    b.u32(track_id);
                    if let Some(off) = explicit_base {
                        b.u64(off);
                    }
                });
                b.boxed(b"tfdt", |b| {
                    b.full(1, 0);
                    b.u64(0);
                });
                b.raw(&make_trun(data_offset));
                if with_senc {
                    b.boxed(b"senc", |b| {
                        b.full(0, 0);
                        b.u32(samples.len() as u32);
                    });
                }
            });
        });
        m.done()
    };

    // First pass measures moof size, second pass writes exact data_offset (moof_len + 8).
    let probe = make_moof(0, (!base_is_moof).then_some(0));
    let mut moof_bytes = make_moof(
        (probe.len() + 8) as i32,
        (!base_is_moof).then_some(0),
    );
    let mut mdat = B::new();
    mdat.start(b"mdat");
    for s in samples {
        mdat.raw(&vec![fill; s.size as usize]);
    }
    mdat.end();
    let mdat_bytes = mdat.done();

    if !base_is_moof {
        // Patch tfhd's 64-bit base_data_offset to the moof box start (caller patches file offset).
        if let Some(pos) = moof_bytes.windows(4).position(|w| w == b"tfhd") {
            let off = pos + 4 + 4 + 4; // type + version/flags + track_id
            moof_bytes[off..off + 8].copy_from_slice(&0xDEAD_BEEF_u64.to_be_bytes());
        }
    }
    let mut out = moof_bytes;
    out.extend_from_slice(&mdat_bytes);
    out
}

fn avc1_entry() -> Vec<u8> {
    let mut b = B::new();
    b.boxed(b"avc1", |b| {
        b.raw(&[0; 6]);
        b.u16(1);
        b.raw(&[0; 16]);
        b.u16(320);
        b.u16(240);
        b.u32(0x0048_0000);
        b.u32(0x0048_0000);
        b.u32(0);
        b.u16(1);
        let mut comp = [0u8; 32];
        comp[..4].copy_from_slice(b"Rism");
        b.raw(&comp);
        b.u16(0x0018);
        b.u16(0xffff);
        b.boxed(b"avcC", |b| {
            b.raw(&[
                1, 0x4D, 0x40, 0x1F, 0xFF, 0xE1, 0x00, 0x08, 0x67, 0x4D, 0x40, 0x1F, 0xD9, 0x00,
                0xD4, 0x04, 0x40, 0x00, 0x00, 0x03, 0x00, 0x01, 0x00, 0x00, 0x03, 0x00, 0x32, 0x0F,
                0x16, 0x2D, 0x96,
            ]);
        });
    });
    b.done()
}

fn mp4a_entry() -> Vec<u8> {
    let mut b = B::new();
    b.boxed(b"mp4a", |b| {
        b.raw(&[0; 6]);
        b.u16(1);
        b.raw(&[0; 8]);
        b.u16(2);
        b.u16(16);
        b.u16(0);
        b.u16(0);
        b.u32(48000 << 16);
        b.boxed(b"esds", |b| {
            b.full(0, 0);
            b.raw(&[
                0x03, 0x19, 0x00, 0x00, 0x00, 0x04, 0x11, 0x40, 0x15, 0x00, 0x00, 0x00, 0x01, 0xF4,
                0x00, 0x00, 0x01, 0xF4, 0x00, 0x05, 0x02, 0x12, 0x10, 0x06, 0x01, 0x02,
            ]);
        });
    });
    b.done()
}

fn video_track(base_is_moof: bool) -> Vec<u8> {
    let mut out = init_segment(1, TIMESCALE_VIDEO, b"vide", "und", &avc1_entry(), 320, 240, 3003, 0);
    let frags = [
        vec![
            S { size: 100, duration: Some(3003), cts: 3003, sync: true },
            S { size: 40, duration: Some(3003), cts: 6006, sync: false },
            S { size: 40, duration: Some(3003), cts: 0, sync: false },
        ],
        vec![
            S { size: 90, duration: Some(3004), cts: 3003, sync: true },
            S { size: 30, duration: Some(3003), cts: 3003, sync: false },
        ],
    ];
    let mut offset = out.len() as u64;
    for (seq, samples) in frags.iter().enumerate() {
        let mut f = fragment(1, seq as u32 + 1, samples, base_is_moof, false, 0xAA);
        if !base_is_moof {
            patch_marker(&mut f, offset);
        }
        offset += f.len() as u64;
        out.extend_from_slice(&f);
    }
    out
}

fn patch_marker(frag: &mut [u8], moof_file_offset: u64) {
    if let Some(pos) = frag.windows(8).position(|w| w == &0xDEAD_BEEF_u64.to_be_bytes()) {
        frag[pos..pos + 8].copy_from_slice(&moof_file_offset.to_be_bytes());
    }
}

fn audio_track() -> Vec<u8> {
    let mut out = init_segment(2, TIMESCALE_AUDIO, b"soun", "eng", &mp4a_entry(), 0, 0, 1024, 8);
    let samples: Vec<S> = (0..4)
        .map(|_| S { size: 8, duration: None, cts: 0, sync: true })
        .collect();
    for seq in 0..2 {
        // Omit duration on samples so the muxer must fall back to trex.default_sample_duration.
        let f = fragment(2, seq + 1, &samples, true, false, 0x55);
        out.extend_from_slice(&f);
    }
    out
}

fn write_tracks(dir: &Path, base_is_moof: bool) -> Vec<PathBuf> {
    let v = dir.join("track0.m4s");
    let a = dir.join("track1.m4s");
    std::fs::write(&v, video_track(base_is_moof)).unwrap();
    std::fs::write(&a, audio_track()).unwrap();
    vec![v, a]
}

// ---- independent output parser -------------------------------------------------------------

struct Parsed {
    /// (handler, track_id, timescale, language, width, height)
    tracks: Vec<([u8; 4], u32, u32, String, u16, u16)>,
    samples: Vec<Vec<(u64, u32, u32, i32, bool)>>,
    edits: Vec<Option<(i64, u64)>>,
    entries: Vec<[u8; 4]>,
}

fn rd16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn rd64(b: &[u8], o: usize) -> u64 {
    u64::from_be_bytes(b[o..o + 8].try_into().unwrap())
}

/// Top-level boxes of `file`.
fn top_boxes(b: &[u8]) -> Vec<([u8; 4], usize, usize)> {
    let mut out = Vec::new();
    let mut p = 0;
    while p + 8 <= b.len() {
        let mut s = rd32(b, p) as usize;
        let mut hdr = 8;
        if s == 1 {
            s = rd64(b, p + 8) as usize;
            hdr = 16;
        }
        if s < hdr || p + s > b.len() {
            break;
        }
        out.push((b[p + 4..p + 8].try_into().unwrap(), p + hdr, s - hdr));
        p += s;
    }
    out
}

/// Child boxes whose parent header starts at `box_start` (where `body` is `box_start + hdr`).
fn kids_at(b: &[u8], box_start: usize) -> Vec<([u8; 4], usize, usize)> {
    let mut s = rd32(b, box_start) as usize;
    let mut hdr = 8;
    if s == 1 {
        s = rd64(b, box_start + 8) as usize;
        hdr = 16;
    }
    let end = box_start + s;
    let mut out = Vec::new();
    let mut p = box_start + hdr;
    while p + 8 <= end {
        let mut cs = rd32(b, p) as usize;
        let mut ch = 8;
        if cs == 1 {
            cs = rd64(b, p + 8) as usize;
            ch = 16;
        }
        if cs < ch || p + cs > end {
            break;
        }
        out.push((b[p + 4..p + 8].try_into().unwrap(), p + ch, cs - ch));
        p += cs;
    }
    out
}

fn find_child(b: &[u8], box_start: usize, want: &[u8; 4]) -> Option<(usize, usize)> {
    kids_at(b, box_start)
        .into_iter()
        .find(|(k, _, _)| k == want)
        .map(|(_, body, len)| (body, len))
}

fn child_box_start(b: &[u8], box_start: usize, want: &[u8; 4]) -> Option<usize> {
    let mut s = rd32(b, box_start) as usize;
    let mut hdr = 8;
    if s == 1 {
        s = rd64(b, box_start + 8) as usize;
        hdr = 16;
    }
    let end = box_start + s;
    let mut p = box_start + hdr;
    while p + 8 <= end {
        let mut cs = rd32(b, p) as usize;
        let mut ch = 8;
        if cs == 1 {
            cs = rd64(b, p + 8) as usize;
            ch = 16;
        }
        if &b[p + 4..p + 8] == want {
            return Some(p);
        }
        p += cs;
    }
    None
}

fn lang_of(v: u16) -> String {
    (0..3)
        .map(|i| ((v >> (10 - 5 * i)) & 0x1F) as u8 + 0x60)
        .map(|c| c as char)
        .collect()
}

fn parse(file: &[u8]) -> Parsed {
    let mut p = Parsed {
        tracks: Vec::new(),
        samples: Vec::new(),
        edits: Vec::new(),
        entries: Vec::new(),
    };
    let moov_body = top_boxes(file)
        .into_iter()
        .find(|(k, _, _)| k == b"moov")
        .expect("no moov")
        .1;
    let moov_start = moov_body - 8;
    for (kind, trak_body, trak_len) in kids_at(file, moov_start) {
        if &kind != b"trak" {
            continue;
        }
        let trak_start = trak_body - 8;
        let tkhd = find_child(file, trak_start, b"tkhd").unwrap().0;
        let v = file[tkhd];
        let id_off = tkhd + if v == 0 { 12 } else { 20 };
        let track_id = rd32(file, id_off);
        let width = rd32(file, tkhd + if v == 0 { 76 } else { 88 }) >> 16;
        let height = rd32(file, tkhd + if v == 0 { 80 } else { 92 }) >> 16;

        let mdia_start = child_box_start(file, trak_start, b"mdia").unwrap();
        let mdhd = find_child(file, mdia_start, b"mdhd").unwrap().0;
        let mv = file[mdhd];
        let timescale = rd32(file, mdhd + if mv == 0 { 12 } else { 20 });
        let language = lang_of(rd16(file, mdhd + if mv == 0 { 20 } else { 32 }));

        let hdlr = find_child(file, mdia_start, b"hdlr").unwrap().0;
        let handler: [u8; 4] = file[hdlr + 8..hdlr + 12].try_into().unwrap();

        let minf_start = child_box_start(file, mdia_start, b"minf").unwrap();
        let stbl_start = child_box_start(file, minf_start, b"stbl").unwrap();
        let stsd = find_child(file, stbl_start, b"stsd").unwrap().0;
        let entry: [u8; 4] = file[stsd + 12..stsd + 16].try_into().unwrap();

        let stts = find_child(file, stbl_start, b"stts").unwrap().0;
        let mut durs = Vec::new();
        for i in 0..rd32(file, stts + 4) {
            let o = stts + 8 + (i as usize) * 8;
            for _ in 0..rd32(file, o) {
                durs.push(rd32(file, o + 4));
            }
        }
        let stsz = find_child(file, stbl_start, b"stsz").unwrap().0;
        let n = rd32(file, stsz + 8) as usize;
        let sizes: Vec<u32> = (0..n).map(|i| rd32(file, stsz + 12 + i * 4)).collect();
        assert_eq!(durs.len(), n, "stts and stsz disagree on sample count");

        let ctts_v1 = find_child(file, stbl_start, b"ctts").map(|(o, _)| file[o] == 1);
        let cts: Vec<i32> = match find_child(file, stbl_start, b"ctts") {
            // Run-length encoded: (count, offset) pairs, expanded.
            Some((o, _)) => {
                let mut v = Vec::new();
                for i in 0..rd32(file, o + 4) {
                    let pair = o + 8 + i as usize * 8;
                    let count = rd32(file, pair);
                    let offset = rd32(file, pair + 4) as i32;
                    for _ in 0..count {
                        v.push(offset);
                    }
                }
                v
            }
            None => vec![0; n],
        };
        let sync: Vec<bool> = match find_child(file, stbl_start, b"stss") {
            Some((o, _)) => {
                let list: Vec<u32> = (0..rd32(file, o + 4))
                    .map(|i| rd32(file, o + 8 + i as usize * 4))
                    .collect();
                (1..=n as u32).map(|i| list.contains(&i)).collect()
            }
            None => vec![true; n],
        };

        let stsc = find_child(file, stbl_start, b"stsc").unwrap().0;
        let (chunk_off_tab, is_co64) = match find_child(file, stbl_start, b"stco") {
            Some((o, _)) => (o, false),
            None => (find_child(file, stbl_start, b"co64").expect("no stco/co64").0, true),
        };
        let chunk_off = |i: usize| -> u64 {
            if is_co64 {
                rd64(file, chunk_off_tab + 8 + i * 8)
            } else {
                rd32(file, chunk_off_tab + 8 + i * 4) as u64
            }
        };
        let entries_n = rd32(file, stsc + 4) as usize;
        let mut samples = Vec::new();
        let mut sample_i = 0usize;
        let mut chunk_i = 0usize;
        for e in 0..entries_n {
            let o = stsc + 8 + e * 12;
            let per_chunk = rd32(file, o + 4) as usize;
            let first_next = if e + 1 < entries_n {
                rd32(file, o + 12) as usize - 1
            } else {
                usize::MAX
            };
            while chunk_i < first_next && sample_i < n {
                let mut off = chunk_off(chunk_i);
                for _ in 0..per_chunk {
                    if sample_i >= n {
                        break;
                    }
                    samples.push((
                        off,
                        sizes[sample_i],
                        durs[sample_i],
                        cts[sample_i],
                        sync[sample_i],
                    ));
                    off += sizes[sample_i] as u64;
                    sample_i += 1;
                }
                chunk_i += 1;
            }
        }
        assert_eq!(sample_i, n, "chunks did not cover every sample");

        let edits = child_box_start(file, trak_start, b"edts")
            .and_then(|e| find_child(file, e, b"elst"))
            .map(|o| {
                let o = o.0;
                let v = file[o];
                let base = o + 8;
                if v == 1 {
                    (rd64(file, base + 8) as i64, rd64(file, base))
                } else {
                    (rd32(file, base + 4) as i64, rd32(file, base) as u64)
                }
            });

        assert!(trak_len > 0);
        p.tracks.push((handler, track_id, timescale, language, width as u16, height as u16));
        p.samples.push(samples);
        p.edits.push(edits);
        p.entries.push(entry);
    }
    p
}

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rism-mux-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    if std::env::var_os("RISM_MUX_KEEP").is_some() {
        eprintln!("kept: {}", dir.display());
    }
    dir
}

// ---- tests --------------------------------------------------------------------------------

#[test]
fn video_and_audio_become_one_playable_mp4() {
    let dir = tmp("av");
    let t = write_tracks(&dir, true);
    let out = dir.join("angel-one.mp4");
    mp4mux::mux(&t, &[], &out).unwrap();
    let file = std::fs::read(&out).unwrap();
    let p = parse(&file);

    assert_eq!(p.entries, vec![*b"avc1", *b"mp4a"]);
    assert_eq!(p.tracks[0].2, TIMESCALE_VIDEO);
    assert_eq!(p.tracks[1].2, TIMESCALE_AUDIO);
    assert_eq!(p.tracks[1].3, "eng");
    assert_eq!(p.tracks[0].4, 320);
    assert_eq!(p.tracks[0].5, 240);

    // B-frame composition offsets + trex default fallback for audio durations.
    let v = &p.samples[0];
    assert_eq!(v.len(), 5);
    assert_eq!(
        v.iter().map(|s| (s.2, s.3, s.4)).collect::<Vec<_>>(),
        vec![
            (3003, 3003, true),
            (3003, 6006, false),
            (3003, 0, false),
            (3004, 3003, true),
            (3003, 3003, false),
        ]
    );
    assert_eq!(p.samples[1].len(), 8);
    assert!(p.samples[1].iter().all(|s| s.2 == 1024));

    // Every sample's bytes are where its table says, and are the bytes of its track.
    for (ti, track) in p.samples.iter().enumerate() {
        let expected_fill: u8 = if ti == 0 { 0xAA } else { 0x55 };
        for (off, size, _, _, _) in track {
            let bytes = &file[*off as usize..*off as usize + *size as usize];
            assert_eq!(bytes.len(), *size as usize);
            assert!(bytes.iter().all(|&b| b == expected_fill), "sample at {off}");
        }
    }
    assert_eq!(p.samples[0].iter().map(|s| s.1).collect::<Vec<_>>(), vec![100, 40, 40, 90, 30]);

    // Edit list skips the leading B-frame composition delay so presentation starts at 0.
    let (media_time, segment) = p.edits[0].expect("video with B-frames needs an edit list");
    assert_eq!(media_time, 3003);
    assert!(segment > 0);

    assert!(!top_boxes(&file).iter().any(|(k, _, _)| k == b"moof"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
}

#[test]
fn explicit_base_data_offset_fragments() {
    let dir = tmp("base");
    let t = write_tracks(&dir, false);
    let out = dir.join("x.mp4");
    mp4mux::mux(&t, &[], &out).unwrap();
    let file = std::fs::read(&out).unwrap();
    let p = parse(&file);
    assert_eq!(p.samples[0].len(), 5);
    assert_eq!(p.samples[1].len(), 8);
    assert_eq!(p.samples[0][0].1, 100);
    assert_eq!(p.samples[0][4].1, 30);
}

#[test]
fn subtitles_are_embedded_as_ttml_tracks_with_their_language() {
    let dir = tmp("subs");
    let t = write_tracks(&dir, true);
    let cue = |begin: f64, end: f64, text: &str| SubtitleCue { begin, end, text: text.into() };
    let subs = vec![
        SubtitleTrack {
            language: "en".into(),
            cues: vec![cue(0.0, 4.0, "Once upon a time"), cue(4.0, 8.5, "in a galaxy far away")],
        },
        SubtitleTrack {
            language: "fa".into(),
            cues: vec![cue(0.0, 4.0, "یکی بود یکی نبود")],
        },
    ];
    let out = dir.join("with-subs.mp4");
    mp4mux::mux(&t, &subs, &out).unwrap();
    let file = std::fs::read(&out).unwrap();
    let p = parse(&file);
    assert_eq!(p.entries, vec![*b"avc1", *b"mp4a", *b"stpp", *b"stpp"]);
    assert_eq!(
        p.tracks.iter().map(|t| t.3.clone()).collect::<Vec<_>>(),
        ["und", "eng", "eng", "fas"]
    );
    assert_eq!(p.tracks[2].0, *b"subt");
    assert_eq!(p.samples[2].len(), 2);
    assert!(file.windows("یکی بود".len()).any(|w| w == "یکی بود".as_bytes()));
    assert!(file.windows(25).any(|w| w == b"http://www.w3.org/ns/ttml"));
    let first = &file[p.samples[2][0].0 as usize..(p.samples[2][0].0 + p.samples[2][0].1 as u64) as usize];
    let text = String::from_utf8_lossy(first);
    assert!(text.contains("begin=\"00:00:00.000\"") && text.contains("end=\"00:00:04.000\""), "{text}");
    assert!(text.contains("Once upon a time"));
}

#[test]
fn subtitle_text_is_escaped() {
    let dir = tmp("esc");
    let t = write_tracks(&dir, true);
    let subs = vec![SubtitleTrack {
        language: "de".into(),
        cues: vec![SubtitleCue { begin: 1.0, end: 2.0, text: "a <b> & \"c\" '".into() }],
    }];
    let out = dir.join("esc.mp4");
    mp4mux::mux(&t, &subs, &out).unwrap();
    let file = std::fs::read(&out).unwrap();
    assert!(file.windows(b"a &lt;b&gt; &amp;".len()).any(|w| w == b"a &lt;b&gt; &amp;"));
}

#[test]
fn srt_vtt_and_utf16_subtitles_parse() {
    let srt = "1\n00:00:01,000 --> 00:00:03,500\nHello <i>world</i>\n\n2\n00:00:04,000 --> 00:00:06,000\n{\\an8}Second line\nwith two rows\n\n";
    let cues = mp4mux::parse_srt_vtt(srt.as_bytes()).unwrap();
    assert_eq!(cues.len(), 2);
    assert_eq!(cues[0].begin, 1.0);
    assert_eq!(cues[0].end, 3.5);
    assert_eq!(cues[0].text, "Hello world");
    assert_eq!(cues[1].text, "Second line\nwith two rows");

    let vtt = "WEBVTT\n\n00:01.000 --> 00:03.500\nVTT cue\n";
    let cues = mp4mux::parse_srt_vtt(vtt.as_bytes()).unwrap();
    assert_eq!(cues[0].text, "VTT cue");
    assert_eq!(cues[0].end, 3.5);

    let text = "1\n00:00:01,000 --> 00:00:02,000\nسلام\n";
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(text.encode_utf16().flat_map(|u| u.to_le_bytes()));
    let cues = mp4mux::parse_srt_vtt(&bytes).unwrap();
    assert_eq!(cues[0].text, "سلام");
}

#[test]
fn broken_or_encrypted_input_is_refused_and_leaves_no_output() {
    let dir = tmp("bad");
    let out = dir.join("bad.mp4");
    let mut t = write_tracks(&dir, true);
    let cut = dir.join("cut.m4s");
    let full = video_track(true);
    std::fs::write(&cut, &full[..full.len() - 10]).unwrap();
    t[0] = cut;
    assert!(matches!(mp4mux::mux(&t, &[], &out), Err(MuxError::Malformed)));
    assert!(!out.exists());

    let junk = dir.join("junk.m4s");
    std::fs::write(&junk, b"not an mp4 file").unwrap();
    assert!(matches!(mp4mux::mux(&[junk], &[], &out), Err(MuxError::Malformed)));
    assert!(!out.exists());

    let enc_in = dir.join("enc.m4s");
    let mut enc = init_segment(1, TIMESCALE_VIDEO, b"vide", "und", &avc1_entry(), 320, 240, 3003, 0);
    enc.extend_from_slice(&fragment(
        1,
        1,
        &[S { size: 32, duration: Some(3003), cts: 0, sync: true }],
        true,
        true,
        0xAA,
    ));
    std::fs::write(&enc_in, &enc).unwrap();
    assert!(matches!(mp4mux::mux(&[enc_in], &[], &out), Err(MuxError::Encrypted)));
    assert!(!out.exists());
}

/// The real thing: Shaka Packager's Angel One (HLS, fMP4, separate audio rendition), the
/// stream Rez's phone split into two files. Both first segments, as the downloader
/// concatenates them (`init` + fragment). Run with `RISM_ANGEL_DIR=<dir>` pointing at the
/// files; skipped otherwise (they are 3.8 MB, not committed).
#[test]
fn real_angel_one_video_and_audio_mux_into_one_mp4() {
    let Ok(dir) = std::env::var("RISM_ANGEL_DIR") else {
        eprintln!("skipped: set RISM_ANGEL_DIR");
        return;
    };
    let t = vec![
        PathBuf::from(&dir).join("track0.mp4"),
        PathBuf::from(&dir).join("track1.m4a"),
    ];
    let out = PathBuf::from(&dir).join("angel-one.mp4");
    let _ = std::fs::remove_file(&out);
    mp4mux::mux(&t, &[], &out).unwrap_or_else(|e| panic!("mux failed: {e:?}"));
    let file = std::fs::read(&out).unwrap();
    let p = parse(&file);
    assert_eq!(p.entries, vec![*b"avc1", *b"mp4a"]);
    assert_eq!((p.tracks[0].4, p.tracks[0].5), (768, 576), "the video's size is kept");
    assert_eq!(p.tracks[0].2, 12800);
    assert_eq!(p.tracks[1].2, 48000);
    // 100 video samples and 189 audio ones, as the fragments declare.
    assert_eq!(p.samples[0].len(), 100, "{:?}", p.samples[0].len());
    assert_eq!(p.samples[1].len(), 189);
    // Every sample lies inside the file and has its bytes.
    for (ti, track) in p.samples.iter().enumerate() {
        for (off, size, _, _, _) in track {
            assert!(*off >= 32 && *off + *size as u64 <= file.len() as u64, "track {ti} sample at {off}");
        }
    }
    // Keyframes are marked: the first sample is one.
    assert!(p.samples[0][0].4);
    // The first segment is 4.000 s (#EXTINF): 100 frames at 25 fps = 51200 units of 12800.
    let total: u64 = p.samples[0].iter().map(|s| s.2 as u64).sum();
    assert!((51_000..=51_400).contains(&total), "video duration {total}");
    assert!(p.samples[0].iter().all(|s| s.2 == 512), "every frame is 512 units (25 fps), from tfhd's default");
    // 189 AAC frames of 1024 samples at 48 kHz = 4.032 s: the 4 s segment, plus the
    // encoder's padding, which the audio's own edit list (kept from its init) trims.
    let audio: u64 = p.samples[1].iter().map(|s| s.2 as u64).sum();
    assert_eq!(audio, 189 * 1024, "audio duration");
    eprintln!("ok: {} bytes, 100+189 samples", file.len());
}

/// A torrent's video is a progressive MP4 with its subtitles as loose `.srt` files beside
/// it. The subtitles go INTO the video (as `stpp` tracks), the video's own tracks untouched.
#[test]
fn subtitles_embed_into_a_progressive_mp4() {
    let dir = tmp("embed");
    // A progressive MP4, as the muxer writes one: video + audio.
    let t = write_tracks(&dir, true);
    let video = dir.join("Sintel.mp4");
    mp4mux::mux(&t, &[], &video).unwrap();
    let before = std::fs::read(&video).unwrap();
    let p0 = parse(&before);
    assert_eq!(p0.entries, vec![*b"avc1", *b"mp4a"]);

    let subs = vec![SubtitleTrack {
        language: "en".into(),
        cues: vec![SubtitleCue { begin: 0.5, end: 2.5, text: "The watchtower".into() }],
    }];
    let out = dir.join("Sintel.embedded.mp4");
    mp4mux::embed_subtitles(&video, &subs, &out).unwrap();
    let after = std::fs::read(&out).unwrap();
    let p1 = parse(&after);

    // The two media tracks are the same samples (timing, sync, bytes) at their new places.
    assert_eq!(p1.entries, vec![*b"avc1", *b"mp4a", *b"stpp"]);
    for ti in 0..2 {
        assert_eq!(p1.samples[ti].len(), p0.samples[ti].len(), "track {ti}");
        for (a, b) in p1.samples[ti].iter().zip(&p0.samples[ti]) {
            assert_eq!((&a.1, a.2, a.3, a.4), (&b.1, b.2, b.3, b.4), "track {ti}");
        }
    }
    // The composition offsets and the edit list survive.
    assert_eq!(p1.edits[0], p0.edits[0], "the video's edit list");
    assert_eq!(p1.tracks[0].2, TIMESCALE_VIDEO);
    assert_eq!(p1.tracks[1].3, "eng");
    // And the subtitle track is there, with its text.
    assert_eq!(p1.tracks[2].0, *b"subt");
    assert_eq!(p1.samples[2].len(), 1);
    assert!(after.windows(b"The watchtower".len()).any(|w| w == b"The watchtower"));
}
