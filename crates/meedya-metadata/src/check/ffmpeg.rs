// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Checking a file with FFmpeg, run as a separate program. MeedyaSuite-core
// ships no FFmpeg and links none: the app says where `ffmpeg` and `ffprobe`
// are. Both only read the file; the output goes to FFmpeg's `null` format.
//
// The commands, results and tolerances are described in `docs/checking.md`.

use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use super::output::{self, ErrorLines, Exit, Progress, StreamList, Verdict};
use super::{
    CannotRun, CheckDepths, CheckReport, CheckRequest, Depth, MediaChecker, MediaKind, Outcome,
    Part, Ran,
};

/// The longest wait for `ffprobe`, and for `ffmpeg -version`.
const PROBE_LIMIT: Duration = Duration::from_secs(60);
/// The longest time between two looks at the cancel flag and the limits.
const POLL: Duration = Duration::from_millis(100);
/// The longest wait for a finished program's output to be read.
const DRAIN: Duration = Duration::from_secs(10);
/// The most output kept from `ffprobe` or `ffmpeg -version`.
const MOST_ANSWER: usize = 4 * 1024 * 1024;
/// The longest line read; the rest of a longer line is dropped.
const MOST_LINE: usize = 16 * 1024;
/// How far short of the end the last position may be for the whole length to
/// count as played: FFmpeg reports where the last packet or two began.
const WHOLE_LENGTH_MS: u64 = 250;

/// Limits and tolerances.
///
/// Build it from the default, so that a field added later does not break the
/// app: `Limits { floor, ..Default::default() }`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// The longest a pass may go without getting further.
    pub stall: Duration,
    /// Every pass may take at least this long.
    pub floor: Duration,
    /// A longer file may take this many seconds for each of its seconds.
    pub per_media_second: f64,
    /// A pass may end this far before the file's length…
    pub shortfall_ms: u64,
    /// …or this share of it, whichever is more.
    pub shortfall_share: f64,
    /// The file's length may differ this much from the expected length…
    pub expected_slack_ms: u64,
    /// …or by this share of it, before a note says so.
    pub expected_slack_share: f64,
    /// Run the programs below normal priority.
    pub low_priority: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            stall: Duration::from_secs(60),
            floor: Duration::from_secs(600),
            per_media_second: 2.0,
            shortfall_ms: 1000,
            shortfall_share: 0.01,
            expected_slack_ms: 2000,
            expected_slack_share: 0.02,
            low_priority: true,
        }
    }
}

/// Checks files with FFmpeg. A check blocks until it ends: call it from a
/// worker thread. One checker may serve several threads.
#[derive(Debug)]
pub struct FfmpegChecker {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    limits: Limits,
    version: OnceLock<String>,
}

impl FfmpegChecker {
    pub fn new(ffmpeg: impl Into<PathBuf>, ffprobe: impl Into<PathBuf>) -> Self {
        Self {
            ffmpeg: ffmpeg.into(),
            ffprobe: ffprobe.into(),
            limits: Limits::default(),
            version: OnceLock::new(),
        }
    }

    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// FFmpeg's version line. A good answer is asked for once and kept; after
    /// a failure the next call asks again.
    pub fn version(&self) -> Result<String, CannotRun> {
        self.version_unless(None).map_err(|stop| match stop {
            Stop::CouldNot(why) => why,
            // Nothing can cancel a call without a flag.
            Stop::Cancelled => CannotRun::ToolFailed {
                detail: "stopped".into(),
            },
        })
    }

    fn version_unless(&self, cancel: Option<&AtomicBool>) -> Result<String, Stop> {
        if let Some(version) = self.version.get() {
            return Ok(version.clone());
        }
        let mut command = Command::new(&self.ffmpeg);
        command.arg("-version");
        let answer = self.ask(command, "ffmpeg", Vec::new(), cancel)?;
        let first = answer.stdout.lines().next().unwrap_or_default().trim();
        if answer.exit != Exit::Code(0) || !first.starts_with("ffmpeg version") {
            return Err(Stop::CouldNot(CannotRun::ToolFailed {
                detail: "ffmpeg did not give its version".into(),
            }));
        }
        Ok(self.version.get_or_init(|| first.to_string()).clone())
    }

