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

// ---- slice 5: language, other tracks, links --------------------------------

use meedya_composition::mp4_links::{translate_layout_with_links, LinkNote, NotLinked};
use meedya_composition::{
    from_json, to_json, AssetId, CompanionKind, LinkKind, LinkTarget, NativeTrackId, Provenance,
    RawField, Role, TrackId,
};

/// The packed three-letter `mdhd` language.
fn pack(s: &str) -> u16 {
    let b = s.as_bytes();
    (u16::from(b[0] - 0x60) << 10) | (u16::from(b[1] - 0x60) << 5) | u16::from(b[2] - 0x60)
}
/// An `mdhd` with duration and language.
fn mdhd_l(version: u8, ts: u32, lang: u16) -> Vec<u8> {
    let mut c = vec![version, 0, 0, 0];
    c.extend(vec![0u8; if version == 1 { 16 } else { 8 }]);
    c.extend_from_slice(&ts.to_be_bytes());
    c.extend(vec![0u8; if version == 1 { 8 } else { 4 }]);
    c.extend_from_slice(&lang.to_be_bytes());
    c.extend(vec![0u8; 2]);
    bx(b"mdhd", &c)
}
fn elng(text: &[u8], nul: bool) -> Vec<u8> {
    let mut c = vec![0u8; 4];
    c.extend_from_slice(text);
    if nul {
        c.push(0);
    }
    bx(b"elng", &c)
}
fn tref_multi(parts: &[(&[u8; 4], &[u32])]) -> Vec<u8> {
    let mut inner = Vec::new();
    for (kind, ids) in parts {
        let c: Vec<u8> = ids.iter().flat_map(|i| i.to_be_bytes()).collect();
        inner.extend(bx(kind, &c));
    }
    bx(b"tref", &inner)
}
/// A track of any handler with flags, alternates number, language boxes and
/// references.
fn atrack(
    id: u32,
    handler: &[u8; 4],
    flags: u32,
    alt: i16,
    lang: Option<(&str, Option<&[u8]>)>,
    refs: &[(&[u8; 4], &[u32])],
) -> Vec<u8> {
    let mut t = Tk::new(id);
    t.flags = flags;
    t.alt = alt;
    let mut mdia_parts = Vec::new();
    match lang {
        Some((l, ext)) => {
            mdia_parts.push(mdhd_l(0, 600, pack(l)));
            mdia_parts.push(hdlr(handler));
            if let Some(e) = ext {
                mdia_parts.push(elng(e, true));
            }
        }
        None => {
            mdia_parts.push(mdhd(0, 600));
            mdia_parts.push(hdlr(handler));
        }
    }
    let mut parts = vec![t.bytes()];
    if !refs.is_empty() {
        parts.push(tref_multi(refs));
    }
    parts.push(bx(b"mdia", &cat(&mdia_parts)));
    trak(&parts)
}

fn example_b() -> Vec<u8> {
    file(
        b"isom",
        &[
            // 1 video, enabled, `und`
            atrack(1, b"vide", 3, 0, Some(("und", None)), &[]),
            // 2 sound, flags 2, group 1, eng / en-US
            atrack(
                2,
                b"soun",
                2,
                1,
                Some(("eng", Some(b"en-US"))),
                &[(b"fall", &[3]), (b"folw", &[5])],
            ),
            atrack(3, b"soun", 3, 1, Some(("eng", Some(b"en-US"))), &[]),
            atrack(4, b"sbtl", 3, 2, Some(("fra", None)), &[(b"forc", &[5])]),
            atrack(5, b"sbtl", 2, 2, Some(("fra", None)), &[]),
        ],
    )
}

fn linked(data: &[u8]) -> meedya_composition::mp4_links::LinkedTranslation {
    let layout = read_layout(data).unwrap();
    translate_layout_with_links(AssetId::new("file").unwrap(), &layout).unwrap()
}
fn tr(s: &str) -> TrackId {
    TrackId::new(s).unwrap()
}

