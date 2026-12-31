# Checking new media files

**Issue: #125.** Decision: [D-032](decisions/032-new-file-checks.md).
Code: `crates/meedya-metadata/src/check/`.

An app asks core to check a new media file and gets back what was found, what
actually ran, and why anything did not. The check only reads the file. It never
moves, changes or deletes one, and it decides nothing about what the app does
next.

This covers checking only. Publishing, holding replaced files and clash rules
from the safe file writing standard are not built here.

## Using it

```toml
meedya-core = { git = "…", features = ["metadata", "check-ffmpeg"] }
```

```rust
use meedya_core::metadata::check::{
    check_with_retries, CheckDepths, CheckRequest, Expect, FfmpegChecker,
};

let checker = FfmpegChecker::new(ffmpeg_path, ffprobe_path);
let report = check_with_retries(
    &checker,
    &CheckRequest {
        path,
        expect: Expect { has_sound: Some(true), ..Default::default() },
        depths: CheckDepths::STANDARD,
        cancel: Some(&cancel),
    },
    &Default::default(),
);
if report.needs_record() {
    // Record report.outcome and report.summary() so it can be checked again.
}
```

A check blocks until it ends: call it from a worker thread. One checker may
serve several threads.

The types, `not_checked`, `check_with_retries` and the `MediaChecker` trait are
always there. `FfmpegChecker` and `Limits` need the `ffmpeg` feature of
`meedya-metadata` (`check-ffmpeg` on `meedya-core`), which is off by default:
without it, nothing here starts a program.

## Depths

| Depth | Meaning |
|---|---|
| `off` | Not checked. |
| `quick` | Every packet is read to the end without decoding. |
| `full` | Decoded all the way through. |

`CheckDepths` has one depth for each case. The standard's defaults
(`CheckDepths::STANDARD`) are:

| Field | Applies to | Default |
|---|---|---|
| `audio` | the sound of an audio file | `full` |
| `video` | the picture of a video file | `quick` |
| `sound_in_video` | the sound inside a video file | `full` |

Anything lower counts as **not fully checked**. A quick check does not show that
sound or picture data plays correctly.

A file is a **video** when it has a video track that is not an attached picture;
cover art in an `.m4a` does not make it a video. Subtitle and data tracks are
never read.

## Results

| `Outcome` | Meaning |
|---|---|
| `passed` | Every track the file has was checked at the standard depth or deeper. |
| `below_standard` | Nothing failed, but something was checked less deeply, or not at all. |
| `failed` | A check ran and failed. Says which part (`structure`, `sound`, `picture`) and why. |
| `could_not_run` | The file is **not known to be damaged**; the check could not be made. |
| `cancelled` | The app stopped it. |

Only `passed` is `fully_checked()`. Every result but `passed` and `cancelled`
`needs_record()`.

| `CannotRun` | Meaning | Repeated at once |
|---|---|---|
| `tool_missing` | `ffmpeg` or `ffprobe` is not there. | No |
| `tool_failed` | The program did not start, crashed, stopped without a reason, or answered in a way that cannot be trusted. | Yes |
| `unsupported` | This FFmpeg cannot read the content. | No |
| `timed_out` | A time limit was reached. | Yes |
| `unreadable` | The file could not be opened or read (missing, no permission, in use, drive failure). | Yes |

`check_with_retries` repeats the last three kinds up to
`RetrySettings::immediate` more times (default 2). Later runs of the app are the
app's to arrange.

`Ran` says what actually ran. A depth other than `off` means that part's check
reached a verdict: it passed, or it is the part that failed. A part that was cut
short is `off`. When a check fails on a message from FFmpeg, only the part at
fault is marked. `summary()` is one line that never calls a part checked when it
did not run.

## What is run

The app supplies both programs. Each path is made absolute and passed as
`file:<path>`, so no file name is read as an option or an address. Nothing goes
through a shell. `-protocol_whitelist file` keeps both programs to files, so
nothing named inside a file can send them to a network. `FFREPORT` and forced colour are removed from the environment.

If every depth is `off`, no program is started and the result is
`below_standard`.

### 1. The stream list (60 s limit)

```
ffprobe -v error -protocol_whitelist file -show_entries format=duration:stream=index,codec_type,codec_name,duration:stream_disposition=attached_pic -of json -- file:<path>
```

