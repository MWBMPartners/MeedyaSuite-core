// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// The checker against a real FFmpeg (#125; standard tests SFW-C-01 to C-04).
// Every test file is made here with FFmpeg's own test sources, so none is
// stored in the repository.
//
// Without `ffmpeg` and `ffprobe` on the PATH these tests do nothing and say
// so. With MEEDYA_REQUIRE_FFMPEG=1 (set in CI) their absence is a failure.
// The libx264, libmp3lame and libopus encoders are needed.

#![cfg(feature = "ffmpeg")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;
use std::time::Duration;

use meedya_metadata::check::{
    CannotRun, CheckDepths, CheckReport, CheckRequest, Depth, Expect, FfmpegChecker, Limits,
    MediaChecker, MediaKind, Outcome, Part, Ran,
};

fn works(program: &str) -> bool {
    Command::new(program)
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn have_ffmpeg() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    let found = *FOUND.get_or_init(|| works("ffmpeg") && works("ffprobe"));
    if !found {
        assert!(
            std::env::var("MEEDYA_REQUIRE_FFMPEG").as_deref() != Ok("1"),
            "MEEDYA_REQUIRE_FFMPEG=1 but ffmpeg or ffprobe cannot be run"
        );
        eprintln!("NOT RUN: ffmpeg and ffprobe are needed for this test");
    }
    found
}

macro_rules! needs_ffmpeg {
    () => {
        if !have_ffmpeg() {
            return;
        }
    };
}

fn checker() -> FfmpegChecker {
    FfmpegChecker::new("ffmpeg", "ffprobe")
}

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    /// Run FFmpeg in this folder.
    fn ffmpeg(&self, args: &[&str]) {
        let output = Command::new("ffmpeg")
            .args(["-nostdin", "-hide_banner", "-v", "error", "-y"])
            .args(args)
            .current_dir(self.0.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "ffmpeg {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// A tone of `seconds`, encoded as `codec`.
    fn sound(&self, name: &str, codec: &str, seconds: u32) -> PathBuf {
        let source = format!("sine=frequency=440:duration={seconds}");
        let mut args = vec!["-f", "lavfi", "-i", &source, "-ac", "2", "-c:a", codec];
        if name.ends_with(".mp4") || name.ends_with(".m4a") {
            args.extend(["-movflags", "+faststart", "-f", "mp4"]);
        }
        args.push(name);
        self.ffmpeg(&args);
        self.path(name)
    }

    /// A picture of `seconds` with sound of `sound_seconds`.
    fn video(&self, name: &str, seconds: u32, sound_seconds: u32) -> PathBuf {
        let picture = format!("testsrc=duration={seconds}:size=320x240:rate=25");
        let sound = format!("sine=duration={sound_seconds}");
        self.ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            &picture,
            "-f",
            "lavfi",
            "-i",
            &sound,
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
            name,
        ]);
        self.path(name)
    }

    /// A copy of `from` cut to `percent` of its bytes.
    fn cut(&self, from: &Path, percent: usize) -> PathBuf {
        let bytes = std::fs::read(from).unwrap();
        self.beside(from, "cut", &bytes[..bytes.len() * percent / 100])
    }

    /// A copy of `from` with the last 15% of its bytes zeroed.
    fn zeroed(&self, from: &Path) -> PathBuf {
        let mut bytes = std::fs::read(from).unwrap();
        let start = bytes.len() * 85 / 100;
        bytes[start..].fill(0);
        self.beside(from, "zeroed", &bytes)
    }

    /// A copy of `from` with the first `old` replaced by `new`.
    fn patched(&self, from: &Path, after: &[u8], old: &[u8; 4], new: &[u8; 4]) -> PathBuf {
        let mut bytes = std::fs::read(from).unwrap();
        let find = |bytes: &[u8], from: usize, what: &[u8]| {
            from + bytes[from..]
                .windows(what.len())
                .position(|w| w == what)
                .unwrap()
        };
        let start = find(&bytes, 0, after);
        let at = find(&bytes, start, old);
        bytes[at..at + 4].copy_from_slice(new);
        self.beside(from, "patched", &bytes)
    }

    fn beside(&self, from: &Path, mark: &str, bytes: &[u8]) -> PathBuf {
        let name = format!("{mark}-{}", from.file_name().unwrap().to_str().unwrap());
        let path = self.path(&name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

fn check_as(
    checker: &FfmpegChecker,
    path: &Path,
    expect: Expect,
    depths: CheckDepths,
) -> CheckReport {
    checker.check(&CheckRequest {
        path,
        expect,
        depths,
        cancel: None,
    })
}

fn check(path: &Path) -> CheckReport {
    check_as(&checker(), path, Expect::default(), CheckDepths::STANDARD)
}

fn failed_part(report: &CheckReport) -> Part {
    match &report.outcome {
        Outcome::Failed { part, .. } => *part,
        other => panic!("{} should fail, got {other:?}", report.path.display()),
    }
}

fn why(report: &CheckReport) -> &CannotRun {
    match &report.outcome {
        Outcome::CouldNotRun { why, .. } => why,
        other => panic!(
            "{} should not be checkable, got {other:?}",
            report.path.display()
        ),
    }
}

const SOUND_FILES: &[(&str, &str)] = &[
    ("alac.mp4", "alac"),
    ("aac.mp4", "aac"),
    ("flac.mp4", "flac"),
    ("ac3.mp4", "ac3"),
    ("eac3.mp4", "eac3"),
    ("tone.mp3", "libmp3lame"),
    ("tone.opus", "libopus"),
];

#[test]
fn the_version_is_reported() {
    needs_ffmpeg!();
    let checker = checker();
    let version = checker.version().unwrap();
    assert!(version.starts_with("ffmpeg version"), "{version}");
    assert_eq!(checker.version().unwrap(), version);
    println!("{version}");
}

#[test]
fn sfw_c_01_good_audio_passes_a_full_check() {
    needs_ffmpeg!();
    let folder = Folder::new();
    for (name, codec) in SOUND_FILES {
        let path = folder.sound(name, codec, 20);
        let before = std::fs::read(&path).unwrap();
        let report = check(&path);
        assert_eq!(report.outcome, Outcome::Passed, "{name}: {report:?}");
        assert!(report.fully_checked() && !report.needs_record());
        assert_eq!(report.kind, Some(MediaKind::Audio), "{name}");
        assert_eq!(
            report.ran,
            Ran {
                structure: Depth::Quick,
                sound: Some(Depth::Full),
                picture: None
            }
        );
        assert!(report.length_ms.unwrap().abs_diff(20_000) < 100, "{name}");
        assert!(report.played_ms.unwrap().abs_diff(20_000) < 500, "{name}");
        assert!(report.notes.is_empty(), "{name}: {:?}", report.notes);
        assert!(report
            .tool
            .as_deref()
            .unwrap()
            .starts_with("ffmpeg version"));
        assert_eq!(std::fs::read(&path).unwrap(), before, "{name} changed");
    }
}

#[test]
fn sfw_c_01_audio_damaged_near_its_end_fails() {
    needs_ffmpeg!();
    let folder = Folder::new();
    for (name, codec) in SOUND_FILES {
        let good = folder.sound(name, codec, 20);
        let zeroed = check(&folder.zeroed(&good));
        failed_part(&zeroed);
        assert!(zeroed.needs_record());
        // An Ogg file cut short is the one case FFmpeg cannot see: below.
        if *codec != "libopus" {
            failed_part(&check(&folder.cut(&good, 60)));
        }
    }
}

#[test]
fn a_cut_opus_file_is_not_noticed() {
    // Ogg stores no length: a file cut short simply says it is shorter. This
    // test records the limit; an expected length leaves a note and no more.
    needs_ffmpeg!();
    let folder = Folder::new();
    let cut = folder.cut(&folder.sound("tone.opus", "libopus", 20), 60);
    let expect = Expect {
        length_ms: Some(20_000),
        ..Expect::default()
    };
    let report = check_as(&checker(), &cut, expect, CheckDepths::STANDARD);
    assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
    assert!(report.length_ms.unwrap() < 15_000);
    assert_eq!(report.notes.len(), 1, "{:?}", report.notes);
    assert!(report.notes[0].contains("0:20 was expected"));
}

#[test]
fn audio_that_ends_early_without_an_error_fails_on_its_length() {
    needs_ffmpeg!();
    let folder = Folder::new();
    // An AIFF file states its length at the front, and FFmpeg reads a cut one
    // to its end without complaint.
    // One channel, so that a cut does not leave half a frame behind.
    folder.ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=duration=20",
        "-c:a",
        "pcm_s16be",
        "tone.aiff",
    ]);
    let cut = folder.cut(&folder.path("tone.aiff"), 60);
    let report = check(&cut);
    match &report.outcome {
        Outcome::Failed {
            part: Part::Sound,
            reason,
        } => assert!(
            reason.starts_with("the sound stops at 0:1") && reason.ends_with("of 0:20"),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
}

/// Three seconds from Apple's own ALAC encoder (`ffmpeg -f lavfi -i
/// sine=duration=3 -ac 1 -c:a alac_at -movflags +faststart -f ipod`): it ends
/// in an empty packet.
const EMPTY_FINAL_PACKET: &[u8] = include_bytes!("fixtures/alac-empty-final.m4a");

#[test]
fn an_empty_final_alac_packet_is_only_a_note() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let path = folder.path("apple.m4a");
    std::fs::write(&path, EMPTY_FINAL_PACKET).unwrap();
    // FFmpeg does complain about it, so the test still tests something.
    let plain = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-xerror", "-i"])
        .arg(&path)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&plain.stderr).contains("invalid samples per frame: 0"),
        "this FFmpeg no longer complains"
    );
    let report = check(&path);
    assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
    assert_eq!(report.ran.sound, Some(Depth::Full));
    assert!(
        report.notes.iter().any(|n| n.contains("empty ALAC packet")),
        "{report:?}"
    );

    // Any other damage in the same file still fails it, and so does a cut.
    failed_part(&check(&folder.zeroed(&path)));
    failed_part(&check(&folder.cut(&path, 60)));
    let mut middle = EMPTY_FINAL_PACKET.to_vec();
    let (half, tenth) = (middle.len() / 2, middle.len() / 10);
    middle[half..half + tenth].fill(0);
    failed_part(&check(&folder.beside(&path, "middle", &middle)));
}

