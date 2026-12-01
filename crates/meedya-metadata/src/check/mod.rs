// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Checking a new media file: what is asked, what comes back, and retries.
//
// The types here need no outside program, so every app can store and show
// results. The checker that runs FFmpeg is in `ffmpeg`, behind the `ffmpeg`
// feature. Nothing in this module writes, moves or deletes a file.
//
// The rules come from the safe file writing standard ("Checking", C1 to C4)
// and are described in `docs/checking.md` (#125, decision D-032).
//
// Consumers: MeedyaDL (checks each new download).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::save_settings::RetrySettings;

#[cfg(feature = "ffmpeg")]
mod ffmpeg;
mod output;

#[cfg(feature = "ffmpeg")]
pub use ffmpeg::{FfmpegChecker, Limits};

/// How deeply one part of a file is checked. `Off < Quick < Full`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Depth {
    /// Not checked.
    Off,
    /// Read to the end without decoding.
    Quick,
    /// Decoded all the way through.
    Full,
}

/// The depth for each kind of content. A missing field takes the standard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckDepths {
    /// The sound of an audio file.
    pub audio: Depth,
    /// The picture of a video file.
    pub video: Depth,
    /// The sound inside a video file.
    pub sound_in_video: Depth,
}

impl CheckDepths {
    /// The depths of the safe file writing standard: full for audio, quick for
    /// the picture, full for the sound inside a video.
    pub const STANDARD: Self = Self {
        audio: Depth::Full,
        video: Depth::Quick,
        sound_in_video: Depth::Full,
    };

    /// Whether any depth is lower than the standard's. A file checked at such
    /// a depth counts as not fully checked.
    pub fn below_standard(&self) -> bool {
        self.audio < Self::STANDARD.audio
            || self.video < Self::STANDARD.video
            || self.sound_in_video < Self::STANDARD.sound_in_video
    }
}

impl Default for CheckDepths {
    fn default() -> Self {
        Self::STANDARD
    }
}

/// An audio file, or a file with a moving or still picture track (cover art
/// does not make a file a video).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum MediaKind {
    Audio,
    Video,
}

/// What the app knows the file should be. `None`: not known.
///
/// Build it from the default, so that a field added later does not break the
/// app: `Expect { has_sound: Some(true), ..Default::default() }`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Expect {
    pub kind: Option<MediaKind>,
    pub has_sound: Option<bool>,
    /// The length the source gave. A difference is only noted, never a failure.
    pub length_ms: Option<u64>,
}

/// One file to check.
#[derive(Debug, Clone, Copy)]
pub struct CheckRequest<'a> {
    pub path: &'a Path,
    pub expect: Expect,
    pub depths: CheckDepths,
    /// Set to stop the check.
    pub cancel: Option<&'a AtomicBool>,
}

impl CheckRequest<'_> {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
    }
}

/// Which part of a file a result is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Part {
    /// The container: its tracks, its length, and reading it.
    Structure,
    Sound,
    Picture,
}

impl Part {
    fn word(self) -> &'static str {
        match self {
            Self::Structure => "structure",
            Self::Sound => "sound",
            Self::Picture => "picture",
        }
    }
}

/// Why a check could not run. The file is not known to be damaged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum CannotRun {
    /// The program is not there.
    ToolMissing { tool: String },
    /// The program did not start, stopped by itself, or answered in a way
    /// that cannot be trusted.
    ToolFailed { detail: String },
    /// The tool cannot read this kind of content.
    Unsupported { what: String },
    /// A time limit was reached.
    TimedOut { after_secs: u64 },
    /// The file could not be opened or read: missing, no permission, in use,
    /// or its drive failed.
    Unreadable { detail: String },
}

impl CannotRun {
    /// Whether trying again at once may help.
    pub fn is_temporary(&self) -> bool {
        matches!(
            self,
            Self::ToolFailed { .. } | Self::TimedOut { .. } | Self::Unreadable { .. }
        )
    }
}