    /// Run a short command and collect its answer.
    fn ask(
        &self,
        command: Command,
        tool: &str,
        names: Vec<String>,
        cancel: Option<&AtomicBool>,
    ) -> Result<Answer, Stop> {
        let finished = run(
            command,
            Run {
                tool,
                names,
                limit: PROBE_LIMIT,
                stall: None,
                cancel,
                low_priority: self.limits.low_priority,
                progress: false,
            },
        )?;
        Ok(Answer {
            exit: finished.exit,
            stdout: String::from_utf8_lossy(&finished.stdout).into_owned(),
            errors: finished.errors,
        })
    }

    fn probe(
        &self,
        input: &Input,
        level: &str,
        cancel: Option<&AtomicBool>,
    ) -> Result<Answer, Stop> {
        let mut command = Command::new(&self.ffprobe);
        command.args([
            "-v",
            level,
            // The file only: nothing in it may send a program elsewhere.
            "-protocol_whitelist",
            "file",
            "-show_entries",
            "format=duration:stream=index,codec_type,codec_name,duration\
             :stream_disposition=attached_pic",
            "-of",
            "json",
            "--",
        ]);
        command.arg(&input.argument);
        self.ask(command, "ffprobe", input.names.clone(), cancel)
    }

    /// Whether the file's length is only a guess from its bit rate, as for an
    /// MP3 or raw AAC file that does not record it.
    fn length_is_estimated(
        &self,
        input: &Input,
        cancel: Option<&AtomicBool>,
    ) -> Result<bool, Stop> {
        let answer = self.probe(input, "warning", cancel)?;
        if answer.exit != Exit::Code(0) {
            return Err(Stop::CouldNot(CannotRun::ToolFailed {
                detail: "ffprobe could not say how the length was found".into(),
            }));
        }
        Ok(answer.errors.estimated_length)
    }