#[test]
fn a_file_that_states_no_length_is_read_and_not_compared() {
    needs_ffmpeg!();
    let folder = Folder::new();
    // Written to a pipe, FFmpeg cannot go back and store the length.
    let piped = |name: &str, args: &[&str]| {
        let output = Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error"])
            .args(args)
            .arg("-")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        std::fs::write(folder.path(name), output.stdout).unwrap();
        folder.path(name)
    };
    let sound = piped(
        "sound.mka",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=duration=5",
            "-c:a",
            "flac",
            "-f",
            "matroska",
        ],
    );
    let video = piped(
        "video.webm",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=5:size=64x64",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=5",
            "-c:v",
            "libvpx",
            "-c:a",
            "libopus",
            "-f",
            "webm",
        ],
    );
    for path in [&sound, &video] {
        let expect = Expect {
            length_ms: Some(60_000),
            ..Expect::default()
        };
        let report = check_as(&checker(), path, expect, CheckDepths::STANDARD);
        assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
        assert_eq!(report.length_ms, None, "this file now states a length");
        assert_eq!(report.ran.sound, Some(Depth::Full));
        assert!(report.played_ms.unwrap() > 4000);
        assert!(report.notes[0].contains("does not state it"), "{report:?}");
        // FFmpeg 8.0 adds a note about Opus: see the test below.
        assert!(
            report.notes[1..].iter().all(|n| n.contains("Opus")),
            "{report:?}"
        );
        assert!(report.notes.len() <= 2, "{report:?}");
    }
    // It is still read: one cut part-way through a block is found.
    failed_part(&check(&folder.cut(&sound, 60)));
}

#[test]
fn a_fragmented_mp4_cut_between_fragments_is_not_noticed() {
    // Like Ogg: the file that is left states its own, shorter length. This
    // test records the limit.
    needs_ffmpeg!();
    let folder = Folder::new();
    folder.ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=duration=20",
        "-c:a",
        "aac",
        "-movflags",
        "+empty_moov+default_base_moof",
        "-frag_duration",
        "1000000",
        "-f",
        "mp4",
        "frag.mp4",
    ]);
    let whole = std::fs::read(folder.path("frag.mp4")).unwrap();
    let (mut at, mut fragments) = (0, Vec::new());
    while at + 8 <= whole.len() {
        let size = u32::from_be_bytes(whole[at..at + 4].try_into().unwrap()) as usize;
        if &whole[at + 4..at + 8] == b"moof" {
            fragments.push(at);
        }
        assert!(size >= 8);
        at += size;
    }
    let cut = folder.path("cut.mp4");
    std::fs::write(&cut, &whole[..fragments[fragments.len() / 2]]).unwrap();
    let report = check(&cut);
    assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
    assert!(report.length_ms.unwrap() < 15_000);
}

#[test]
fn a_length_ffmpeg_only_estimates_does_not_fail_a_file() {
    // Silence then noise, with no stored length: FFmpeg guesses far too long.
    needs_ffmpeg!();
    let folder = Folder::new();
    let filter = "[0:a][1:a]concat=n=2:v=0:a=1";
    for (name, codec) in [
        (
            "vbr.mp3",
            &["-c:a", "libmp3lame", "-q:a", "4", "-write_xing", "0"][..],
        ),
        ("raw.aac", &["-c:a", "aac"][..]),
    ] {
        let mut args = vec![
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=mono:d=90",
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=d=30:a=0.5:r=48000",
            "-filter_complex",
            filter,
        ];
        args.extend(codec);
        args.push(name);
        folder.ffmpeg(&args);
        let report = check(&folder.path(name));
        assert_eq!(report.outcome, Outcome::Passed, "{name}: {report:?}");
        assert!(
            report.length_ms.unwrap() > report.played_ms.unwrap() + 5000,
            "{name} no longer shows the fault this test is for: {report:?}"
        );
        assert!(report.notes.iter().any(|n| n.contains("estimates")));
        assert!(report.summary().contains("not compared"));
    }
}