impl std::fmt::Display for CannotRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ToolMissing { tool } => write!(f, "{tool} could not be found"),
            Self::ToolFailed { detail } => write!(f, "the checking program failed: {detail}"),
            Self::Unsupported { what } => write!(f, "the checking program cannot read {what}"),
            Self::TimedOut { after_secs } => {
                write!(f, "the check was stopped after {after_secs} s")
            }
            Self::Unreadable { detail } => write!(f, "the file could not be read: {detail}"),
        }
    }
}

/// How a check ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Outcome {
    /// Every part the file has was checked at the standard's depth or deeper.
    Passed,
    /// Nothing failed, but a part was checked below the standard's depth or
    /// not at all.
    BelowStandard,
    /// A check ran and failed.
    Failed { part: Part, reason: String },
    /// A check could not run.
    CouldNotRun { part: Part, why: CannotRun },
    /// Stopped by the app.
    Cancelled,
}

/// What actually ran.
///
/// A depth other than `Off` means that part's check ran at that depth to a
/// verdict: it passed, or it is the part named by [`Outcome::Failed`]. A part
/// that was cut short is `Off`. `None`: the file has no such track, or its
/// tracks were never read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    /// `Quick` once the stream list was read.
    pub structure: Depth,
    pub sound: Option<Depth>,
    pub picture: Option<Depth>,
}

impl Default for Ran {
    fn default() -> Self {
        Self {
            structure: Depth::Off,
            sound: None,
            picture: None,
        }
    }
}

/// The result of checking one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    pub path: PathBuf,
    /// `None` when the file's tracks were never read.
    pub kind: Option<MediaKind>,
    pub outcome: Outcome,
    pub ran: Ran,
    /// The length the file states.
    pub length_ms: Option<u64>,
    /// How far into the file the pass got.
    pub played_ms: Option<u64>,
    /// Things worth recording that do not change the outcome.
    pub notes: Vec<String>,
    /// The checking program's version line.
    pub tool: Option<String>,
    pub took_ms: u64,
}

impl CheckReport {
    /// Whether the file passed a check at the standard's depths. Only such a
    /// file may replace another or allow a held one to be deleted.
    pub fn fully_checked(&self) -> bool {
        self.outcome == Outcome::Passed
    }

    /// Whether the app must record this result, so the file can be checked
    /// again later (rule C3). A cancelled check says nothing about the file.
    pub fn needs_record(&self) -> bool {
        !matches!(self.outcome, Outcome::Passed | Outcome::Cancelled)
    }

    /// One line for a log or a record. A part that did not run is never
    /// described as checked (rule C4).
    pub fn summary(&self) -> String {
        let failed = match &self.outcome {
            Outcome::Failed { part, .. } => Some(*part),
            _ => None,
        };
        let head = match &self.outcome {
            Outcome::Passed => "passed".to_string(),
            Outcome::BelowStandard => "not fully checked (below the recommended level)".to_string(),
            Outcome::Failed { part, reason } => format!("failed ({}): {reason}", part.word()),
            Outcome::CouldNotRun { part, why } => {
                format!("not fully checked ({}): {why}", part.word())
            }
            Outcome::Cancelled => "cancelled before the check finished".to_string(),
        };
        let mut parts = Vec::new();
        parts.push(if failed == Some(Part::Structure) {
            "structure: failed".to_string()
        } else if self.ran.structure == Depth::Off {
            "structure: not checked".to_string()
        } else {
            "structure: tracks and length read".to_string()
        });
        for (part, depth) in [
            (Part::Sound, self.ran.sound),
            (Part::Picture, self.ran.picture),
        ] {
            let word = part.word();
            let said = match depth {
                _ if failed == Some(part) => "failed",
                // The tracks were never read, so nothing is known of this one.
                None if self.kind.is_none() => "not checked",
                None => continue,
                Some(Depth::Off) => "not checked",
                Some(Depth::Quick) if part == Part::Sound => {
                    "read but not played through (quick check)"
                }
                Some(Depth::Quick) => "read but not decoded (quick check)",
                Some(Depth::Full) if part == Part::Sound => "played through",
                Some(Depth::Full) => "decoded all the way through",
            };
            parts.push(format!("{word}: {said}"));
        }
        let mut line = format!("{head}. {}", parts.join("; "));
        for note in &self.notes {
            line.push_str(". ");
            line.push_str(note);
        }
        line
    }
}