    /// The check itself. `report` is filled in as facts are learned, so that
    /// it says what ran however the check ends.
    fn examine(&self, request: &CheckRequest<'_>, report: &mut CheckReport) -> Result<(), End> {
        let cancel = request.cancel;
        if request.is_cancelled() {
            return Err(Stop::Cancelled.into());
        }
        let input = Input::new(request.path)?;
        // The version is for the record; a failure shows in the passes below.
        match self.version_unless(cancel) {
            Ok(version) => report.tool = Some(version),
            Err(Stop::Cancelled) => return Err(Stop::Cancelled.into()),
            Err(Stop::CouldNot(_)) => {}
        }

        // 1. The stream list.
        let answer = self.probe(&input, "error", cancel)?;
        if answer.exit != Exit::Code(0) {
            return Err(match output::judge(answer.exit, &answer.errors) {
                Verdict::CouldNot(why) => Stop::CouldNot(why).into(),
                _ => {
                    report.ran.structure = Depth::Quick;
                    End::failed(
                        Part::Structure,
                        format!(
                            "FFmpeg cannot read the file's structure: {}",
                            answer.errors.reason()
                        ),
                    )
                }
            });
        }
        let list = output::read_stream_list(&answer.stdout).map_err(|detail| {
            Stop::CouldNot(CannotRun::ToolFailed {
                detail: format!("ffprobe's answer could not be read: {detail}"),
            })
        })?;
        let kind = if list.picture.is_empty() {
            MediaKind::Audio
        } else {
            MediaKind::Video
        };
        report.kind = Some(kind);
        report.length_ms = list.length_ms;
        report.ran = Ran {
            structure: Depth::Quick,
            sound: (!list.sound.is_empty()).then_some(Depth::Off),
            picture: (!list.picture.is_empty()).then_some(Depth::Off),
        };
        // A file may state no length at all, as some streamed Matroska and
        // WebM files do not: its tracks are then read, and only the length is
        // not compared.
        let no_tracks = list.sound.is_empty() && list.picture.is_empty();
        match list.length_ms {
            Some(length) if length > output::NO_LENGTH_MS => {}
            None if !no_tracks => report.notes.push(
                "the length was not compared: the file does not state it, so a missing end \
                 may not be noticed"
                    .into(),
            ),
            _ => return Err(End::failed(Part::Structure, "the file has no length")),
        }
        if request.expect.has_sound == Some(true) && list.sound.is_empty() {
            return Err(End::failed(Part::Structure, "no sound track"));
        }
        if request.expect.kind == Some(MediaKind::Video) && list.picture.is_empty() {
            return Err(End::failed(Part::Structure, "no picture track"));
        }
        if no_tracks {
            // Nothing could be played, so nothing may be said to have passed.
            return Err(End::Stop(Stop::CouldNot(CannotRun::Unsupported {
                what: "a file with no sound or picture track".into(),
            })));
        }
        if let (Some(expected), Some(length)) = (request.expect.length_ms, list.length_ms) {
            if output::differs(
                expected,
                length,
                self.limits.expected_slack_ms,
                self.limits.expected_slack_share,
            ) {
                report.notes.push(format!(
                    "the file is {} long; {} was expected",
                    output::clock(length),
                    output::clock(expected)
                ));
            }
        }

        // 2. One pass over the file.
        let sound_depth = match kind {
            MediaKind::Audio => request.depths.audio,
            MediaKind::Video => request.depths.sound_in_video,
        };
        let sound = (!list.sound.is_empty() && sound_depth != Depth::Off).then_some(sound_depth);
        let picture = (!list.picture.is_empty() && request.depths.video != Depth::Off)
            .then_some(request.depths.video);
        if sound.is_some() || picture.is_some() {
            self.pass(request, &input, &list, sound, picture, report)?;
        }

        let reached = |ran: Option<Depth>, needed: Depth| ran.is_none_or(|ran| ran >= needed);
        let needed = CheckDepths::STANDARD;
        let sound_needed = match kind {
            MediaKind::Audio => needed.audio,
            MediaKind::Video => needed.sound_in_video,
        };
        report.outcome = if reached(report.ran.sound, sound_needed)
            && reached(report.ran.picture, needed.video)
        {
            Outcome::Passed
        } else {
            Outcome::BelowStandard
        };
        Ok(())
    }

    /// A further pass over the file, with `before` given ahead of the input
    /// and `maps` after it, under the same limits as the first.
    fn read_again(
        &self,
        request: &CheckRequest<'_>,
        input: &Input,
        list: &StreamList,
        before: &[&str],
        maps: &[String],
        part: Part,
    ) -> Result<Finished, End> {
        let mut command = Command::new(&self.ffmpeg);
        command.args([
            "-nostdin",
            "-hide_banner",
            "-nostats",
            "-v",
            "error",
            "-xerror",
            "-progress",
            "pipe:1",
            "-protocol_whitelist",
            "file",
        ]);
        command.args(before);
        command.arg("-i").arg(&input.argument);
        command.args(maps);
        command.args(["-sn", "-dn", "-f", "null", "-"]);
        let length = list.length_ms.unwrap_or_default();
        run(
            command,
            Run {
                tool: "ffmpeg",
                names: input.names.clone(),
                limit: output::time_limit(self.limits.floor, self.limits.per_media_second, length),
                stall: Some(self.limits.stall),
                cancel: request.cancel,
                low_priority: self.limits.low_priority,
                progress: true,
            },
        )
        .map_err(|stop| End::StopAt(part, stop))
    }

