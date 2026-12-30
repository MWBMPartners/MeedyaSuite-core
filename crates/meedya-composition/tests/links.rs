// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Links and labels (issue #161, slice 5): the worked examples D to K, every
//! row of the allowed-ends table, every new error and warning with a near
//! miss, what is never inferred, and hostile input. The always-compiled part
//! of the slice; the MP4/MOV part is tested in `tests/isobmff.rs` and in
//! `mp4_links.rs`.

use meedya_composition::*;
use meedya_lang::{
    canonicalise, sort_for_presentation, sort_tracks, Accessibility, PresentationContext,
};

fn r(n: i64) -> Rational {
    Rational::from_integer(n)
}
fn tid(s: &str) -> TrackId {
    TrackId::new(s).unwrap()
}
fn gid(s: &str) -> GroupId {
    GroupId::new(s).unwrap()
}
fn aid(s: &str) -> AssetId {
    AssetId::new(s).unwrap()
}
fn cid(s: &str) -> CompositionId {
    CompositionId::new(s).unwrap()
}
fn rect(x: i64, y: i64, w: i64, h: i64) -> Rect {
    Rect::new(r(x), r(y), r(w), r(h))
}
fn vt(t: &str, rc: Rect) -> View {
    View::new(ViewSource::Track(tid(t)), rc)
}
fn vg(g: &str, rc: Rect) -> View {
    View::new(ViewSource::AlternateGroup(gid(g)), rc)
}
fn full() -> Rect {
    rect(0, 0, 1920, 1080)
}
fn comp(id: &str, views: Vec<View>) -> Composition {
    Composition::new(
        cid(id),
        Provenance::Meedya,
        Canvas::new(r(1920), r(1080)),
        views,
    )
}
fn video(d: &mut VideoPresentation, ids: &[&str]) {
    for i in ids {
        d.tracks.push(VideoTrack::new(tid(i), aid("a")));
    }
}
fn companions(d: &mut VideoPresentation, kind: CompanionKind, ids: &[&str]) {
    for i in ids {
        d.companion_tracks
            .push(CompanionTrack::new(tid(i), aid("a"), kind));
    }
}
fn empty_doc() -> VideoPresentation {
    let mut d = VideoPresentation::new();
    d.assets.push(Asset::new(aid("a")));
    d
}
fn lk(from: &str, to: LinkTarget, kind: LinkKind) -> Link {
    Link::new(tid(from), to, kind, Provenance::Meedya)
}
fn to_t(t: &str) -> LinkTarget {
    LinkTarget::Track(tid(t))
}
fn to_g(g: &str) -> LinkTarget {
    LinkTarget::AlternateGroup(gid(g))
}
fn to_c(c: &str) -> LinkTarget {
    LinkTarget::Composition(cid(c))
}
fn to_v(c: &str, s: ViewSource) -> LinkTarget {
    LinkTarget::View {
        composition: cid(c),
        source: s,
    }
}
fn src_t(t: &str) -> ViewSource {
    ViewSource::Track(tid(t))
}
fn src_g(g: &str) -> ViewSource {
    ViewSource::AlternateGroup(gid(g))
}
fn errs(d: &VideoPresentation) -> Vec<ModelError> {
    d.validate().errors
}
fn warns(d: &VideoPresentation) -> Vec<ModelWarning> {
    d.validate().warnings
}
fn stated<T>(v: T) -> Stated<T> {
    Stated::new(v, Provenance::Meedya)
}
fn labels_lang(l: &str) -> TrackLabels {
    let mut t = TrackLabels::new();
    t.language = Some(stated(l.to_string()));
    t
}
fn labels_roles(roles: Vec<Role>) -> TrackLabels {
    let mut t = TrackLabels::new();
    t.roles = Some(stated(roles));
    t
}

/// Video v1 v2 v3; group `g` = [v3]; compositions `pip` (v1, v2) and `main`
/// (group g); audio a1 a2; subtitles s1 s2; other o1.
fn rich() -> VideoPresentation {
    let mut d = empty_doc();
    video(&mut d, &["v1", "v2", "v3"]);
    d.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("v3")],
    ));
    d.compositions.push(comp(
        "pip",
        vec![vt("v1", full()), vt("v2", rect(10, 10, 100, 100))],
    ));
    d.compositions.push(comp("main", vec![vg("g", full())]));
    companions(&mut d, CompanionKind::Audio, &["a1", "a2"]);
    companions(&mut d, CompanionKind::Subtitle, &["s1", "s2"]);
    companions(&mut d, CompanionKind::Other, &["o1"]);
    d
}
fn with(link: Link) -> VideoPresentation {
    let mut d = rich();
    d.links.push(link);
    d
}

// ------------------------------------------------------------ examples D, E

fn example_d() -> VideoPresentation {
    let mut d = empty_doc();
    video(&mut d, &["v1", "v2"]);
    d.tracks[1].labels = Some(labels_lang("bfi"));
    d.compositions.push(comp(
        "pip",
        vec![vt("v1", full()), vt("v2", rect(1440, 760, 400, 225))],
    ));
    companions(&mut d, CompanionKind::Audio, &["a1"]);
    d.links
        .push(lk("a1", to_v("pip", src_t("v1")), LinkKind::SoundFor));
    d.links
        .push(lk("v2", to_c("pip"), LinkKind::SignLanguageFor));
    d
}

#[test]
fn example_d_signer_in_the_corner() {
    let d = example_d();
    let v = d.validate();
    assert_eq!(v.errors, vec![]);
    assert_eq!(v.warnings, vec![]);
    let vl = |i, scope| ViewLink { link: i, scope };
    assert_eq!(
        d.links_for_view(&cid("pip"), &src_t("v1")),
        vec![vl(0, LinkScope::View), vl(1, LinkScope::Composition)]
    );
    assert_eq!(
        d.links_for_view(&cid("pip"), &src_t("v2")),
        vec![vl(1, LinkScope::Composition)]
    );
    // The same link 1 aimed at the view that shows the signer itself.
    let mut bad = d.clone();
    bad.links[1] = lk("v2", to_v("pip", src_t("v2")), LinkKind::SignLanguageFor);
    assert_eq!(errs(&bad), vec![ModelError::LinkToItself { link: 1 }]);
}

fn example_e(main_shows_group: bool) -> VideoPresentation {
    let mut d = empty_doc();
    video(&mut d, &["v1", "v2"]);
    d.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("v1"), tid("v2")],
    ));
    let v = if main_shows_group {
        vg("g", full())
    } else {
        vt("v2", full())
    };
    d.compositions.push(comp("main", vec![v]));
    companions(&mut d, CompanionKind::Audio, &["a1", "a2"]);
    d.links.push(lk("a1", to_g("g"), LinkKind::SoundFor));
    d.links.push(lk("a2", to_t("v2"), LinkKind::SoundFor));
    d
}