#[test]
fn good_videos_and_cover_art_pass() {
    needs_ffmpeg!();
    let folder = Folder::new();

    let video = check(&folder.video("video.mp4", 20, 20));
    assert_eq!(video.outcome, Outcome::Passed, "{video:?}");
    assert_eq!(video.kind, Some(MediaKind::Video));
    assert_eq!(
        video.ran,
        Ran {
            structure: Depth::Quick,
            sound: Some(Depth::Full),
            picture: Some(Depth::Quick)
        }
    );

    folder.ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=10:size=320x240:rate=25",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-movflags",
        "+faststart",
        "silent.mp4",
    ]);
    let silent = check(&folder.path("silent.mp4"));
    assert_eq!(silent.outcome, Outcome::Passed, "{silent:?}");
    assert_eq!(silent.ran.sound, None);

    // One picture every five seconds: the last position FFmpeg reports is far
    // short of the end, which must not count against the file.
    folder.ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=30:size=64x64:rate=1/5",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-movflags",
        "+faststart",
        "slow.mp4",
    ]);
    let slow = check(&folder.path("slow.mp4"));
    assert_eq!(slow.outcome, Outcome::Passed, "{slow:?}");

    folder.sound("plain.m4a", "alac", 5);
    folder.ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=red:s=64x64",
        "-frames:v",
        "1",
        "cover.png",
    ]);
    folder.ffmpeg(&[
        "-i",
        "plain.m4a",
        "-i",
        "cover.png",
        "-map",
        "0",
        "-map",
        "1",
        "-c:a",
        "copy",
        "-c:v",
        "mjpeg",
        "-disposition:v:0",
        "attached_pic",
        "-f",
        "mp4",
        "art.m4a",
    ]);
    let art = check(&folder.path("art.m4a"));
    assert_eq!(art.outcome, Outcome::Passed, "{art:?}");
    assert_eq!(art.kind, Some(MediaKind::Audio));
    assert_eq!(art.ran.picture, None);
}

#[test]
fn sound_that_is_shorter_than_its_picture_is_not_a_fault() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let video = folder.video("short-sound.mp4", 20, 10);
    let report = check(&video);
    assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
    // With the picture off, only the sound's own length is expected.
    let depths = CheckDepths {
        video: Depth::Off,
        ..CheckDepths::STANDARD
    };
    let report = check_as(&checker(), &video, Expect::default(), depths);
    assert_eq!(report.outcome, Outcome::BelowStandard, "{report:?}");
    assert_eq!(report.ran.picture, Some(Depth::Off));
}

#[test]
fn sfw_c_02_a_cut_video_fails_the_quick_check() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let good = folder.video("video.mp4", 20, 20);
    let report = check(&folder.cut(&good, 60));
    failed_part(&report);
    assert_eq!(report.ran.structure, Depth::Quick);
}

#[test]
fn sfw_c_02_broken_structure_and_missing_tracks_fail() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let good = folder.video("video.mp4", 5, 5);
    let broken = check(&folder.patched(&good, b"ftyp", b"moov", b"xxxx"));
    assert_eq!(failed_part(&broken), Part::Structure);
    assert_eq!(broken.kind, None);

    let nonsense = folder.path("nonsense.m4a");
    std::fs::write(&nonsense, vec![0x5a; 4096]).unwrap();
    assert_eq!(failed_part(&check(&nonsense)), Part::Structure);

    folder.ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=5:size=320x240:rate=25",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "silent.mp4",
    ]);
    let needs_sound = Expect {
        has_sound: Some(true),
        ..Expect::default()
    };
    let report = check_as(
        &checker(),
        &folder.path("silent.mp4"),
        needs_sound,
        CheckDepths::STANDARD,
    );
    assert_eq!(
        report.outcome,
        Outcome::Failed {
            part: Part::Structure,
            reason: "no sound track".into()
        }
    );
    let needs_picture = Expect {
        kind: Some(MediaKind::Video),
        ..Expect::default()
    };
    let sound = folder.sound("tone.m4a", "aac", 5);
    let report = check_as(&checker(), &sound, needs_picture, CheckDepths::STANDARD);
    assert_eq!(
        report.outcome,
        Outcome::Failed {
            part: Part::Structure,
            reason: "no picture track".into()
        }
    );
}

#[test]
fn a_different_expected_length_is_only_a_note() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let tone = folder.sound("tone.m4a", "aac", 10);
    let expect = Expect {
        length_ms: Some(60_000),
        ..Expect::default()
    };
    let report = check_as(&checker(), &tone, expect, CheckDepths::STANDARD);
    assert_eq!(report.outcome, Outcome::Passed);
    assert_eq!(report.notes, ["the file is 0:10 long; 1:00 was expected"]);
}

#[test]
fn sfw_c_03_sound_damaged_in_the_last_second_of_a_video_fails() {
    needs_ffmpeg!();
    let folder = Folder::new();
    folder.sound("head.mp4", "aac", 19);
    folder.sound("tail.mp4", "aac", 1);
    folder.ffmpeg(&[
        "-i",
        "tail.mp4",
        "-c",
        "copy",
        "-bsf:a",
        "noise=amount=1",
        "bad.mp4",
    ]);
    let join = |tail: &str, name: &str| {
        std::fs::write(
            folder.path("list.txt"),
            format!("file head.mp4\nfile {tail}\n"),
        )
        .unwrap();
        folder.ffmpeg(&[
            "-f", "concat", "-safe", "0", "-i", "list.txt", "-c", "copy", "j.mp4",
        ]);
        folder.ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=20:size=320x240:rate=25",
            "-i",
            "j.mp4",
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "copy",
            "-movflags",
            "+faststart",
            name,
        ]);
        check(&folder.path(name))
    };
    // The same join without the damage passes, so the damage is what is found.
    let control = join("tail.mp4", "control.mp4");
    assert_eq!(control.outcome, Outcome::Passed, "{control:?}");
    let damaged = join("bad.mp4", "damaged.mp4");
    assert_eq!(failed_part(&damaged), Part::Sound, "{damaged:?}");
    assert_eq!(damaged.ran.sound, Some(Depth::Full));
    assert_eq!(damaged.ran.picture, Some(Depth::Off));
}