#[test]
fn example_b_apple_style_file_from_bytes() {
    let t = linked(&example_b());
    assert_eq!(t.notes, vec![]);
    let doc = &t.timed.translation.presentation;
    assert_eq!(doc.validate().warnings, vec![]);
    assert_eq!(doc.validate().errors, vec![]);
    let groups: Vec<_> = doc
        .companion_groups
        .iter()
        .map(|g| {
            (
                g.id.to_string(),
                g.members.iter().map(|m| m.to_string()).collect::<Vec<_>>(),
                g.default.as_ref().map(|d| d.to_string()),
                g.provenance,
            )
        })
        .collect();
    assert_eq!(
        groups,
        vec![
            (
                "alt-1-audio".to_string(),
                vec!["track-2".to_string(), "track-3".to_string()],
                Some("track-3".to_string()),
                Provenance::Native
            ),
            (
                "alt-2-subtitle".to_string(),
                vec!["track-4".to_string(), "track-5".to_string()],
                Some("track-4".to_string()),
                Provenance::Native
            ),
        ]
    );
    let links: Vec<_> = doc
        .links
        .iter()
        .map(|l| (l.from.to_string(), l.kind, l.to.clone(), l.evidence.clone()))
        .collect();
    assert_eq!(
        links,
        vec![
            (
                "track-3".to_string(),
                LinkKind::FallbackFor,
                LinkTarget::Track(tr("track-2")),
                vec![RawField::new("tref.fall", "2>3")]
            ),
            (
                "track-2".to_string(),
                LinkKind::DefaultSubtitles,
                LinkTarget::Track(tr("track-5")),
                vec![RawField::new("tref.folw", "2>5")]
            ),
            (
                "track-4".to_string(),
                LinkKind::ForcedSubtitles,
                LinkTarget::Track(tr("track-5")),
                vec![RawField::new("tref.forc", "4>5")]
            ),
        ]
    );
    assert!(doc
        .links
        .iter()
        .all(|l| l.provenance == Provenance::Translated));
    // The first link's JSON form.
    assert_eq!(
        serde_json::to_string(&doc.links[0]).unwrap(),
        r#"{"from":"track-3","to":{"track":"track-2"},"kind":"fallback_for","provenance":"translated","evidence":[{"name":"tref.fall","value":"2>3"}]}"#
    );
    // Roles: only the forced-only track states any.
    let roles: Vec<_> = doc
        .companion_tracks
        .iter()
        .map(|c| {
            c.labels
                .as_ref()
                .and_then(|l| l.roles.as_ref())
                .map(|r| r.value.clone())
        })
        .collect();
    assert_eq!(roles, vec![None, None, None, Some(vec![Role::Forced])]);
    let ids: Vec<_> = doc
        .unlinked_tracks()
        .iter()
        .map(|t| t.to_string())
        .collect();
    assert_eq!(ids, ["track-2", "track-3", "track-4", "track-5"]);
    // Languages, with the file's own words.
    let lang = |i: usize| {
        let l = doc.companion_tracks[i]
            .labels
            .as_ref()
            .unwrap()
            .language
            .clone()
            .unwrap();
        (l.value, l.provenance)
    };
    assert_eq!(lang(0), ("en-US".to_string(), Provenance::Native));
    assert_eq!(lang(2), ("fr".to_string(), Provenance::Translated));
    let v = doc.tracks[0]
        .labels
        .as_ref()
        .unwrap()
        .language
        .clone()
        .unwrap();
    assert_eq!(
        (v.value.as_str(), v.provenance),
        ("und", Provenance::Native)
    );
    // Companion tracks carry what the file says.
    let c = &doc.companion_tracks[0];
    assert_eq!(c.kind, CompanionKind::Audio);
    assert_eq!(c.native_id, Some(NativeTrackId::Mp4 { track_id: 2 }));
    assert_eq!(c.raw, vec![RawField::new("hdlr", "soun")]);
    assert_eq!(c.mp4_header.as_ref().unwrap().flags, 2);
    assert_eq!(doc.companion_tracks[2].kind, CompanionKind::Subtitle);
    // The whole document writes and reads back.
    let text = to_json(doc).unwrap();
    assert_eq!(from_json(text.as_bytes()).unwrap().0, *doc);
}

fn example_c() -> Vec<u8> {
    file(
        b"isom",
        &[
            atrack(
                1,
                b"vide",
                3,
                0,
                Some(("eng", None)),
                &[(b"clcp", &[6]), (b"sync", &[2])],
            ),
            atrack(
                2,
                b"soun",
                3,
                0,
                Some(("eng", None)),
                &[(b"fall", &[0, 9, 2, 3, 5]), (b"folw", &[3, 4])],
            ),
            atrack(3, b"sbtl", 3, 0, Some(("eng", None)), &[]),
            atrack(4, b"sbtl", 3, 0, Some(("eng", None)), &[]),
            atrack(5, b"soun", 3, 0, Some(("eng", None)), &[(b"fall", &[2, 2])]),
            atrack(6, b"clcp", 3, 0, Some(("eng", None)), &[]),
        ],
    )
}