#[test]
fn example_e_camera_angles() {
    let d = example_e(true);
    assert_eq!(errs(&d), vec![]);
    let vl = |i, scope| ViewLink { link: i, scope };
    assert_eq!(
        d.links_for_view(&cid("main"), &src_g("g")),
        vec![
            vl(0, LinkScope::Group),
            vl(1, LinkScope::GroupMember { track: tid("v2") })
        ]
    );
    assert_eq!(d.links_for_view(&cid("main"), &src_t("v2")), vec![]);
    // A link to a view that is not there.
    let mut bad = d.clone();
    bad.links.push(lk(
        "a1",
        to_v("main", src_t("v1")),
        LinkKind::AudioDescriptionOf,
    ));
    assert_eq!(
        errs(&bad),
        vec![ModelError::UnknownReference {
            from: "link 2 to".into(),
            kind: "view",
            id: "v1".into()
        }]
    );
    // main shows track v2 instead.
    let d2 = example_e(false);
    assert_eq!(errs(&d2), vec![]);
    assert_eq!(
        d2.links_for_view(&cid("main"), &src_t("v2")),
        vec![vl(0, LinkScope::Group), vl(1, LinkScope::Track)]
    );
    // Unknown composition: empty.
    assert_eq!(d2.links_for_view(&cid("nope"), &src_t("v2")), vec![]);
}

// --------------------------------------------------------------- example F

fn example_f() -> VideoPresentation {
    let mut d = empty_doc();
    video(&mut d, &["v1", "v2", "v3"]);
    d.compositions.push(comp(
        "pip",
        vec![vt("v1", full()), vt("v2", rect(0, 0, 100, 100))],
    ));
    d.links.push(lk("v3", to_c("pip"), LinkKind::FallbackFor));
    d
}

#[test]
fn example_f_flattened_stand_in() {
    let d = example_f();
    assert_eq!(errs(&d), vec![]);
    let shown = vec![ModelError::FallbackShownToo {
        link: 0,
        composition: cid("pip"),
    }];
    // v3 added as a third view.
    let mut d1 = d.clone();
    d1.compositions[0].views.push(vt("v3", rect(0, 0, 50, 50)));
    assert_eq!(errs(&d1), shown);
    // v3 in a group with v2, the group shown instead of v2.
    let mut d2 = d.clone();
    d2.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("v2"), tid("v3")],
    ));
    d2.compositions[0].views[1] = vg("g", rect(0, 0, 100, 100));
    assert_eq!(errs(&d2), shown);
    // v3 as a fallback for track v1.
    let mut d3 = d.clone();
    d3.links[0] = lk("v3", to_t("v1"), LinkKind::FallbackFor);
    assert_eq!(errs(&d3), vec![]);
    d3.compositions.push(comp(
        "both",
        vec![vt("v1", full()), vt("v3", rect(0, 0, 10, 10))],
    ));
    assert_eq!(
        errs(&d3),
        vec![ModelError::FallbackShownToo {
            link: 0,
            composition: cid("both")
        }]
    );
    // Valid when they share a group and only the group is shown.
    let mut d4 = d.clone();
    d4.links[0] = lk("v3", to_t("v1"), LinkKind::FallbackFor);
    d4.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("v1"), tid("v3")],
    ));
    d4.compositions[0].views = vec![vg("g", full())];
    assert_eq!(errs(&d4), vec![]);
    // Near miss: a fallback to a sound track is never "shown".
    let mut d5 = rich();
    d5.links.push(lk("a1", to_t("a2"), LinkKind::FallbackFor));
    assert_eq!(errs(&d5), vec![]);
}

// --------------------------------------------------------------- example G

#[test]
fn example_g_several_faults() {
    let mut d = empty_doc();
    video(&mut d, &["v1", "v2"]);
    companions(&mut d, CompanionKind::Audio, &["a1", "a2"]);
    companions(&mut d, CompanionKind::Subtitle, &["s1", "s2"]);
    d.links = vec![
        lk("a1", to_t("v1"), LinkKind::SoundFor),
        lk("a1", to_t("v1"), LinkKind::SoundFor),
        lk("a9", to_t("v9"), LinkKind::SoundFor),
        lk("v1", to_t("v1"), LinkKind::SignLanguageFor),
        lk("s1", to_t("v1"), LinkKind::SoundFor),
        lk("a1", to_t("s1"), LinkKind::DefaultSubtitles),
        lk("a1", to_t("s2"), LinkKind::DefaultSubtitles),
        lk("a1", to_t("a2"), LinkKind::FallbackFor),
        lk("a2", to_t("a1"), LinkKind::FallbackFor),
    ];
    let unknown = |from: &str, id: &str| ModelError::UnknownReference {
        from: from.into(),
        kind: "track",
        id: id.into(),
    };
    assert_eq!(
        errs(&d),
        vec![
            ModelError::DuplicateLink {
                first: 0,
                second: 1
            },
            unknown("link 2 from", "a9"),
            unknown("link 2 to", "v9"),
            ModelError::LinkToItself { link: 3 },
            ModelError::InvalidLinkEnds { link: 4 },
            ModelError::SeveralLinkTargets {
                first: 5,
                second: 6
            },
            ModelError::LinkCycle { link: 7 },
            ModelError::LinkCycle { link: 8 },
        ]
    );
}

// --------------------------------------------------------------- example H, I