#[test]
fn sfw_c_04_the_chosen_depth_is_used_and_reported() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let tone = folder.sound("tone.m4a", "alac", 5);
    let video = folder.video("video.mp4", 5, 5);
    let run = |path: &Path, depths| check_as(&checker(), path, Expect::default(), depths);

    let report = run(
        &tone,
        CheckDepths {
            audio: Depth::Quick,
            ..CheckDepths::STANDARD
        },
    );
    assert_eq!(report.outcome, Outcome::BelowStandard);
    assert_eq!(report.ran.sound, Some(Depth::Quick));
    assert!(report.needs_record() && !report.fully_checked());
    assert!(report.summary().contains("not played through"));

    let report = run(
        &video,
        CheckDepths {
            video: Depth::Full,
            ..CheckDepths::STANDARD
        },
    );
    assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
    assert_eq!(report.ran.picture, Some(Depth::Full));

    let report = run(
        &video,
        CheckDepths {
            sound_in_video: Depth::Off,
            ..CheckDepths::STANDARD
        },
    );
    assert_eq!(report.outcome, Outcome::BelowStandard);
    assert_eq!(report.ran.sound, Some(Depth::Off));
    assert_eq!(report.ran.picture, Some(Depth::Quick));

    // Its own kind's depth off: only the tracks are read.
    let report = run(
        &tone,
        CheckDepths {
            audio: Depth::Off,
            ..CheckDepths::STANDARD
        },
    );
    assert_eq!(report.outcome, Outcome::BelowStandard);
    assert_eq!(report.ran.sound, Some(Depth::Off));
    assert_eq!(report.ran.structure, Depth::Quick);
    assert_eq!(report.played_ms, None);

    // The audio depth has no say over a video's sound.
    let report = run(
        &video,
        CheckDepths {
            audio: Depth::Off,
            ..CheckDepths::STANDARD
        },
    );
    assert_eq!(report.outcome, Outcome::Passed);
}

#[test]
fn with_everything_off_no_program_is_started() {
    let off = CheckDepths {
        audio: Depth::Off,
        video: Depth::Off,
        sound_in_video: Depth::Off,
    };
    let nowhere = FfmpegChecker::new("/no/such/ffmpeg", "/no/such/ffprobe");
    let report = check_as(&nowhere, Path::new("a.m4a"), Expect::default(), off);
    assert_eq!(report.outcome, Outcome::BelowStandard);
    assert_eq!(report.ran, Ran::default());
    assert_eq!(report.tool, None);
}

#[test]
fn a_missing_program_is_named() {
    let folder = Folder::new();
    let file = folder.path("a.m4a");
    std::fs::write(&file, b"x").unwrap();
    let missing = folder.path("not-here");
    let nowhere = FfmpegChecker::new(&missing, &missing);
    assert!(matches!(
        nowhere.version(),
        Err(CannotRun::ToolMissing { .. })
    ));
    let report = check_as(&nowhere, &file, Expect::default(), CheckDepths::STANDARD);
    assert_eq!(
        why(&report),
        &CannotRun::ToolMissing {
            tool: "ffprobe".into()
        }
    );
    assert_eq!(report.ran, Ran::default());

    needs_ffmpeg!();
    let tone = folder.sound("tone.m4a", "aac", 2);
    let no_ffmpeg = FfmpegChecker::new(&missing, "ffprobe");
    let report = check_as(&no_ffmpeg, &tone, Expect::default(), CheckDepths::STANDARD);
    assert_eq!(
        why(&report),
        &CannotRun::ToolMissing {
            tool: "ffmpeg".into()
        }
    );
    // The tracks were read; the sound was not.
    assert_eq!(report.ran.structure, Depth::Quick);
    assert_eq!(report.ran.sound, Some(Depth::Off));
}

#[test]
fn a_file_that_is_not_there_could_not_be_read() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let report = check(&folder.path("Permission denied.m4a"));
    match why(&report) {
        CannotRun::Unreadable { detail } => {
            assert!(detail.contains("No such file"), "{detail}");
            assert!(!detail.contains("Permission"), "{detail}");
        }
        other => panic!("{other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn a_file_without_permission_could_not_be_read() {
    use std::os::unix::fs::PermissionsExt;
    needs_ffmpeg!();
    let folder = Folder::new();
    let tone = folder.sound("tone.m4a", "aac", 2);
    std::fs::set_permissions(&tone, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&tone).is_ok() {
        eprintln!("NOT RUN: this user can read a file without permission");
        return;
    }
    let report = check(&tone);
    assert!(
        matches!(why(&report), CannotRun::Unreadable { .. }),
        "{report:?}"
    );
}

#[test]
fn a_codec_ffmpeg_does_not_know_is_unsupported() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let good = folder.sound("alac.m4a", "alac", 5);
    let unknown = folder.patched(&good, b"stsd", b"alac", b"zzzz");
    let report = check(&unknown);
    assert!(
        matches!(why(&report), CannotRun::Unsupported { .. }),
        "{report:?}"
    );
    assert_eq!(report.ran.sound, Some(Depth::Off));
}

#[test]
fn awkward_file_names_are_checked() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let tone = folder.sound("tone.m4a", "aac", 2);
    #[cfg(unix)]
    let name = "-i pipe:1 'Caf\u{e9}' %03d \"x\".m4a";
    #[cfg(not(unix))]
    let name = "-i 'Caf\u{e9}' %03d.m4a";
    #[cfg(unix)]
    let names = [name, "concat:a|b.m4a", "http:x.m4a"];
    #[cfg(not(unix))]
    let names = [name];
    for name in names {
        let awkward = folder.path(name);
        std::fs::copy(&tone, &awkward).unwrap();
        let report = check(&awkward);
        assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
        assert_eq!(report.path, awkward);
    }
}

#[test]
fn tiny_limits_stop_the_check() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let long = folder.sound("long.m4a", "aac", 600);
    for limits in [
        Limits {
            floor: Duration::ZERO,
            per_media_second: 0.0,
            ..Limits::default()
        },
        Limits {
            stall: Duration::ZERO,
            ..Limits::default()
        },
    ] {
        let report = check_as(
            &checker().with_limits(limits),
            &long,
            Expect::default(),
            CheckDepths::STANDARD,
        );
        assert_eq!(why(&report), &CannotRun::TimedOut { after_secs: 0 });
        assert_eq!(report.ran.sound, Some(Depth::Off));
        assert!(report.needs_record());
    }
}

#[test]
fn a_check_cancelled_before_it_starts_runs_nothing() {
    let cancel = AtomicBool::new(true);
    let nowhere = FfmpegChecker::new("/no/such/ffmpeg", "/no/such/ffprobe");
    let report = nowhere.check(&CheckRequest {
        path: Path::new("a.m4a"),
        expect: Expect::default(),
        depths: CheckDepths::STANDARD,
        cancel: Some(&cancel),
    });
    assert_eq!(report.outcome, Outcome::Cancelled);
    assert!(!report.needs_record());
}

/// Stand-in programs, to show what the checker makes of a program that
/// misbehaves, and to hold a real FFmpeg still long enough to cancel it.
#[cfg(unix)]
mod stand_ins {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::Ordering;
    use std::time::Instant;

    use meedya_metadata::check::check_with_retries;
    use meedya_metadata::RetrySettings;

    use super::*;

