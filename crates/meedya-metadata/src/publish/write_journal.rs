// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Records for writes that take several steps (SAFE-FILE-WRITING A10, K5, L2,
// L3, K7).
//
// A new file is published, a name reserved, an original held: each has a time
// between its steps in which a crash can leave things half done. Before each
// step the library stores a record, through the app's own record store, so
// that the start-up recovery step can finish or undo the work and never has
// to guess. This has the same shape as `LinkJournal` (the record store for
// saves of files with several names), so an app can keep both in one folder.
//
// A record this library cannot read (a kind or version from a newer version)
// is never dropped: it is read as `WriteRecord::Unknown`, kept as it is, and
// written back as it was.

use std::io;
use std::path::{Path, PathBuf};

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The version of the record layout this library writes.
const VERSION: u64 = 1;

/// Where an app keeps the records of multi-step writes in progress.
///
/// `save` must be durable when it returns (written under a temporary name,
/// flushed, renamed, folder flushed) and replaces a record with the same id.
/// `records` must return every record stored, including ones this library
/// cannot read (see [`WriteRecord::Unknown`]).
pub trait WriteJournal {
    fn save(&self, record: &WriteRecord) -> io::Result<()>;
    fn remove(&self, id: &str) -> io::Result<()>;
    fn records(&self) -> io::Result<Vec<WriteRecord>>;
}

/// A file's volume and file number: what tells one file from another with the
/// same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileIdentity {
    pub volume: u64,
    pub file: u64,
}

impl From<(u64, u64)> for FileIdentity {
    fn from((volume, file): (u64, u64)) -> Self {
        Self { volume, file }
    }
}

/// A finished new file about to be given its final name (rule B4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PublishRecord {
    pub id: String,
    /// The finished file, under its temporary name.
    pub temp: PathBuf,
    /// The name it is to be given.
    pub final_name: PathBuf,
    /// Which file the temporary is, so that a finished publish is told from a
    /// name somebody else took.
    pub identity: FileIdentity,
}

/// A name being reserved with an empty placeholder (rule L3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ReserveRecord {
    pub id: String,
    /// The finished file, under its temporary name.
    pub temp: PathBuf,
    /// The name being reserved.
    pub final_name: PathBuf,
    /// Which file the finished one is, so that a finished publish is told from
    /// a name somebody else took.
    pub finished: FileIdentity,
    /// The placeholder's identity. `None`: only the intention is recorded, so
    /// whatever stands at `final_name` cannot be shown to be ours and is never
    /// removed automatically.
    pub placeholder: Option<FileIdentity>,
}

/// How an original is being kept (rules K3, K5, K6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum HoldMethod {
    /// A hard link in the hold folder.
    Link,
    /// The original is renamed into the hold folder.
    Rename,
    /// The original is copied to the hold folder on another drive.
    Copy,
}

/// An original being replaced and kept (rule K).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HoldRecord {
    pub id: String,
    /// The original, at the final name.
    pub original: PathBuf,
    /// Its name in the hold folder.
    pub hold_name: PathBuf,
    pub method: HoldMethod,
    /// The new file, under its temporary name.
    pub new_temp: PathBuf,
    pub final_name: PathBuf,
}

/// A replaced original, held, whose replacement has completed (rule K7): the
/// holding period starts at `completed_at`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HeldRecord {
    pub id: String,
    pub hold_name: PathBuf,
    /// Where it was before.
    pub original_name: PathBuf,
    /// Seconds since 1 January 1970, when the replacement completed.
    pub completed_at: i64,
    /// The new file at the final name.
    pub new_identity: FileIdentity,
    /// A content fingerprint of the new file, to check it is still there.
    pub new_fingerprint: String,
    /// The volume the hold folder is on.
    pub drive: u64,
}

/// One stored record.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum WriteRecord {
    Publish(PublishRecord),
    Reserve(ReserveRecord),
    Hold(HoldRecord),
    Held(HeldRecord),
    /// A record of a kind or version this library does not know. Kept as it is.
    Unknown {
        id: String,
        raw: serde_json::Value,
    },
}

impl WriteRecord {
    pub fn id(&self) -> &str {
        match self {
            Self::Publish(r) => &r.id,
            Self::Reserve(r) => &r.id,
            Self::Hold(r) => &r.id,
            Self::Held(r) => &r.id,
            Self::Unknown { id, .. } => id,
        }
    }

