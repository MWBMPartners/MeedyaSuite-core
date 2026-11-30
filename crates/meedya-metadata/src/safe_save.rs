// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Safe saving: a file is never changed in place.
//
// 1. Copy it to a temporary file beside it.
// 2. Change the copy.
// 3. Read the copy back and confirm the result.
// 4. Flush it to disk and swap it in with one rename.
//
// A failure, a panic or a crash at any point before the rename leaves the
// original exactly as it was. The copy is removed on every failure the
// process survives; a killed process can leave a `.meedya-save-*.tmp` file
// behind, which is safe to delete.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use thiserror::Error;

/// Why a file was not saved. In every case the original is unchanged.
#[derive(Debug, Error)]
pub enum SaveError {
    #[error(
        "not enough disk space to save {path} safely (a full temporary copy is \
         needed beside it); the file was left unchanged"
    )]
    NotEnoughSpace { path: PathBuf },
    #[error("{path} is read-only; the file was left unchanged")]
    ReadOnly { path: PathBuf },
    #[error("could not {step} while saving {path}; the file was left unchanged: {source}")]
    Io {
        path: PathBuf,
        step: &'static str,
        source: io::Error,
    },
    #[error("could not write the tags of {path}; the file was left unchanged: {reason}")]
    Write { path: PathBuf, reason: String },
    #[error(
        "the saved copy of {path} did not read back as expected, so it was thrown \
         away; the file was left unchanged: {reason}"
    )]
    NotConfirmed { path: PathBuf, reason: String },
}

/// What went wrong while changing or checking the temporary copy.
#[derive(Debug)]
pub(crate) enum StepError {
    Io(io::Error),
    Other(String),
}

impl From<mp4ameta::Error> for StepError {
    fn from(error: mp4ameta::Error) -> Self {
        let text = error.to_string();
        match error.kind {
            mp4ameta::ErrorKind::Io(io) => Self::Io(io),
            _ => Self::Other(text),
        }
    }
}