    fn script(folder: &Folder, name: &str, body: &str) -> PathBuf {
        let path = folder.path(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Another test starting a program just now can hold the new script
        // open for a moment, which stops it being run. Wait that out.
        for _ in 0..200 {
            match Command::new(&path).arg("-version").output() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => break,
            }
        }
        path
    }

    const VERSION: &str = r#"[ "$1" = -version ] && { echo "ffmpeg version stand-in"; exit 0; }"#;
    const STREAMS: &str = r#"echo '{"streams":[{"index":0,"codec_type":"audio","codec_name":"aac","duration":"10.0"}],"format":{"duration":"10.0"}}'"#;

    /// Check with a good stand-in ffprobe and an ffmpeg that does `body`.
    fn with_ffmpeg(body: &str, limits: Limits) -> CheckReport {
        let folder = Folder::new();
        let ffprobe = script(&folder, "ffprobe", STREAMS);
        let ffmpeg = script(&folder, "ffmpeg", &format!("{VERSION}\n{body}"));
        let checker = FfmpegChecker::new(ffmpeg, ffprobe).with_limits(limits);
        check_as(
            &checker,
            &folder.path("a.m4a"),
            Expect::default(),
            CheckDepths::STANDARD,
        )
    }

    #[test]
    fn a_program_that_misbehaves_does_not_condemn_the_file() {
        let done = "echo out_time_us=10000000; echo progress=end";
        let good = with_ffmpeg(done, Limits::default());
        assert_eq!(good.outcome, Outcome::Passed, "{good:?}");
        for body in [
            // Says nothing and fails.
            "exit 1".to_string(),
            // Ends well without ever finishing.
            "echo out_time_us=10000000".to_string(),
            // Finishes without saying how far it got.
            "echo progress=end".to_string(),
            // Is killed.
            format!("{done}; kill -9 $$"),
        ] {
            let report = with_ffmpeg(&body, Limits::default());
            assert!(
                matches!(why(&report), CannotRun::ToolFailed { .. }),
                "{body}: {report:?}"
            );
            assert_eq!(report.ran.sound, Some(Depth::Off), "{body}");
        }
        // A complaint about the file fails it, whatever the exit code.
        let report = with_ffmpeg(
            &format!("echo '[aac @ 0x1] broken' >&2; {done}"),
            Limits::default(),
        );
        assert_eq!(failed_part(&report), Part::Sound);
    }

    #[test]
    fn an_empty_alac_packet_is_passed_over_only_on_its_own_at_the_very_end() {
        let streams = STREAMS.replace("\"aac\"", "\"alac\"");
        let cause = "echo '[alac @ 0x1] invalid samples per frame: 0' >&2";
        let after = "echo '[aist#0:0/alac @ 0x2] Decoding error: Invalid data found \
                     when processing input' >&2";
        let run = |lines: &str, played_us: u32, code: i32| {
            let folder = Folder::new();
            let ffprobe = script(&folder, "ffprobe", &streams);
            let ffmpeg = script(
                &folder,
                "ffmpeg",
                &format!(
                    "{VERSION}\n{lines}\necho out_time_us={played_us}; echo progress=end\nexit {code}"
                ),
            );
            check_as(
                &FfmpegChecker::new(ffmpeg, ffprobe),
                &folder.path("a.m4a"),
                Expect::default(),
                CheckDepths::STANDARD,
            )
        };
        let alone = format!("{cause}\n{after}");
        // The file is 10 s long. FFmpeg 9 ends with a failing code, 6.1 not.
        for (played, code) in [(10_000_000, 183), (9_750_000, 0)] {
            let report = run(&alone, played, code);
            assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
            assert_eq!(report.notes.len(), 1, "{report:?}");
        }
        // Short of the end, though within the ordinary tolerance.
        assert_eq!(failed_part(&run(&alone, 9_700_000, 183)), Part::Sound);
        for other in [
            format!("{alone}\necho '[alac @ 0x1] no end tag found' >&2"),
            format!("{cause}\n{alone}"),
        ] {
            assert_eq!(failed_part(&run(&other, 10_000_000, 183)), Part::Sound);
        }
    }

    #[test]
    fn both_programs_are_allowed_files_only() {
        let folder = Folder::new();
        let log = folder.path("args");
        let record = format!("echo \"$*\" >> '{}'", log.display());
        let ffprobe = script(&folder, "ffprobe", &format!("{record}\n{STREAMS}"));
        let ffmpeg = script(
            &folder,
            "ffmpeg",
            &format!("{VERSION}\n{record}\necho out_time_us=10000000; echo progress=end"),
        );
        let report = check_as(
            &FfmpegChecker::new(ffmpeg, ffprobe),
            &folder.path("a.m4a"),
            Expect::default(),
            CheckDepths::STANDARD,
        );
        assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
        let calls: Vec<String> = std::fs::read_to_string(log)
            .unwrap()
            .lines()
            .filter(|line| *line != "-version")
            .map(str::to_string)
            .collect();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert!(calls[0].contains("-protocol_whitelist file "), "{calls:?}");
        assert!(
            calls[1].contains("-protocol_whitelist file -i file:"),
            "{calls:?}"
        );
    }

