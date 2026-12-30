// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! `rebind`: all or nothing, one refusal (and its near miss) at a time.

use meedya_composition::*;

fn tid(s: &str) -> TrackId {
    TrackId::new(s).unwrap()
}
fn aid(s: &str) -> AssetId {
    AssetId::new(s).unwrap()
}
fn mp4(n: u32) -> NativeTrackId {
    NativeTrackId::Mp4 { track_id: n }
}
fn mkv(n: u64) -> NativeTrackId {
    NativeTrackId::Matroska { track_uid: n }
}

/// Video `v1` (MP4 track 1) and `v2` (2), sound `s` (3).
fn doc() -> VideoPresentation {
    let mut d = VideoPresentation::new();
    d.assets.push(Asset::new(aid("a")));
    for (t, n) in [("v1", 1), ("v2", 2)] {
        let mut v = VideoTrack::new(tid(t), aid("a"));
        v.native_id = Some(mp4(n));
        d.tracks.push(v);
    }
    let mut s = CompanionTrack::new(tid("s"), aid("a"), CompanionKind::Audio);
    s.native_id = Some(mp4(3));
    d.companion_tracks.push(s);
    d
}

fn entry(t: &str, kind: TrackKind, n: NativeTrackId) -> NewTrackId {
    NewTrackId::new(tid(t), kind, n)
}
fn list(v1: NativeTrackId, v2: NativeTrackId, s: NativeTrackId) -> Vec<NewTrackId> {
    vec![
        entry("v1", TrackKind::Video, v1),
        entry("v2", TrackKind::Video, v2),
        entry("s", TrackKind::Audio, s),
    ]
}
fn natives(d: &VideoPresentation) -> Vec<Option<NativeTrackId>> {
    d.tracks
        .iter()
        .map(|t| t.native_id.clone())
        .chain(d.companion_tracks.iter().map(|t| t.native_id.clone()))
        .collect()
}

#[test]
fn new_identifiers_replace_old_ones_and_nothing_else_changes() {
    let d = doc();
    let out = rebind(&d, &list(mkv(11), mkv(12), mkv(13))).unwrap();
    assert_eq!(natives(&out), [Some(mkv(11)), Some(mkv(12)), Some(mkv(13))]);
    let mut same = out.clone();
    for (t, o) in same.tracks.iter_mut().zip(&d.tracks) {
        t.native_id = o.native_id.clone();
    }
    same.companion_tracks[0].native_id = Some(mp4(3));
    assert_eq!(same, d);
    assert!(out.validate().is_ok());
    // The list's order does not matter.
    let mut reversed = list(mkv(11), mkv(12), mkv(13));
    reversed.reverse();
    assert_eq!(rebind(&d, &reversed).unwrap(), out);
}

#[test]
fn two_swapped_identifiers_work() {
    let out = rebind(&doc(), &list(mp4(2), mp4(1), mp4(3))).unwrap();
    assert_eq!(natives(&out), [Some(mp4(2)), Some(mp4(1)), Some(mp4(3))]);
}

#[test]
fn a_track_with_no_identifier_gets_one() {
    let mut d = doc();
    d.tracks[0].native_id = None;
    let out = rebind(&d, &list(mp4(7), mp4(2), mp4(3))).unwrap();
    assert_eq!(out.tracks[0].native_id, Some(mp4(7)));
}

#[test]
fn missing_is_refused_for_video_and_sound() {
    for (at, track) in [(0, "v1"), (2, "s")] {
        let mut l = list(mp4(1), mp4(2), mp4(3));
        l.remove(at);
        assert_eq!(
            rebind(&doc(), &l),
            Err(RebindError::Missing { track: tid(track) })
        );
    }
    // Near miss: an empty document needs an empty list.
    let empty = VideoPresentation::new();
    assert_eq!(rebind(&empty, &[]).unwrap(), empty);
}