#[test]
fn example_h_labels_typed_by_hand() {
    let mut d = empty_doc();
    video(&mut d, &["v1", "v2", "v3", "v4", "v5"]);
    let langs = ["English", "eng", "en-JJ", "en-GB", "und"];
    for (t, l) in d.tracks.iter_mut().zip(langs) {
        t.labels = Some(labels_lang(l));
    }
    let w = warns(&d);
    assert_eq!(
        w,
        vec![
            ModelWarning::LanguageNotRecognised {
                track: tid("v1"),
                value: "English".into()
            },
            ModelWarning::LanguageNotCanonical {
                track: tid("v2"),
                value: "eng".into(),
                canonical: "en".into()
            },
            ModelWarning::LanguageDoubt {
                track: tid("v3"),
                value: "en-JJ".into()
            },
        ]
    );
    // Written and read again: all five texts are unchanged.
    let (back, _) = from_json(to_json(&d).unwrap().as_bytes()).unwrap();
    let texts: Vec<_> = back
        .tracks
        .iter()
        .map(|t| {
            t.labels
                .as_ref()
                .unwrap()
                .language
                .as_ref()
                .unwrap()
                .value
                .clone()
        })
        .collect();
    assert_eq!(texts, langs);
    let tags: Vec<_> = back
        .tracks
        .iter()
        .map(|t| t.labels.as_ref().unwrap().language_tag().unwrap())
        .collect();
    let tag_texts: Vec<&str> = tags.iter().map(|t| t.tag.as_str()).collect();
    assert_eq!(tag_texts, ["English", "en", "en-JJ", "en-GB", "und"]);
    assert!(tags[0].is_malformed());
    assert_eq!(TrackLabels::new().language_tag(), None);
    // Other near misses: `xyz` is not known (und), `en_US` and empty text.
    assert_eq!(labels_lang("xyz").language_tag().unwrap().tag, "und");
    assert!(labels_lang("en_US").language_tag().unwrap().is_malformed());
    assert!(labels_lang("").language_tag().unwrap().is_malformed());
    let mut d2 = empty_doc();
    video(&mut d2, &["v1", "v2", "v3", "v4"]);
    for (t, l) in d2.tracks.iter_mut().zip(["xyz", "en_US", "", "jp-JP"]) {
        t.labels = Some(labels_lang(l));
    }
    let codes: Vec<_> = warns(&d2).iter().map(|w| w.code()).collect();
    assert_eq!(
        codes,
        [
            "language_not_recognised",
            "language_not_recognised",
            "language_not_recognised",
            "language_doubt"
        ]
    );
}

#[test]
fn example_i_roles() {
    let mk = |roles: Option<Vec<Role>>| {
        let mut d = rich();
        d.companion_tracks[0].labels = roles.map(labels_roles);
        d.links.push(lk("a1", to_t("v1"), LinkKind::CommentaryOn));
        d
    };
    assert_eq!(warns(&mk(None)), vec![]);
    assert_eq!(
        warns(&mk(Some(vec![]))),
        vec![ModelWarning::RoleDisagreesWithLink { link: 0 }]
    );
    assert_eq!(warns(&mk(Some(vec![Role::Commentary]))), vec![]);
    assert_eq!(
        errs(&mk(Some(vec![Role::Sdh, Role::Sdh]))),
        vec![ModelError::RepeatedRole { track: tid("a1") }]
    );
    // Audio description, and the forced-only track.
    let mut d = rich();
    d.companion_tracks[0].labels = Some(labels_roles(vec![Role::Commentary]));
    d.links
        .push(lk("a1", to_t("v1"), LinkKind::AudioDescriptionOf));
    assert_eq!(
        warns(&d),
        vec![ModelWarning::RoleDisagreesWithLink { link: 0 }]
    );
    let mut d = rich();
    d.companion_tracks[3].labels = Some(labels_roles(vec![Role::Sdh]));
    d.links
        .push(lk("s1", to_t("s2"), LinkKind::ForcedSubtitles));
    assert_eq!(
        warns(&d),
        vec![ModelWarning::RoleDisagreesWithLink { link: 0 }]
    );
    d.companion_tracks[3].labels = Some(labels_roles(vec![Role::Sdh, Role::Forced]));
    assert_eq!(warns(&d), vec![]);
    // `sign_language` is not a role word: reading is refused.
    let json = to_json(&mk(Some(vec![Role::Sdh]))).unwrap();
    let bad = json.replace("\"sdh\"", "\"sign_language\"");
    assert!(matches!(
        from_json(bad.as_bytes()),
        Err(DocumentError::Json(_))
    ));
    assert!(matches!(
        from_json_unchecked(bad.as_bytes()),
        Err(DocumentError::Json(_))
    ));
}

#[test]
fn role_words_are_the_six_known() {
    let words: Vec<&str> = Role::ALL.iter().map(|r| r.as_str()).collect();
    assert_eq!(
        words,
        [
            "alternate",
            "audio_description",
            "commentary",
            "sdh",
            "forced",
            "other"
        ]
    );
}

// ------------------------------------------------------ example J, labelled

#[test]
fn example_j_stored_order_and_menu_order() {
    let mut d = rich();
    d.companion_tracks.truncate(2);
    d.companion_tracks[0].labels = {
        let mut l = labels_lang("en");
        l.roles = Some(stated(vec![Role::Commentary]));
        Some(l)
    };
    d.companion_tracks[1].labels = {
        let mut l = labels_lang("de");
        l.roles = Some(stated(vec![]));
        Some(l)
    };
    d.companion_tracks.push(CompanionTrack::new(
        tid("a3"),
        aid("a"),
        CompanionKind::Audio,
    ));
    d.companion_tracks[2].labels = {
        let mut l = labels_lang("en");
        l.roles = Some(stated(vec![]));
        Some(l)
    };
    let before = d.clone();
    let ids = |v: &[LabelledTrack]| v.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    let mut t = d.labelled_tracks(CompanionKind::Audio);
    assert_eq!(ids(&t), ["a1", "a2", "a3"]);
    sort_tracks(&mut t);
    assert_eq!(ids(&t), ["a2", "a3", "a1"]);
    let mut t = d.labelled_tracks(CompanionKind::Audio);
    let ctx = PresentationContext {
        preferences: vec![canonicalise("en")],
        accessibility: Accessibility::default(),
    };
    sort_for_presentation(&mut t, &ctx, |a: &str, b: &str| a.cmp(b));
    assert_eq!(ids(&t), ["a3", "a1", "a2"]);
    assert_eq!(d, before);
}