    #[test]
    fn a_program_that_reports_but_gets_no_further_has_stalled() {
        let limits = Limits {
            stall: Duration::from_secs(1),
            ..Limits::default()
        };
        let started = Instant::now();
        let report = with_ffmpeg(
            "while true; do echo out_time_us=5; echo progress=continue; sleep 0.1; done",
            limits,
        );
        assert_eq!(why(&report), &CannotRun::TimedOut { after_secs: 1 });
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn a_probe_that_misbehaves_does_not_condemn_the_file() {
        let folder = Folder::new();
        let ffmpeg = script(&folder, "ffmpeg", VERSION);
        for (name, body) in [
            ("silent", "exit 1"),
            ("empty", "exit 0"),
            ("garbled", "echo '{}'"),
            (
                "wrong",
                "echo \"Unrecognized option 'show_entries'.\" >&2; exit 1",
            ),
        ] {
            let ffprobe = script(&folder, name, body);
            let checker = FfmpegChecker::new(&ffmpeg, ffprobe);
            let report = check_as(
                &checker,
                &folder.path("a.m4a"),
                Expect::default(),
                CheckDepths::STANDARD,
            );
            assert!(
                matches!(why(&report), CannotRun::ToolFailed { .. }),
                "{name}: {report:?}"
            );
        }
    }

    /// A stand-in pair for a file with sound (track 0, `sound`) and picture
    /// (track 1, 20 s). `ffmpeg` gets the arguments in `$*`.
    fn video_with(sound: &str, ffmpeg: &str, depths: CheckDepths) -> (CheckReport, String) {
        let folder = Folder::new();
        let log = folder.path("args");
        let streams = format!(
            r#"echo '{{"streams":[{sound},{{"index":1,"codec_type":"video","codec_name":"h264","duration":"20.0"}}],"format":{{"duration":"20.0"}}}}'"#
        );
        let ffprobe = script(&folder, "ffprobe", &streams);
        let body = format!("{VERSION}\necho \"$*\" >> '{}'\n{ffmpeg}", log.display());
        let ffmpeg = script(&folder, "ffmpeg", &body);
        let report = check_as(
            &FfmpegChecker::new(ffmpeg, ffprobe),
            &folder.path("a.mp4"),
            Expect::default(),
            depths,
        );
        (report, std::fs::read_to_string(log).unwrap_or_default())
    }

    const AAC_10: &str = r#"{"index":0,"codec_type":"audio","codec_name":"aac","duration":"10.0"}"#;
    const OPUS: &str = r#"{"index":0,"codec_type":"audio","codec_name":"opus"}"#;

    #[test]
    fn the_sound_of_a_video_is_measured_on_its_own_when_the_two_disagree() {
        // As FFmpeg 7 and 8 do: the position is where the shorter track ended.
        let main = r#"case "$*" in *"-map 0:a -map 0:1"*) echo out_time_us=10000000;; *) echo out_time_us=$ALONE;; esac; echo progress=end"#;
        let run = |alone: &str| {
            video_with(
                AAC_10,
                &main.replace("$ALONE", alone),
                CheckDepths::STANDARD,
            )
        };
        let (report, calls) = run("10000000");
        assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
        assert!(calls.contains("-map 0:0 -sn"), "{calls}");
        let (report, _) = run("6000000");
        assert_eq!(
            report.outcome,
            Outcome::Failed {
                part: Part::Sound,
                reason: "the sound stops at 0:06 of 0:10".into()
            }
        );
        // A track that states no length: some read must come near the file's
        // length.
        let bare = AAC_10.replace(r#","duration":"10.0""#, "");
        let run =
            |alone: &str| video_with(&bare, &main.replace("$ALONE", alone), CheckDepths::STANDARD);
        for (alone, reached) in [("6000000", "0:10"), ("14000000", "0:14")] {
            let (report, calls) = run(alone);
            assert_eq!(
                report.outcome,
                Outcome::Failed {
                    part: Part::Sound,
                    reason: format!("the sound stops at {reached} of 0:20")
                }
            );
            assert!(calls.contains("-map 0:0 -sn"), "{calls}");
            assert!(calls.contains("-map 0:1 -c:v copy -sn"), "{calls}");
        }
        let (report, _) = run("20000000");
        assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
        // The second pass must finish to count.
        let (report, _) = video_with(
            AAC_10,
            r#"case "$*" in *"-map 0:a -map 0:1"*) echo out_time_us=10000000; echo progress=end;; *) echo out_time_us=10000000;; esac"#,
            CheckDepths::STANDARD,
        );
        assert!(
            matches!(why(&report), CannotRun::ToolFailed { .. }),
            "{report:?}"
        );
    }

    #[test]
    fn the_opus_line_is_passed_over_only_when_a_second_decode_is_clean() {
        let line = "echo '[opus @ 0x1] Error parsing Opus packet header.' >&2";
        let end = "echo out_time_us=20000000; echo progress=end";
        let decoder = "echo '[opus @ 0x2] Error parsing the packet header.' >&2";
        let with = |first: &str, second: &str, depths| {
            video_with(
                OPUS,
                &format!("case \"$*\" in *noparse*) {second};; *) {first};; esac\n{end}"),
                depths,
            )
        };
        let (report, calls) = with(line, "true", CheckDepths::STANDARD);
        assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
        assert!(
            report.notes.iter().any(|n| n.contains("Opus")),
            "{report:?}"
        );
        assert!(calls.contains("-fflags +noparse+nofillin"), "{calls}");
        let (report, _) = with(line, decoder, CheckDepths::STANDARD);
        assert_eq!(failed_part(&report), Part::Sound);
        assert_eq!(report.ran.sound, Some(Depth::Full));
        let off = CheckDepths {
            sound_in_video: Depth::Off,
            ..CheckDepths::STANDARD
        };
        let (report, _) = with(line, decoder, off);
        assert_eq!(failed_part(&report), Part::Structure);
        assert_eq!(report.ran.sound, Some(Depth::Off));
        // Twice for one track, or beside anything else: failed at once.
        for first in [
            format!("{line}; {line}"),
            format!("{line}; echo '    Last message repeated 1 times' >&2"),
            format!("{line}; echo '[matroska,webm @ 0x3] File ended prematurely' >&2"),
            "echo '[NULL @ 0x1] Error parsing Opus packet header.' >&2".to_string(),
        ] {
            let (report, calls) = with(&first, "true", CheckDepths::STANDARD);
            failed_part(&report);
            assert!(!calls.contains("noparse"), "{first}: {calls}");
        }
        // A second pass that cannot run leaves the file unjudged.
        let (report, _) = with(line, "exit 1", CheckDepths::STANDARD);
        assert!(
            matches!(why(&report), CannotRun::ToolFailed { .. }),
            "{report:?}"
        );
    }

    /// Sound that states no length, in a file of 20 s. The first read reports
    /// the shortest end (10 s), as FFmpeg 7 and 8 do; the sound alone ends at
    /// 10 s; the picture alone does `picture`.
    fn picture_alone(picture: &str, limits: Limits, cancel_after: Option<Duration>) -> CheckReport {
        let folder = Folder::new();
        let bare = AAC_10.replace(r#","duration":"10.0""#, "");
        let streams = format!(
            r#"echo '{{"streams":[{bare},{{"index":1,"codec_type":"video","codec_name":"h264"}}],"format":{{"duration":"20.0"}}}}'"#
        );
        let ffprobe = script(&folder, "ffprobe", &streams);
        let short = "echo out_time_us=10000000; echo progress=end";
        let ffmpeg = script(
            &folder,
            "ffmpeg",
            &format!(
                "{VERSION}\ncase \"$*\" in *\"-map 0:a -map 0:1\"*) {short};; \
                 *\"-map 0:1 -c:v copy\"*) {picture};; *) {short};; esac"
            ),
        );
        let cancel = AtomicBool::new(false);
        std::thread::scope(|scope| {
            if let Some(after) = cancel_after {
                let cancel = &cancel;
                scope.spawn(move || {
                    std::thread::sleep(after);
                    cancel.store(true, Ordering::Relaxed);
                });
            }
            FfmpegChecker::new(ffmpeg, ffprobe)
                .with_limits(limits)
                .check(&CheckRequest {
                    path: &folder.path("a.mkv"),
                    expect: Expect::default(),
                    depths: CheckDepths::STANDARD,
                    cancel: Some(&cancel),
                })
        })
    }

    #[test]
    fn the_picture_is_read_alone_before_sound_of_no_stated_length_is_called_short() {
        let at = |us: u32| {
            picture_alone(
                &format!("echo out_time_us={us}; echo progress=end"),
                Limits::default(),
                None,
            )
        };
        // The picture reaches the file's end.
        let report = at(20_000_000);
        assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
        // It ran past the sound, but not to the end: nothing can be told.
        let report = at(14_000_000);
        match why(&report) {
            CannotRun::ToolFailed { detail } => {
                assert!(detail.contains("picture's own end"), "{detail}")
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(report.ran.sound, Some(Depth::Off));
        // It stopped with the sound.
        let report = at(10_500_000);
        assert_eq!(
            report.outcome,
            Outcome::Failed {
                part: Part::Sound,
                reason: "the sound stops at 0:10 of 0:20".into()
            }
        );
    }

    #[test]
    fn a_picture_read_alone_that_goes_wrong_is_judged_like_the_others() {
        let go = |picture: &str, limits| picture_alone(picture, limits, None);
        let report = go(
            "echo '[matroska,webm @ 0x1] File ended prematurely' >&2; \
             echo out_time_us=20000000; echo progress=end",
            Limits::default(),
        );
        assert_eq!(failed_part(&report), Part::Picture);
        for body in [
            "exit 1",
            "echo out_time_us=20000000",
            "echo progress=end",
            "kill -9 $$",
        ] {
            let report = go(body, Limits::default());
            assert!(
                matches!(why(&report), CannotRun::ToolFailed { .. }),
                "{body}: {report:?}"
            );
        }
        let stalling = "while true; do echo out_time_us=5; echo progress=continue; sleep 0.1; done";
        let limits = Limits {
            stall: Duration::from_secs(1),
            ..Limits::default()
        };
        let report = go(stalling, limits);
        assert!(
            matches!(why(&report), CannotRun::TimedOut { .. }),
            "{report:?}"
        );
        let report = picture_alone(stalling, Limits::default(), Some(Duration::from_secs(1)));
        assert_eq!(report.outcome, Outcome::Cancelled, "{report:?}");
    }

    #[test]
    fn a_track_read_alone_that_crashes_is_not_passed_over() {
        let line = "echo '[opus @ 0x1] Error parsing Opus packet header.' >&2";
        let end = "echo out_time_us=20000000; echo progress=end";
        let run = |after: &str| {
            video_with(
                OPUS,
                &format!(
                    "case \"$*\" in *\"-map 0:a -map 0:1\"*) echo out_time_us=10000000; \
                     echo progress=end;; *) {line}; {end}; {after};; esac"
                ),
                CheckDepths::STANDARD,
            )
        };
        let (report, _) = run("true");
        assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
        let (report, _) = run("kill -SEGV $$");
        assert_eq!(failed_part(&report), Part::Sound);
    }

    fn running(pid: &str) -> bool {
        Command::new("kill")
            .args(["-0", pid])
            .output()
            .unwrap()
            .status
            .success()
    }

    #[test]
    fn cancelling_stops_ffmpeg_and_leaves_no_process() {
        needs_ffmpeg!();
        let folder = Folder::new();
        let long = folder.sound("long.m4a", "aac", 600);
        let pid_file = folder.path("pid");
        // The real FFmpeg, read at playing speed so it is still busy when the
        // cancel comes. `exec` keeps the process number.
        let slow = script(
            &folder,
            "slow-ffmpeg",
            &format!(
                "[ \"$1\" = -version ] && exec ffmpeg -version\n\
                 echo $$ > '{}'\nexec ffmpeg -re \"$@\"",
                pid_file.display()
            ),
        );
        let checker = FfmpegChecker::new(slow, "ffprobe");
        let cancel = AtomicBool::new(false);
        let (report, pid, took) = std::thread::scope(|scope| {
            let check = scope.spawn(|| {
                check_with_retries(
                    &checker,
                    &CheckRequest {
                        path: &long,
                        expect: Expect::default(),
                        depths: CheckDepths::STANDARD,
                        cancel: Some(&cancel),
                    },
                    &RetrySettings::default(),
                )
            });
            let deadline = Instant::now() + Duration::from_secs(30);
            let pid = loop {
                let text = std::fs::read_to_string(&pid_file).unwrap_or_default();
                if text.ends_with('\n') {
                    break text.trim().to_string();
                }
                assert!(Instant::now() < deadline, "ffmpeg never started");
                std::thread::sleep(Duration::from_millis(10));
            };
            std::thread::sleep(Duration::from_millis(500));
            assert!(running(&pid), "ffmpeg ended before the cancel");
            let asked = Instant::now();
            cancel.store(true, Ordering::Relaxed);
            let report = check.join().unwrap();
            (report, pid, asked.elapsed())
        });
        assert_eq!(report.outcome, Outcome::Cancelled);
        assert_eq!(report.ran.sound, Some(Depth::Off));
        assert!(took < Duration::from_secs(5), "{took:?}");
        assert!(!running(&pid), "ffmpeg process {pid} is still there");
    }
}

/// Opus in Matroska or WebM, as `name`, with `extra` arguments.
fn opus(folder: &Folder, name: &str, extra: &[&str]) -> PathBuf {
    let mut args = vec!["-f", "lavfi", "-i", "sine=duration=5"];
    args.extend(extra);
    args.extend(["-c:a", "libopus", name]);
    folder.ffmpeg(&args);
    folder.path(name)
}

#[test]
fn opus_in_matroska_passes_at_every_depth() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let video = folder.path("video.webm");
    folder.ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=5:size=64x64",
        "-f",
        "lavfi",
        "-i",
        "sine=duration=5",
        "-c:v",
        "libvpx",
        "-c:a",
        "libopus",
        "video.webm",
    ]);
    for path in [
        opus(&folder, "mono.mka", &[]),
        opus(&folder, "stereo.webm", &["-ac", "2"]),
        video,
    ] {
        for depth in [Depth::Full, Depth::Quick, Depth::Off] {
            let depths = CheckDepths {
                audio: depth,
                sound_in_video: depth,
                ..CheckDepths::STANDARD
            };
            let report = check_as(&checker(), &path, Expect::default(), depths);
            assert!(
                matches!(report.outcome, Outcome::Passed | Outcome::BelowStandard),
                "{depth:?} {report:?}"
            );
            assert!(
                report
                    .notes
                    .iter()
                    .all(|n| n.contains("Opus") || n.contains("no sound was read")),
                "{report:?}"
            );
            if depth != Depth::Off {
                assert_eq!(report.ran.sound, Some(depth), "{report:?}");
            }
        }
    }
}

#[test]
fn a_damaged_opus_packet_in_matroska_fails() {
    needs_ffmpeg!();
    let folder = Folder::new();
    for (name, extra) in [("mono.mka", &[][..]), ("stereo.webm", &["-ac", "2"][..])] {
        let good = opus(&folder, name, extra);
        // The second packet's header: its first byte asks for a count of
        // frames, and the count that follows is made 0.
        let output = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "a",
                "-show_entries",
                "packet=pos",
                "-of",
                "csv=p=0",
            ])
            .arg(&good)
            .output()
            .unwrap();
        let pos: usize = String::from_utf8_lossy(&output.stdout)
            .lines()
            .nth(1)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let mut bytes = std::fs::read(&good).unwrap();
        // Track number, time and flags come first in a Matroska block.
        bytes[pos + 4] |= 3;
        bytes[pos + 5] = 0;
        let bad = folder.beside(&good, "bad", &bytes);
        for depth in [Depth::Full, Depth::Quick] {
            let depths = CheckDepths {
                audio: depth,
                ..CheckDepths::STANDARD
            };
            let report = check_as(&checker(), &bad, Expect::default(), depths);
            failed_part(&report);
        }
    }
}