#[test]
fn extra_and_doubled_entries_are_refused() {
    let mut l = list(mp4(1), mp4(2), mp4(3));
    l.push(entry("v9", TrackKind::Video, mp4(9)));
    assert_eq!(
        rebind(&doc(), &l),
        Err(RebindError::Extra { track: tid("v9") })
    );

    // Twice, even with the same value.
    let mut l = list(mp4(1), mp4(2), mp4(3));
    l.push(entry("v1", TrackKind::Video, mp4(1)));
    assert_eq!(
        rebind(&doc(), &l),
        Err(RebindError::RepeatedTrack { track: tid("v1") })
    );
}

#[test]
fn two_tracks_to_one_identifier_are_refused_within_an_asset_only() {
    assert_eq!(
        rebind(&doc(), &list(mp4(1), mp4(2), mp4(1))),
        Err(RebindError::RepeatedNativeId {
            first: tid("v1"),
            second: tid("s")
        })
    );
    let mut d = doc();
    d.assets.push(Asset::new(aid("b")));
    d.companion_tracks[0].asset = aid("b");
    assert!(rebind(&d, &list(mp4(1), mp4(2), mp4(1))).is_ok());
}

#[test]
fn wrong_kind_is_refused() {
    let mut l = list(mp4(1), mp4(2), mp4(3));
    l[2].kind = TrackKind::Subtitle;
    assert_eq!(
        rebind(&doc(), &l),
        Err(RebindError::WrongKind {
            track: tid("s"),
            expected: TrackKind::Audio,
            found: TrackKind::Subtitle
        })
    );
    let mut l = list(mp4(1), mp4(2), mp4(3));
    l[0].kind = TrackKind::Audio;
    assert_eq!(rebind(&doc(), &l).unwrap_err().code(), "wrong_kind");
}

#[test]
fn an_invalid_identifier_or_document_is_refused() {
    assert_eq!(
        rebind(&doc(), &list(mp4(0), mp4(2), mp4(3))),
        Err(RebindError::InvalidNativeId { track: tid("v1") })
    );
    let mut d = doc();
    d.tracks.push(VideoTrack::new(tid("v1"), aid("a")));
    let got = rebind(&d, &list(mp4(1), mp4(2), mp4(3))).unwrap_err();
    assert_eq!(got.code(), "invalid_document");
}

#[test]
fn codes_are_fixed() {
    let t = || tid("t");
    let errors = [
        RebindError::InvalidDocument(Vec::new()),
        RebindError::Missing { track: t() },
        RebindError::Extra { track: t() },
        RebindError::RepeatedTrack { track: t() },
        RebindError::WrongKind {
            track: t(),
            expected: TrackKind::Video,
            found: TrackKind::Other,
        },
        RebindError::InvalidNativeId { track: t() },
        RebindError::RepeatedNativeId {
            first: t(),
            second: t(),
        },
        RebindError::MixedSchemes {
            first: t(),
            second: t(),
        },
    ];
    assert_eq!(
        errors.iter().map(RebindError::code).collect::<Vec<_>>(),
        [
            "invalid_document",
            "missing",
            "extra",
            "repeated_track",
            "wrong_kind",
            "invalid_native_id",
            "repeated_native_id",
            "mixed_schemes"
        ]
    );
    let kinds = [
        TrackKind::Video,
        TrackKind::Audio,
        TrackKind::Subtitle,
        TrackKind::Other,
    ];
    assert_eq!(
        kinds.iter().map(TrackKind::code).collect::<Vec<_>>(),
        ["video", "audio", "subtitle", "other"]
    );
}

#[test]
fn one_asset_is_not_named_in_two_containers_ways() {
    let error = rebind(&doc(), &list(mkv(11), mkv(12), mp4(3))).unwrap_err();
    assert_eq!(error.code(), "mixed_schemes", "{error}");
    // One scheme throughout is fine.
    rebind(&doc(), &list(mp4(11), mp4(12), mp4(13))).unwrap();
}