    /// The names this record asks never to be touched, for the app to show.
    pub fn paths(&self) -> Vec<&Path> {
        match self {
            Self::Publish(r) => vec![&r.temp, &r.final_name],
            Self::Reserve(r) => vec![&r.temp, &r.final_name],
            Self::Hold(r) => vec![&r.original, &r.hold_name, &r.new_temp, &r.final_name],
            Self::Held(r) => vec![&r.hold_name, &r.original_name],
            Self::Unknown { .. } => Vec::new(),
        }
    }
}

/// The kinds written, with the layout version beside them.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Known {
    Publish(PublishRecord),
    Reserve(ReserveRecord),
    Hold(HoldRecord),
    Held(HeldRecord),
}

impl Serialize for WriteRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let known = match self {
            Self::Publish(r) => Known::Publish(r.clone()),
            Self::Reserve(r) => Known::Reserve(r.clone()),
            Self::Hold(r) => Known::Hold(r.clone()),
            Self::Held(r) => Known::Held(r.clone()),
            // Written back exactly as it was read.
            Self::Unknown { raw, .. } => return raw.serialize(serializer),
        };
        let mut value = serde_json::to_value(known).map_err(serde::ser::Error::custom)?;
        if let Some(map) = value.as_object_mut() {
            map.insert("version".into(), VERSION.into());
        }
        value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for WriteRecord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = serde_json::Value::deserialize(deserializer)?;
        let id = raw
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or_else(|| D::Error::custom("a write record has no id"))?;
        let ours = raw.get("version").and_then(|v| v.as_u64()) == Some(VERSION);
        if ours {
            // Only a kind or layout we do not know is kept as `Unknown`; the
            // kinds this version knows are read exactly, or not at all.
            if let Ok(known) = serde_json::from_value::<Known>(raw.clone()) {
                return Ok(match known {
                    Known::Publish(r) => Self::Publish(r),
                    Known::Reserve(r) => Self::Reserve(r),
                    Known::Hold(r) => Self::Hold(r),
                    Known::Held(r) => Self::Held(r),
                });
            }
        }
        Ok(Self::Unknown { id, raw })
    }
}

/// A new unique id for a record, as text.
pub(crate) fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "{now:x}-{:x}-{:x}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg(test)]
pub(crate) use memory::{FailingJournal, MemoryJournal};

#[cfg(test)]
mod memory {
    use super::*;
    use std::sync::Mutex;

    /// An in-memory record store for tests. Records go through their stored
    /// text, as an app's store would put them.
    #[derive(Default)]
    pub(crate) struct MemoryJournal(Mutex<Vec<(String, String)>>);

    impl MemoryJournal {
        /// Store text as it is, as a newer version of the library might have.
        pub(crate) fn save_raw(&self, id: &str, text: &str) {
            self.0
                .lock()
                .unwrap()
                .push((id.to_owned(), text.to_owned()));
        }
    }

    impl WriteJournal for MemoryJournal {
        fn save(&self, record: &WriteRecord) -> io::Result<()> {
            let text = serde_json::to_string(record)?;
            let mut all = self.0.lock().unwrap();
            all.retain(|(id, _)| id != record.id());
            all.push((record.id().to_owned(), text));
            Ok(())
        }
        fn remove(&self, id: &str) -> io::Result<()> {
            self.0.lock().unwrap().retain(|(i, _)| i != id);
            Ok(())
        }
        fn records(&self) -> io::Result<Vec<WriteRecord>> {
            self.0
                .lock()
                .unwrap()
                .iter()
                .map(|(_, text)| serde_json::from_str(text).map_err(io::Error::from))
                .collect()
        }
    }

    /// A record store that fails on demand: after `allowed` good `save` calls.
    pub(crate) struct FailingJournal {
        pub(crate) inner: MemoryJournal,
        allowed: Mutex<usize>,
        reads_fail: bool,
    }

    impl FailingJournal {
        pub(crate) fn after(allowed: usize) -> Self {
            Self {
                inner: MemoryJournal::default(),
                allowed: Mutex::new(allowed),
                reads_fail: false,
            }
        }

        /// A store that cannot be read.
        pub(crate) fn reads_fail() -> Self {
            Self {
                reads_fail: true,
                ..Self::after(usize::MAX)
            }
        }
    }