| Found | Result |
|---|---|
| The program is not there | `tool_missing` |
| It stops without a message, crashes, or answers something else | `tool_failed` |
| "No such file", "Permission denied", "busy", a drive error | `unreadable` |
| Any other message with a failure | `failed`, structure: "FFmpeg cannot read the file's structure: …" |
| A stated length of 0.1 s or less, or no length and no tracks | `failed`, structure: "the file has no length" |
| Tracks, but no stated length (some streamed Matroska and WebM files) | The pass is run; only the length is not compared, and a note says so |
| Sound expected, none there | `failed`, structure: "no sound track" |
| A video expected, no picture there | `failed`, structure: "no picture track" |
| Neither sound nor picture, and neither expected | `unsupported`: nothing could be played, so nothing may pass |

### 2. One pass over the file

```
ffmpeg -nostdin -hide_banner -nostats -v error -xerror -progress pipe:1 -protocol_whitelist file -i file:<path> <maps> -sn -dn -f null -
```

- Sound: `-map 0:a`, decoded for `full`, `-c:a copy` for `quick`, left out for `off`.
- Picture: one `-map 0:<number>` for each picture track (never cover art),
  `-c:v copy` for `quick`, decoded for `full`, left out for `off`.
- With nothing to map, there is no pass.

The programs run below normal priority (`Limits::low_priority`; on Unix nice
10, on Windows "below normal"), and on Windows without a console window.

The pass is stopped, as `timed_out`, if it gets no further for `stall` (60 s;
the position must advance, since report lines keep coming while it is stuck) or
runs longer than `max(floor, length × per_media_second)` (600 s; 2.0). The
cancel flag is looked at at least every 100 ms. The program has always ended
before the check returns.

### 3. Judging