impl From<io::Error> for StepError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn is_out_of_space(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

fn io_error(path: &Path, step: &'static str, source: io::Error) -> SaveError {
    if is_out_of_space(&source) {
        SaveError::NotEnoughSpace { path: path.into() }
    } else {
        SaveError::Io {
            path: path.into(),
            step,
            source,
        }
    }
}

/// Replace `path` with a changed copy of itself.
///
/// `change` edits the temporary copy; `confirm` is given the original and the
/// finished copy and must approve it before the swap.
///
/// A symbolic link is followed, so the file it points to is replaced and the
/// link stays. Permissions are kept. The modification time becomes now,
/// because the file did change. Other names hard-linked to the file keep the
/// old content.
pub(crate) fn replace_file(
    path: &Path,
    change: impl FnOnce(&Path) -> Result<(), StepError>,
    confirm: impl FnOnce(&Path, &Path) -> Result<(), StepError>,
) -> Result<(), SaveError> {
    replace_file_using(path, |from, to| std::fs::copy(from, to), change, confirm)
}

fn replace_file_using(
    path: &Path,
    copy: impl FnOnce(&Path, &Path) -> io::Result<u64>,
    change: impl FnOnce(&Path) -> Result<(), StepError>,
    confirm: impl FnOnce(&Path, &Path) -> Result<(), StepError>,
) -> Result<(), SaveError> {
    let original = std::fs::canonicalize(path).map_err(|e| io_error(path, "find the file", e))?;
    let permissions = std::fs::metadata(&original)
        .map_err(|e| io_error(path, "read the file details", e))?
        .permissions();
    // A rename would silently replace a read-only file.
    if permissions.readonly() {
        return Err(SaveError::ReadOnly { path: path.into() });
    }
    let folder = original.parent().unwrap_or_else(|| Path::new("."));

    // Removed when dropped, so on every early return and on a panic.
    let temp = tempfile::Builder::new()
        .prefix(".meedya-save-")
        .suffix(".tmp")
        .tempfile_in(folder)
        .map_err(|e| io_error(path, "create a temporary copy", e))?
        .into_temp_path();

    copy(&original, &temp).map_err(|e| io_error(path, "copy the file", e))?;

    change(&temp).map_err(|e| match e {
        StepError::Io(e) => io_error(path, "write the temporary copy", e),
        StepError::Other(reason) => SaveError::Write {
            path: path.into(),
            reason,
        },
    })?;

    confirm(&original, &temp).map_err(|e| SaveError::NotConfirmed {
        path: path.into(),
        reason: match e {
            StepError::Io(e) => e.to_string(),
            StepError::Other(reason) => reason,
        },
    })?;

    std::fs::set_permissions(&temp, permissions)
        .map_err(|e| io_error(path, "keep the permissions", e))?;
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(&temp)
        .and_then(|f| f.sync_all())
        .map_err(|e| io_error(path, "flush the temporary copy to disk", e))?;

    temp.persist(&original)
        .map_err(|e| io_error(path, "swap the new file in", e.error))?;

    // Make the rename itself durable where the system allows it. The file is
    // already saved, so a failure here is not reported as a failed save.
    #[cfg(unix)]
    if let Err(e) = File::open(folder).and_then(|f| f.sync_all()) {
        log::debug!("Could not flush folder {}: {e}", folder.display());
    }
    Ok(())
}

/// Confirm that the media data (`mdat`) of two MP4 files is identical.
pub(crate) fn same_media_data(a: &Path, b: &Path) -> Result<(), StepError> {
    let mut first = File::open(a)?;
    let mut second = File::open(b)?;
    let left = media_boxes(&mut first)?;
    let right = media_boxes(&mut second)?;
    let differs = || StepError::Other("the audio or video data changed".into());
    if left.is_empty() || left.len() != right.len() {
        return Err(differs());
    }
    let mut x = vec![0; 64 * 1024];
    let mut y = vec![0; 64 * 1024];
    for ((start_a, len_a), (start_b, len_b)) in left.into_iter().zip(right) {
        if len_a != len_b {
            return Err(differs());
        }
        first.seek(SeekFrom::Start(start_a))?;
        second.seek(SeekFrom::Start(start_b))?;
        let mut remaining = len_a;
        while remaining > 0 {
            let n = remaining.min(x.len() as u64) as usize;
            first.read_exact(&mut x[..n])?;
            second.read_exact(&mut y[..n])?;
            if x[..n] != y[..n] {
                return Err(differs());
            }
            remaining -= n as u64;
        }
    }
    Ok(())
}

/// `(offset, length)` of the content of every top-level `mdat` box.
fn media_boxes(file: &mut File) -> Result<Vec<(u64, u64)>, StepError> {
    let end = file.seek(SeekFrom::End(0))?;
    let mut at = 0;
    let mut found = Vec::new();
    while at + 8 <= end {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0; 8];
        file.read_exact(&mut head)?;
        let mut size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        let mut header = 8;
        if size == 1 {
            let mut long = [0; 8];
            file.read_exact(&mut long)?;
            size = u64::from_be_bytes(long);
            header = 16;
        } else if size == 0 {
            size = end - at;
        }
        if size < header || size > end - at {
            return Err(StepError::Other("the file structure is damaged".into()));
        }
        if &head[4..] == b"mdat" {
            found.push((at + header, size - header));
        }
        at += size;
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &[u8] = b"the original content";

    struct Folder {
        dir: tempfile::TempDir,
        file: PathBuf,
    }

    impl Folder {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("track.m4a");
            std::fs::write(&file, ORIGINAL).unwrap();
            Self { dir, file }
        }

        /// The original is intact and nothing else is in the folder.
        fn assert_untouched(&self) {
            assert_eq!(std::fs::read(&self.file).unwrap(), ORIGINAL);
            assert_eq!(std::fs::read_dir(self.dir.path()).unwrap().count(), 1);
        }
    }

    fn scribble(temp: &Path) -> Result<(), StepError> {
        std::fs::write(temp, b"half writ")?;
        Ok(())
    }

    fn approve(_: &Path, _: &Path) -> Result<(), StepError> {
        Ok(())
    }

    #[test]
    fn success_swaps_the_new_content_in() {
        let f = Folder::new();
        replace_file(&f.file, scribble, approve).unwrap();
        assert_eq!(std::fs::read(&f.file).unwrap(), b"half writ");
        assert_eq!(std::fs::read_dir(f.dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn the_original_is_whole_at_every_moment_before_the_swap() {
        let f = Folder::new();
        replace_file(
            &f.file,
            |temp| {
                assert_eq!(std::fs::read(temp)?, ORIGINAL);
                scribble(temp)?;
                assert_eq!(std::fs::read(&f.file)?, ORIGINAL);
                Ok(())
            },
            |original, _| {
                assert_eq!(std::fs::read(original)?, ORIGINAL);
                Ok(())
            },
        )
        .unwrap();
    }

    #[test]
    fn a_failed_write_leaves_the_original() {
        let f = Folder::new();
        let error = replace_file(
            &f.file,
            |temp| {
                scribble(temp)?;
                Err(StepError::Other("interrupted".into()))
            },
            approve,
        )
        .unwrap_err();
        assert!(matches!(error, SaveError::Write { .. }));
        f.assert_untouched();
    }

    #[test]
    fn a_panic_during_the_write_leaves_the_original() {
        let f = Folder::new();
        let result = std::panic::catch_unwind(|| {
            replace_file(
                &f.file,
                |temp| {
                    scribble(temp)?;
                    panic!("crash");
                },
                approve,
            )
        });
        assert!(result.is_err());
        f.assert_untouched();
    }

    #[test]
    fn a_failed_read_back_leaves_the_original() {
        let f = Folder::new();
        let error = replace_file(&f.file, scribble, |_, _| {
            Err(StepError::Other("wrong tags".into()))
        })
        .unwrap_err();
        assert!(matches!(error, SaveError::NotConfirmed { .. }));
        assert!(error.to_string().contains("left unchanged"));
        f.assert_untouched();
    }

    #[test]
    fn a_full_disk_is_named_and_leaves_the_original() {
        let full = || io::Error::from(io::ErrorKind::StorageFull);
        let f = Folder::new();
        let copying = replace_file_using(
            &f.file,
            |_, to| {
                std::fs::write(to, b"the ori")?;
                Err(full())
            },
            scribble,
            approve,
        )
        .unwrap_err();
        let writing = replace_file(&f.file, |_| Err(StepError::Io(full())), approve).unwrap_err();
        for error in [copying, writing] {
            assert!(matches!(error, SaveError::NotEnoughSpace { .. }), "{error}");
            assert!(error.to_string().contains("not enough disk space"));
        }
        f.assert_untouched();
    }

    #[cfg(unix)]
    #[test]
    fn the_operating_systems_full_disk_code_is_recognised() {
        // 28 is ENOSPC on Linux and macOS.
        assert!(is_out_of_space(&io::Error::from_raw_os_error(28)));
    }

    #[test]
    fn changed_media_data_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let p = dir.path().join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };
        let a = file("a", b"\0\0\0\x0cmdatAAAA");
        let b = file("b", b"\0\0\0\x08free\0\0\0\x0cmdatAAAA");
        let c = file("c", b"\0\0\0\x0cmdatAAAB");
        let d = file("d", b"\0\0\0\x08free");
        assert!(same_media_data(&a, &b).is_ok());
        assert!(same_media_data(&a, &c).is_err());
        assert!(same_media_data(&a, &d).is_err());
    }
}