#[test]
fn a_slow_picture_with_sound_to_the_end_is_not_a_fault() {
    needs_ffmpeg!();
    let folder = Folder::new();
    folder.ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=30:size=64x64:rate=1/5",
        "-f",
        "lavfi",
        "-i",
        "sine=duration=30",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-movflags",
        "+faststart",
        "slow.mp4",
    ]);
    let report = check(&folder.path("slow.mp4"));
    assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
}

#[test]
fn sound_tracks_of_different_lengths_are_not_a_fault() {
    needs_ffmpeg!();
    let folder = Folder::new();
    folder.ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=duration=20",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=880:duration=10",
        "-map",
        "0",
        "-map",
        "1",
        "-c:a",
        "aac",
        "-movflags",
        "+faststart",
        "two.m4a",
    ]);
    let report = check(&folder.path("two.m4a"));
    assert_eq!(report.outcome, Outcome::Passed, "{report:?}");
}

/// A copy of `from`, a Matroska or WebM file, that states a length of 20 s.
fn states_20_seconds(folder: &Folder, from: &Path) -> PathBuf {
    let mut bytes = std::fs::read(from).unwrap();
    // The segment's Duration: its id, a size of 8, and a number of
    // milliseconds.
    let at = bytes
        .windows(3)
        .position(|w| w == [0x44, 0x89, 0x88])
        .unwrap()
        + 3;
    bytes[at..at + 8].copy_from_slice(&20_000f64.to_be_bytes());
    folder.beside(from, "long", &bytes)
}

