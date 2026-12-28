// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Reading what ffprobe and ffmpeg say, and judging it. Pure functions: no
// program is started and no file is touched, so all of it is tested without
// FFmpeg. The checker that uses them is `ffmpeg` (behind the `ffmpeg`
// feature); the rules are described in `docs/checking.md`.

#![cfg_attr(not(feature = "ffmpeg"), allow(dead_code))]

use std::time::Duration;

use serde_json::Value;

use super::{CannotRun, Part};

/// The error lines kept for a report.
pub(super) const KEPT_LINES: usize = 20;
/// The most bytes of error lines kept.
pub(super) const KEPT_BYTES: usize = 16 * 1024;
/// A file this long or shorter has no length.
pub(super) const NO_LENGTH_MS: u64 = 100;
/// The most characters of a reason.
const REASON_CHARS: usize = 600;

/// One track of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Track {
    pub index: u64,
    /// Empty when ffprobe names none.
    pub codec: String,
    pub length_ms: Option<u64>,
}

/// What ffprobe says a file holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct StreamList {
    pub length_ms: Option<u64>,
    pub sound: Vec<Track>,
    /// Video tracks that are not attached pictures (cover art).
    pub picture: Vec<Track>,
    /// Subtitle, data and other tracks, never read by a check.
    pub others: usize,
}

fn milliseconds(value: Option<&Value>) -> Option<u64> {
    let seconds: f64 = value?.as_str()?.trim().parse().ok()?;
    (seconds.is_finite() && seconds >= 0.0).then(|| (seconds * 1000.0).round() as u64)
}

/// Read `ffprobe -show_entries … -of json`.
pub(super) fn read_stream_list(json: &str) -> Result<StreamList, String> {
    let value: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let root = value.as_object().ok_or("the answer is not an object")?;
    // Both are asked for, so an answer with neither is not ffprobe's.
    if !root.contains_key("streams") && !root.contains_key("format") {
        return Err("the answer lists neither streams nor a format".into());
    }
    let mut list = StreamList {
        length_ms: milliseconds(value.pointer("/format/duration")),
        ..StreamList::default()
    };
    let streams = match root.get("streams") {
        Some(streams) => streams.as_array().ok_or("`streams` is not a list")?,
        None => return Ok(list),
    };
    for stream in streams {
        let attached = stream
            .pointer("/disposition/attached_pic")
            .and_then(Value::as_u64)
            == Some(1);
        let kind = stream.get("codec_type").and_then(Value::as_str);
        let tracks = match kind {
            Some("audio") => &mut list.sound,
            Some("video") if attached => continue,
            Some("video") => &mut list.picture,
            _ => {
                list.others += 1;
                continue;
            }
        };
        tracks.push(Track {
            index: stream
                .get("index")
                .and_then(Value::as_u64)
                .ok_or("a stream has no index")?,
            codec: stream
                .get("codec_name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            length_ms: milliseconds(stream.get("duration")),
        });
    }
    Ok(list)
}

/// What `-progress` has reported so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Progress {
    pub out_time_us: Option<u64>,
    pub frame: Option<u64>,
    /// `progress=end` was read.
    pub ended: bool,
}

impl Progress {
    /// Read one line. True when the pass got further, which is what shows it
    /// has not stalled: report lines alone keep coming while it is stuck.
    pub(super) fn read(&mut self, line: &str) -> bool {
        let Some((key, value)) = line.trim().split_once('=') else {
            return false;
        };
        let value = value.trim();
        match key.trim() {
            // "N/A" and negative values mean nothing is known yet.
            "out_time_us" => advance(&mut self.out_time_us, value),
            "frame" => advance(&mut self.frame, value),
            "progress" => {
                self.ended |= value == "end";
                false
            }
            _ => false,
        }
    }

    pub(super) fn played_ms(&self) -> Option<u64> {
        self.out_time_us.map(|us| us / 1000)
    }
}

fn advance(held: &mut Option<u64>, value: &str) -> bool {
    match value.parse::<u64>() {
        Ok(new) if held.is_none_or(|old| new > old) => {
            *held = Some(new);
            true
        }
        _ => false,
    }
}

/// Messages that mean this copy of FFmpeg has no way to read a track.
fn no_decoder(lower: &str) -> bool {
    lower.contains("unknown decoder")
        || lower.contains("no decoder found")
        || (lower.contains("decoder") && lower.contains("not found"))
}