    /// Read the file once: each of `sound` and `picture` is decoded when
    /// `Full`, copied without decoding when `Quick`, and left out when `None`.
    fn pass(
        &self,
        request: &CheckRequest<'_>,
        input: &Input,
        list: &StreamList,
        sound: Option<Depth>,
        picture: Option<Depth>,
        report: &mut CheckReport,
    ) -> Result<(), End> {
        let mut command = Command::new(&self.ffmpeg);
        command.args([
            "-nostdin",
            "-hide_banner",
            "-nostats",
            "-v",
            "error",
            "-xerror",
            "-progress",
            "pipe:1",
            // For the input only; it also covers anything the file refers to.
            "-protocol_whitelist",
            "file",
            "-i",
        ]);
        command.arg(&input.argument);
        if sound.is_some() {
            command.args(["-map", "0:a"]);
        }
        if picture.is_some() {
            // By number, so that cover art is never taken for a picture.
            for track in &list.picture {
                command.args(["-map", &format!("0:{}", track.index)]);
            }
        }
        if sound == Some(Depth::Quick) {
            command.args(["-c:a", "copy"]);
        }
        if picture == Some(Depth::Quick) {
            command.args(["-c:v", "copy"]);
        }
        command.args(["-sn", "-dn", "-f", "null", "-"]);

        let length = list.length_ms.unwrap_or_default();
        let part = if sound.is_some() {
            Part::Sound
        } else {
            Part::Picture
        };
        let finished = run(
            command,
            Run {
                tool: "ffmpeg",
                names: input.names.clone(),
                limit: output::time_limit(self.limits.floor, self.limits.per_media_second, length),
                stall: Some(self.limits.stall),
                cancel: request.cancel,
                low_priority: self.limits.low_priority,
                progress: true,
            },
        )
        .map_err(|stop| End::StopAt(part, stop))?;
        report.played_ms = finished.progress.played_ms();

        let ran = |report: &mut CheckReport, part| match part {
            Part::Sound if sound.is_some() => report.ran.sound = sound,
            Part::Picture if picture.is_some() => report.ran.picture = picture,
            _ => {}
        };
        // Apple's ALAC encoder can end a file with an empty packet, which
        // FFmpeg reports as invalid. Passed over only when that is all that is
        // wrong, only the sound was read, and it played its whole length.
        let empty_packet = sound == Some(Depth::Full)
            && picture.is_none()
            && matches!(list.sound.as_slice(), [track] if track.codec == "alac")
            && finished.exit != Exit::Crashed
            && finished.errors.only_an_empty_alac_packet()
            && list.length_ms.is_some()
            && output::expected_end(list, true, false)
                .zip(report.played_ms)
                .is_some_and(|(end, played)| end.saturating_sub(played) <= WHOLE_LENGTH_MS);
        // FFmpeg 8.0 ends every Opus track in Matroska or WebM with a
        // complaint that a damaged packet also sets off: decode the Opus sound
        // again without the step that prints it, and judge that instead.
        let opus: Vec<u64> = list
            .sound
            .iter()
            .filter(|t| t.codec == "opus")
            .map(|t| t.index)
            .collect();
        let opus_line = !opus.is_empty()
            && finished.exit != Exit::Crashed
            && finished.errors.only_opus_header_lines(opus.len());
        let verdict = if empty_packet {
            report.notes.push(
                "FFmpeg reported one empty ALAC packet (\"invalid samples per frame: 0\"), \
                 as at the end of some files from Apple's encoder; the whole length played"
                    .into(),
            );
            Verdict::Clean
        } else if opus_line {
            let at_fault = if sound.is_some() {
                Part::Sound
            } else {
                Part::Structure
            };
            let maps: Vec<String> = opus
                .iter()
                .flat_map(|i| ["-map".to_string(), format!("0:{i}")])
                .collect();
            let again = self.read_again(
                request,
                input,
                list,
                &["-fflags", "+noparse+nofillin"],
                &maps,
                part,
            )?;
            match output::judge(again.exit, &again.errors) {
                Verdict::Clean if again.progress.ended => {
                    report.notes.push(
                        "FFmpeg reported \"Error parsing Opus packet header.\", as FFmpeg 8.0 \
                         does at the end of every Opus track in Matroska or WebM; the Opus sound \
                         was decoded again without that step and no fault was found"
                            .into(),
                    );
                    Verdict::Clean
                }
                Verdict::Clean => {
                    return Err(End::StopAt(
                        part,
                        Stop::CouldNot(CannotRun::ToolFailed {
                            detail: "ffmpeg did not report that it had finished".into(),
                        }),
                    ))
                }
                Verdict::CouldNot(why) => return Err(End::StopAt(part, Stop::CouldNot(why))),
                Verdict::Failed { reason } => {
                    ran(report, at_fault);
                    return Err(End::failed(at_fault, reason));
                }
            }
        } else {
            output::judge(finished.exit, &finished.errors)
        };
        match verdict {
            Verdict::CouldNot(why) => return Err(End::StopAt(part, Stop::CouldNot(why))),
            Verdict::Failed { reason } => {
                let first = finished.errors.kept.first().map_or("", String::as_str);
                let mut at_fault = output::part_of(first, &list.sound, &list.picture);
                // A part that was not read cannot be the one at fault.
                if (at_fault == Part::Sound && sound.is_none())
                    || (at_fault == Part::Picture && picture.is_none())
                {
                    at_fault = Part::Structure;
                }
                // The other parts may have been cut short: they stay `Off`.
                ran(report, at_fault);
                return Err(End::failed(at_fault, reason));
            }
            Verdict::Clean => {}
        }
        if !finished.progress.ended {
            return Err(End::StopAt(
                part,
                Stop::CouldNot(CannotRun::ToolFailed {
                    detail: "ffmpeg did not report that it had finished".into(),
                }),
            ));
        }

        // 3. Did the pass reach the end? Only sound is held to this: without
        // it, the last position reported is well short of a slow picture's end.
        if list.length_ms.is_none() {
            // Said already. A position is still needed to know sound was read.
            if sound.is_some() && report.played_ms.is_none() {
                return Err(End::StopAt(
                    part,
                    Stop::CouldNot(CannotRun::ToolFailed {
                        detail: "ffmpeg did not report how far it got".into(),
                    }),
                ));
            }
        } else if sound.is_some() {
            let Some(end) = output::expected_end(list, true, picture.is_some()) else {
                report.notes.push(
                    "the length was not compared: the file does not say how long its sound is"
                        .into(),
                );
                ran(report, Part::Sound);
                ran(report, Part::Picture);
                return Ok(());
            };
            let Some(played) = report.played_ms else {
                return Err(End::StopAt(
                    part,
                    Stop::CouldNot(CannotRun::ToolFailed {
                        detail: "ffmpeg did not report how far it got".into(),
                    }),
                ));
            };
            let mut short = output::falls_short(
                end,
                played,
                self.limits.shortfall_ms,
                self.limits.shortfall_share,
            )
            .then_some((played, end));
            // With more than one track read, FFmpeg 6.1 and 9 report where the
            // longest ended, 7 and 8 where the shortest did. Read each sound
            // track on its own to see its own end.
            let read = list.sound.len() + picture.map_or(0, |_| list.picture.len());
            if short.is_some() && read > 1 {
                short = None;
                let quick = sound == Some(Depth::Quick);
                let opus = list.sound.iter().filter(|t| t.codec == "opus").count();
                // Read one track on its own: how far it got, or why the check
                // ends here, with `blame` the part a fault would be in.
                let read_alone = |report: &mut CheckReport, maps: &[String], blame: Part| {
                    let alone = self.read_again(request, input, list, &[], maps, part)?;
                    // The Opus line was dealt with above, on the first pass. As
                    // there, nothing is passed over for a program that crashed.
                    let only_opus = opus > 0
                        && alone.exit != Exit::Crashed
                        && alone.errors.only_opus_header_lines(opus);
                    if !only_opus {
                        match output::judge(alone.exit, &alone.errors) {
                            Verdict::Clean => {}
                            Verdict::CouldNot(why) => {
                                return Err(End::StopAt(part, Stop::CouldNot(why)))
                            }
                            Verdict::Failed { reason } => {
                                ran(report, blame);
                                return Err(End::failed(blame, reason));
                            }
                        }
                    }
                    alone
                        .progress
                        .played_ms()
                        .filter(|_| alone.progress.ended)
                        .ok_or_else(|| {
                            End::StopAt(
                                part,
                                Stop::CouldNot(CannotRun::ToolFailed {
                                    detail: "ffmpeg did not report how far it got".into(),
                                }),
                            )
                        })
                };
                // The furthest any sound track got on its own, and whether one
                // states no length of its own (usual in Matroska and WebM).
                let mut heard = 0;
                let mut unstated = false;
                for track in &list.sound {
                    let mut maps = vec!["-map".to_string(), format!("0:{}", track.index)];
                    if quick {
                        maps.extend(["-c:a".to_string(), "copy".to_string()]);
                    }
                    let alone = read_alone(report, &maps, Part::Sound)?;
                    heard = heard.max(alone);
                    let Some(own) = track
                        .length_ms
                        .map(|l| list.length_ms.map_or(l, |file| l.min(file)))
                    else {
                        unstated = true;
                        continue;
                    };
                    if output::falls_short(
                        own,
                        alone,
                        self.limits.shortfall_ms,
                        self.limits.shortfall_share,
                    ) {
                        short = Some((alone, own));
                        break;
                    }
                }
                // With a sound length unstated, `end` is the file's length and
                // no track was left out (`expected_end`): some read must have
                // come near it.
                let is_short = |reached| {
                    output::falls_short(
                        end,
                        reached,
                        self.limits.shortfall_ms,
                        self.limits.shortfall_share,
                    )
                };
                let mut furthest = played.max(heard);
                if short.is_none() && unstated && is_short(furthest) {
                    // The file's length may be the picture's: where FFmpeg 7
                    // and 8 report the shortest track, only reading the picture
                    // on its own shows that.
                    let mut seen = 0;
                    for track in picture.iter().flat_map(|_| &list.picture) {
                        let maps = [
                            "-map".to_string(),
                            format!("0:{}", track.index),
                            "-c:v".to_string(),
                            "copy".to_string(),
                        ];
                        seen = seen.max(read_alone(report, &maps, Part::Picture)?);
                    }
                    furthest = furthest.max(seen);
                    if is_short(furthest) {
                        // A picture that ran past the sound and still stopped
                        // short may only be one whose end was not reported: the
                        // last position of a slow picture is well before it.
                        if output::falls_short(
                            seen,
                            heard,
                            self.limits.shortfall_ms,
                            self.limits.shortfall_share,
                        ) {
                            return Err(End::StopAt(
                                part,
                                Stop::CouldNot(CannotRun::ToolFailed {
                                    detail: "the picture's own end could not be measured exactly"
                                        .into(),
                                }),
                            ));
                        }
                        short = Some((furthest, end));
                    }
                }
            }
            if let Some((played, end)) = short {
                let estimated = self
                    .length_is_estimated(input, request.cancel)
                    .map_err(|stop| End::StopAt(part, stop))?;
                if !estimated {
                    ran(report, Part::Sound);
                    ran(report, Part::Picture);
                    return Err(End::failed(
                        Part::Sound,
                        format!(
                            "the sound stops at {} of {}",
                            output::clock(played),
                            output::clock(end)
                        ),
                    ));
                }
                report.notes.push(
                    "the length was not compared: the file does not record it, and FFmpeg \
                     only estimates it, so a missing end cannot be noticed"
                        .into(),
                );
            }
        } else {
            report
                .notes
                .push("the length was not compared: no sound was read".into());
        }
        ran(report, Part::Sound);
        ran(report, Part::Picture);
        Ok(())
    }
}

