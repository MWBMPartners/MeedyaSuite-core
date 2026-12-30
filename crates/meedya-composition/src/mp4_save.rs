// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Stores a planned layout in an MP4 or MOV file (issue #171, decision
//! D-066). Feature `mp4-save`.
//!
//! **No file is edited in place** (D-015). The save goes through
//! [`meedya_metadata::save_with_change`], the shared safe save: a temporary
//! copy is changed and checked, and only then takes the file's place. Hard
//! links, permissions, retries and every other saving rule are the safe
//! save's, set by the [`SaveSettings`] given.
//!
//! **The calculation is made inside the save, from the copy.** The bytes of
//! `ftyp` and the one `moov` are read from the copy and given to
//! [`plan_mp4_changes`], so a file that no longer matches the document is
//! refused, never written from stale values.
//!
//! **What must hold before the copy replaces the file:**
//!
//! - every byte to be replaced was what the calculation expected;
//! - the copy has the same length, and the same SHA-256 with the planned
//!   ranges treated as zeros: **every other byte is identical**;
//! - the planned bytes are there;
//! - this crate's reader reads the copy, and finds the planned picture
//!   headers in it;
//! - the safe save's own proof that the media and chunk positions did not
//!   change.
//!
//! Anything else leaves the file as it was. A plan that changes no byte saves
//! nothing ([`Mp4SaveOutcome::Unchanged`]). No player was tested: what an
//! ordinary player shows for the stored layout is not known.

use crate::id::AssetId;
use crate::isobmff::{read_layout, Mp4Layout, MAX_BOXES, MAX_COMPATIBLE_BRANDS};
use crate::model::VideoPresentation;
use crate::mp4_links::translate_layout_with_links;
use crate::mp4_translate::plan_headers;
use crate::mp4_write::{plan_mp4_changes, ByteChange, Mp4WriteError, MAX_MOVIE_BOX_BYTES};
use crate::native::Mp4TrackHeader;
use crate::output_plan::{LayoutAction, OutputPlan};
use meedya_metadata::{save_with_change, PendingRetry, SaveError, SaveFailure, SaveSettings};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::rc::Rc;

/// What [`save_mp4_layout`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mp4SaveOutcome {
    /// The file already holds what the plan says; it was not replaced.
    Unchanged,
    /// The file was replaced by a copy with these bytes changed.
    Saved {
        /// What changed, sorted by position.
        changes: Vec<ByteChange>,
    },
}

impl Mp4SaveOutcome {
    /// A stable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unchanged => "unchanged",
            Self::Saved { .. } => "saved",
        }
    }
}

/// Why nothing was saved. The file is as it was, except where
/// [`SaveError::Incomplete`] says otherwise.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Mp4SaveError {
    /// The layout may not be written to this file.
    #[error("the layout was not written: {0}")]
    Refused(#[from] Mp4WriteError),
    /// The safe save did not replace the file.
    #[error("{0}")]
    NotSaved(Box<SaveFailure>),
}

impl Mp4SaveError {
    /// A stable code. [`Mp4WriteError::code`] says why a refusal happened.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused(_) => "refused",
            Self::NotSaved(_) => "not_saved",
        }
    }
}

/// The boxes the calculation needs, read from a file.
struct Parts {
    ftyp: Vec<u8>,
    moov: Vec<u8>,
    moov_offset: u64,
}

impl Parts {
    /// The crate's reader on these boxes.
    fn layout(&self) -> Result<Mp4Layout, Mp4WriteError> {
        read_layout(&[self.ftyp.as_slice(), &self.moov].concat())
            .map_err(|_| Mp4WriteError::UnreadableFile)
    }
}

/// Why [`read_parts`] failed.
enum PartsError {
    Io(io::Error),
    Refused(Mp4WriteError),
}

impl From<io::Error> for PartsError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<Mp4WriteError> for PartsError {
    fn from(e: Mp4WriteError) -> Self {
        Self::Refused(e)
    }
}