#[test]
fn matroska_sound_that_ends_well_before_the_stated_length_fails() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let picture = "testsrc=duration=10:size=64x64";
    let low = "sine=duration=10";
    let high = "sine=frequency=880:duration=10";
    let cases: [(&str, [&str; 2], &[&str]); 3] = [
        (
            "va.mkv",
            [picture, low],
            &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"],
        ),
        (
            "vo.webm",
            [picture, low],
            &["-c:v", "libvpx", "-c:a", "libopus"],
        ),
        ("aa.mkv", [low, high], &["-c:a", "aac"]),
    ];
    for (name, [first, second], codecs) in cases {
        let mut args = vec![
            "-f", "lavfi", "-i", first, "-f", "lavfi", "-i", second, "-map", "0", "-map", "1",
        ];
        args.extend(codecs);
        args.push(name);
        folder.ffmpeg(&args);
        let good = folder.path(name);
        let report = check(&good);
        assert_eq!(report.outcome, Outcome::Passed, "{name}: {report:?}");
        let long = states_20_seconds(&folder, &good);
        for depth in [Depth::Full, Depth::Quick] {
            let depths = CheckDepths {
                audio: depth,
                sound_in_video: depth,
                ..CheckDepths::STANDARD
            };
            let report = check_as(&checker(), &long, Expect::default(), depths);
            assert_eq!(report.length_ms, Some(20_000), "{name}");
            match &report.outcome {
                Outcome::Failed {
                    part: Part::Sound,
                    reason,
                } => assert!(reason.starts_with("the sound stops at 0:10"), "{reason}"),
                other => panic!("{name} {depth:?} should fail, got {other:?}"),
            }
        }
    }
}

#[test]
fn matroska_sound_tracks_of_different_lengths_are_not_a_fault() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let picture = "testsrc=duration=20:size=64x64";
    let long = "sine=duration=20";
    let short = "sine=frequency=880:duration=10";
    let cases: [(&str, &[&str], &[&str]); 4] = [
        ("two.mka", &[long, short], &["-c:a", "aac"]),
        ("two.webm", &[short, long], &["-c:a", "libopus"]),
        (
            "video.mkv",
            &[picture, long, short],
            &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"],
        ),
        (
            "video.webm",
            &[picture, short, long],
            &["-c:v", "libvpx", "-c:a", "libopus"],
        ),
    ];
    for (name, inputs, codecs) in cases {
        let maps: Vec<String> = (0..inputs.len()).map(|i| i.to_string()).collect();
        let mut args = Vec::new();
        for input in inputs {
            args.extend(["-f", "lavfi", "-i", input]);
        }
        for map in &maps {
            args.extend(["-map", map]);
        }
        args.extend(codecs);
        args.push(name);
        folder.ffmpeg(&args);
        for depth in [Depth::Full, Depth::Quick] {
            let depths = CheckDepths {
                audio: depth,
                sound_in_video: depth,
                ..CheckDepths::STANDARD
            };
            let report = check_as(&checker(), &folder.path(name), Expect::default(), depths);
            assert!(
                matches!(report.outcome, Outcome::Passed | Outcome::BelowStandard),
                "{name} {depth:?}: {report:?}"
            );
        }
    }
}

#[test]
fn a_matroska_picture_longer_than_its_sound_is_not_a_fault() {
    needs_ffmpeg!();
    let folder = Folder::new();
    let cases: [(&str, &[&str]); 2] = [
        (
            "long-picture.mkv",
            &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"],
        ),
        ("long-picture.webm", &["-c:v", "libvpx", "-c:a", "libopus"]),
    ];
    for (name, codecs) in cases {
        let mut args = vec![
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=20:size=64x64",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=10",
        ];
        args.extend(codecs);
        args.push(name);
        folder.ffmpeg(&args);
        for depth in [Depth::Full, Depth::Quick] {
            let depths = CheckDepths {
                sound_in_video: depth,
                ..CheckDepths::STANDARD
            };
            let report = check_as(&checker(), &folder.path(name), Expect::default(), depths);
            assert!(
                matches!(report.outcome, Outcome::Passed | Outcome::BelowStandard),
                "{name} {depth:?}: {report:?}"
            );
        }
    }
}

#[test]
fn a_slow_matroska_picture_longer_than_its_sound_is_not_called_damaged() {
    needs_ffmpeg!();
    let folder = Folder::new();
    folder.ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=30:size=64x64:rate=1/5",
        "-f",
        "lavfi",
        "-i",
        "sine=duration=20",
        "-c:v",
        "libvpx",
        "-c:a",
        "libopus",
        "slow.webm",
    ]);
    // Where the picture's end is reported short (FFmpeg 6.1), nothing can be
    // told; otherwise the file passes.
    let report = check(&folder.path("slow.webm"));
    println!("slow picture: {:?}", report.outcome);
    match &report.outcome {
        Outcome::Passed => {}
        Outcome::CouldNotRun {
            why: CannotRun::ToolFailed { detail },
            ..
        } => assert!(detail.contains("picture's own end"), "{detail}"),
        other => panic!("a healthy file: {other:?}"),
    }
}