impl MediaChecker for FfmpegChecker {
    fn check(&self, request: &CheckRequest<'_>) -> CheckReport {
        let started = Instant::now();
        let mut report = CheckReport {
            path: request.path.to_path_buf(),
            kind: None,
            outcome: Outcome::BelowStandard,
            ran: Ran::default(),
            length_ms: None,
            played_ms: None,
            notes: Vec::new(),
            tool: None,
            took_ms: 0,
        };
        let off = CheckDepths {
            audio: Depth::Off,
            video: Depth::Off,
            sound_in_video: Depth::Off,
        };
        // With everything off, no program is started.
        if request.depths != off {
            if let Err(end) = self.examine(request, &mut report) {
                report.outcome = match end {
                    End::Failed { part, reason } => Outcome::Failed { part, reason },
                    End::Stop(Stop::CouldNot(why)) => Outcome::CouldNotRun {
                        part: Part::Structure,
                        why,
                    },
                    End::StopAt(part, Stop::CouldNot(why)) => Outcome::CouldNotRun { part, why },
                    End::Stop(Stop::Cancelled) | End::StopAt(_, Stop::Cancelled) => {
                        Outcome::Cancelled
                    }
                };
            }
        }
        report.took_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        report
    }
}

/// Why a program gave no answer.
enum Stop {
    CouldNot(CannotRun),
    Cancelled,
}

