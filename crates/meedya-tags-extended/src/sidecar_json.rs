// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// The old `.meedya.json` companion file — read only.
//
// It is read so that what it holds can be carried into the `.meedyameta`
// sidecar (`meedya-sidecar`, feature `extended-tags`; decision D-062,
// MeedyaMuxer D-260). Nothing here writes, renames or deletes it.

use std::io::Read;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use meedya_metadata::companion::{read_companion, CompanionError};
use serde::{Deserialize, Serialize};

use crate::model::ExtendedTags;

/// The newest version of the old format this code understands.
pub const SCHEMA_VERSION: u32 = 1;

/// Sidecar suffix appended to media filenames: `track.flac` → `track.flac.meedya.json`.
pub const SIDECAR_SUFFIX: &str = ".meedya.json";

/// The largest old file that is read.
pub const MAX_SIDECAR_BYTES: u64 = 1024 * 1024;

/// The content of an old sidecar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeedyaSidecar {
    /// Schema version.
    pub version: u32,
    /// Tool that wrote this sidecar (e.g. `"meedya-manager 0.5.0"`).
    pub generated_by: String,
    /// UTC timestamp the sidecar was generated.
    pub generated_at: DateTime<Utc>,
    /// The full ExtendedTags payload.
    pub extended_tags: ExtendedTags,
}

/// An old sidecar that was read, with what identifies the file it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct OldFile {
    /// What it holds.
    pub sidecar: MeedyaSidecar,
    /// Its file name, without any folder.
    pub file_name: String,
    /// The SHA-256 of its content.
    pub sha256: [u8; 32],
}

/// What [`read_sidecar`] found. In no case is the file changed.
#[derive(Debug, Clone, PartialEq)]
pub enum OldSidecar {
    /// Read and understood.
    Old(Box<OldFile>),
    /// Written by a newer version of the format.
    Newer {
        /// Its version.
        version: u64,
    },
    /// Not readable: damaged, too large, a link, or refused by the disk.
    Unreadable(String),
}

/// Compute the sidecar path for `media`: `track.flac` → `track.flac.meedya.json`.
pub fn sidecar_path_for(media: &Path) -> PathBuf {
    let mut s = media.as_os_str().to_owned();
    s.push(SIDECAR_SUFFIX);
    PathBuf::from(s)
}

/// Reads the old sidecar of `media`. `None`: there is none.
///
/// A link at the name is never followed, and nothing over
/// [`MAX_SIDECAR_BYTES`] is read.
pub fn read_sidecar(media: &Path) -> Option<OldSidecar> {
    let path = sidecar_path_for(media);
    let mut file = match read_companion(&path, MAX_SIDECAR_BYTES) {
        Ok(Some(file)) => file,
        Ok(None) => return None,
        Err(e) => return Some(unreadable(&e)),
    };
    let sha256 = file.sha256();
    let mut bytes = Vec::new();
    if let Err(e) = file.read_to_end(&mut bytes) {
        return Some(OldSidecar::Unreadable(e.to_string()));
    }
    // The version is looked at first: a newer file may not fit the old shape.
    let value: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(e) => return Some(OldSidecar::Unreadable(format!("not JSON: {e}"))),
    };
    if let Some(version) = value.get("version").and_then(serde_json::Value::as_u64) {
        if version > u64::from(SCHEMA_VERSION) {
            return Some(OldSidecar::Newer { version });
        }
    }
    // From the bytes, not the value: a repeated member is refused this way.
    Some(match serde_json::from_slice(&bytes) {
        Ok(sidecar) => OldSidecar::Old(Box::new(OldFile {
            sidecar,
            file_name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            sha256,
        })),
        Err(e) => OldSidecar::Unreadable(format!("not an old sidecar: {e}")),
    })
}

fn unreadable(error: &CompanionError) -> OldSidecar {
    // Not the error's own text: it says "nothing was changed" about writing.
    OldSidecar::Unreadable(match error {
        CompanionError::TooLarge { .. } => format!("larger than {MAX_SIDECAR_BYTES} bytes"),
        CompanionError::NotRegularFile { .. } => "not an ordinary file".to_owned(),
        other => other.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(version: u32) -> String {
        format!(
            r#"{{"version":{version},"generated_by":"t","generated_at":"2026-01-01T00:00:00Z","extended_tags":{}}}"#,
            serde_json::to_string(&ExtendedTags {
                bpm: Some(128.5),
                comment: Some("Δοκιμή 🎵".to_owned()),
                ..ExtendedTags::default()
            })
            .unwrap()
        )
    }

    fn read_holding(content: &[u8]) -> OldSidecar {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("track.flac");
        let path = sidecar_path_for(&media);
        std::fs::write(&path, content).unwrap();
        let found = read_sidecar(&media).expect("something is there");
        assert_eq!(std::fs::read(&path).unwrap(), content, "left as it was");
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
        found
    }

    #[test]
    fn sidecar_path_appends_suffix() {
        let p = sidecar_path_for(Path::new("/music/track.flac"));
        assert_eq!(p, Path::new("/music/track.flac.meedya.json"));
    }

    #[test]
    fn sidecar_path_works_for_mp3() {
        let p = sidecar_path_for(Path::new("song.mp3"));
        assert_eq!(p, Path::new("song.mp3.meedya.json"));
    }

    #[test]
    fn an_old_file_is_read_with_its_name_and_digest() {
        let OldSidecar::Old(old) = read_holding(text(1).as_bytes()) else {
            panic!("not read");
        };
        assert_eq!(old.file_name, "track.flac.meedya.json");
        assert_eq!(old.sidecar.extended_tags.bpm, Some(128.5));
        assert_eq!(
            old.sidecar.extended_tags.comment.as_deref(),
            Some("Δοκιμή 🎵")
        );
        use sha2::Digest;
        assert_eq!(old.sha256[..], sha2::Sha256::digest(text(1))[..]);
    }

    #[test]
    fn a_missing_file_is_none() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(read_sidecar(&tmp.path().join("nope.flac")), None);
    }

    #[test]
    fn a_newer_version_is_named_and_left() {
        assert_eq!(
            read_holding(text(2).as_bytes()),
            OldSidecar::Newer { version: 2 }
        );
        // Even one that no longer has the old shape.
        assert_eq!(
            read_holding(br#"{"version":999}"#),
            OldSidecar::Newer { version: 999 }
        );
    }

    #[test]
    fn a_damaged_or_large_file_is_unreadable_and_left() {
        for content in [
            b"not json".to_vec(),
            b"{}".to_vec(),
            text(1).as_bytes()[..40].to_vec(),
            vec![b' '; 2 * 1024 * 1024],
        ] {
            assert!(matches!(read_holding(&content), OldSidecar::Unreadable(_)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let media = tmp.path().join("track.flac");
        let target = tmp.path().join("target");
        std::fs::write(&target, text(1)).unwrap();
        std::os::unix::fs::symlink(&target, sidecar_path_for(&media)).unwrap();
        assert!(matches!(
            read_sidecar(&media),
            Some(OldSidecar::Unreadable(_))
        ));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), text(1));
    }
}