One exception comes first. Apple's ALAC encoder (FFmpeg's `alac_at`) can end a
file with an empty packet, which FFmpeg reports as "invalid samples per frame:
0". It is a note, not a failure, only when **all** of this holds: that message
appears once; every other line is one FFmpeg prints because of it; only the
sound was read, decoded, from a file with one sound track, ALAC; and the
position reached is within 250 ms of the stated length. Otherwise the file is
judged as below. (In a video whose picture is read in the same pass it is not
passed over, because the sound's own end cannot then be seen.)

A second exception is for Opus. FFmpeg 8.0 (8.0 to 8.0.2, by its published
source) prints "[opus @ …] Error parsing Opus packet header." at the end of
every Opus track in a Matroska or WebM file, healthy or not. A damaged Opus
packet prints the same line, so the line alone proves nothing. When the file
has Opus sound, the program did not crash, and every line is that one, at most
once for each Opus track, the Opus tracks are decoded again with the step that
prints it turned off:

```
ffmpeg -nostdin -hide_banner -nostats -v error -xerror -progress pipe:1 -protocol_whitelist file -fflags +noparse+nofillin -i file:<path> -map 0:<number>… -sn -dn -f null -
```

This pass always decodes, whatever the sound depth. If it is clean and reports
that it finished, the first pass is treated as clean and a note says what was
done. A fault it reports fails the file (the sound, or the structure when the
sound depth is `off`). If it cannot be run to its end, the result is "could not
check". Any other line beside the first pass's Opus line, or more such lines
than there are Opus tracks, is judged as below.

In this order:

1. A missing decoder ("Decoder … not found", "Unknown decoder", "no decoder
   found"), or "patches welcome" with no "Invalid data" beside it:
   `unsupported`.
2. A message about reaching the file or its drive: `unreadable`.
3. A message about the program or the computer (unknown option, out of memory):
   `tool_failed`.
4. Any other message, **whatever the exit code**: `failed`. FFmpeg 6.1 ends
   with success on many damaged files, so the message is what counts. The part
   comes from the first line's `[name @ 0x…]` prefix: a sound codec means
   sound, a picture codec means picture, anything else structure. The reason is
   the first three lines with the file's path removed.
5. No message, but a failing exit code, a crash, no "finished" report, or no
   position reported: `tool_failed`. A program that gives no reason is not
   evidence against the file. So is exit code 126 or 127 (the program could not
   be run).

Then, **only when sound was read**, the position reached is compared with the
length it should reach: more than `max(1000 ms, 1 %)` short is `failed`, sound:
"the sound stops at 2:31 of 4:05".

- The length to reach is the longest of the lengths of the tracks that were
  read, so a video whose sound ends early is not at fault (for Matroska and
  WebM, see the picture reads below). Where a track states no length (as in
  Matroska), the file's length is used if no track was left out; otherwise
  nothing is compared and a note says so.
- When more than one track was read, a final position that falls short does not
  fail the file by itself: FFmpeg 6.1 and 9 report where the longest track
  ended, 7 and 8 where the shortest did. Each sound track is then read again on
  its own (decoded for `full`, copied for `quick`) and compared with its own
  stated length, never beyond the file's. In these passes the Opus line above is
  passed over (unless the program crashed), and other messages are judged as
  above. A pass that does not report its position and that it finished is "could
  not check". A track that falls short on its own goes on to the check below.
  Where a sound track states no length (usual in Matroska and WebM), the
  furthest position of all these passes, the first one included, is compared
  with the file's stated length.
- If that is short, the file's length may be the picture's: each picture track
  the first pass read is read on its own, copied without decoding, and judged in
  the same way. If any pass then comes near the file's length, the file passes.
  If none does and the picture got further than every sound track by more than
  the same allowance, the result is "could not check" ("the picture's own end
  could not be measured exactly"). Otherwise it goes on to the check below.
- Each extra read (the second Opus decode, and each track read on its own) has
  its own time limit, so a check with extra reads may take several times the
  limit of one.
- Where FFmpeg only **estimates** the length from the bit rate (some MP3 files
  and raw AAC), the estimate can be far too long. Before failing a file, the
  stream list is asked for once more with `-v warning`; if FFmpeg says it is
  estimating, the file is not failed and a note says the length was not
  compared.
- A pass that read only the picture is not compared: the last position FFmpeg
  reports is several pictures short of the end, which for a slow picture is many
  seconds.

An expected length from the app that differs by more than `max(2 s, 2 %)` is a
note only, never a failure.

## Tolerances

| `Limits` field | Default |
|---|---|
| `stall` | 60 s |
| `floor` | 600 s |
| `per_media_second` | 2.0 |
| `shortfall_ms` / `shortfall_share` | 1000 ms / 0.01 |
| `expected_slack_ms` / `expected_slack_share` | 2000 ms / 0.02 |
| `low_priority` | yes |

The 60 s limit on the stream list and on `ffmpeg -version` is fixed.

## What a check cannot see

- A pass shows only that this FFmpeg read the file without complaint. Damage
  that still decodes (a changed sample, a silent stretch) is not found.
- An **Ogg file** (Opus, Vorbis) cut short states its new, shorter length, and
  FFmpeg says nothing. It passes. An expected length adds a note.
- A file whose length is only estimated, cut short at a clean point, passes.
- A **fragmented MP4** cut between two fragments states its new, shorter length,
  as Ogg does, and passes. An expected length adds a note.
- A file that states no length, cut at a clean point, may pass.
- On FFmpeg 6.1 and 9, sound missing from the end of a video is hidden by a
  longer picture when both are read together, unless FFmpeg reports an error.
  In the same way, one of several sound tracks stopping early is hidden by a
  longer one.
- Where sound tracks state no length, one of several sound tracks stopping early
  without an error is hidden by a longer one.
- Where a sound track states no length, a file whose sound ends early without an
  error, and whose picture already ran past it, is "could not check" and not
  failed, when the picture also stops short of the file's stated length. If the
  picture reaches that length, the file passes.
- A healthy Matroska file with one picture every 5 s can still fail, with
  FFmpeg's "non monotonically increasing dts" message (#134).
- A quick check of a picture does not show that it plays.
- Messages differ between FFmpeg versions and builds. A healthy file for which
  some build prints an error is reported as failed. Tested with FFmpeg 9.0.2
  (macOS), 8.0.1 (Ubuntu 26.04, and the gyan.dev "essentials" build on the
  automatic checks' Windows Server machine), 7.1.5 (Debian 13) and 6.1.1
  (Ubuntu 24.04), on files made by FFmpeg itself; FFmpeg 8.1 and real downloads
  have not been tested.

## Tests

`cargo test -p meedya-metadata --features ffmpeg`. The tests in
`tests/ffmpeg_check.rs` make their files with FFmpeg (with libx264, libmp3lame
and libopus). Without FFmpeg they do nothing and say so; with
`MEEDYA_REQUIRE_FFMPEG=1`, as in CI, its absence fails them. CI runs them on
Linux and Windows. The stand-in program tests (misbehaving tools, cancelling)
are shell scripts and run on Unix only, so those paths are not tested on
Windows.

## Licence

MeedyaSuite-core stays MIT. It contains no FFmpeg code, links no FFmpeg library
and ships no FFmpeg program: it runs the one the app supplies, as a separate
program. An app that distributes FFmpeg takes on that build's licence (LGPL or
GPL) itself.

## Layouts in MP4 and MOV: what ordinary players show (measured)

This part is not about the file check above. It records what was measured for
issue #171 (plan step 14 of `docs/plans/issue-140-170-171-plan.md`): a layout
written by this library into the file's own track headers.

**Result: by default, without a video composition, nothing measured showed
the inset** (VLC, the Quick Look thumbnail, AVFoundation): each showed the main
picture alone, at full size. **AVFoundation does draw it** when the app gives
the player item or image generator a video composition built from the asset,
`AVVideoComposition.videoComposition(withPropertiesOf:)`. So a written layout
is not shown unless the program playing it asks for composition, and must not
be described as "plays in" anything on the strength of the file alone.

Measured on 2026-12-31, macOS 27.3.1 (build 26C91), with no window opened.

**Test file** (made from `ffmpeg` 9.1 test patterns and `mkvmerge` 104.0 by
`crates/meedya-sidecar/tests/round_trip.rs`): MP4 with H.264 (no B-pictures)
and FLAC sound, a 320×240 `testsrc` picture and a 160×120 `testsrc2` picture
placed at 120×90 in the top right corner. SHA-256
`8f3d4060eda236a9138d8ea87e167c46cc419c2439426be8c9c5ca476eacd674`. The second
file is the same after MP4 → MKV → MP4, its layout written again from the
record: SHA-256
`074fae8b8325f19d7b42ae38b77db4ab3d1c144fbf688a80d6999778cfd083e5`. A later
`ffmpeg` may make other bytes.

**Seen** at 0.48 to 0.5 seconds:

| What | How it was asked | Written file | Round-tripped file | Picture (written file) |
|---|---|---|---|---|
| VLC 3.0.24 | `-I dummy --vout=dummy`, `scene` filter snapshot | main picture only | main picture only | [inset-vlc.png](measurements/inset-vlc.png) |
| Quick Look thumbnail | `qlmanage -t` | main picture only | main picture only | [inset-quicklook.png](measurements/inset-quicklook.png) |
| AVFoundation player item video output, by default | Swift script; it reported both picture tracks enabled | main picture only | main picture only | [inset-avplayeritem.png](measurements/inset-avplayeritem.png) |
| AVFoundation image generator, by default | Swift script | main picture only | main picture only | |
| AVFoundation player item video output, with a video composition | the same, with `videoComposition(withPropertiesOf:)` | **inset shown**, top right | **inset shown**, top right | [inset-avplayeritem-composition.png](measurements/inset-avplayeritem-composition.png) |
| AVFoundation image generator, with a video composition | the same | **inset shown**, top right | **inset shown**, top right | |

The pictures are frames the programs wrote, not screen captures.

**A time shift this test avoids (known gap).** With AAC sound, which has an
encoder lead-in, `mkvmerge` moves the picture about 23 ms later against the
file's zero, and the MP4 made back from the MKV gets an empty edit at the
start of each video track. `derive_record` must then be told the time changed
and given a corrected document; no helper makes one (#208; the Matroska timing
values are #186). The test's source has no lead-in, and it checks that packet
times are kept to within a millisecond.

**NOT RUN:** QuickTime Player 10.5 and IINA 1.5.2 (both can only be driven by
opening windows on the screen, which was not done; the AVFoundation rows are
**not** a QuickTime Player result). Also not run: any other player, any Windows,
Linux, iOS or TV player, a turned inset, side-by-side layouts, and a MOV file.
The capability table's `execute` column stays `NotMeasured` (#194).