/// Something that can check a media file. A check blocks until it ends: call
/// it from a worker thread.
pub trait MediaChecker: Send + Sync {
    fn check(&self, request: &CheckRequest<'_>) -> CheckReport;
}

/// The report for a file that was not checked, for instance because the app
/// found no tool to check it with.
pub fn not_checked(path: &Path, part: Part, why: CannotRun) -> CheckReport {
    CheckReport {
        path: path.to_path_buf(),
        kind: None,
        outcome: Outcome::CouldNotRun { part, why },
        ran: Ran::default(),
        length_ms: None,
        played_ms: None,
        notes: Vec::new(),
        tool: None,
        took_ms: 0,
    }
}

/// Check a file, repeating a check that could not run for a temporary reason up
/// to `retries.immediate` more times. A failed check, an unsupported file and a
/// missing tool are never repeated. The last report is returned.
/// (`retries.later_runs` is for the app, which remembers the file.)
pub fn check_with_retries(
    checker: &dyn MediaChecker,
    request: &CheckRequest<'_>,
    retries: &RetrySettings,
) -> CheckReport {
    let mut report = checker.check(request);
    for _ in 0..retries.immediate {
        match &report.outcome {
            Outcome::CouldNotRun { why, .. } if why.is_temporary() => {}
            _ => break,
        }
        if request.is_cancelled() {
            report.outcome = Outcome::Cancelled;
            break;
        }
        report = checker.check(request);
    }
    report
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn the_defaults_are_the_standard() {
        assert_eq!(CheckDepths::default(), CheckDepths::STANDARD);
        assert_eq!(CheckDepths::STANDARD.audio, Depth::Full);
        assert_eq!(CheckDepths::STANDARD.video, Depth::Quick);
        assert_eq!(CheckDepths::STANDARD.sound_in_video, Depth::Full);
        assert!(!CheckDepths::default().below_standard());
        assert!(Depth::Off < Depth::Quick && Depth::Quick < Depth::Full);
    }

    #[test]
    fn each_lowered_part_is_below_the_standard() {
        let standard = CheckDepths::STANDARD;
        for lowered in [Depth::Off, Depth::Quick] {
            assert!(CheckDepths {
                audio: lowered,
                ..standard
            }
            .below_standard());
            assert!(CheckDepths {
                sound_in_video: lowered,
                ..standard
            }
            .below_standard());
        }
        assert!(CheckDepths {
            video: Depth::Off,
            ..standard
        }
        .below_standard());
        assert!(!CheckDepths {
            video: Depth::Full,
            ..standard
        }
        .below_standard());
    }

    #[test]
    fn settings_round_trip_and_missing_fields_are_filled_in() {
        let json = r#"{"audio":"full","video":"quick","sound_in_video":"full"}"#;
        assert_eq!(serde_json::to_string(&CheckDepths::STANDARD).unwrap(), json);
        let read: CheckDepths = serde_json::from_str(json).unwrap();
        assert_eq!(read, CheckDepths::STANDARD);
        let read: CheckDepths = serde_json::from_str(r#"{"audio":"off"}"#).unwrap();
        assert_eq!(
            read,
            CheckDepths {
                audio: Depth::Off,
                ..CheckDepths::STANDARD
            }
        );
        let read: CheckDepths = serde_json::from_str("{}").unwrap();
        assert_eq!(read, CheckDepths::STANDARD);
    }

    #[test]
    fn every_outcome_and_reason_round_trips() {
        let reasons = [
            CannotRun::ToolMissing {
                tool: "FFmpeg".into(),
            },
            CannotRun::ToolFailed { detail: "d".into() },
            CannotRun::Unsupported { what: "w".into() },
            CannotRun::TimedOut { after_secs: 3 },
            CannotRun::Unreadable { detail: "d".into() },
        ];
        let mut outcomes = vec![
            Outcome::Passed,
            Outcome::BelowStandard,
            Outcome::Failed {
                part: Part::Sound,
                reason: "r".into(),
            },
            Outcome::Cancelled,
        ];
        outcomes.extend(reasons.into_iter().map(|why| Outcome::CouldNotRun {
            part: Part::Picture,
            why,
        }));
        for outcome in outcomes {
            let mut report = not_checked(
                Path::new("a.m4a"),
                Part::Structure,
                CannotRun::TimedOut { after_secs: 1 },
            );
            report.outcome = outcome;
            let json = serde_json::to_string(&report).unwrap();
            assert_eq!(serde_json::from_str::<CheckReport>(&json).unwrap(), report);
        }
        assert_eq!(
            serde_json::to_string(&Outcome::CouldNotRun {
                part: Part::Sound,
                why: CannotRun::TimedOut { after_secs: 2 }
            })
            .unwrap(),
            r#"{"result":"could_not_run","part":"sound","why":{"kind":"timed_out","after_secs":2}}"#
        );
    }

    fn report(outcome: Outcome, ran: Ran, kind: Option<MediaKind>) -> CheckReport {
        CheckReport {
            outcome,
            ran,
            kind,
            ..not_checked(
                Path::new("a.mp4"),
                Part::Structure,
                CannotRun::TimedOut { after_secs: 1 },
            )
        }
    }

    #[test]
    fn only_a_pass_is_fully_checked_and_only_a_pass_or_cancel_needs_no_record() {
        let make = |outcome| report(outcome, Ran::default(), None);
        let passed = make(Outcome::Passed);
        assert!(passed.fully_checked() && !passed.needs_record());
        let cancelled = make(Outcome::Cancelled);
        assert!(!cancelled.fully_checked() && !cancelled.needs_record());
        for outcome in [
            Outcome::BelowStandard,
            Outcome::Failed {
                part: Part::Sound,
                reason: "r".into(),
            },
            Outcome::CouldNotRun {
                part: Part::Sound,
                why: CannotRun::TimedOut { after_secs: 1 },
            },
        ] {
            let other = make(outcome);
            assert!(!other.fully_checked() && other.needs_record());
        }
    }

    #[test]
    fn a_summary_never_claims_a_part_that_did_not_run() {
        let off = Ran {
            structure: Depth::Quick,
            sound: Some(Depth::Off),
            picture: Some(Depth::Off),
        };
        let nothing = [
            report(Outcome::BelowStandard, Ran::default(), None),
            report(Outcome::Cancelled, off, Some(MediaKind::Video)),
            report(
                Outcome::CouldNotRun {
                    part: Part::Sound,
                    why: CannotRun::TimedOut { after_secs: 1 },
                },
                off,
                Some(MediaKind::Video),
            ),
        ];
        for report in nothing {
            let line = report.summary();
            assert!(line.contains("sound: not checked"), "{line}");
            assert!(line.contains("picture: not checked"), "{line}");
            assert!(!line.contains("played"), "{line}");
            assert!(!line.contains("decoded"), "{line}");
            assert!(!line.contains("passed"), "{line}");
        }
        let line = report(Outcome::BelowStandard, Ran::default(), None).summary();
        assert!(line.contains("structure: not checked"), "{line}");

        let quick = report(
            Outcome::Passed,
            Ran {
                structure: Depth::Quick,
                sound: Some(Depth::Full),
                picture: Some(Depth::Quick),
            },
            Some(MediaKind::Video),
        )
        .summary();
        assert!(quick.contains("sound: played through"), "{quick}");
        assert!(
            quick.contains("picture: read but not decoded (quick check)"),
            "{quick}"
        );

        // A part that ran and failed is not described as played through.
        let failed = report(
            Outcome::Failed {
                part: Part::Sound,
                reason: "broken".into(),
            },
            Ran {
                structure: Depth::Quick,
                sound: Some(Depth::Full),
                picture: Some(Depth::Off),
            },
            Some(MediaKind::Video),
        )
        .summary();
        assert!(failed.contains("sound: failed"), "{failed}");
        assert!(!failed.contains("played through"), "{failed}");

        // An audio file has no picture to speak of.
        let audio = report(
            Outcome::Passed,
            Ran {
                structure: Depth::Quick,
                sound: Some(Depth::Full),
                picture: None,
            },
            Some(MediaKind::Audio),
        )
        .summary();
        assert!(!audio.contains("picture"), "{audio}");
    }

    /// Gives its outcomes in turn and counts the calls.
    struct Fake {
        outcomes: Mutex<Vec<Outcome>>,
        calls: Mutex<u32>,
    }

    impl Fake {
        fn new(outcomes: Vec<Outcome>) -> Self {
            Self {
                outcomes: Mutex::new(outcomes),
                calls: Mutex::new(0),
            }
        }
        fn calls(&self) -> u32 {
            *self.calls.lock().unwrap()
        }
    }

    impl MediaChecker for Fake {
        fn check(&self, _: &CheckRequest<'_>) -> CheckReport {
            *self.calls.lock().unwrap() += 1;
            let mut outcomes = self.outcomes.lock().unwrap();
            let outcome = if outcomes.len() > 1 {
                outcomes.remove(0)
            } else {
                outcomes[0].clone()
            };
            report(outcome, Ran::default(), None)
        }
    }

    fn could_not(why: CannotRun) -> Outcome {
        Outcome::CouldNotRun {
            part: Part::Sound,
            why,
        }
    }

    fn run(fake: &Fake, immediate: u32, cancel: Option<&AtomicBool>) -> Outcome {
        let request = CheckRequest {
            path: Path::new("a.m4a"),
            expect: Expect::default(),
            depths: CheckDepths::STANDARD,
            cancel,
        };
        let retries = RetrySettings {
            immediate,
            ..RetrySettings::default()
        };
        check_with_retries(fake, &request, &retries).outcome
    }

    #[test]
    fn only_temporary_reasons_are_repeated() {
        let timed_out = could_not(CannotRun::TimedOut { after_secs: 1 });
        let fake = Fake::new(vec![timed_out.clone(), timed_out.clone(), Outcome::Passed]);
        assert_eq!(run(&fake, 2, None), Outcome::Passed);
        assert_eq!(fake.calls(), 3);

        for temporary in [
            CannotRun::ToolFailed { detail: "d".into() },
            CannotRun::Unreadable { detail: "d".into() },
        ] {
            let fake = Fake::new(vec![could_not(temporary.clone())]);
            assert_eq!(run(&fake, 2, None), could_not(temporary));
            assert_eq!(fake.calls(), 3);
        }

        for last in [
            Outcome::Failed {
                part: Part::Sound,
                reason: "r".into(),
            },
            Outcome::BelowStandard,
            Outcome::Cancelled,
            could_not(CannotRun::Unsupported { what: "w".into() }),
            could_not(CannotRun::ToolMissing { tool: "t".into() }),
        ] {
            let fake = Fake::new(vec![last.clone(), Outcome::Passed]);
            assert_eq!(run(&fake, 2, None), last);
            assert_eq!(fake.calls(), 1);
        }

        let fake = Fake::new(vec![timed_out.clone(), Outcome::Passed]);
        assert_eq!(run(&fake, 0, None), timed_out);
        assert_eq!(fake.calls(), 1);
    }

    #[test]
    fn cancelling_stops_the_retries() {
        let cancel = AtomicBool::new(true);
        let fake = Fake::new(vec![could_not(CannotRun::TimedOut { after_secs: 1 })]);
        assert_eq!(run(&fake, 2, Some(&cancel)), Outcome::Cancelled);
        assert_eq!(fake.calls(), 1);
    }
}