    impl WriteJournal for FailingJournal {
        fn save(&self, record: &WriteRecord) -> io::Result<()> {
            let mut allowed = self.allowed.lock().unwrap();
            if *allowed == 0 {
                return Err(io::Error::other("the record store is full"));
            }
            *allowed -= 1;
            self.inner.save(record)
        }
        fn remove(&self, id: &str) -> io::Result<()> {
            self.inner.remove(id)
        }
        fn records(&self) -> io::Result<Vec<WriteRecord>> {
            if self.reads_fail {
                return Err(io::Error::other("the record store cannot be read"));
            }
            self.inner.records()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> FileIdentity {
        FileIdentity {
            volume: 7,
            file: 42,
        }
    }

    fn every_kind() -> Vec<WriteRecord> {
        vec![
            WriteRecord::Publish(PublishRecord {
                id: "p1".into(),
                temp: "/m/.meedya-save-0123456789abcdef-abc123.tmp".into(),
                final_name: "/m/01 Song.m4a".into(),
                identity: identity(),
            }),
            WriteRecord::Reserve(ReserveRecord {
                id: "r1".into(),
                temp: "/m/.t".into(),
                final_name: "/m/01 Song.m4a".into(),
                finished: identity(),
                placeholder: None,
            }),
            WriteRecord::Reserve(ReserveRecord {
                id: "r2".into(),
                temp: "/m/.t".into(),
                final_name: "/m/01 Song.m4a".into(),
                finished: identity(),
                placeholder: Some(identity()),
            }),
            WriteRecord::Hold(HoldRecord {
                id: "h1".into(),
                original: "/m/01 Song.m4a".into(),
                hold_name: "/m/.hold/01 Song.m4a".into(),
                method: HoldMethod::Rename,
                new_temp: "/m/.t".into(),
                final_name: "/m/01 Song.m4a".into(),
            }),
            WriteRecord::Held(HeldRecord {
                id: "k1".into(),
                hold_name: "/m/.hold/01 Song.m4a".into(),
                original_name: "/m/01 Song.m4a".into(),
                completed_at: 1_800_000_000,
                new_identity: identity(),
                new_fingerprint: "abc".into(),
                drive: 7,
            }),
        ]
    }

    #[test]
    fn every_kind_survives_being_stored_and_read() {
        let journal = MemoryJournal::default();
        for record in every_kind() {
            journal.save(&record).unwrap();
        }
        let mut read = journal.records().unwrap();
        read.sort_by(|a, b| a.id().cmp(b.id()));
        let mut expected = every_kind();
        expected.sort_by(|a, b| a.id().cmp(b.id()));
        assert_eq!(read, expected);
    }

    #[test]
    fn saving_again_replaces_and_removing_removes() {
        let journal = MemoryJournal::default();
        let mut record = every_kind().remove(1);
        journal.save(&record).unwrap();
        if let WriteRecord::Reserve(r) = &mut record {
            r.placeholder = Some(identity());
        }
        journal.save(&record).unwrap();
        assert_eq!(journal.records().unwrap(), vec![record.clone()]);
        journal.remove(record.id()).unwrap();
        journal.remove(record.id()).unwrap();
        assert!(journal.records().unwrap().is_empty());
    }

    #[test]
    fn a_record_from_a_newer_version_is_kept_as_it_was() {
        let text = r#"{"version":2,"kind":"publish","id":"future","extra":[1,2,3]}"#;
        let record: WriteRecord = serde_json::from_str(text).unwrap();
        assert!(matches!(&record, WriteRecord::Unknown { id, .. } if id == "future"));
        let journal = MemoryJournal::default();
        journal.save(&record).unwrap();
        let back = journal.records().unwrap();
        assert_eq!(back, vec![record]);
        let again: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&back[0]).unwrap()).unwrap();
        assert_eq!(
            again,
            serde_json::from_str::<serde_json::Value>(text).unwrap()
        );
    }

    #[test]
    fn a_record_of_an_unknown_kind_is_kept() {
        let text = r#"{"version":1,"kind":"something_new","id":"x","a":1}"#;
        let record: WriteRecord = serde_json::from_str(text).unwrap();
        assert!(matches!(record, WriteRecord::Unknown { .. }));
    }

    #[test]
    fn a_known_kind_with_a_missing_field_is_kept_not_dropped() {
        let text = r#"{"version":1,"kind":"publish","id":"short"}"#;
        let record: WriteRecord = serde_json::from_str(text).unwrap();
        assert!(matches!(record, WriteRecord::Unknown { .. }));
    }

    #[test]
    fn a_record_without_an_id_is_an_error_and_never_silently_dropped() {
        assert!(serde_json::from_str::<WriteRecord>(r#"{"version":1,"kind":"publish"}"#).is_err());
    }

    #[test]
    fn ids_are_not_repeated() {
        let ids: std::collections::HashSet<String> = (0..100).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 100);
    }

    #[test]
    fn a_failing_store_fails_after_the_allowed_saves() {
        let journal = FailingJournal::after(1);
        let records = every_kind();
        journal.save(&records[0]).unwrap();
        assert!(journal.save(&records[1]).is_err());
        assert_eq!(journal.records().unwrap().len(), 1);
    }
}
