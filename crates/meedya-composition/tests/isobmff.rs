// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Tests for the read-only MP4/MOV reader, using hand-made byte builders.
#![cfg(feature = "isobmff")]

use meedya_composition::isobmff::*;
use meedya_composition::Rational;

const IDENT: [i32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];

fn bx(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut v = ((content.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(content);
    v
}
fn cat(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}
fn mat(m: &[i32; 9]) -> Vec<u8> {
    m.iter().flat_map(|n| n.to_be_bytes()).collect()
}
fn ftyp(major: &[u8; 4], compat: &[&[u8; 4]]) -> Vec<u8> {
    let mut c = major.to_vec();
    c.extend_from_slice(&512u32.to_be_bytes());
    for b in compat {
        c.extend_from_slice(*b);
    }
    bx(b"ftyp", &c)
}
fn mvhd(version: u8, timescale: u32, m: &[i32; 9]) -> Vec<u8> {
    let mut c = vec![version, 0, 0, 0];
    c.extend(vec![0u8; if version == 1 { 16 } else { 8 }]);
    c.extend_from_slice(&timescale.to_be_bytes());
    c.extend(vec![0u8; if version == 1 { 8 } else { 4 }]);
    c.extend(vec![0u8; 16]);
    c.extend(mat(m));
    c.extend(vec![0u8; 28]);
    bx(b"mvhd", &c)
}
#[derive(Clone)]
struct Tk {
    version: u8,
    flags: u32,
    id: u32,
    layer: i16,
    alt: i16,
    m: [i32; 9],
    w: u32,
    h: u32,
}
impl Tk {
    fn new(id: u32) -> Self {
        Tk {
            version: 0,
            flags: 3,
            id,
            layer: 0,
            alt: 0,
            m: IDENT,
            w: 1920 << 16,
            h: 1080 << 16,
        }
    }
    fn bytes(&self) -> Vec<u8> {
        let mut c = vec![self.version];
        c.extend_from_slice(&self.flags.to_be_bytes()[1..]);
        c.extend(vec![0u8; if self.version == 1 { 16 } else { 8 }]);
        c.extend_from_slice(&self.id.to_be_bytes());
        c.extend(vec![0u8; 4]);
        c.extend(vec![0u8; if self.version == 1 { 8 } else { 4 }]);
        c.extend(vec![0u8; 8]);
        c.extend_from_slice(&self.layer.to_be_bytes());
        c.extend_from_slice(&self.alt.to_be_bytes());
        c.extend(vec![0u8; 4]);
        c.extend(mat(&self.m));
        c.extend_from_slice(&self.w.to_be_bytes());
        c.extend_from_slice(&self.h.to_be_bytes());
        bx(b"tkhd", &c)
    }
}
fn mdhd(version: u8, timescale: u32) -> Vec<u8> {
    let mut c = vec![version, 0, 0, 0];
    c.extend(vec![0u8; if version == 1 { 16 } else { 8 }]);
    c.extend_from_slice(&timescale.to_be_bytes());
    c.extend(vec![0u8; 8]);
    bx(b"mdhd", &c)
}
fn hdlr(kind: &[u8; 4]) -> Vec<u8> {
    let mut c = vec![0u8; 8];
    c.extend_from_slice(kind);
    c.extend(vec![0u8; 13]);
    bx(b"hdlr", &c)
}
fn mdia(handler: &[u8; 4], ts: u32) -> Vec<u8> {
    bx(b"mdia", &cat(&[mdhd(0, ts), hdlr(handler)]))
}
fn elst(version: u8, entries: &[(u64, i64, i16, i16)]) -> Vec<u8> {
    let mut c = vec![version, 0, 0, 0];
    c.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (d, t, i, f) in entries {
        if version == 1 {
            c.extend_from_slice(&d.to_be_bytes());
            c.extend_from_slice(&t.to_be_bytes());
        } else {
            c.extend_from_slice(&(*d as u32).to_be_bytes());
            c.extend_from_slice(&(*t as i32).to_be_bytes());
        }
        c.extend_from_slice(&i.to_be_bytes());
        c.extend_from_slice(&f.to_be_bytes());
    }
    bx(b"elst", &c)
}
fn tref(kind: &[u8; 4], ids: &[u32]) -> Vec<u8> {
    let c: Vec<u8> = ids.iter().flat_map(|i| i.to_be_bytes()).collect();
    bx(b"tref", &bx(kind, &c))
}
fn trak(parts: &[Vec<u8>]) -> Vec<u8> {
    bx(b"trak", &cat(parts))
}
fn video(id: u32) -> Vec<u8> {
    trak(&[Tk::new(id).bytes(), mdia(b"vide", 600)])
}
fn file(major: &[u8; 4], tracks: &[Vec<u8>]) -> Vec<u8> {
    let mut moov = mvhd(0, 1000, &IDENT);
    for t in tracks {
        moov.extend(t);
    }
    cat(&[
        ftyp(major, &[b"isom", b"mp41"]),
        bx(b"moov", &moov),
        bx(b"mdat", &[1, 2, 3, 4]),
    ])
}

#[test]
fn brand_and_movie_header_mp4() {
    let l = read_layout(&file(b"isom", &[video(1)])).unwrap();
    let b = l.brand.unwrap();
    assert_eq!(b.major.0, *b"isom");
    assert_eq!(b.minor_version, 512);
    assert_eq!(
        b.compatible.iter().map(|c| c.0).collect::<Vec<_>>(),
        [*b"isom", *b"mp41"]
    );
    assert!(!b.is_quicktime());
    assert_eq!((l.movie.version, l.movie.timescale), (0, 1000));
    assert_eq!(l.movie.matrix, IDENT);
    assert_eq!(l.track_count, 1);
    assert!(l.duplicate_track_ids.is_empty());
}

#[test]
fn quicktime_brand_is_recognised() {
    let l = read_layout(&file(b"qt  ", &[video(1)])).unwrap();
    assert!(l.brand.unwrap().is_quicktime());
}

#[test]
fn mov_without_ftyp_has_no_brand() {
    let mut data = bx(b"moov", &cat(&[mvhd(0, 600, &IDENT), video(1)]));
    data.extend(bx(b"mdat", &[]));
    let l = read_layout(&data).unwrap();
    assert!(l.brand.is_none());
    assert_eq!(l.video_tracks.len(), 1);
}

#[test]
fn mvhd_version_1_with_extreme_matrix() {
    let m = [i32::MIN, i32::MAX, -1, 0, 7, -7, i32::MIN, 1, i32::MAX];
    let moov = bx(b"moov", &cat(&[mvhd(1, 90_000, &m), video(1)]));
    let l = read_layout(&moov).unwrap();
    assert_eq!((l.movie.version, l.movie.timescale), (1, 90_000));
    assert_eq!(l.movie.matrix, m);
}

#[test]
fn tkhd_version_0_raw_values_exact() {
    let mut t = Tk::new(7);
    t.flags = 0x00FF_FFFF;
    t.layer = -32768;
    t.alt = 32767;
    t.m = [i32::MIN, i32::MAX, 0, -5, 5, 0, 1, -1, i32::MIN];
    t.w = u32::MAX;
    t.h = 1;
    let f = file(b"isom", &[trak(&[t.bytes(), mdia(b"vide", 24_000)])]);
    let v = &read_layout(&f).unwrap().video_tracks[0];
    assert_eq!((v.track_id, v.tkhd_version), (7, 0));
    assert_eq!(v.header.flags, 0x00FF_FFFF);
    assert_eq!((v.header.layer, v.header.alternate_group), (-32768, 32767));
    assert_eq!(v.header.matrix, t.m);
    assert_eq!((v.header.width, v.header.height), (u32::MAX, 1));
    assert_eq!(v.width, Rational::new(i64::from(u32::MAX), 65_536).unwrap());
    assert_eq!(v.height, Rational::new(1, 65_536).unwrap());
    assert_eq!(v.media_timescale, Some(24_000));
}

#[test]
fn tkhd_version_1() {
    let mut t = Tk::new(9);
    t.version = 1;
    t.flags = 0x1;
    t.layer = -3;
    t.alt = 2;
    let f = file(b"isom", &[trak(&[t.bytes(), mdia(b"vide", 600)])]);
    let v = &read_layout(&f).unwrap().video_tracks[0];
    assert_eq!((v.track_id, v.tkhd_version), (9, 1));
    assert!(v.header.is_enabled() && !v.header.is_in_movie());
    assert_eq!((v.header.layer, v.header.alternate_group), (-3, 2));
    assert_eq!(v.width, Rational::from_integer(1920));
}

#[test]
fn flag_0x8_is_kept_not_interpreted() {
    let mut t = Tk::new(1);
    t.flags = 0x8;
    let f = file(b"isom", &[trak(&[t.bytes(), mdia(b"vide", 1)])]);
    let h = &read_layout(&f).unwrap().video_tracks[0].header;
    assert_eq!(h.flags, 0x8);
    assert!(!h.is_enabled() && !h.is_in_movie());
}

#[test]
fn non_video_tracks_are_skipped_but_counted() {
    let audio = trak(&[Tk::new(2).bytes(), mdia(b"soun", 48_000)]);
    let no_handler = trak(&[Tk::new(3).bytes()]);
    let l = read_layout(&file(b"isom", &[video(1), audio, no_handler, video(4)])).unwrap();
    assert_eq!(l.track_count, 4);
    assert_eq!(
        l.video_tracks
            .iter()
            .map(|v| v.track_id)
            .collect::<Vec<_>>(),
        [1, 4]
    );
}

#[test]
fn bad_tkhd_in_a_non_video_track_does_not_refuse_the_file() {
    let mut bad = Tk::new(2).bytes();
    bad[8] = 9; // version 9
    let audio = trak(&[bad, mdia(b"soun", 1)]);
    let l = read_layout(&file(b"isom", &[video(1), audio])).unwrap();
    assert_eq!(l.video_tracks.len(), 1);
}

#[test]
fn video_track_without_tkhd_is_refused() {
    let f = file(b"isom", &[trak(&[mdia(b"vide", 1)])]);
    assert_eq!(
        read_layout(&f).unwrap_err(),
        IsobmffError::MissingBox("tkhd")
    );
}

#[test]
fn unsupported_tkhd_version_is_refused() {
    let mut t = Tk::new(1).bytes();
    t[8] = 2;
    let f = file(b"isom", &[trak(&[t, mdia(b"vide", 1)])]);
    let e = read_layout(&f).unwrap_err();
    assert!(matches!(
        e,
        IsobmffError::UnsupportedVersion { version: 2, .. }
    ));
    assert_eq!(e.code(), "unsupported_version");
}

#[test]
fn elst_version_0_and_1() {
    let e0 = elst(0, &[(1000, -1, 1, 0), (5000, 20, 1, 0)]);
    let f = file(
        b"isom",
        &[trak(&[
            Tk::new(1).bytes(),
            bx(b"edts", &e0),
            mdia(b"vide", 600),
        ])],
    );
    let v = &read_layout(&f).unwrap().video_tracks[0];
    let el = v.edit_list.as_ref().unwrap();
    assert_eq!(el.version, 0);
    assert_eq!(el.entries.len(), 2);
    assert_eq!(el.entries[0].media_time, -1);
    assert_eq!(el.entries[0].segment_duration, 1000);
    assert_eq!(
        (el.entries[1].media_time, el.entries[1].rate_integer),
        (20, 1)
    );

    let big = u64::MAX;
    let e1 = elst(1, &[(big, i64::MIN, -2, 3), (1, i64::MAX, 0, i16::MIN)]);
    let f = file(
        b"isom",
        &[trak(&[
            Tk::new(1).bytes(),
            bx(b"edts", &e1),
            mdia(b"vide", 600),
        ])],
    );
    let el = read_layout(&f).unwrap().video_tracks[0]
        .edit_list
        .clone()
        .unwrap();
    assert_eq!(el.version, 1);
    assert_eq!(el.entries[0].segment_duration, big);
    assert_eq!(el.entries[0].media_time, i64::MIN);
    assert_eq!(
        (el.entries[0].rate_integer, el.entries[0].rate_fraction),
        (-2, 3)
    );
    assert_eq!(el.entries[1].media_time, i64::MAX);
    assert_eq!(el.entries[1].rate_fraction, i16::MIN);
}

#[test]
fn elst_count_larger_than_data_is_refused() {
    let mut e = elst(0, &[(1, 1, 1, 0)]);
    e[12..16].copy_from_slice(&1000u32.to_be_bytes());
    let f = file(
        b"isom",
        &[trak(&[
            Tk::new(1).bytes(),
            bx(b"edts", &e),
            mdia(b"vide", 1),
        ])],
    );
    assert_eq!(read_layout(&f).unwrap_err().code(), "malformed");
}

#[test]
fn elst_count_over_limit_is_refused_before_reading() {
    let mut e = elst(0, &[]);
    e[12..16].copy_from_slice(&u32::MAX.to_be_bytes());
    let f = file(
        b"isom",
        &[trak(&[
            Tk::new(1).bytes(),
            bx(b"edts", &e),
            mdia(b"vide", 1),
        ])],
    );
    assert_eq!(read_layout(&f).unwrap_err().code(), "limit_exceeded");
}

#[test]
fn tref_entries() {
    let t = trak(&[
        Tk::new(1).bytes(),
        tref(b"cdsc", &[2, 3, u32::MAX]),
        mdia(b"vide", 1),
    ]);
    let v = &read_layout(&file(b"isom", &[t])).unwrap().video_tracks[0];
    assert_eq!(v.references.len(), 1);
    assert_eq!(v.references[0].kind.0, *b"cdsc");
    assert_eq!(v.references[0].track_ids, [2, 3, u32::MAX]);
    assert_eq!(v.references[0].kind.to_string(), "cdsc");
}

#[test]
fn tref_with_odd_length_is_refused() {
    let t = trak(&[
        Tk::new(1).bytes(),
        bx(b"tref", &bx(b"chap", &[0, 0, 0])),
        mdia(b"vide", 1),
    ]);
    assert_eq!(
        read_layout(&file(b"isom", &[t])).unwrap_err().code(),
        "malformed"
    );
}

#[test]
fn duplicate_track_ids_are_reported_not_refused() {
    let audio = trak(&[Tk::new(1).bytes(), mdia(b"soun", 1)]);
    let l = read_layout(&file(
        b"isom",
        &[video(1), audio, video(1), video(5), video(5)],
    ))
    .unwrap();
    assert_eq!(l.duplicate_track_ids, [1, 5]);
    assert_eq!(l.video_tracks.len(), 4);
}

#[test]
fn missing_moov_and_mvhd() {
    assert_eq!(
        read_layout(&ftyp(b"isom", &[])).unwrap_err(),
        IsobmffError::MissingBox("moov")
    );
    assert_eq!(
        read_layout(&bx(b"moov", &video(1))).unwrap_err(),
        IsobmffError::MissingBox("mvhd")
    );
    assert_eq!(
        read_layout(&[]).unwrap_err(),
        IsobmffError::MissingBox("moov")
    );
}

#[test]
fn second_copies_are_ignored() {
    let mut data = file(b"isom", &[video(1)]);
    data.extend(ftyp(b"qt  ", &[]));
    data.extend(bx(b"moov", &cat(&[mvhd(0, 1, &IDENT), video(8)])));
    let l = read_layout(&data).unwrap();
    assert_eq!(l.brand.unwrap().major.0, *b"isom");
    assert_eq!(l.video_tracks[0].track_id, 1);
}

#[test]
fn size_zero_runs_to_the_end_and_size_one_uses_largesize() {
    // moov with size 0 as the last box.
    let body = cat(&[mvhd(0, 1000, &IDENT), video(1)]);
    let mut data = ftyp(b"isom", &[]);
    data.extend_from_slice(&0u32.to_be_bytes());
    data.extend_from_slice(b"moov");
    data.extend(&body);
    assert_eq!(read_layout(&data).unwrap().video_tracks.len(), 1);

    // moov with a 64-bit size.
    let mut data = ftyp(b"isom", &[]);
    data.extend_from_slice(&1u32.to_be_bytes());
    data.extend_from_slice(b"moov");
    data.extend_from_slice(&((body.len() + 16) as u64).to_be_bytes());
    data.extend(&body);
    assert_eq!(read_layout(&data).unwrap().video_tracks.len(), 1);
}

#[test]
fn bad_sizes_are_refused_with_typed_errors() {
    let mut small = 4u32.to_be_bytes().to_vec();
    small.extend_from_slice(b"free");
    assert_eq!(read_layout(&small).unwrap_err().code(), "bad_box_size");

    let mut huge = u32::MAX.to_be_bytes().to_vec();
    huge.extend_from_slice(b"moov");
    assert_eq!(read_layout(&huge).unwrap_err().code(), "box_exceeds_input");

    let mut huge64 = 1u32.to_be_bytes().to_vec();
    huge64.extend_from_slice(b"moov");
    huge64.extend_from_slice(&u64::MAX.to_be_bytes());
    assert_eq!(
        read_layout(&huge64).unwrap_err().code(),
        "box_exceeds_input"
    );

    let mut small64 = 1u32.to_be_bytes().to_vec();
    small64.extend_from_slice(b"moov");
    small64.extend_from_slice(&15u64.to_be_bytes());
    assert_eq!(read_layout(&small64).unwrap_err().code(), "bad_box_size");

    // size 1 but no room for the 64-bit size
    let mut cut = 1u32.to_be_bytes().to_vec();
    cut.extend_from_slice(b"moov");
    cut.extend_from_slice(&[0, 0]);
    assert_eq!(read_layout(&cut).unwrap_err().code(), "truncated");

    // a few stray bytes after the last box
    let mut tail = file(b"isom", &[video(1)]);
    tail.extend_from_slice(&[0, 0, 0]);
    assert_eq!(read_layout(&tail).unwrap_err().code(), "truncated");
}

#[test]
fn inner_box_larger_than_its_parent_is_refused() {
    let mut inner = bx(b"tkhd", &[0; 4]);
    inner[0..4].copy_from_slice(&1000u32.to_be_bytes());
    let f = bx(b"moov", &cat(&[mvhd(0, 1, &IDENT), trak(&[inner])]));
    assert_eq!(read_layout(&f).unwrap_err().code(), "box_exceeds_input");
}

#[test]
fn every_prefix_of_a_sample_is_refused_or_read_never_a_crash() {
    let sample = file(
        b"qt  ",
        &[
            trak(&[
                Tk::new(1).bytes(),
                bx(b"edts", &elst(1, &[(5, 6, 1, 0)])),
                tref(b"cdsc", &[2]),
                mdia(b"vide", 600),
            ]),
            trak(&[Tk::new(2).bytes(), mdia(b"soun", 48_000)]),
        ],
    );
    assert!(read_layout(&sample).is_ok());
    // The only cut that leaves whole boxes is right after `moov` (the media
    // data box is then simply absent); every other cut must be refused.
    let whole = sample.len() - bx(b"mdat", &[1, 2, 3, 4]).len();
    for n in 0..sample.len() {
        let r = read_layout(&sample[..n]);
        if n == whole {
            assert!(r.is_ok());
        } else {
            assert!(r.is_err(), "prefix of {n} bytes was accepted");
            assert!(!r.unwrap_err().code().is_empty());
        }
    }
}

#[test]
fn every_single_byte_change_never_crashes() {
    let sample = file(
        b"isom",
        &[trak(&[
            Tk::new(1).bytes(),
            bx(b"edts", &elst(0, &[(5, 6, 1, 0)])),
            tref(b"cdsc", &[2]),
            mdia(b"vide", 600),
        ])],
    );
    for i in 0..sample.len() {
        for v in [0u8, 1, 0x7F, 0xFF] {
            let mut m = sample.clone();
            m[i] = v;
            let _ = read_layout(&m);
        }
    }
}

#[test]
fn deep_nesting_is_not_followed_and_stays_linear() {
    // moov inside moov inside moov ... 20,000 deep: only the outer is read,
    // the rest is skipped by size.
    let mut inner = bx(b"free", &[]);
    for _ in 0..20_000 {
        inner = bx(b"moov", &inner);
    }
    let e = read_layout(&inner).unwrap_err();
    assert_eq!(e, IsobmffError::MissingBox("mvhd"));
    // trak inside trak: the inner trak is not entered.
    let nested = trak(&[trak(&[Tk::new(1).bytes(), mdia(b"vide", 1)])]);
    let l = read_layout(&bx(b"moov", &cat(&[mvhd(0, 1, &IDENT), nested]))).unwrap();
    assert!(l.video_tracks.is_empty());
    assert_eq!(l.track_count, 1);
}

#[test]
fn too_many_tracks_is_refused() {
    let tracks: Vec<Vec<u8>> = (0..=MAX_TRACKS as u32).map(|i| video(i + 1)).collect();
    let e = read_layout(&file(b"isom", &tracks)).unwrap_err();
    assert_eq!(
        e,
        IsobmffError::LimitExceeded {
            what: "tracks",
            max: MAX_TRACKS
        }
    );
    let ok: Vec<Vec<u8>> = (0..MAX_TRACKS as u32).map(|i| video(i + 1)).collect();
    assert_eq!(
        read_layout(&file(b"isom", &ok)).unwrap().video_tracks.len(),
        MAX_TRACKS
    );
}

#[test]
fn too_many_boxes_is_refused() {
    let one = bx(b"free", &[]);
    let data: Vec<u8> = one
        .iter()
        .copied()
        .cycle()
        .take(one.len() * (MAX_BOXES + 1))
        .collect();
    let e = read_layout(&data).unwrap_err();
    assert_eq!(e.code(), "limit_exceeded");
}

#[test]
fn too_many_reference_types_brands_and_ids_are_refused() {
    let many: Vec<u8> = (0..=MAX_REFERENCE_TYPES)
        .flat_map(|_| bx(b"cdsc", &[0, 0, 0, 1]))
        .collect();
    let t = trak(&[Tk::new(1).bytes(), bx(b"tref", &many), mdia(b"vide", 1)]);
    assert_eq!(
        read_layout(&file(b"isom", &[t])).unwrap_err().code(),
        "limit_exceeded"
    );

    let ids = vec![0u8; 4 * (MAX_REFERENCED_IDS + 1)];
    let t = trak(&[
        Tk::new(1).bytes(),
        bx(b"tref", &bx(b"cdsc", &ids)),
        mdia(b"vide", 1),
    ]);
    assert_eq!(
        read_layout(&file(b"isom", &[t])).unwrap_err().code(),
        "limit_exceeded"
    );

    let mut c = b"isom".to_vec();
    c.extend_from_slice(&[0; 4]);
    c.extend(vec![b'a'; 4 * (MAX_COMPATIBLE_BRANDS + 1)]);
    let mut data = bx(b"ftyp", &c);
    data.extend(bx(b"moov", &cat(&[mvhd(0, 1, &IDENT), video(1)])));
    assert_eq!(read_layout(&data).unwrap_err().code(), "limit_exceeded");
}

#[test]
fn short_boxes_are_malformed() {
    assert_eq!(
        read_layout(&bx(b"ftyp", &[1, 2])).unwrap_err().code(),
        "malformed"
    );
    let f = bx(b"moov", &bx(b"mvhd", &[0, 0, 0, 0, 1]));
    assert_eq!(read_layout(&f).unwrap_err().code(), "malformed");
    let f = file(
        b"isom",
        &[trak(&[
            Tk::new(1).bytes(),
            bx(b"mdia", &bx(b"hdlr", &[0; 6])),
        ])],
    );
    assert_eq!(read_layout(&f).unwrap_err().code(), "malformed");
    let f = file(
        b"isom",
        &[trak(&[bx(b"tkhd", &[0, 0, 0, 0]), mdia(b"vide", 1)])],
    );
    assert_eq!(read_layout(&f).unwrap_err().code(), "malformed");
    let f = file(
        b"isom",
        &[trak(&[
            Tk::new(1).bytes(),
            bx(b"mdia", &bx(b"mdhd", &[0; 6])),
            mdia(b"vide", 1),
        ])],
    );
    assert_eq!(read_layout(&f).unwrap_err().code(), "malformed");
}

#[test]
fn every_error_has_a_distinct_stable_code() {
    let errs = [
        IsobmffError::Truncated { offset: 0 },
        IsobmffError::BadBoxSize { offset: 0, size: 0 },
        IsobmffError::BoxExceedsInput { offset: 0, size: 0 },
        IsobmffError::TooDeep { max: 1 },
        IsobmffError::LimitExceeded { what: "x", max: 1 },
        IsobmffError::MissingBox("x"),
        IsobmffError::UnsupportedVersion {
            kind: FourCc(*b"tkhd"),
            version: 2,
        },
        IsobmffError::Malformed {
            kind: FourCc(*b"tkhd"),
        },
    ];
    let mut codes: Vec<_> = errs.iter().map(|e| e.code()).collect();
    codes.sort();
    codes.dedup();
    assert_eq!(codes.len(), errs.len());
    assert!(errs.iter().all(|e| !e.to_string().is_empty()));
}

#[test]
fn matrices_are_never_turned_into_a_picture_in_picture_verdict() {
    // A track scaled down and offset (looks like picture-in-picture) is
    // returned as raw numbers only; nothing in the output decides anything.
    let mut t = Tk::new(2);
    t.m = [
        0x0000_8000,
        0,
        0,
        0,
        0x0000_8000,
        0,
        100 << 16,
        50 << 16,
        0x4000_0000,
    ];
    t.layer = -1;
    let f = file(b"isom", &[video(1), trak(&[t.bytes(), mdia(b"vide", 1)])]);
    let l = read_layout(&f).unwrap();
    assert_eq!(l.video_tracks[1].header.matrix, t.m);
    assert_eq!(l.video_tracks[1].header.layer, -1);
}

// ---- slice 4: media duration, mdhd version, fragmented flag ---------------

/// An `mdhd` whose duration is `duration` (`None`: the box ends right after
/// the timescale). Version 1 holds a 64-bit duration.
fn mdhd_dur(version: u8, ts: u32, duration: Option<u64>) -> Vec<u8> {
    let mut c = vec![version, 0, 0, 0];
    c.extend(vec![0u8; if version == 1 { 16 } else { 8 }]);
    c.extend_from_slice(&ts.to_be_bytes());
    if let Some(d) = duration {
        if version == 1 {
            c.extend_from_slice(&d.to_be_bytes());
        } else {
            c.extend_from_slice(&(d as u32).to_be_bytes());
        }
        c.extend(vec![0u8; 4]); // language, pre_defined
    }
    bx(b"mdhd", &c)
}
fn vtrack(id: u32, mdhd_box: Vec<u8>, edits: Option<Vec<u8>>) -> Vec<u8> {
    let mut parts = vec![Tk::new(id).bytes()];
    if let Some(e) = edits {
        parts.push(bx(b"edts", &e));
    }
    parts.push(bx(b"mdia", &cat(&[mdhd_box, hdlr(b"vide")])));
    trak(&parts)
}
fn file_with(
    movie_ts: u32,
    extra_in_moov: &[Vec<u8>],
    top_level: &[Vec<u8>],
    tracks: &[Vec<u8>],
) -> Vec<u8> {
    let mut moov = mvhd(0, movie_ts, &IDENT);
    for t in tracks {
        moov.extend(t);
    }
    for e in extra_in_moov {
        moov.extend(e);
    }
    let mut out = ftyp(b"isom", &[b"isom"]);
    out.extend(bx(b"moov", &moov));
    for t in top_level {
        out.extend(t);
    }
    out
}

#[test]
fn mdhd_version_and_duration_are_returned_as_stored() {
    let f = file_with(
        1000,
        &[],
        &[],
        &[
            vtrack(1, mdhd_dur(0, 600, Some(4_000_000_000)), None),
            vtrack(2, mdhd_dur(1, 600, Some(u64::MAX)), None),
            vtrack(3, mdhd_dur(0, 600, Some(0)), None),
        ],
    );
    let l = read_layout(&f).unwrap();
    let t = &l.video_tracks;
    assert_eq!(
        (t[0].mdhd_version, t[0].media_duration),
        (Some(0), Some(4_000_000_000))
    );
    assert_eq!(
        (t[1].mdhd_version, t[1].media_duration),
        (Some(1), Some(u64::MAX))
    );
    assert_eq!((t[2].mdhd_version, t[2].media_duration), (Some(0), Some(0)));
    assert_eq!(t[0].media_timescale, Some(600));
}

#[test]
fn mdhd_that_ends_after_the_timescale_is_still_accepted() {
    for v in [0u8, 1] {
        let f = file_with(1000, &[], &[], &[vtrack(1, mdhd_dur(v, 600, None), None)]);
        let t = &read_layout(&f).unwrap().video_tracks[0];
        assert_eq!(t.media_timescale, Some(600));
        assert_eq!((t.mdhd_version, t.media_duration), (Some(v), None));
    }
    // a duration cut in half
    let mut c = vec![0u8, 0, 0, 0];
    c.extend(vec![0u8; 8]);
    c.extend_from_slice(&600u32.to_be_bytes());
    c.extend_from_slice(&[0, 1]);
    let f = file_with(1000, &[], &[], &[vtrack(1, bx(b"mdhd", &c), None)]);
    let t = &read_layout(&f).unwrap().video_tracks[0];
    assert_eq!((t.media_timescale, t.media_duration), (Some(600), None));
    // a box too short for the timescale is still refused
    let f = file_with(
        1000,
        &[],
        &[],
        &[vtrack(1, bx(b"mdhd", &[0, 0, 0, 0, 0, 0]), None)],
    );
    assert!(read_layout(&f).is_err());
}

#[test]
fn no_mdhd_means_no_version_and_no_duration() {
    let f = file_with(
        1000,
        &[],
        &[],
        &[trak(&[Tk::new(1).bytes(), bx(b"mdia", &hdlr(b"vide"))])],
    );
    let t = &read_layout(&f).unwrap().video_tracks[0];
    assert_eq!(
        (t.media_timescale, t.mdhd_version, t.media_duration),
        (None, None, None)
    );
}

#[test]
fn fragmented_means_mvex_directly_in_moov() {
    let tracks = [vtrack(1, mdhd_dur(0, 600, Some(5)), None)];
    let mvex = bx(b"mvex", &bx(b"trex", &[0u8; 24]));
    assert!(
        !read_layout(&file_with(1000, &[], &[], &tracks))
            .unwrap()
            .fragmented
    );
    assert!(
        read_layout(&file_with(1000, std::slice::from_ref(&mvex), &[], &tracks))
            .unwrap()
            .fragmented
    );
    // an mvex at the top level is not counted
    assert!(
        !read_layout(&file_with(1000, &[], std::slice::from_ref(&mvex), &tracks))
            .unwrap()
            .fragmented
    );
    // nor one inside a track
    let inside = trak(&[Tk::new(1).bytes(), mvex.clone(), mdia(b"vide", 600)]);
    assert!(
        !read_layout(&file_with(1000, &[], &[], &[inside]))
            .unwrap()
            .fragmented
    );
}

// ---- slice 4: timing from real bytes (rows 3, 11 and 16) -------------------

use meedya_composition::mp4_timing::*;
use meedya_composition::TimeSegment;

fn seg(a: &str, b: Option<&str>, s: &str) -> TimeSegment {
    TimeSegment::new(
        a.parse().unwrap(),
        b.map(|x| x.parse().unwrap()),
        s.parse().unwrap(),
    )
}

#[test]
fn row_3_from_bytes() {
    let e = elst(0, &[(300, -1, 1, 0), (6000, 0, 1, 0)]);
    let f = file_with(
        600,
        &[],
        &[],
        &[vtrack(1, mdhd_dur(0, 90000, Some(900_000)), Some(e))],
    );
    let l = read_layout(&f).unwrap();
    let t = track_time_map(&l, 1).unwrap();
    assert_eq!(t.time_map.segments, vec![seg("1/2", Some("21/2"), "0")]);
    assert!(t.warnings.is_empty());
}

#[test]
fn row_11_from_bytes_version_1() {
    let e = elst(1, &[(4_500_000_000, 8_589_934_592, 1, 0)]);
    let f = file_with(
        90000,
        &[],
        &[],
        &[vtrack(1, mdhd_dur(1, 90000, Some(13_500_000_000)), Some(e))],
    );
    let l = read_layout(&f).unwrap();
    let t = track_time_map(&l, 1).unwrap();
    assert_eq!(
        t.time_map.segments,
        vec![seg("0", Some("50000"), "536870912/5625")]
    );
}

#[test]
fn row_16_from_bytes_fragmented_or_not() {
    let e = elst(0, &[(0, 1024, 1, 0)]);
    let tracks = [vtrack(1, mdhd_dur(0, 12800, Some(0)), Some(e))];
    let mvex = bx(b"mvex", &bx(b"trex", &[0u8; 24]));
    let frag = read_layout(&file_with(1000, std::slice::from_ref(&mvex), &[], &tracks)).unwrap();
    assert_eq!(
        track_time_map(&frag, 1).unwrap().time_map.segments,
        vec![seg("0", None, "2/25")]
    );
    let plain = read_layout(&file_with(1000, &[], &[], &tracks)).unwrap();
    assert_eq!(
        track_time_map(&plain, 1),
        Err(TimeNotTranslated::ZeroLengthEdit { entry: 0 })
    );
}