/// Reads `ftyp`, which must come first, and the one `moov`, walking every
/// top-level box. Anything after the last whole box is refused.
fn read_parts(path: &Path) -> Result<Parts, PartsError> {
    use Mp4WriteError as E;
    let mut file = File::open(path)?;
    let end = file.seek(SeekFrom::End(0))?;
    let mut ftyp = None;
    let mut moov = None;
    let mut at = 0u64;
    let mut count = 0usize;
    while at < end {
        count += 1;
        if end - at < 8 || count > MAX_BOXES {
            return Err(E::UnreadableFile.into());
        }
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 8];
        file.read_exact(&mut head)?;
        let (mut size, mut header) = (
            u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]])),
            8u64,
        );
        let kind = [head[4], head[5], head[6], head[7]];
        if at == 0 && kind != *b"ftyp" {
            return Err(E::NoFileTypeBox.into());
        }
        if size == 1 {
            if end - at < 16 {
                return Err(E::UnreadableFile.into());
            }
            let mut long = [0u8; 8];
            file.read_exact(&mut long)?;
            (size, header) = (u64::from_be_bytes(long), 16);
        } else if size == 0 {
            size = end - at;
        }
        if size < header || size > end - at {
            return Err(E::UnreadableFile.into());
        }
        let limit = match &kind {
            b"ftyp" if ftyp.is_some() => return Err(E::NoFileTypeBox.into()),
            b"moov" if moov.is_some() => return Err(E::MovieBoxRepeated.into()),
            b"ftyp" => Some((16 + 8 + 4 * MAX_COMPATIBLE_BRANDS, E::FileTypeBoxTooLarge)),
            b"moov" => Some((MAX_MOVIE_BOX_BYTES, E::MovieBoxTooLarge)),
            _ => None,
        };
        if let Some((max, too_large)) = limit {
            let len = usize::try_from(size)
                .ok()
                .filter(|len| *len <= max)
                .ok_or(too_large)?;
            let mut bytes = vec![0; len];
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut bytes)?;
            if kind == *b"ftyp" {
                ftyp = Some(bytes);
            } else {
                moov = Some((at, bytes));
            }
        }
        at += size;
    }
    let ftyp = ftyp.ok_or(E::NoFileTypeBox)?;
    let (moov_offset, moov) = moov.ok_or(E::NoMovieBox)?;
    Ok(Parts {
        ftyp,
        moov,
        moov_offset,
    })
}

/// The length of the file, and its SHA-256 with the changed ranges taken as
/// zeros. `changes` are sorted and do not overlap.
fn masked_digest(path: &Path, changes: &[ByteChange]) -> io::Result<(u64, [u8; 32])> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut at = 0u64;
    loop {
        let read = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let chunk = &mut buffer[..read];
        let chunk_end = at + read as u64;
        for c in changes {
            let start = c.file_offset.max(at);
            let stop = (c.file_offset + c.new_bytes.len() as u64).min(chunk_end);
            if start < stop {
                chunk[(start - at) as usize..(stop - at) as usize].fill(0);
            }
        }
        hash.update(&*chunk);
        at = chunk_end;
    }
    Ok((at, hash.finalize().into()))
}

/// Whether the file holds `want` at `at`.
fn holds(file: &mut File, at: u64, want: &[u8]) -> io::Result<bool> {
    let mut there = vec![0; want.len()];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut there)?;
    Ok(there == want)
}

/// What the change step did, for the check step and the result.
#[derive(Default)]
struct Work {
    /// The change step ran in some attempt.
    reached: bool,
    nothing_to_change: bool,
    refused: Option<Mp4WriteError>,
    changes: Vec<ByteChange>,
    before: (u64, [u8; 32]),
}