#[test]
fn example_c_bad_references_from_bytes() {
    let t = linked(&example_c());
    let doc = &t.timed.translation.presentation;
    assert_eq!(doc.links.len(), 1);
    let l = &doc.links[0];
    assert_eq!(
        (l.from.as_str(), l.kind, &l.to),
        (
            "track-6",
            LinkKind::SubtitlesFor,
            &LinkTarget::Track(tr("track-1"))
        )
    );
    let roles = doc.companion_tracks[4]
        .labels
        .as_ref()
        .unwrap()
        .roles
        .clone()
        .unwrap();
    assert_eq!(roles.value, vec![Role::Sdh]);
    assert_eq!(roles.provenance, Provenance::Translated);
    assert_eq!(roles.evidence, vec![RawField::new("hdlr", "clcp")]);
    let got: Vec<_> = t
        .notes
        .iter()
        .map(|n| match n {
            LinkNote::ReferenceNotLinked {
                track_id,
                kind,
                to,
                reason,
            } => (*track_id, kind.to_string(), *to, *reason),
            other => panic!("unexpected note {other:?}"),
        })
        .collect();
    let f = |a: u32, k: &str, b: u32, r: NotLinked| (a, k.to_string(), b, r);
    assert_eq!(
        got,
        vec![
            f(1, "sync", 2, NotLinked::UnknownType),
            f(2, "fall", 9, NotLinked::MissingTrack),
            f(2, "fall", 2, NotLinked::ItselfReferenced),
            f(2, "fall", 3, NotLinked::WrongTrackKinds),
            f(2, "folw", 3, NotLinked::SeveralTargets),
            f(2, "folw", 4, NotLinked::SeveralTargets),
            f(2, "fall", 5, NotLinked::Cycle),
            f(5, "fall", 2, NotLinked::Cycle),
        ]
    );
}

#[test]
fn files_that_differ_only_in_track_order_give_the_same_links() {
    let a = linked(&example_b());
    let b = linked(&file(
        b"isom",
        &[
            atrack(5, b"sbtl", 2, 2, Some(("fra", None)), &[]),
            atrack(4, b"sbtl", 3, 2, Some(("fra", None)), &[(b"forc", &[5])]),
            atrack(3, b"soun", 3, 1, Some(("eng", Some(b"en-US"))), &[]),
            atrack(
                2,
                b"soun",
                2,
                1,
                Some(("eng", Some(b"en-US"))),
                &[(b"fall", &[3]), (b"folw", &[5])],
            ),
            atrack(1, b"vide", 3, 0, Some(("und", None)), &[]),
        ],
    ));
    let set = |t: &meedya_composition::mp4_links::LinkedTranslation| {
        let mut v: Vec<String> = t
            .timed
            .translation
            .presentation
            .links
            .iter()
            .map(|l| serde_json::to_string(l).unwrap())
            .collect();
        v.sort();
        v
    };
    assert_eq!(set(&a), set(&b));
    assert_eq!(set(&a).len(), 3);
}

#[test]
fn b_file_prefixes_and_byte_changes_never_crash() {
    let f = example_b();
    for n in 0..f.len() {
        if let Ok(layout) = read_layout(&f[..n]) {
            let _ = translate_layout_with_links(AssetId::new("x").unwrap(), &layout);
        }
    }
    for i in 0..f.len() {
        for v in [0u8, 1, 0x7F, 0xFF] {
            let mut m = f.clone();
            m[i] = v;
            if let Ok(layout) = read_layout(&m) {
                let _ = translate_layout_with_links(AssetId::new("x").unwrap(), &layout);
            }
        }
    }
}