/// FFmpeg's own words for a feature it has not got.
fn not_implemented(lower: &str) -> bool {
    lower.contains("patches welcome") || lower.contains("not yet implemented in ffmpeg")
}

/// System messages that mean the file or its drive could not be read.
const UNREADABLE: &[&str] = &[
    "no such file or directory",
    "permission denied",
    "operation not permitted",
    "resource busy",
    "device or resource busy",
    "resource temporarily unavailable",
    "being used by another process",
    "is a directory",
    "input/output error",
    "i/o error",
    "stale file handle",
    "stale nfs file handle",
    "transport endpoint is not connected",
    "socket is not connected",
    "device not configured",
    "no such device",
    "host is down",
    "no route to host",
    "network is down",
    "network is unreachable",
    "operation timed out",
    "connection timed out",
];

/// Messages that are about the program or the computer, not the file.
const TOOL_PROBLEM: &[&str] = &[
    "unrecognized option",
    "option not found",
    "error splitting the argument list",
    "cannot allocate memory",
    "no space left on device",
    "too many open files",
    "error while loading shared libraries",
];

/// What Apple's ALAC encoder sets off: its files can end in an empty packet.
const EMPTY_ALAC_PACKET: &str = "invalid samples per frame: 0";

/// What FFmpeg 6.1, 9.0 and 9.1 print after that one message (9.1 words the
/// last two lines without the error code).
const AFTER_EMPTY_ALAC_PACKET: &[&str] = &[
    "Decoding error: Invalid data found when processing input",
    "Error processing packet in decoder: Invalid data found when processing input",
    "Decoder thread returned error: Invalid data found when processing input",
    "Task finished with error code: -1094995529 (Invalid data found when processing input)",
    "Terminating thread with return code -1094995529 (Invalid data found when processing input)",
    "Task finished with error: Invalid data found when processing input",
    "Terminating thread with error: Invalid data found when processing input",
];

/// What FFmpeg 8.0 prints at the end of each Opus track of a Matroska or WebM
/// file, healthy or not. A damaged Opus packet sets off the same line in every
/// version, so it is never passed over without the Opus sound decoded again.
const OPUS_PACKET_HEADER: &str = "Error parsing Opus packet header.";

/// The error lines of one run: the first few are kept, and every line is
/// looked at for the messages that mean "could not check".
#[derive(Debug, Clone, Default)]
pub(super) struct ErrorLines {
    /// How the file was named on the command line, taken out of every line so
    /// that a file's name cannot be mistaken for a message.
    names: Vec<String>,
    pub kept: Vec<String>,
    bytes: usize,
    unsupported: Option<String>,
    not_implemented: Option<String>,
    invalid_data: bool,
    /// ffprobe said the file's length is a guess from its bit rate.
    pub estimated_length: bool,
    unreadable: Option<String>,
    tool: Option<String>,
    empty_alac_packets: u32,
    /// A line that is neither that message nor what follows from it.
    beside_empty_alac_packets: bool,
    opus_header_lines: u32,
    /// A line that is not the Opus packet header line.
    beside_opus_header_lines: bool,
}

impl ErrorLines {
    /// `names` are tried in order: give the longer form of a name first.
    pub(super) fn new(names: Vec<String>) -> Self {
        Self {
            names,
            ..Self::default()
        }
    }