/// Calculates from the copy and writes the planned bytes into it.
fn change_copy(
    copy: &Path,
    doc: &VideoPresentation,
    plan: &OutputPlan,
    work: &mut Work,
) -> Result<(), String> {
    *work = Work {
        reached: true,
        ..Work::default()
    };
    let calculated = read_parts(copy).and_then(|p| {
        plan_mp4_changes(&p.ftyp, &p.moov, p.moov_offset, doc, plan).map_err(PartsError::from)
    });
    let changes = match calculated {
        Ok(changes) => changes,
        Err(PartsError::Io(e)) => return Err(e.to_string()),
        Err(PartsError::Refused(e)) => {
            let reason = e.to_string();
            work.refused = Some(e);
            return Err(reason);
        }
    };
    if changes.is_empty() {
        work.nothing_to_change = true;
        return Err("nothing needs to change".into());
    }
    let io = |e: io::Error| e.to_string();
    work.before = masked_digest(copy, &changes).map_err(io)?;
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(copy)
        .map_err(io)?;
    // Every old byte first, so that nothing is written on a mismatch.
    for c in &changes {
        if !holds(&mut file, c.file_offset, &c.old_bytes).map_err(io)? {
            return Err("the bytes to be replaced are not the ones expected".into());
        }
    }
    for c in &changes {
        file.seek(SeekFrom::Start(c.file_offset)).map_err(io)?;
        file.write_all(&c.new_bytes).map_err(io)?;
    }
    work.changes = changes;
    Ok(())
}

/// The whole proof about the changed copy.
fn check_copy(
    copy: &Path,
    doc: &VideoPresentation,
    plan: &OutputPlan,
    work: &Work,
) -> Result<(), String> {
    let io = |e: io::Error| e.to_string();
    if masked_digest(copy, &work.changes).map_err(io)? != work.before {
        return Err("bytes outside the planned ones changed".into());
    }
    let mut file = File::open(copy).map_err(io)?;
    for c in &work.changes {
        if !holds(&mut file, c.file_offset, &c.new_bytes).map_err(io)? {
            return Err("a planned byte was not written".into());
        }
    }
    let parts = read_parts(copy).map_err(|e| match e {
        PartsError::Io(e) => e.to_string(),
        PartsError::Refused(e) => e.to_string(),
    })?;
    let layout = parts.layout().map_err(|e| e.to_string())?;
    check_layout(&layout, doc, plan, &work.changes)
}

/// The crate's reader, which did not take part in the calculation of the
/// positions, must find the planned picture headers.
fn check_layout(
    layout: &Mp4Layout,
    doc: &VideoPresentation,
    plan: &OutputPlan,
    changes: &[ByteChange],
) -> Result<(), String> {
    let [asset] = doc.assets.as_slice() else {
        return Err("the document is not about one file".into());
    };
    let asset = AssetId::clone(&asset.id);
    let read = translate_layout_with_links(asset, layout)
        .map_err(|e| format!("the new file's layout cannot be read: {e}"))?;
    let tracks = &read.timed.translation.presentation.tracks;
    // When no picture byte changed, the pictures are as they were.
    let changed_picture = changes
        .iter()
        .any(|c| tracks.iter().any(|t| t.id == c.track));
    if !changed_picture {
        return Ok(());
    }
    let planned = match &plan.layout {
        LayoutAction::Write(c) => Some(plan_headers(doc, c).map_err(|e| e.to_string())?.headers),
        _ => None,
    };
    for t in tracks {
        let header: &Mp4TrackHeader = t
            .mp4_header
            .as_ref()
            .ok_or("a picture has no header when read back")?;
        let off = plan.not_automatic.contains(&t.id);
        let (place_ok, on) = match &planned {
            Some(headers) => match headers.iter().find(|h| h.track == t.id) {
                Some(h) => (
                    header.matrix == h.matrix
                        && header.layer == h.layer
                        && (header.width, header.height) == (h.width, h.height),
                    !off,
                ),
                // A picture the layout does not show is only switched off.
                None => (true, false),
            },
            None => (
                header.matrix == Mp4TrackHeader::IDENTITY_MATRIX && header.layer == 0,
                !off,
            ),
        };
        if !place_ok || header.is_enabled() != on {
            return Err(format!(
                "reading the new file back does not give the planned layout ({})",
                t.id
            ));
        }
    }
    Ok(())
}