/// Why a check ended before a pass or "below the standard".
enum End {
    Failed {
        part: Part,
        reason: String,
    },
    /// While reading the structure.
    Stop(Stop),
    /// While reading the sound or picture.
    StopAt(Part, Stop),
}

impl End {
    fn failed(part: Part, reason: impl Into<String>) -> Self {
        Self::Failed {
            part,
            reason: reason.into(),
        }
    }
}

impl From<Stop> for End {
    fn from(stop: Stop) -> Self {
        Self::Stop(stop)
    }
}

/// The file as the programs are given it.
struct Input {
    /// `file:` and the full path, so that no name is read as an option or as
    /// another kind of address.
    argument: OsString,
    /// The same, as it may appear in a message.
    names: Vec<String>,
}

impl Input {
    fn new(path: &Path) -> Result<Self, Stop> {
        let full = std::path::absolute(path).map_err(|e| {
            Stop::CouldNot(CannotRun::Unreadable {
                detail: e.to_string(),
            })
        })?;
        let mut argument = OsString::from("file:");
        argument.push(&full);
        Ok(Self {
            names: vec![
                argument.to_string_lossy().into_owned(),
                full.to_string_lossy().into_owned(),
            ],
            argument,
        })
    }
}

/// A short command's answer.
struct Answer {
    exit: Exit,
    stdout: String,
    errors: ErrorLines,
}