    pub(super) fn push(&mut self, line: &str) {
        let mut line = line.trim_end().to_string();
        for name in self.names.iter().filter(|n| !n.is_empty()) {
            line = line.replace(name.as_str(), "the file");
        }
        if line.trim().is_empty() {
            return;
        }
        let said = without_prefixes(&line).trim_end();
        if line.starts_with("[alac @ ") && said == EMPTY_ALAC_PACKET {
            self.empty_alac_packets = self.empty_alac_packets.saturating_add(1);
        } else if !((line.starts_with("[aist#") || line.starts_with("[dec:alac @ "))
            && (line.contains("/alac @ ") || line.contains("[dec:alac @ "))
            && AFTER_EMPTY_ALAC_PACKET.contains(&said))
        {
            self.beside_empty_alac_packets = true;
        }
        if line.starts_with("[opus @ ") && said == OPUS_PACKET_HEADER {
            self.opus_header_lines = self.opus_header_lines.saturating_add(1);
        } else {
            self.beside_opus_header_lines = true;
        }
        let lower = line.to_lowercase();
        if self.unsupported.is_none() && no_decoder(&lower) {
            self.unsupported = Some(missing_codec(&line));
        }
        if self.not_implemented.is_none() && not_implemented(&lower) {
            self.not_implemented = Some(shorten(without_prefixes(&line)));
        }
        self.invalid_data |= lower.contains("invalid data found");
        self.estimated_length |= lower.contains("estimating duration from bitrate");
        if self.unreadable.is_none() && UNREADABLE.iter().any(|m| lower.contains(m)) {
            self.unreadable = Some(shorten(&line));
        }
        if self.tool.is_none() && TOOL_PROBLEM.iter().any(|m| lower.contains(m)) {
            self.tool = Some(shorten(&line));
        }
        if self.kept.len() < KEPT_LINES && self.bytes < KEPT_BYTES {
            let mut end = line.len().min(KEPT_BYTES - self.bytes);
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            line.truncate(end);
            self.bytes += line.len();
            self.kept.push(line);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// Whether the one thing wrong is a single empty ALAC packet: that
    /// message once, and nothing but what FFmpeg prints because of it.
    pub(super) fn only_an_empty_alac_packet(&self) -> bool {
        self.empty_alac_packets == 1 && !self.beside_empty_alac_packets
    }

    /// Whether every line is the Opus packet header line, at most once for
    /// each of the file's `opus_tracks`.
    pub(super) fn only_opus_header_lines(&self, opus_tracks: usize) -> bool {
        self.opus_header_lines >= 1
            && self.opus_header_lines as usize <= opus_tracks
            && !self.beside_opus_header_lines
    }

    /// Why the lines mean "could not check", if they do. A missing decoder
    /// comes first, then reading the file, then the program itself.
    pub(super) fn cannot_run(&self) -> Option<CannotRun> {
        if let Some(what) = &self.unsupported {
            return Some(CannotRun::Unsupported { what: what.clone() });
        }
        // A damaged file can set off "not implemented" too; it then also
        // reports invalid data, and counts as damaged.
        if let (Some(what), false) = (&self.not_implemented, self.invalid_data) {
            return Some(CannotRun::Unsupported {
                what: format!("a feature of this file ({what})"),
            });
        }
        if let Some(detail) = &self.unreadable {
            return Some(CannotRun::Unreadable {
                detail: detail.clone(),
            });
        }
        self.tool.as_ref().map(|detail| CannotRun::ToolFailed {
            detail: detail.clone(),
        })
    }

    /// The first three lines.
    pub(super) fn reason(&self) -> String {
        let lines: Vec<&str> = self.kept.iter().take(3).map(|l| l.trim()).collect();
        shorten(&lines.join(" / "))
    }
}

fn shorten(text: &str) -> String {
    match text.char_indices().nth(REASON_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// The codec a "no decoder" line names, if it names one.
fn missing_codec(line: &str) -> String {
    let lower = line.to_lowercase();
    let name = ["(codec ", "no decoder found for: ", "unknown decoder "]
        .iter()
        .find_map(|marker| {
            let rest = &lower[lower.find(marker)? + marker.len()..];
            let name: String = rest
                .trim_start_matches(['\'', '"'])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            Some(name)
        });
    match name.as_deref() {
        Some("") | Some("none") | Some("unknown") | None => "one of its codecs".into(),
        Some(name) => format!("the {name} codec"),
    }
}

fn without_prefixes(line: &str) -> &str {
    let mut rest = line.trim_start();
    while rest.starts_with('[') {
        match rest.find(']') {
            Some(end) => rest = rest[end + 1..].trim_start(),
            None => break,
        }
    }
    rest
}

const SOUND_CODECS: &[&str] = &[
    "aac",
    "aac_fixed",
    "aac_latm",
    "aac_at",
    "libfdk_aac",
    "alac",
    "alac_at",
    "flac",
    "mp1",
    "mp1float",
    "mp2",
    "mp2float",
    "mp3",
    "mp3float",
    "mp3_at",
    "ac3",
    "ac3_fixed",
    "ac3_at",
    "eac3",
    "eac3_at",
    "ac4",
    "opus",
    "libopus",
    "vorbis",
    "libvorbis",
    "truehd",
    "mlp",
    "dca",
    "wmav1",
    "wmav2",
    "wavpack",
    "ape",
    "tta",
];

const PICTURE_CODECS: &[&str] = &[
    "h264",
    "hevc",
    "vvc",
    "av1",
    "libdav1d",
    "libaom-av1",
    "vp8",
    "vp9",
    "libvpx",
    "libvpx-vp9",
    "mpeg1video",
    "mpeg2video",
    "mpeg4",
    "vc1",
    "prores",
    "mjpeg",
    "png",
    "theora",
    "wmv3",
];

/// The part a line is about, from its `[name @ 0x…]` prefixes. `sound` and
/// `picture` add the codec names of the file's own tracks.
pub(super) fn part_of(line: &str, sound: &[Track], picture: &[Track]) -> Part {
    let mut rest = line.trim_start();
    while let Some(inside) = rest.strip_prefix('[') {
        let Some(end) = inside.find(']') else { break };
        let prefix = &inside[..end];
        rest = inside[end + 1..].trim_start();
        let Some((name, _)) = prefix.split_once(" @ ") else {
            continue;
        };
        // FFmpeg 6 and later: `aist#0:0/aac`, `dec:aac`, `vost#0:1/…`.
        if name.starts_with("aist#") || name.starts_with("aost#") {
            return Part::Sound;
        }
        if name.starts_with("vist#") || name.starts_with("vost#") {
            return Part::Picture;
        }
        let name = name.strip_prefix("dec:").unwrap_or(name);
        let is = |tracks: &[Track]| tracks.iter().any(|t| t.codec == name);
        if SOUND_CODECS.contains(&name) || name.starts_with("pcm_") || is(sound) {
            return Part::Sound;
        }
        if PICTURE_CODECS.contains(&name) || is(picture) {
            return Part::Picture;
        }
    }
    Part::Structure
}

/// How a program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Exit {
    Code(i32),
    /// Killed by a signal, or crashed.
    Crashed,
}

/// What one pass over a file showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Read to the end with no complaint.
    Clean,
    /// The file is at fault; the part is that of the first line.
    Failed {
        reason: String,
    },
    CouldNot(CannotRun),
}

/// Judge a program that ended by itself. "Failed" needs a message about the
/// file: a program that stops without one, or crashes without one, is not
/// evidence against the file.
pub(super) fn judge(exit: Exit, errors: &ErrorLines) -> Verdict {
    if let Some(why) = errors.cannot_run() {
        return Verdict::CouldNot(why);
    }
    let tool_failed = |detail: String| Verdict::CouldNot(CannotRun::ToolFailed { detail });
    match exit {
        // The shell's codes for "could not run it".
        Exit::Code(code @ (126 | 127)) => tool_failed(format!("it could not be run (code {code})")),
        Exit::Crashed if errors.is_empty() => tool_failed("it was killed or crashed".into()),
        Exit::Code(code) if code != 0 && errors.is_empty() => {
            tool_failed(format!("it stopped with code {code} and gave no reason"))
        }
        _ if !errors.is_empty() => Verdict::Failed {
            reason: errors.reason(),
        },
        _ => Verdict::Clean,
    }
}

/// The length a pass should reach, given which tracks it read. `None`: it
/// cannot be told, so nothing is compared.
///
/// The longest length of the tracks read, when each states one. Otherwise the
/// file's length, but only when no track was left out, since a track left out
/// may be what makes the file that long.
pub(super) fn expected_end(list: &StreamList, sound: bool, picture: bool) -> Option<u64> {
    let read = list
        .sound
        .iter()
        .filter(|_| sound)
        .chain(list.picture.iter().filter(|_| picture));
    let lengths: Option<Vec<u64>> = read.map(|t| t.length_ms).collect();
    if let Some(longest) = lengths.and_then(|l| l.into_iter().max()) {
        // Never beyond the file's own length.
        return Some(list.length_ms.map_or(longest, |file| longest.min(file)));
    }
    let all_read = list.others == 0
        && (sound || list.sound.is_empty())
        && (picture || list.picture.is_empty());
    list.length_ms.filter(|_| all_read)
}

/// The larger of a fixed allowance and a share of `length_ms`.
fn allowance(length_ms: u64, fixed_ms: u64, share: f64) -> f64 {
    (fixed_ms as f64).max(length_ms as f64 * share)
}

/// Whether the pass ended too far before the length it should reach.
pub(super) fn falls_short(length_ms: u64, played_ms: u64, fixed_ms: u64, share: f64) -> bool {
    length_ms.saturating_sub(played_ms) as f64 > allowance(length_ms, fixed_ms, share)
}

/// Whether the file's length is too far from the length the app expected.
pub(super) fn differs(expected_ms: u64, length_ms: u64, fixed_ms: u64, share: f64) -> bool {
    expected_ms.abs_diff(length_ms) as f64 > allowance(expected_ms, fixed_ms, share)
}

/// `2:31`, or `1:02:03` from an hour up.
pub(super) fn clock(ms: u64) -> String {
    let seconds = ms / 1000;
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// The longest a pass may take: `floor`, or `per_media_second` seconds for
/// each second of the file if that is longer.
pub(super) fn time_limit(floor: Duration, per_media_second: f64, length_ms: u64) -> Duration {
    let wanted = length_ms as f64 / 1000.0 * per_media_second;
    if wanted.is_nan() || wanted <= 0.0 {
        return floor;
    }
    floor.max(Duration::try_from_secs_f64(wanted).unwrap_or(Duration::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(index: u64, codec: &str, length_ms: Option<u64>) -> Track {
        Track {
            index,
            codec: codec.into(),
            length_ms,
        }
    }

    #[test]
    fn cover_art_does_not_make_an_audio_file_a_video() {
        let json = r#"{"programs":[],"streams":[
            {"index":0,"codec_name":"alac","codec_type":"audio","duration":"20.000000",
             "disposition":{"attached_pic":0}},
            {"index":1,"codec_name":"mjpeg","codec_type":"video",
             "disposition":{"attached_pic":1}}],
            "format":{"duration":"20.000000"}}"#;
        let list = read_stream_list(json).unwrap();
        assert_eq!(list.sound, [track(0, "alac", Some(20_000))]);
        assert!(list.picture.is_empty());
        assert_eq!(list.others, 0);
        assert_eq!(list.length_ms, Some(20_000));
    }

    #[test]
    fn a_music_video_has_picture_and_sound() {
        let json = r#"{"streams":[
            {"index":0,"codec_name":"h264","codec_type":"video","disposition":{"attached_pic":0}},
            {"index":1,"codec_name":"aac","codec_type":"audio"},
            {"index":2,"codec_name":"mov_text","codec_type":"subtitle"},
            {"index":3,"codec_type":"data"}],
            "format":{"duration":"3.5004"}}"#;
        let list = read_stream_list(json).unwrap();
        assert_eq!(list.picture, [track(0, "h264", None)]);
        assert_eq!(list.sound, [track(1, "aac", None)]);
        assert_eq!(list.others, 2);
        assert_eq!(list.length_ms, Some(3500));
    }

    #[test]
    fn a_file_may_list_no_streams_or_no_length() {
        for json in [
            r#"{"streams":[],"format":{}}"#,
            r#"{"format":{"duration":"N/A"}}"#,
            r#"{"streams":[]}"#,
        ] {
            assert_eq!(read_stream_list(json).unwrap(), StreamList::default());
        }
        // A codec ffprobe cannot name.
        let list = read_stream_list(r#"{"streams":[{"index":0,"codec_type":"audio"}]}"#).unwrap();
        assert_eq!(list.sound, [track(0, "", None)]);
    }

    #[test]
    fn an_answer_that_is_not_ffprobes_is_refused() {
        for json in [
            "",
            "{}",
            "[]",
            "not json",
            r#"{"streams":3}"#,
            "{\"streams\":[",
        ] {
            assert!(read_stream_list(json).is_err(), "{json}");
        }
    }

    #[test]
    fn progress_lines_are_read() {
        let mut progress = Progress::default();
        assert!(!progress.read("out_time_us=N/A"));
        assert!(!progress.read("out_time_us=-9223372036854775808"));
        assert!(!progress.read("total_size=N/A"));
        assert!(!progress.read("nonsense"));
        assert!(progress.read("frame=3"));
        assert!(progress.read("out_time_us=1500000"));
        // A report that repeats the same place is not progress.
        assert!(!progress.read("frame=3"));
        assert!(!progress.read("out_time_us=1500000"));
        assert!(!progress.read("progress=continue"));
        assert!(!progress.ended);
        assert!(progress.read("out_time_us=2000999\r\n"));
        assert!(!progress.read("progress=end"));
        assert!(progress.ended);
        assert_eq!(progress.played_ms(), Some(2000));
    }

    fn lines(input: &[&str]) -> ErrorLines {
        let mut errors = ErrorLines::new(vec!["file:/m/a.m4a".into(), "/m/a.m4a".into()]);
        for line in input {
            errors.push(line);
        }
        errors
    }

    #[test]
    fn a_missing_decoder_is_unsupported() {
        for (line, what) in [
            (
                "Decoder (codec ac4) not found for input stream #0:0",
                "the ac4 codec",
            ),
            ("Unknown decoder 'libfoo'", "the libfoo codec"),
            (
                "[aist#0:0/none @ 0x1] Decoding requested, but no decoder found for: none",
                "one of its codecs",
            ),
        ] {
            let errors = lines(&[line, "Error opening output files: Invalid argument"]);
            assert_eq!(
                judge(Exit::Code(1), &errors),
                Verdict::CouldNot(CannotRun::Unsupported { what: what.into() })
            );
        }
    }

    #[test]
    fn a_feature_ffmpeg_has_not_got_is_unsupported_unless_data_is_invalid() {
        let line = "[aac @ 0x1] Not yet implemented in FFmpeg, patches welcome";
        assert!(matches!(
            judge(Exit::Code(1), &lines(&[line])),
            Verdict::CouldNot(CannotRun::Unsupported { .. })
        ));
        let damaged = lines(&[line, "Error: Invalid data found when processing input"]);
        assert!(matches!(
            judge(Exit::Code(1), &damaged),
            Verdict::Failed { .. }
        ));
    }

    #[test]
    fn access_and_program_problems_could_not_be_checked() {
        for line in [
            "file:/m/a.m4a: Permission denied",
            "file:/m/a.m4a: No such file or directory",
            "[in#0 @ 0x1] Error during demuxing: Input/output error",
            "file:/m/a.m4a: Device or resource busy",
        ] {
            assert!(
                matches!(
                    judge(Exit::Code(1), &lines(&[line])),
                    Verdict::CouldNot(CannotRun::Unreadable { .. })
                ),
                "{line}"
            );
        }
        // Even when it comes after the lines that are kept.
        let mut many = vec!["[aac @ 0x1] broken"; 40];
        many.push("x: Input/output error");
        assert!(matches!(
            judge(Exit::Code(1), &lines(&many)),
            Verdict::CouldNot(CannotRun::Unreadable { .. })
        ));
        for line in ["Unrecognized option 'progress'.", "Cannot allocate memory"] {
            assert!(matches!(
                judge(Exit::Code(1), &lines(&[line])),
                Verdict::CouldNot(CannotRun::ToolFailed { .. })
            ));
        }
    }

    #[test]
    fn a_files_name_is_not_read_as_a_message_and_is_removed() {
        let name = "/m/Permission denied.m4a";
        let mut errors = ErrorLines::new(vec![format!("file:{name}"), name.into()]);
        errors.push(&format!(
            "file:{name}: Invalid data found when processing input"
        ));
        errors.push(&format!("Error opening input file {name}."));
        assert_eq!(errors.cannot_run(), None);
        assert_eq!(
            errors.reason(),
            "the file: Invalid data found when processing input / \
             Error opening input file the file."
        );
    }

    #[test]
    fn only_the_first_lines_are_kept_and_the_reason_is_three_of_them() {
        let mut errors = ErrorLines::new(Vec::new());
        errors.push("");
        assert!(errors.is_empty());
        for i in 0..50 {
            errors.push(&format!("line {i}"));
        }
        assert_eq!(errors.kept.len(), KEPT_LINES);
        assert_eq!(errors.reason(), "line 0 / line 1 / line 2");
        let mut long = ErrorLines::new(Vec::new());
        long.push(&"é".repeat(KEPT_BYTES));
        long.push("after");
        assert!(long.kept.iter().map(String::len).sum::<usize>() <= KEPT_BYTES);
        assert!(long.reason().chars().count() <= REASON_CHARS + 1);
    }

    #[test]
    fn an_estimated_length_is_seen_wherever_the_warning_comes() {
        let mut warnings = vec!["[mp3 @ 0x1] something else"; 40];
        assert!(!lines(&warnings).estimated_length);
        warnings.push("[mp3 @ 0x1] Estimating duration from bitrate, this may be inaccurate");
        assert!(lines(&warnings).estimated_length);
    }

    #[test]
    fn only_a_lone_empty_alac_packet_is_recognised() {
        let cause = "[alac @ 0x1] invalid samples per frame: 0";
        // As FFmpeg 9 and as FFmpeg 6.1 say it.
        let nine = [
            cause,
            "[aist#0:0/alac @ 0x2] [dec:alac @ 0x3] Decoding error: Invalid data found when processing input",
            "[aist#0:0/alac @ 0x2] [dec:alac @ 0x3] Error processing packet in decoder: Invalid data found when processing input",
            "[aist#0:0/alac @ 0x2] [dec:alac @ 0x3] Task finished with error code: -1094995529 (Invalid data found when processing input)",
            "[aist#0:0/alac @ 0x2] [dec:alac @ 0x3] Terminating thread with return code -1094995529 (Invalid data found when processing input)",
        ];
        // FFmpeg 9.1 leaves the error code out of the last two lines.
        let nine_one = [
            cause,
            "[aist#0:0/alac @ 0x2] [dec:alac @ 0x3] Decoding error: Invalid data found when processing input",
            "[aist#0:0/alac @ 0x2] [dec:alac @ 0x3] Error processing packet in decoder: Invalid data found when processing input",
            "[aist#0:0/alac @ 0x2] [dec:alac @ 0x3] Task finished with error: Invalid data found when processing input",
            "[aist#0:0/alac @ 0x2] [dec:alac @ 0x3] Terminating thread with error: Invalid data found when processing input",
        ];
        let six = [
            cause,
            "[aist#0:0/alac @ 0x2] Decoding error: Invalid data found when processing input",
            "[aist#0:0/alac @ 0x2] Error processing packet in decoder: Invalid data found when processing input",
            "[aist#0:0/alac @ 0x2] Decoder thread returned error: Invalid data found when processing input",
        ];
        assert!(lines(&nine).only_an_empty_alac_packet());
        assert!(lines(&six).only_an_empty_alac_packet());
        assert!(lines(&nine_one).only_an_empty_alac_packet());
        // The same wording from another decoder is still damage.
        let mut other_decoder = nine_one.to_vec();
        other_decoder.push("[aist#0:1/aac @ 0x2] [dec:aac @ 0x3] Terminating thread with error: Invalid data found when processing input");
        assert!(!lines(&other_decoder).only_an_empty_alac_packet());
        for other in [
            // A second one, another count, and any other complaint.
            cause,
            "[alac @ 0x1] invalid samples per frame: 951730760",
            "[alac @ 0x1] invalid samples per frame: 01",
            "[alac @ 0x1] no end tag found. incomplete packet.",
            "[aist#0:0/alac @ 0x2] Error submitting packet to decoder: Invalid data found when processing input",
            "[aist#0:1/aac @ 0x2] Decoding error: Invalid data found when processing input",
            "[in#0/mov,mp4 @ 0x2] corrupt input packet in stream 0",
            "Error while filtering: Invalid data found when processing input",
        ] {
            let mut all = six.to_vec();
            all.push(other);
            assert!(!lines(&all).only_an_empty_alac_packet(), "{other}");
        }
        // Even beyond the lines that are kept.
        let mut many = nine.to_vec();
        many.extend([nine[1]; 40]);
        many.push("[aac @ 0x1] broken");
        assert!(!lines(&many).only_an_empty_alac_packet());
        assert!(!lines(&six[1..]).only_an_empty_alac_packet());
        assert!(!ErrorLines::default().only_an_empty_alac_packet());
    }

    #[test]
    fn the_part_comes_from_the_prefix() {
        let part = |line: &str| part_of(line, &[], &[]);
        assert_eq!(
            part("[aac @ 0x7f] channel element 0.0 is not allocated"),
            Part::Sound
        );
        assert_eq!(
            part("[mov,mp4,m4a,3gp,3g2,mj2 @ 0x7f] stream 0, partial file"),
            Part::Structure
        );
        assert_eq!(
            part("[aist#0:0/alac @ 0x1] [dec:alac @ 0x2] Error"),
            Part::Sound
        );
        assert_eq!(part("[dec:mp3float @ 0x2] Error"), Part::Sound);
        assert_eq!(part("[pcm_s16le @ 0x2] Error"), Part::Sound);
        assert_eq!(part("[h264 @ 0x2] Invalid NAL unit size"), Part::Picture);
        assert_eq!(part("[vist#0:0/hevc @ 0x2] Error"), Part::Picture);
        assert_eq!(part("[in#0/ogg @ 0x2] CRC mismatch!"), Part::Structure);
        assert_eq!(part("[NULL @ 0x2] Invalid NAL unit size"), Part::Structure);
        assert_eq!(part("Error while filtering"), Part::Structure);
        // A codec this list does not know, named by the file's own tracks.
        let odd = [track(0, "newcodec", None)];
        assert_eq!(part_of("[newcodec @ 0x1] bad", &odd, &[]), Part::Sound);
        assert_eq!(part_of("[newcodec @ 0x1] bad", &[], &odd), Part::Picture);
    }

    #[test]
    fn only_a_message_about_the_file_fails_it() {
        let none = ErrorLines::default();
        assert_eq!(judge(Exit::Code(0), &none), Verdict::Clean);
        for exit in [
            Exit::Code(1),
            Exit::Code(255),
            Exit::Crashed,
            Exit::Code(127),
        ] {
            assert!(matches!(
                judge(exit, &none),
                Verdict::CouldNot(CannotRun::ToolFailed { .. })
            ));
        }
        let complaint = lines(&["[aac @ 0x1] broken"]);
        for exit in [Exit::Code(0), Exit::Code(183), Exit::Crashed] {
            assert!(matches!(judge(exit, &complaint), Verdict::Failed { .. }));
        }
    }

    #[test]
    fn the_shortfall_rule_at_its_edges() {
        // Short files: the fixed second.
        assert!(!falls_short(20_000, 19_000, 1000, 0.01));
        assert!(falls_short(20_000, 18_999, 1000, 0.01));
        // Long files: one in a hundred.
        assert!(!falls_short(600_000, 594_000, 1000, 0.01));
        assert!(falls_short(600_000, 593_999, 1000, 0.01));
        assert!(!falls_short(20_000, 25_000, 1000, 0.01));
    }

    #[test]
    fn the_expected_length_rule_at_its_edges() {
        for (expected, length, wanted) in [
            (20_000, 22_000, false),
            (20_000, 22_001, true),
            (20_000, 18_000, false),
            (20_000, 17_999, true),
            (600_000, 612_000, false),
            (600_000, 612_001, true),
        ] {
            assert_eq!(differs(expected, length, 2000, 0.02), wanted, "{length}");
        }
    }

    #[test]
    fn the_end_to_reach_follows_the_tracks_read() {
        let list = |sound, picture, others| StreamList {
            length_ms: Some(20_000),
            sound: vec![track(0, "aac", sound)],
            picture,
            others,
        };
        let video = |length| vec![track(1, "h264", length)];
        // A short sound track in a longer video is not a shortfall.
        let short = list(Some(10_000), video(Some(20_000)), 0);
        assert_eq!(expected_end(&short, true, false), Some(10_000));
        assert_eq!(expected_end(&short, true, true), Some(20_000));
        // A longer subtitle track makes no difference when lengths are known.
        let subtitled = list(Some(19_000), vec![], 1);
        assert_eq!(expected_end(&subtitled, true, false), Some(19_000));
        // Without track lengths, the file's length only if all tracks are read.
        let bare = list(None, video(None), 0);
        assert_eq!(expected_end(&bare, true, true), Some(20_000));
        assert_eq!(expected_end(&bare, true, false), None);
        assert_eq!(
            expected_end(&list(None, vec![], 0), true, false),
            Some(20_000)
        );
        assert_eq!(expected_end(&list(None, vec![], 1), true, false), None);
        // A track longer than the file is held to the file's length.
        let long = list(Some(21_000), vec![], 0);
        assert_eq!(expected_end(&long, true, false), Some(20_000));
    }

    #[test]
    fn the_time_limit_is_the_longer_of_the_floor_and_the_share() {
        let floor = Duration::from_secs(600);
        assert_eq!(time_limit(floor, 2.0, 60_000), floor);
        assert_eq!(time_limit(floor, 2.0, 300_000), floor);
        assert_eq!(time_limit(floor, 2.0, 301_000), Duration::from_secs(602));
        assert_eq!(time_limit(floor, 0.0, 301_000), floor);
        assert_eq!(time_limit(floor, -1.0, 301_000), floor);
        assert_eq!(time_limit(floor, f64::NAN, 301_000), floor);
        assert_eq!(time_limit(floor, f64::INFINITY, 1000), Duration::MAX);
    }

    #[test]
    fn times_are_written_for_people() {
        assert_eq!(clock(151_999), "2:31");
        assert_eq!(clock(245_000), "4:05");
        assert_eq!(clock(3_723_000), "1:02:03");
    }
}