#[test]
fn labelled_tracks_only_trusts_actionable_labels() {
    let mut d = rich();
    let mut l = labels_lang("fr");
    l.roles = Some(stated(vec![Role::Sdh]));
    l.original = Some(stated(true));
    l.default = Some(stated(true));
    d.companion_tracks[0].labels = Some(l.clone());
    // Archival and unknown facts are records.
    for p in [Provenance::Archival, Provenance::Unknown] {
        let mut l2 = l.clone();
        l2.language.as_mut().unwrap().provenance = p;
        l2.roles.as_mut().unwrap().provenance = p;
        l2.original.as_mut().unwrap().provenance = p;
        l2.default.as_mut().unwrap().provenance = p;
        d.companion_tracks[0].labels = Some(l2);
        let t = &d.labelled_tracks(CompanionKind::Audio)[0];
        assert_eq!(t.language.tag, "und");
        assert!(t.roles.is_empty() && !t.roles_stated && !t.original && !t.default);
    }
    d.companion_tracks[0].labels = Some(l);
    let t = &d.labelled_tracks(CompanionKind::Audio)[0];
    assert_eq!(t.language.tag, "fr");
    assert_eq!(t.roles, vec![Role::Sdh]);
    assert!(t.roles_stated && t.original && t.default);
    // An actionable group's default counts; an archival group's does not.
    let mut d = rich();
    let mut g = AlternateGroup::new(gid("ag"), Provenance::Native, vec![tid("a1"), tid("a2")]);
    g.default = Some(tid("a2"));
    d.companion_groups.push(g);
    let t = d.labelled_tracks(CompanionKind::Audio);
    assert!(!t[0].default && t[1].default);
    d.companion_groups[0].provenance = Provenance::Archival;
    assert!(!d.labelled_tracks(CompanionKind::Audio)[1].default);
    // Other has no presentation kind; subtitle and audio do.
    use meedya_lang::{PresentationItem, PresentationKind, SelectableTrack, TrackItem, TrackType};
    let o = &d.labelled_tracks(CompanionKind::Other)[0];
    assert_eq!(o.kind(), None);
    assert_eq!(o.track_type(), TrackType::Other);
    let s = &d.labelled_tracks(CompanionKind::Subtitle)[0];
    assert_eq!(s.kind(), Some(PresentationKind::Subtitle));
    assert_eq!(s.id(), "s1");
    assert!(!s.is_default());
}