/// Stores what `plan` says in the MP4 or MOV file at `path`, through the safe
/// save.
///
/// `doc` is the document read from this file (with
/// [`translate_layout_with_links`](crate::mp4_links::translate_layout_with_links),
/// then edited) and `plan` was made from it for the same container.
/// `settings` and `previous` are the safe save's: see
/// [`meedya_metadata::save_with_change`].
///
/// To find out that nothing needs to change, the temporary copy has to be
/// made, so a file that cannot be copied (read-only, no space) is reported as
/// not saved even then.
///
/// # Errors
///
/// [`Mp4SaveError::Refused`] when the layout may not be written to this file,
/// [`Mp4SaveError::NotSaved`] when the safe save did not replace it. In both
/// cases the file is as it was (see [`SaveError::Incomplete`] for the one
/// exception, a hard-linked file).
pub fn save_mp4_layout(
    path: &Path,
    doc: &VideoPresentation,
    plan: &OutputPlan,
    settings: &SaveSettings<'_>,
    previous: Option<&PendingRetry>,
) -> Result<Mp4SaveOutcome, Mp4SaveError> {
    // Known without looking at the file.
    if !plan.can_proceed() {
        return Err(Mp4WriteError::PlanBlocked.into());
    }
    let work = Rc::new(RefCell::new(Work::default()));
    // The safe save takes a check that borrows nothing, so it gets its own
    // copies.
    let confirm = {
        let (work, doc, plan) = (Rc::clone(&work), doc.clone(), plan.clone());
        move |copy: &Path| check_copy(copy, &doc, &plan, &work.borrow())
    };
    let result = save_with_change(
        path,
        settings,
        previous,
        &mut |copy| change_copy(copy, doc, plan, &mut work.borrow_mut()),
        Some(&confirm),
    );
    let work = work.take();
    match result {
        Ok(()) => Ok(Mp4SaveOutcome::Saved {
            changes: work.changes,
        }),
        Err(failure) => {
            if let Some(SaveError::Write { .. }) = failure.error() {
                if work.nothing_to_change {
                    return Ok(Mp4SaveOutcome::Unchanged);
                }
                if let Some(refused) = work.refused {
                    return Err(refused.into());
                }
            }
            // The safe save refuses a file it cannot verify before this
            // module sees it; say which rule of ours it breaks, if one. The
            // save has already opened the file, so reading it again cannot
            // fetch a file that is only online.
            if !work.reached && matches!(failure.error(), Some(SaveError::NotConfirmed { .. })) {
                if let Err(PartsError::Refused(refused)) = read_parts(path) {
                    return Err(refused.into());
                }
            }
            Err(Mp4SaveError::NotSaved(Box::new(failure)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::Target;
    use crate::id::TrackId;
    use crate::model::{Fit, Rect, View, ViewSource};
    use crate::output_plan::{plan_output, LossCode, LossPolicy, OutputOptions};
    use crate::rational::Rational;
    use crate::source_facts::SourceFacts;

    fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let mut b = ((content.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(kind);
        b.extend_from_slice(content);
        b
    }

    fn refusal(bytes: &[u8]) -> &'static str {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.mp4");
        std::fs::write(&path, bytes).unwrap();
        match read_parts(&path) {
            Ok(_) => "ok",
            Err(PartsError::Refused(e)) => e.code(),
            Err(PartsError::Io(e)) => panic!("{e}"),
        }
    }

    #[test]
    fn only_one_whole_ftyp_and_moov_are_read() {
        let ftyp = boxed(b"ftyp", b"isom\0\0\0\0");
        let moov = boxed(b"moov", &[]);
        let mdat = boxed(b"mdat", b"abcd");
        let good = [ftyp.clone(), moov.clone(), mdat.clone()].concat();
        assert_eq!(refusal(&good), "ok");
        let with = |extra: &[u8]| [good.as_slice(), extra].concat();
        assert_eq!(refusal(&with(&moov)), "movie_box_repeated");
        assert_eq!(refusal(&with(&ftyp)), "no_file_type_box");
        assert_eq!(refusal(&with(b"junk")), "unreadable_file");
        assert_eq!(
            refusal(&with(&[0, 0, 0, 99, b'f', b'r', b'e', b'e'])),
            "unreadable_file"
        );
        assert_eq!(
            refusal(&[mdat.clone(), ftyp.clone(), moov].concat()),
            "no_file_type_box"
        );
        assert_eq!(refusal(&[ftyp.clone(), mdat].concat()), "no_movie_box");
        let long = boxed(b"ftyp", &vec![0; 8 + 4 * MAX_COMPATIBLE_BRANDS + 9]);
        assert_eq!(refusal(&long), "file_type_box_too_large");
    }

    #[test]
    fn the_masked_digest_sees_every_byte_outside_the_planned_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x");
        // Longer than one read buffer, with a range across the join.
        let mut bytes = vec![7u8; (1 << 16) + 100];
        std::fs::write(&path, &bytes).unwrap();
        let change = ByteChange {
            file_offset: (1 << 16) - 2,
            old_bytes: vec![7; 4],
            new_bytes: vec![1; 4],
            field: crate::mp4_write::HeaderField::Layer,
            track: TrackId::new("track-1").unwrap(),
        };
        let changes = [change];
        let before = masked_digest(&path, &changes).unwrap();
        bytes[(1 << 16) - 2..(1 << 16) + 2].fill(1);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(masked_digest(&path, &changes).unwrap(), before);
        for at in [0, (1 << 16) - 3, (1 << 16) + 2, bytes.len() - 1] {
            bytes[at] ^= 1;
            std::fs::write(&path, &bytes).unwrap();
            assert_ne!(masked_digest(&path, &changes).unwrap(), before, "{at}");
            bytes[at] ^= 1;
        }
        bytes.push(0);
        std::fs::write(&path, &bytes).unwrap();
        assert_ne!(masked_digest(&path, &changes).unwrap(), before);
    }

    /// The check of the copy refuses each way the copy could be wrong.
    #[test]
    fn a_wrong_copy_is_refused_by_the_check() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=s=320x240:d=1"])
            .args(["-f", "lavfi", "-i", "testsrc2=s=160x120:d=1"])
            .args(["-map", "0", "-map", "1", "-c:v", "mpeg4"])
            .arg(&path)
            .status();
        if !made.is_ok_and(|s| s.success()) {
            eprintln!("SKIPPED: ffmpeg is not available");
            return;
        }
        let bytes = std::fs::read(&path).unwrap();
        let layout = read_layout(&bytes).unwrap();
        let asset = AssetId::new("file").unwrap();
        let linked = translate_layout_with_links(asset, &layout).unwrap();
        let facts = SourceFacts::from_mp4(&linked, &layout);
        let mut doc = linked.timed.translation.presentation.clone();
        let r = Rational::from_integer;
        let mut view = View::new(
            ViewSource::Track(TrackId::new("track-2").unwrap()),
            Rect::new(r(0), r(0), r(160), r(120)),
        );
        view.fit = Fit::Stretch;
        doc.compositions[0].views.push(view);
        let allowed = LossCode::ALL
            .into_iter()
            .filter(|c| c.can_be_allowed() && !c.is_request_only())
            .collect();
        let options = OutputOptions {
            loss_policy: LossPolicy::Allow(allowed),
            ..OutputOptions::default()
        };
        let target = Target::new(facts.container.clone());
        let plan = plan_output(&doc, &facts, &target, &options).unwrap();

        let mut work = Work::default();
        change_copy(&path, &doc, &plan, &mut work).unwrap();
        check_copy(&path, &doc, &plan, &work).unwrap();
        let good = std::fs::read(&path).unwrap();

        // A byte of the media.
        let mut bad = good.clone();
        let mdat = bad.windows(4).position(|w| w == b"mdat").unwrap();
        bad[mdat + 20] ^= 1;
        std::fs::write(&path, &bad).unwrap();
        let why = check_copy(&path, &doc, &plan, &work).unwrap_err();
        assert!(why.contains("outside"), "{why}");

        // A planned byte put back.
        let mut bad = good.clone();
        let c = &work.changes[0];
        let at = c.file_offset as usize;
        bad[at..at + c.old_bytes.len()].copy_from_slice(&c.old_bytes);
        std::fs::write(&path, &bad).unwrap();
        let why = check_copy(&path, &doc, &plan, &work).unwrap_err();
        assert!(why.contains("not written"), "{why}");

        // Right bytes, but not the layout that was asked for.
        std::fs::write(&path, &good).unwrap();
        let mut other = doc.clone();
        other.compositions[0].views[1].rect = Rect::new(r(8), r(8), r(160), r(120));
        let why = check_copy(&path, &other, &plan, &work).unwrap_err();
        assert!(why.contains("planned layout"), "{why}");
    }
}