/// How to run one program.
struct Run<'a> {
    tool: &'a str,
    names: Vec<String>,
    limit: Duration,
    stall: Option<Duration>,
    cancel: Option<&'a AtomicBool>,
    low_priority: bool,
    /// The standard output is `-progress` lines, not an answer to keep.
    progress: bool,
}

struct Finished {
    exit: Exit,
    stdout: Vec<u8>,
    progress: Progress,
    errors: ErrorLines,
}

/// A running program. Dropping it stops the program and waits for it to end.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        // Both do nothing to a program already waited for.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What the reading threads have collected.
struct Collected {
    stdout: Vec<u8>,
    progress: Progress,
    errors: ErrorLines,
    advanced: Instant,
}

fn lock(shared: &Mutex<Collected>) -> MutexGuard<'_, Collected> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// Read to the end, handing on one line at a time. An over-long line is cut.
fn read_lines(mut from: impl Read, mut line: impl FnMut(&str)) -> io::Result<()> {
    let mut buffer = [0u8; 8192];
    let mut held = Vec::new();
    loop {
        let read = match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        for &byte in &buffer[..read] {
            if byte == b'\n' {
                line(&String::from_utf8_lossy(&held));
                held.clear();
            } else if held.len() < MOST_LINE {
                held.push(byte);
            }
        }
    }
    if !held.is_empty() {
        line(&String::from_utf8_lossy(&held));
    }
    Ok(())
}