#[test]
fn reader_gives_language_and_other_tracks() {
    // Both mdhd versions.
    let tk = |version: u8, lang: u16| {
        trak(&[
            Tk::new(2).bytes(),
            bx(b"mdia", &cat(&[mdhd_l(version, 600, lang), hdlr(b"soun")])),
        ])
    };
    for v in [0u8, 1] {
        let l = read_layout(&file(b"isom", &[video(1), tk(v, pack("eng"))])).unwrap();
        assert_eq!(l.other_tracks.len(), 1);
        let o = &l.other_tracks[0];
        assert_eq!(o.track_id, 2);
        assert_eq!(o.handler.map(|h| h.0), Some(*b"soun"));
        assert_eq!(o.language, Some(pack("eng")));
        assert_eq!(o.extended_language, None);
    }
    // The language of a video track.
    let l = read_layout(&file(
        b"isom",
        &[trak(&[
            Tk::new(1).bytes(),
            bx(b"mdia", &cat(&[mdhd_l(0, 600, 0x7FFF), hdlr(b"vide")])),
        ])],
    ))
    .unwrap();
    assert_eq!(l.video_tracks[0].language, Some(0x7FFF));
    // An mdhd that ends before the language.
    for (v, d) in [(0u8, Some(5u64)), (1, None), (0, None)] {
        let m = if d.is_some() {
            // duration present but the box stops right after it
            let mut c = vec![v, 0, 0, 0];
            c.extend(vec![0u8; if v == 1 { 16 } else { 8 }]);
            c.extend_from_slice(&600u32.to_be_bytes());
            c.extend(if v == 1 { vec![0u8; 8] } else { vec![0u8; 4] });
            bx(b"mdhd", &c)
        } else {
            mdhd_dur(v, 600, None)
        };
        let f = file(
            b"isom",
            &[
                video(1),
                trak(&[Tk::new(2).bytes(), bx(b"mdia", &cat(&[m, hdlr(b"soun")]))]),
            ],
        );
        let l = read_layout(&f).unwrap();
        assert_eq!(l.other_tracks[0].language, None);
    }
    // A bad or missing tkhd in a sound track is counted, not refused.
    let mut bad = Tk::new(2).bytes();
    bad[8] = 9;
    let f = file(
        b"isom",
        &[
            video(1),
            trak(&[bad, mdia(b"soun", 1)]),
            trak(&[mdia(b"soun", 1)]),
            trak(&[Tk::new(7).bytes(), mdia(b"soun", 1)]),
        ],
    );
    let l = read_layout(&f).unwrap();
    assert_eq!(l.unreadable_other_tracks, 2);
    assert_eq!(l.other_tracks.len(), 1);
    assert_eq!(l.track_count, 4);
    // A bad mdhd in a sound track gives no language and no refusal.
    let mut badm = mdhd_l(0, 600, pack("eng"));
    badm[8] = 7; // version 7
    let f = file(
        b"isom",
        &[
            trak(&[
                Tk::new(2).bytes(),
                bx(b"mdia", &cat(&[badm, hdlr(b"soun")])),
            ]),
            video(1),
        ],
    );
    assert_eq!(read_layout(&f).unwrap().other_tracks[0].language, None);
    // (The plain `video(1)` helper has an `mdhd` language of 0: a Macintosh
    // code, noted and never taken for English; the sound track says nothing.)
    let t = linked(&f);
    assert_eq!(
        t.notes,
        vec![LinkNote::MacLanguageCode {
            track_id: 1,
            code: 0
        }]
    );
}

#[test]
fn elng_cases() {
    let get = |e: Vec<u8>| {
        let f = file(
            b"isom",
            &[trak(&[
                Tk::new(2).bytes(),
                bx(
                    b"mdia",
                    &cat(&[mdhd_l(0, 600, pack("eng")), hdlr(b"soun"), e]),
                ),
            ])],
        );
        read_layout(&f).unwrap().other_tracks[0]
            .extended_language
            .clone()
    };
    let text = |s: &str| Some(ExtendedLanguage::Text(s.to_string()));
    assert_eq!(get(elng(b"en-GB", true)), text("en-GB"));
    assert_eq!(get(elng(b"en-GB", false)), text("en-GB"));
    assert_eq!(get(elng(b"", false)), text(""));
    assert_eq!(get(elng(b"en\0-GB", true)), text("en"));
    assert_eq!(get(elng(&[b'a'; 256], true)), text(&"a".repeat(256)));
    assert_eq!(
        get(elng(&[b'a'; 257], true)),
        Some(ExtendedLanguage::Unreadable { bytes: 262 })
    );
    assert!(matches!(
        get(elng(&[0xFF, 0xFE, b'x'], true)),
        Some(ExtendedLanguage::Unreadable { .. })
    ));
    // Under 4 bytes.
    assert_eq!(
        get(bx(b"elng", &[0, 0, 0])),
        Some(ExtendedLanguage::Unreadable { bytes: 3 })
    );
    // Exactly 4 bytes: version and flags only, no text.
    assert_eq!(get(bx(b"elng", &[0, 0, 0, 0])), text(""));
    // A second copy is ignored.
    assert_eq!(
        get(cat(&[elng(b"fr", true), elng(b"de", true)])),
        text("fr")
    );
    // One outside `mdia` is not read.
    let f = file(
        b"isom",
        &[trak(&[
            Tk::new(2).bytes(),
            elng(b"fr", true),
            mdia(b"soun", 600),
        ])],
    );
    assert_eq!(
        read_layout(&f).unwrap().other_tracks[0].extended_language,
        None
    );
}