#[test]
fn example_k_json_forms() {
    let mut d = empty_doc();
    video(&mut d, &["v1"]);
    companions(&mut d, CompanionKind::Audio, &["a1", "a2"]);
    let mut l = Link::new(
        tid("a2"),
        to_t("a1"),
        LinkKind::FallbackFor,
        Provenance::Translated,
    );
    l.evidence.push(RawField::new("tref.fall", "1>2"));
    d.links.push(l);
    let text = serde_json::to_string(&d.links[0]).unwrap();
    assert_eq!(
        text,
        r#"{"from":"a2","to":{"track":"a1"},"kind":"fallback_for","provenance":"translated","evidence":[{"name":"tref.fall","value":"1>2"}]}"#
    );
    let dd = example_d();
    assert_eq!(
        serde_json::to_string(&dd.links[0].to).unwrap(),
        r#"{"view":{"composition":"pip","source":{"track":"v1"}}}"#
    );
    let mut labels = TrackLabels::new();
    let mut lang = Stated::new("en-GB".to_string(), Provenance::Native);
    lang.evidence.push(RawField::new("elng", "en-GB"));
    lang.evidence.push(RawField::new("mdhd", "eng"));
    labels.language = Some(lang);
    assert_eq!(
        serde_json::to_string(&labels).unwrap(),
        r#"{"language":{"value":"en-GB","provenance":"native","evidence":[{"name":"elng","value":"en-GB"},{"name":"mdhd","value":"eng"}]}}"#
    );
    let main = Stated::new(Vec::<Role>::new(), Provenance::Meedya);
    assert_eq!(
        serde_json::to_string(&main).unwrap(),
        r#"{"value":[],"provenance":"meedya"}"#
    );
    // Targets.
    assert_eq!(
        serde_json::to_string(&to_g("g")).unwrap(),
        r#"{"alternate_group":"g"}"#
    );
    assert_eq!(
        serde_json::to_string(&to_c("c")).unwrap(),
        r#"{"composition":"c"}"#
    );
    // The whole document round-trips and stays at version 1.
    let text = to_json(&d).unwrap();
    assert!(text.starts_with(r#"{"schema_version":1,"#));
    let (back, _) = from_json(text.as_bytes()).unwrap();
    assert_eq!(back, d);
    assert_eq!(SCHEMA_VERSION, 1);
}

#[test]
fn documents_without_the_new_parts_are_written_as_before() {
    let mut d = empty_doc();
    video(&mut d, &["v1"]);
    assert_eq!(
        to_json(&d).unwrap(),
        r#"{"schema_version":1,"assets":[{"id":"a"}],"tracks":[{"id":"v1","asset":"a"}],"alternate_groups":[],"compositions":[]}"#
    );
}

#[test]
fn unknown_fields_survive_at_the_three_new_levels() {
    let mut d = rich();
    let mut l = labels_lang("en");
    l.title = Some(stated("T".to_string()));
    d.companion_tracks[0].labels = Some(l);
    d.links.push(lk("a1", to_t("v1"), LinkKind::SoundFor));
    let mut v: serde_json::Value = serde_json::from_str(&to_json(&d).unwrap()).unwrap();
    v["companion_tracks"][0]["x_track"] = serde_json::json!(1);
    v["companion_tracks"][0]["labels"]["x_labels"] = serde_json::json!({"k": [1, 2]});
    v["links"][0]["x_link"] = serde_json::json!("keep");
    let (back, _) = from_json(v.to_string().as_bytes()).unwrap();
    assert!(back.companion_tracks[0]
        .unknown_fields()
        .contains_key("x_track"));
    assert!(back.companion_tracks[0]
        .labels
        .as_ref()
        .unwrap()
        .unknown_fields()
        .contains_key("x_labels"));
    assert!(back.links[0].unknown_fields().contains_key("x_link"));
    let again: serde_json::Value = serde_json::from_str(&to_json(&back).unwrap()).unwrap();
    assert_eq!(again["links"][0]["x_link"], "keep");
    assert_eq!(again["companion_tracks"][0]["x_track"], 1);
    assert_eq!(
        again["companion_tracks"][0]["labels"]["x_labels"]["k"][1],
        2
    );
}

// ------------------------------------------------------- allowed ends table

#[test]
fn allowed_ends_table_row_by_row() {
    // (kind, from, good targets, one wrong from, one wrong target)
    let pic = |_: ()| vec![to_t("v1"), to_g("g"), to_v("pip", src_t("v1")), to_c("pip")];
    let mut rows: Vec<(LinkKind, &str, Vec<LinkTarget>, &str, LinkTarget)> = Vec::new();
    rows.push((LinkKind::SoundFor, "a1", pic(()), "s1", to_t("a2")));
    rows.push((
        LinkKind::AudioDescriptionOf,
        "a1",
        pic(()),
        "s1",
        to_t("s2"),
    ));
    let mut with_audio = pic(());
    with_audio.push(to_t("a2"));
    rows.push((
        LinkKind::SubtitlesFor,
        "s1",
        with_audio.clone(),
        "a1",
        to_t("s2"),
    ));
    for from in ["a1", "s1", "v2"] {
        // `v2` to a picture: not itself and not shown with `g`.
        rows.push((
            LinkKind::CommentaryOn,
            from,
            vec![to_t("v1"), to_c("main")],
            "o1",
            to_t("o1"),
        ));
    }
    rows.push((
        LinkKind::CommentaryOn,
        "a1",
        vec![to_t("a2")],
        "o1",
        to_t("s2"),
    ));
    rows.push((
        LinkKind::SignLanguageFor,
        "v2",
        vec![to_t("v1"), to_g("g"), to_c("main"), to_t("a1")],
        "a1",
        to_t("s2"),
    ));
    rows.push((
        LinkKind::DefaultSubtitles,
        "a1",
        vec![to_t("s2")],
        "s1",
        to_t("v1"),
    ));
    rows.push((
        LinkKind::ForcedSubtitles,
        "s1",
        vec![to_t("s2")],
        "a1",
        to_t("a2"),
    ));
    rows.push((
        LinkKind::FallbackFor,
        "a1",
        vec![to_t("a2")],
        "o1",
        to_t("s2"),
    ));
    rows.push((
        LinkKind::FallbackFor,
        "s1",
        vec![to_t("s2")],
        "o1",
        to_t("a1"),
    ));
    rows.push((
        LinkKind::FallbackFor,
        "v3",
        vec![to_t("v1"), to_c("pip")],
        "o1",
        to_t("a1"),
    ));
    for (kind, from, good, wrong_from, wrong_to) in rows {
        for to in good {
            let d = with(lk(from, to.clone(), kind));
            assert_eq!(errs(&d), vec![], "{kind:?} {from} -> {to:?}");
        }
        // One wrong `from`.
        let to = match kind {
            LinkKind::DefaultSubtitles | LinkKind::ForcedSubtitles => to_t("s2"),
            LinkKind::FallbackFor => to_t("a2"),
            _ => to_t("v1"),
        };
        let d = with(lk(wrong_from, to, kind));
        assert_eq!(
            errs(&d),
            vec![ModelError::InvalidLinkEnds { link: 0 }],
            "{kind:?} wrong from {wrong_from}"
        );
        // One wrong `to`.
        let d = with(lk(from, wrong_to.clone(), kind));
        assert_eq!(
            errs(&d),
            vec![ModelError::InvalidLinkEnds { link: 0 }],
            "{kind:?} wrong to {wrong_to:?}"
        );
    }
    // Further wrong ends: an audio track as the fallback for a composition,
    // and a video fallback for a group.
    let d = with(lk("a1", to_c("pip"), LinkKind::FallbackFor));
    assert_eq!(errs(&d), vec![ModelError::InvalidLinkEnds { link: 0 }]);
    let d = with(lk("v1", to_g("g"), LinkKind::FallbackFor));
    assert_eq!(errs(&d), vec![ModelError::InvalidLinkEnds { link: 0 }]);
    // A fallback track of the wrong kind: video for audio.
    let d = with(lk("v3", to_t("a1"), LinkKind::FallbackFor));
    assert_eq!(errs(&d), vec![ModelError::InvalidLinkEnds { link: 0 }]);
}

#[test]
fn every_new_error_and_warning_has_a_near_miss() {
    // UnknownReference: each kind, and the near miss of a known one.
    let unknown = |link: Link| errs(&with(link));
    assert_eq!(
        unknown(lk("a1", to_g("nope"), LinkKind::SoundFor)),
        vec![ModelError::UnknownReference {
            from: "link 0 to".into(),
            kind: "alternate group",
            id: "nope".into()
        }]
    );
    assert_eq!(
        unknown(lk("a1", to_c("nope"), LinkKind::SoundFor)),
        vec![ModelError::UnknownReference {
            from: "link 0 to".into(),
            kind: "composition",
            id: "nope".into()
        }]
    );
    assert_eq!(
        unknown(lk("a1", to_v("nope", src_t("v1")), LinkKind::SoundFor)),
        vec![ModelError::UnknownReference {
            from: "link 0 to".into(),
            kind: "composition",
            id: "nope".into()
        }]
    );
    assert_eq!(
        unknown(lk("a1", to_v("pip", src_g("g")), LinkKind::SoundFor)),
        vec![ModelError::UnknownReference {
            from: "link 0 to".into(),
            kind: "view",
            id: "g".into()
        }]
    );
    assert_eq!(
        errs(&with(lk(
            "a1",
            to_v("pip", src_t("v2")),
            LinkKind::SoundFor
        ))),
        vec![]
    );
    // LinkToItself: the track, a group holding it, a view showing it; but a
    // composition showing it is fine.
    let mut d = rich();
    d.alternate_groups[0].members.push(tid("v2"));
    // v2 is in `g` now, so `pip` shows v2 and `main` shows its group.
    d.compositions[0].views[1] = vg("g", rect(0, 0, 10, 10));
    d.compositions[1].views = vec![vt("v1", full())];
    d.links.push(lk("v2", to_g("g"), LinkKind::SignLanguageFor));
    assert_eq!(errs(&d), vec![ModelError::LinkToItself { link: 0 }]);
    d.links[0] = lk("v2", to_v("pip", src_g("g")), LinkKind::SignLanguageFor);
    assert_eq!(errs(&d), vec![ModelError::LinkToItself { link: 0 }]);
    d.links[0] = lk("v2", to_c("pip"), LinkKind::SignLanguageFor);
    assert_eq!(errs(&d), vec![]);
    d.links[0] = lk("v1", to_g("g"), LinkKind::SignLanguageFor);
    assert_eq!(errs(&d), vec![]);
    // DuplicateLink whatever the provenance; a different target is no duplicate.
    let mut d = rich();
    d.links.push(lk("a1", to_t("v1"), LinkKind::SoundFor));
    let mut l2 = lk("a1", to_t("v1"), LinkKind::SoundFor);
    l2.provenance = Provenance::Archival;
    d.links.push(l2);
    assert_eq!(
        errs(&d),
        vec![ModelError::DuplicateLink {
            first: 0,
            second: 1
        }]
    );
    d.links[1] = lk("a1", to_t("v2"), LinkKind::SoundFor);
    assert_eq!(errs(&d), vec![]);
    // SeveralLinkTargets for forced as well; different `from` is fine.
    let mut d = rich();
    d.links
        .push(lk("s1", to_t("s2"), LinkKind::ForcedSubtitles));
    d.links
        .push(lk("s1", to_t("s1"), LinkKind::ForcedSubtitles));
    // the second names itself, so is faulty for another reason:
    assert_eq!(errs(&d), vec![ModelError::LinkToItself { link: 1 }]);
    d.companion_tracks.push(CompanionTrack::new(
        tid("s3"),
        aid("a"),
        CompanionKind::Subtitle,
    ));
    d.links[1] = lk("s1", to_t("s3"), LinkKind::ForcedSubtitles);
    assert_eq!(
        errs(&d),
        vec![ModelError::SeveralLinkTargets {
            first: 0,
            second: 1
        }]
    );
    d.links[1] = lk("s2", to_t("s3"), LinkKind::ForcedSubtitles);
    assert_eq!(errs(&d), vec![]);
    // LinkCycle for forced_subtitles; a chain is no cycle.
    d.links[1] = lk("s2", to_t("s1"), LinkKind::ForcedSubtitles);
    assert_eq!(
        errs(&d),
        vec![
            ModelError::LinkCycle { link: 0 },
            ModelError::LinkCycle { link: 1 }
        ]
    );
    // MixedCompanionGroup and DefaultDisagrees, with near misses.
    let mut d = rich();
    let mut g = AlternateGroup::new(gid("ag"), Provenance::Meedya, vec![tid("a1"), tid("a2")]);
    g.default = Some(tid("a1"));
    d.companion_groups.push(g);
    assert_eq!(warns(&d), vec![]);
    d.companion_groups[0].members.push(tid("s1"));
    assert_eq!(
        warns(&d),
        vec![ModelWarning::MixedCompanionGroup { group: gid("ag") }]
    );
    d.companion_groups[0].members.pop();
    let flag = |v: bool| {
        let mut l = TrackLabels::new();
        l.default = Some(stated(v));
        Some(l)
    };
    d.companion_tracks[0].labels = flag(false);
    assert_eq!(
        warns(&d),
        vec![ModelWarning::DefaultDisagrees { group: gid("ag") }]
    );
    d.companion_tracks[0].labels = flag(true);
    assert_eq!(warns(&d), vec![]);
    d.companion_tracks[1].labels = flag(true);
    assert_eq!(
        warns(&d),
        vec![ModelWarning::DefaultDisagrees { group: gid("ag") }]
    );
    d.companion_tracks[1].labels = flag(false);
    assert_eq!(warns(&d), vec![]);
}

#[test]
fn companion_tracks_and_groups_get_the_existing_errors() {
    let mut d = rich();
    // Duplicate identifiers across both lists, and a bad asset.
    d.companion_tracks.push(CompanionTrack::new(
        tid("v1"),
        aid("a"),
        CompanionKind::Audio,
    ));
    d.companion_tracks.push(CompanionTrack::new(
        tid("a1"),
        aid("zz"),
        CompanionKind::Audio,
    ));
    assert_eq!(
        errs(&d),
        vec![
            ModelError::DuplicateId {
                kind: "track",
                id: "v1".into()
            },
            ModelError::DuplicateId {
                kind: "track",
                id: "a1".into()
            },
            ModelError::UnknownReference {
                from: "track a1".into(),
                kind: "asset",
                id: "zz".into()
            },
        ]
    );
    // Native identifiers are unique across both lists, per asset.
    let mut d = rich();
    d.tracks[0].native_id = Some(NativeTrackId::Mp4 { track_id: 7 });
    d.companion_tracks[0].native_id = Some(NativeTrackId::Mp4 { track_id: 7 });
    assert_eq!(
        errs(&d),
        vec![ModelError::DuplicateNativeId {
            asset: aid("a"),
            first: tid("v1"),
            second: tid("a1")
        }]
    );
    d.companion_tracks[0].native_id = Some(NativeTrackId::Mp4 { track_id: 0 });
    assert_eq!(
        errs(&d),
        vec![ModelError::InvalidNativeId { track: tid("a1") }]
    );
    d.companion_tracks[0].native_id = None;
    d.companion_tracks[0].mp4_header = Some(Mp4TrackHeader::new(
        0x0100_0000,
        0,
        0,
        Mp4TrackHeader::IDENTITY_MATRIX,
        0,
        0,
    ));
    assert_eq!(
        errs(&d),
        vec![ModelError::InvalidMp4Flags { track: tid("a1") }]
    );
    // Groups: members must be companion tracks.
    let mut d = rich();
    d.companion_groups
        .push(AlternateGroup::new(gid("g"), Provenance::Meedya, vec![]));
    d.companion_groups.push(AlternateGroup::new(
        gid("c1"),
        Provenance::Meedya,
        vec![tid("a1"), tid("a1"), tid("v1")],
    ));
    d.companion_groups.push(AlternateGroup::new(
        gid("c2"),
        Provenance::Meedya,
        vec![tid("a1")],
    ));
    d.companion_groups[1].default = Some(tid("a2"));
    d.companion_groups[2].default = Some(tid("zz"));
    assert_eq!(
        errs(&d),
        vec![
            ModelError::DuplicateId {
                kind: "alternate group",
                id: "g".into()
            },
            ModelError::EmptyGroup { group: gid("g") },
            ModelError::RepeatedGroupMember {
                group: gid("c1"),
                track: tid("a1")
            },
            ModelError::UnknownReference {
                from: "group c1".into(),
                kind: "companion track",
                id: "v1".into()
            },
            ModelError::DefaultNotInGroup {
                group: gid("c1"),
                track: tid("a2")
            },
            ModelError::TrackInSeveralGroups {
                track: tid("a1"),
                first: gid("c1"),
                second: gid("c2")
            },
            ModelError::UnknownReference {
                from: "group c2 default".into(),
                kind: "companion track",
                id: "zz".into()
            },
        ]
    );
    // A native group whose members disagree.
    let mut d = rich();
    let hdr = |n| {
        Some(Mp4TrackHeader::new(
            3,
            0,
            n,
            Mp4TrackHeader::IDENTITY_MATRIX,
            0,
            0,
        ))
    };
    d.companion_tracks[0].mp4_header = hdr(1);
    d.companion_tracks[1].mp4_header = hdr(2);
    d.companion_groups.push(AlternateGroup::new(
        gid("ag"),
        Provenance::Native,
        vec![tid("a1"), tid("a2")],
    ));
    assert_eq!(
        warns(&d),
        vec![ModelWarning::NativeGroupDisagrees { group: gid("ag") }]
    );
    d.companion_tracks[1].mp4_header = hdr(1);
    assert_eq!(warns(&d), vec![]);
    // Video groups and views still name video tracks only.
    let mut d = rich();
    d.alternate_groups.push(AlternateGroup::new(
        gid("bad"),
        Provenance::Meedya,
        vec![tid("a1")],
    ));
    assert_eq!(
        errs(&d),
        vec![ModelError::UnknownReference {
            from: "group bad".into(),
            kind: "track",
            id: "a1".into()
        }]
    );
    let mut d = rich();
    d.compositions[0].views.push(vt("a1", full()));
    assert!(matches!(
        errs(&d)[0],
        ModelError::UnknownReference { kind: "track", .. }
    ));
}

#[test]
fn codes_are_distinct_and_fixed() {
    let all_errors: Vec<ModelError> = vec![
        ModelError::RepeatedRole { track: tid("t") },
        ModelError::LinkToItself { link: 0 },
        ModelError::InvalidLinkEnds { link: 0 },
        ModelError::DuplicateLink {
            first: 0,
            second: 1,
        },
        ModelError::SeveralLinkTargets {
            first: 0,
            second: 1,
        },
        ModelError::FallbackShownToo {
            link: 0,
            composition: cid("c"),
        },
        ModelError::LinkCycle { link: 0 },
    ];
    let codes: Vec<&str> = all_errors.iter().map(|e| e.code()).collect();
    assert_eq!(
        codes,
        [
            "repeated_role",
            "link_to_itself",
            "invalid_link_ends",
            "duplicate_link",
            "several_link_targets",
            "fallback_shown_too",
            "link_cycle"
        ]
    );
    let all_warnings = vec![
        ModelWarning::LanguageNotRecognised {
            track: tid("t"),
            value: String::new(),
        },
        ModelWarning::LanguageNotCanonical {
            track: tid("t"),
            value: String::new(),
            canonical: String::new(),
        },
        ModelWarning::LanguageDoubt {
            track: tid("t"),
            value: String::new(),
        },
        ModelWarning::MixedCompanionGroup { group: gid("g") },
        ModelWarning::DefaultDisagrees { group: gid("g") },
        ModelWarning::RoleDisagreesWithLink { link: 0 },
    ];
    let codes: Vec<&str> = all_warnings.iter().map(|e| e.code()).collect();
    assert_eq!(
        codes,
        [
            "language_not_recognised",
            "language_not_canonical",
            "language_doubt",
            "mixed_companion_group",
            "default_disagrees",
            "role_disagrees_with_link"
        ]
    );
    // Messages never panic and are not empty.
    for e in &all_errors {
        assert!(!e.to_string().is_empty());
    }
    for w in &all_warnings {
        assert!(!w.to_string().is_empty());
    }
    let kinds: Vec<String> = LinkKind::ALL
        .iter()
        .map(|k| serde_json::to_string(k).unwrap())
        .collect();
    assert_eq!(kinds.len(), 8);
    assert_eq!(
        kinds.iter().collect::<std::collections::HashSet<_>>().len(),
        8
    );
}

// ------------------------------------------------------- never inferred

#[test]
fn nothing_is_inferred() {
    // One picture and one sound give no link, and the sound is unlinked.
    let mut d = empty_doc();
    video(&mut d, &["v1"]);
    companions(&mut d, CompanionKind::Audio, &["a1"]);
    assert!(d.links.is_empty());
    assert_eq!(d.unlinked_tracks(), vec![&tid("a1")]);
    // A title that says "commentary" gives no role, no warning.
    let mut l = TrackLabels::new();
    l.title = Some(stated("Director's commentary".to_string()));
    d.companion_tracks[0].labels = Some(l);
    let t = &d.labelled_tracks(CompanionKind::Audio)[0];
    assert!(t.roles.is_empty() && !t.roles_stated);
    assert_eq!(warns(&d), vec![]);
    // One enabled sound track outside any group is no default.
    let mut h = Mp4TrackHeader::new(3, 0, 0, Mp4TrackHeader::IDENTITY_MATRIX, 0, 0);
    h.alternate_group = 0;
    d.companion_tracks[0].mp4_header = Some(h);
    assert!(!d.labelled_tracks(CompanionKind::Audio)[0].default);
    // Same language, same names: still unlinked.
    d.companion_tracks[0].labels = Some(labels_lang("en"));
    d.tracks[0].labels = Some(labels_lang("en"));
    assert!(d.links_for_view(&cid("x"), &src_t("v1")).is_empty());
    assert_eq!(d.unlinked_tracks(), vec![&tid("a1")]);
}

#[test]
fn unlinked_tracks_counts_only_picture_links() {
    let mut d = rich();
    d.links.push(lk("a1", to_t("v1"), LinkKind::SoundFor));
    d.links.push(lk("a2", to_t("a1"), LinkKind::FallbackFor));
    d.links.push(lk("s1", to_t("v1"), LinkKind::SubtitlesFor));
    let mut arch = lk("s2", to_t("v1"), LinkKind::SubtitlesFor);
    arch.provenance = Provenance::Archival;
    d.links.push(arch);
    let u: Vec<&str> = d.unlinked_tracks().iter().map(|t| t.as_str()).collect();
    assert_eq!(u, ["a2", "s2"]);
}

// ---------------------------------------------------------------- hostile

#[test]
fn limits_at_and_one_over() {
    let limit_only = |d: &VideoPresentation| {
        let e = errs(d);
        e.iter()
            .all(|x| matches!(x, ModelError::LimitExceeded { .. }))
            && !e.is_empty()
    };
    // companion tracks
    let mut d = empty_doc();
    for i in 0..256 {
        d.companion_tracks.push(CompanionTrack::new(
            tid(&format!("c{i}")),
            aid("a"),
            CompanionKind::Audio,
        ));
    }
    assert_eq!(errs(&d), vec![]);
    d.companion_tracks.push(CompanionTrack::new(
        tid("c256"),
        aid("a"),
        CompanionKind::Audio,
    ));
    assert!(limit_only(&d));
    // companion groups
    let mut d = empty_doc();
    companions(&mut d, CompanionKind::Audio, &["a1"]);
    for i in 0..256 {
        d.companion_groups.push(AlternateGroup::new(
            gid(&format!("g{i}")),
            Provenance::Meedya,
            vec![tid("a1")],
        ));
    }
    assert!(!limit_only(&d));
    d.companion_groups.push(AlternateGroup::new(
        gid("g256"),
        Provenance::Meedya,
        vec![tid("a1")],
    ));
    assert!(limit_only(&d));
    // evidence, roles, title and language bytes
    let evidence = |n: usize| -> Vec<RawField> {
        (0..n)
            .map(|i| RawField::new(format!("f{i}"), "v"))
            .collect()
    };
    let mk = |f: &dyn Fn(&mut TrackLabels)| {
        let mut d = empty_doc();
        companions(&mut d, CompanionKind::Audio, &["a1"]);
        let mut l = TrackLabels::new();
        f(&mut l);
        d.companion_tracks[0].labels = Some(l);
        d
    };
    let ev16 = |l: &mut TrackLabels| {
        let mut s = stated("en".to_string());
        s.evidence = evidence(16);
        l.language = Some(s);
    };
    assert_eq!(errs(&mk(&ev16)), vec![]);
    let ev17 = |l: &mut TrackLabels| {
        let mut s = stated("en".to_string());
        s.evidence = evidence(17);
        l.language = Some(s);
    };
    assert!(limit_only(&mk(&ev17)));
    let roles16 = |l: &mut TrackLabels| l.roles = Some(stated(vec![Role::Sdh; 16]));
    assert!(!limit_only(&mk(&roles16)));
    let roles17 = |l: &mut TrackLabels| l.roles = Some(stated(vec![Role::Sdh; 17]));
    assert!(limit_only(&mk(&roles17)));
    let title = |n: usize| move |l: &mut TrackLabels| l.title = Some(stated("t".repeat(n)));
    assert_eq!(errs(&mk(&title(1024))), vec![]);
    assert!(limit_only(&mk(&title(1025))));
    let lang = |n: usize| move |l: &mut TrackLabels| l.language = Some(stated("e".repeat(n)));
    assert!(!limit_only(&mk(&lang(256))));
    assert!(limit_only(&mk(&lang(257))));
    // evidence on a link, and raw text as today
    let mut d = rich();
    let mut l = lk("a1", to_t("v1"), LinkKind::SoundFor);
    l.evidence = evidence(16);
    d.links.push(l);
    assert_eq!(errs(&d), vec![]);
    d.links[0].evidence = evidence(17);
    assert!(limit_only(&d));
    d.links[0].evidence = vec![RawField::new("n", "x".repeat(4097))];
    assert!(limit_only(&d));
    d.links[0].evidence = vec![RawField::new("n", "x".repeat(4096))];
    assert_eq!(errs(&d), vec![]);
}

#[test]
fn a_thousand_and_twenty_four_links_and_one_more() {
    let mut d = empty_doc();
    video(&mut d, &["v1", "v2"]);
    d.alternate_groups.push(AlternateGroup::new(
        gid("g"),
        Provenance::Meedya,
        vec![tid("v2")],
    ));
    d.compositions.push(comp("pip", vec![vt("v1", full())]));
    for i in 0..256 {
        let id = format!("a{i}");
        companions(&mut d, CompanionKind::Audio, &[id.as_str()]);
        for to in [to_t("v1"), to_t("v2"), to_g("g"), to_c("pip")] {
            d.links.push(lk(&id, to, LinkKind::SoundFor));
        }
    }
    assert_eq!(d.links.len(), 1024);
    assert_eq!(errs(&d), vec![]);
    d.links.push(lk("a0", to_t("v1"), LinkKind::CommentaryOn));
    assert!(errs(&d)
        .iter()
        .all(|e| matches!(e, ModelError::LimitExceeded { what: "links", .. })));
    assert!(!errs(&d).is_empty());
}

#[test]
fn a_long_loop_is_found_without_recursion() {
    let mut d = empty_doc();
    for i in 0..256 {
        companions(&mut d, CompanionKind::Audio, &[format!("a{i}").as_str()]);
    }
    for i in 0..256 {
        let next = (i + 1) % 256;
        d.links.push(lk(
            &format!("a{i}"),
            to_t(&format!("a{next}")),
            LinkKind::FallbackFor,
        ));
    }
    let e = errs(&d);
    assert_eq!(e.len(), 256);
    assert!(e
        .iter()
        .enumerate()
        .all(|(i, x)| *x == ModelError::LinkCycle { link: i }));
    // A chain of the same length is no loop.
    d.links.pop();
    assert_eq!(errs(&d), vec![]);
}

#[test]
fn awkward_text_is_kept_exactly() {
    let title = "<script>alert(1)</script>\u{200F}rtl\u{0}end";
    let mut d = rich();
    let mut l = TrackLabels::new();
    l.title = Some(stated(title.to_string()));
    d.companion_tracks[0].labels = Some(l);
    let text = to_json(&d).unwrap();
    let (back, _) = from_json(text.as_bytes()).unwrap();
    assert_eq!(
        back.companion_tracks[0]
            .labels
            .as_ref()
            .unwrap()
            .title
            .as_ref()
            .unwrap()
            .value,
        title
    );
    assert_eq!(errs(&d), vec![]);
}

#[test]
fn unchecked_documents_never_panic_or_loop() {
    let mut d = rich();
    d.links = vec![
        lk("a9", to_t("v9"), LinkKind::SoundFor),
        lk("a1", to_g("none"), LinkKind::SoundFor),
        lk("a1", to_v("pip", src_t("v9")), LinkKind::FallbackFor),
        lk("a1", to_t("a2"), LinkKind::FallbackFor),
        lk("a2", to_t("a1"), LinkKind::FallbackFor),
        lk("a1", to_t("a1"), LinkKind::FallbackFor),
        lk("v1", to_c("pip"), LinkKind::SignLanguageFor),
    ];
    d.companion_groups.push(AlternateGroup::new(
        gid("zz"),
        Provenance::Native,
        vec![tid("a1"), tid("nope")],
    ));
    d.companion_groups[0].default = Some(tid("nope"));
    for c in ["pip", "main", "zz"] {
        for s in [src_t("v1"), src_t("v9"), src_g("g"), src_g("zz")] {
            let _ = d.links_for_view(&cid(c), &s);
        }
    }
    let _ = d.unlinked_tracks();
    for k in [
        CompanionKind::Audio,
        CompanionKind::Subtitle,
        CompanionKind::Other,
    ] {
        let _ = d.labelled_tracks(k);
    }
    assert!(!errs(&d).is_empty());
}

#[test]
fn archival_and_unknown_links_are_checked_but_never_acted_on() {
    let mut d = rich();
    for p in [Provenance::Archival, Provenance::Unknown] {
        let mut l = lk("a1", to_t("v1"), LinkKind::SoundFor);
        l.provenance = p;
        d.links = vec![l];
        assert_eq!(errs(&d), vec![]);
        assert_eq!(d.links_for_view(&cid("pip"), &src_t("v1")), vec![]);
        assert_eq!(d.unlinked_tracks().len(), 4);
        // Checked the same: a faulty record is still an error.
        d.links[0].to = to_t("v9");
        assert_eq!(errs(&d).len(), 1);
    }
}