fn prepare(command: &mut Command, low_priority: bool) {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Plain messages, and no report file written beside the app.
        .env_remove("FFREPORT")
        .env_remove("AV_LOG_FORCE_COLOR")
        .env("AV_LOG_FORCE_NOCOLOR", "1");
    #[cfg(unix)]
    if low_priority {
        use std::os::unix::process::CommandExt;
        // SAFETY: between fork and exec only `setpriority` is called, a plain
        // system call that allocates nothing and takes no lock.
        unsafe {
            command.pre_exec(|| {
                // A refusal leaves the priority as it was.
                libc::setpriority(libc::PRIO_PROCESS, 0, 10);
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let priority = if low_priority {
            BELOW_NORMAL_PRIORITY_CLASS
        } else {
            0
        };
        command.creation_flags(priority | CREATE_NO_WINDOW);
    }
    #[cfg(not(any(unix, windows)))]
    let _ = low_priority;
}

fn exit_of(status: ExitStatus) -> Exit {
    match status.code() {
        // Windows reports a crash or a missing library as such a code.
        Some(code) if cfg!(windows) && (code as u32) >> 28 == 0xC => Exit::Crashed,
        Some(code) => Exit::Code(code),
        None => Exit::Crashed,
    }
}

/// Run a program to its end, or stop it on cancel, a stall or the time limit.
/// The program has always ended when this returns.
fn run(mut command: Command, how: Run<'_>) -> Result<Finished, Stop> {
    let cancelled = || how.cancel.is_some_and(|c| c.load(Ordering::Relaxed));
    if cancelled() {
        return Err(Stop::Cancelled);
    }
    prepare(&mut command, how.low_priority);
    let failed = |detail: String| Stop::CouldNot(CannotRun::ToolFailed { detail });
    let child = command.spawn().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => Stop::CouldNot(CannotRun::ToolMissing {
            tool: how.tool.into(),
        }),
        _ => failed(format!("{} could not be started: {e}", how.tool)),
    })?;
    let mut child = Running(child);
    let started = Instant::now();
    let shared = Arc::new(Mutex::new(Collected {
        stdout: Vec::new(),
        progress: Progress::default(),
        errors: ErrorLines::new(how.names),
        advanced: started,
    }));
    let (done, finished) = mpsc::channel::<io::Result<()>>();
    let (Some(stdout), Some(stderr)) = (child.0.stdout.take(), child.0.stderr.take()) else {
        return Err(failed(format!("{}: its output cannot be read", how.tool)));
    };
    {
        let (shared, done, progress) = (shared.clone(), done.clone(), how.progress);
        let mut stdout = stdout;
        thread::Builder::new()
            .spawn(move || {
                let read = if progress {
                    read_lines(stdout, |line| {
                        let mut held = lock(&shared);
                        if held.progress.read(line) {
                            held.advanced = Instant::now();
                        }
                    })
                } else {
                    let mut answer = Vec::new();
                    let read = (&mut stdout)
                        .take(MOST_ANSWER as u64)
                        .read_to_end(&mut answer)
                        // Empty the pipe, so the program is not held up.
                        .and_then(|_| io::copy(&mut stdout, &mut io::sink()));
                    lock(&shared).stdout = answer;
                    read.map(|_| ())
                };
                let _ = done.send(read);
            })
            .map_err(|e| failed(format!("no thread to read {}: {e}", how.tool)))?;
    }
    {
        let shared = shared.clone();
        thread::Builder::new()
            .spawn(move || {
                let read = read_lines(stderr, |line| lock(&shared).errors.push(line));
                let _ = done.send(read);
            })
            .map_err(|e| failed(format!("no thread to read {}: {e}", how.tool)))?;
    }

    let mut wait = Duration::from_millis(1);
    let status = loop {
        if cancelled() {
            return Err(Stop::Cancelled);
        }
        match child.0.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => return Err(failed(format!("{} cannot be watched: {e}", how.tool))),
        }
        let stalled = how.stall.filter(|s| lock(&shared).advanced.elapsed() >= *s);
        let over = (started.elapsed() >= how.limit).then_some(how.limit);
        if let Some(after) = stalled.or(over) {
            return Err(Stop::CouldNot(CannotRun::TimedOut {
                after_secs: after.as_secs(),
            }));
        }
        thread::sleep(wait);
        wait = (wait * 2).min(POLL);
    };

    // The program has ended; take in the rest of what it said.
    let deadline = Instant::now() + DRAIN;
    for _ in 0..2 {
        loop {
            if cancelled() {
                return Err(Stop::Cancelled);
            }
            match finished.recv_timeout(POLL) {
                Ok(Ok(())) => break,
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                _ => {
                    return Err(failed(format!(
                        "{}: its output could not be read to the end",
                        how.tool
                    )))
                }
            }
        }
    }
    let mut held = lock(&shared);
    Ok(Finished {
        exit: exit_of(status),
        stdout: std::mem::take(&mut held.stdout),
        progress: held.progress,
        errors: std::mem::take(&mut held.errors),
    })
}
