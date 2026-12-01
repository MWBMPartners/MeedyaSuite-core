// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Our temporary names, and the clean-up of ones left behind.
//
// A temporary is `.meedya-save-<hash>-<random>.tmp` (a copy this library made),
// `.meedya-link-<hash>-<random>.tmp` (a further name for a file that also has
// another) or `.meedya-kept-<hash>-<random>.tmp` (kept from a save the app
// closed), beside the file it belongs to. `<hash>` says which name in the
// folder that is. While a temporary is in use, a `.lock` file of the same name
// is held locked; a process that dies releases the lock.
//
// These names are also how every app, whatever its record store, knows that a
// save of several names is unfinished: once the record is stored, the lock file
// of each reserved name is marked, and a marked lock file stays until the app
// holding the record finishes or closes the save.

use std::collections::{BTreeMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use crate::audio_check;
use crate::hard_links::LinkJournal;
use crate::safe_save::{folder_identity, stamp};

const PREFIX: &str = ".meedya-";
const HASH_DIGITS: usize = 16;
const RANDOM_CHARS: usize = 6;
const DATA: &str = "tmp";
const LOCK: &str = "lock";

/// What a temporary name stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    /// A copy this library made, to become the new file.
    Copy,
    /// A further name for a file, made while hard-linked names are replaced.
    Link,
    /// Content kept when a save was closed. It blocks nothing.
    Kept,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Self::Copy => "save",
            Self::Link => "link",
            Self::Kept => "kept",
        }
    }
}

/// A stable hash (FNV-1a) of a file name, exactly as stored in its folder.
fn name_hash(name: &OsStr) -> u64 {
    name.as_encoded_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// The parts of one of our temporary names; `None` for any other name.
fn parse(name: &OsStr) -> Option<(Kind, u64, &str, bool)> {
    let rest = name.to_str()?.strip_prefix(PREFIX)?;
    let (stem, extension) = rest.rsplit_once('.')?;
    let lock = match extension {
        DATA => false,
        LOCK => true,
        _ => return None,
    };
    let mut parts = stem.split('-');
    let kind = match parts.next()? {
        "save" => Kind::Copy,
        "link" => Kind::Link,
        "kept" => Kind::Kept,
        _ => return None,
    };
    let (hash, random) = (parts.next()?, parts.next()?);
    let exact = parts.next().is_none()
        && hash.len() == HASH_DIGITS
        && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && random.len() == RANDOM_CHARS
        && random.bytes().all(|b| b.is_ascii_alphanumeric());
    if !exact {
        return None;
    }
    Some((kind, u64::from_str_radix(hash, 16).ok()?, random, lock))
}

/// Whether `path` is named like one of our temporaries of this kind.
pub(crate) fn is_temporary(path: &Path, kind: Kind) -> bool {
    path.file_name()
        .and_then(parse)
        .is_some_and(|(k, _, _, lock)| k == kind && !lock)
}

/// Whether a name is any of our temporary or lock names.
pub(crate) fn is_ours(name: &OsStr) -> bool {
    parse(name).is_some()
}

/// A temporary or lock file beside the file called `name` in `folder` that
/// says a save of it is unfinished: with `any`, any of ours (but what a closed
/// save kept, and a copy [`abandoned`] before anything was recorded);
/// otherwise only a further name, which only a recorded save of several names
/// makes. `own` is the running save's copy.
pub(crate) fn unfinished_beside(
    folder: &Path,
    name: &OsStr,
    any: bool,
    own: Option<&Path>,
) -> io::Result<Option<PathBuf>> {
    let wanted = name_hash(name);
    let own = own.and_then(|p| p.file_stem());
    for entry in std::fs::read_dir(folder)? {
        let file = entry?.file_name();
        let Some((kind, hash, _, _)) = parse(&file) else {
            continue;
        };
        let counts = match kind {
            Kind::Link => true,
            Kind::Copy => any,
            Kind::Kept => false,
        };
        if counts
            && hash == wanted
            && Path::new(&file).file_stem() != own
            && !(kind == Kind::Copy && abandoned(&folder.join(&file).with_extension(LOCK)))
        {
            return Ok(Some(folder.join(file)));
        }
    }
    Ok(None)
}

/// Whether a copy was left by a save that ended before anything was recorded:
/// its lock file is there, unmarked, and held by nobody. A recorded save has
/// further names beside every name, which count on their own, so such a copy
/// cannot mean that names are split. Anything unclear (no lock file, a drive
/// that cannot lock) is not abandoned. Nothing is removed here.
fn abandoned(lock_path: &Path) -> bool {
    if lock_path.file_name().is_some_and(|n| live().contains(n)) {
        return false;
    }
    let Ok(file) = OpenOptions::new().write(true).open(lock_path) else {
        return false;
    };
    lock(&file).unwrap_or(false) && file.metadata().is_ok_and(|m| m.len() == 0)
}

/// Lock names held by this process. A file lock alone does not stop the same
/// process on every file system.
static LIVE: LazyLock<Mutex<HashSet<OsString>>> = LazyLock::new(Mutex::default);

fn live() -> std::sync::MutexGuard<'static, HashSet<OsString>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Take the lock on a lock file. `Ok(false)`: someone holds it. A file system
/// that cannot lock gives an error.
fn lock(file: &File) -> io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// One temporary name that is in use. Dropping it removes the temporary,
/// unless [`Scratch::keep`] was called, and always the lock file.
#[derive(Debug)]
pub(crate) struct Scratch {
    path: PathBuf,
    lock_path: PathBuf,
    keep: bool,
    /// The lock file says a recorded save is unfinished.
    marked: bool,
    lock: File,
}

impl Scratch {
    /// Reserve a new name in `folder` for the file called `original` there.
    /// The temporary itself is not created.
    pub(crate) fn new(folder: &Path, kind: Kind, original: &OsStr) -> io::Result<Self> {
        let prefix = format!("{PREFIX}{}-{:016x}-", kind.word(), name_hash(original));
        for _ in 0..16 {
            let (file, lock_path) = tempfile::Builder::new()
                .prefix(&prefix)
                .suffix(".lock")
                .rand_bytes(RANDOM_CHARS)
                .tempfile_in(folder)?
                .keep()
                .map_err(|e| e.error)?;
            let path = lock_path.with_extension(DATA);
            // A file system without locks still saves; clean-up then keeps
            // everything it cannot lock.
            let held = lock(&file).unwrap_or(true);
            if !held || path.symlink_metadata().is_ok() {
                continue;
            }
            live().extend(lock_path.file_name().map(OsStr::to_owned));
            return Ok(Self {
                path,
                lock_path,
                keep: false,
                marked: false,
                lock: file,
            });
        }
        Err(io::Error::other("could not reserve a temporary name"))
    }

    /// Take over a temporary name recorded earlier (it need not exist).
    /// `None`: it is in use.
    pub(crate) fn adopt(path: &Path) -> io::Result<Option<Self>> {
        let lock_path = path.with_extension(LOCK);
        let Some(name) = lock_path.file_name() else {
            return Ok(None);
        };
        if live().contains(name) {
            return Ok(None);
        }
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)?;
        if !lock(&file).unwrap_or(true) {
            return Ok(None);
        }
        live().insert(name.to_owned());
        let marked = file.metadata()?.len() != 0;
        Ok(Some(Self {
            path: path.into(),
            lock_path,
            keep: true,
            marked,
            lock: file,
        }))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Mark the lock file as belonging to a recorded save, durably. A marked
    /// lock file outlives the process, so that no other save takes the file.
    pub(crate) fn mark(&mut self, note: &str) -> io::Result<()> {
        self.lock.set_len(0)?;
        self.lock.seek(SeekFrom::Start(0))?;
        self.lock.write_all(note.as_bytes())?;
        self.lock.sync_all()?;
        self.marked = true;
        Ok(())
    }

    /// The save is closed but the content must stay: move it to a kept name,
    /// which blocks nothing, and drop the mark. Returns where it now is.
    pub(crate) fn set_aside(&mut self) -> io::Result<PathBuf> {
        let name = self
            .path
            .file_name()
            .and_then(parse)
            .map(|(_, hash, random, _)| {
                format!("{PREFIX}{}-{hash:016x}-{random}.{DATA}", Kind::Kept.word())
            })
            .ok_or_else(|| io::Error::other("not one of our names"))?;
        let kept = self.path.with_file_name(name);
        if kept.symlink_metadata().is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        std::fs::rename(&self.path, &kept)?;
        self.keep = true;
        self.marked = false;
        Ok(kept)
    }

    /// Leave the temporary where it is when dropped.
    pub(crate) fn keep(&mut self) {
        self.keep = true;
    }

    /// Remove the temporary and its lock file when dropped.
    pub(crate) fn discard(&mut self) {
        self.keep = false;
        self.marked = false;
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(name) = self.lock_path.file_name() {
            live().remove(name);
        }
        // A simulated crash leaves everything behind, as a real one would.
        if crate::fault::crashed() {
            return;
        }
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
        if !(self.keep && self.marked) {
            let _ = std::fs::remove_file(&self.lock_path);
        }
    }
}

/// The name of a file as its folder stores it, which can differ in capitals or
/// Unicode form from the path used to open it.
pub(crate) fn stored_name(path: &Path) -> io::Result<OsString> {
    let given = path
        .file_name()
        .ok_or_else(|| io::Error::other("the path names no file"))?;
    let (wanted, _) = stamp(path)?;
    let mut others = Vec::new();
    for entry in std::fs::read_dir(folder_of(path))? {
        let name = entry?.file_name();
        if name == given {
            return Ok(name);
        }
        others.push(name);
    }
    // Spelled differently here: find it by identity, if the drive gives one.
    if wanted.identity == (0, 0) {
        return Ok(given.to_owned());
    }
    let same = others.into_iter().find(|name| {
        !is_ours(name)
            && stamp(&folder_of(path).join(name)).is_ok_and(|(s, _)| s.identity == wanted.identity)
    });
    Ok(same.unwrap_or_else(|| given.to_owned()))
}

pub(crate) fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

// ============================================================
// Clean-up
// ============================================================

/// Why one of our temporary names was left in place.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LeftoverKept {
    /// Younger than the threshold.
    TooNew,
    /// A save is using it, or the file system cannot say that none is.
    InUse,
    /// A link, a folder or something else that is not a regular file.
    NotARegularFile,
    /// An unfinished save recorded in the app's store needs it.
    PartOfUnfinishedSave,
    /// The file it belongs to is not in the folder: this may be the only copy.
    OriginalMissing,
    /// It is the only name of its content.
    OnlyName,
    /// The file it belongs to does not read as a whole media file.
    OriginalNotWhole,
    /// A whole copy that differs from its file: it may be the only good copy
    /// of something.
    MayBeOnlyGoodCopy,
    /// A further name for content its file does not hold: a hard-link save
    /// that did not finish and has no record.
    UnfinishedWithoutRecord,
    /// It could not be examined or removed.
    Failed(String),
}

/// What a clean-up did.
#[derive(Debug, Clone, Default)]
pub struct LeftoverReport {
    pub removed: Vec<PathBuf>,
    pub kept: Vec<(PathBuf, LeftoverKept)>,
    /// Folders that could not be read, or the app's store.
    pub unreadable: Vec<(PathBuf, String)>,
}

/// How far one clean-up goes.
const MAX_DEPTH: usize = 32;
const MAX_ENTRIES: usize = 500_000;

/// Remove temporary names this library left behind in `folders` and their
/// subfolders (links to folders are not followed).
///
/// A name is removed only if it is exactly one of ours, is a regular file, is
/// older than `older_than`, is not in use, is not needed by an unfinished save
/// in `journal`, belongs to a file still in its folder, and losing it loses
/// nothing:
///
/// - a marked lock file, and its temporary, stay: some app's record of an
///   unfinished save needs them;
/// - a further name goes only while its content has another name, and its file
///   holds that content;
/// - a copy goes if its content has another name too; if it is the only name,
///   only when its file is a whole media file and the copy is either
///   incomplete or holds the same audio.
///
/// Anything that might be the only good copy is kept and reported. No other
/// name is ever touched. Pass the app's `journal` whenever it has one; if it
/// cannot be read, nothing is removed.
pub fn remove_leftover_save_files(
    folders: &[PathBuf],
    older_than: Duration,
    journal: Option<&dyn LinkJournal>,
) -> LeftoverReport {
    let mut report = LeftoverReport::default();
    let mut recorded: HashSet<OsString> = HashSet::new();
    if let Some(journal) = journal {
        match journal.records() {
            Ok(records) => {
                for record in records {
                    recorded.extend(
                        record
                            .temporaries()
                            .filter_map(|p| p.file_name().map(OsStr::to_owned)),
                    );
                }
            }
            Err(e) => {
                report.unreadable.push((PathBuf::new(), e.to_string()));
                return report;
            }
        }
    }
    let mut seen = HashSet::new();
    let mut queue: Vec<(PathBuf, usize)> = folders.iter().rev().map(|f| (f.clone(), 0)).collect();
    let mut entries = 0;
    while let Some((folder, depth)) = queue.pop() {
        // A folder is cleaned once, however it is reached.
        if folder_identity(&folder).is_ok_and(|id| !seen.insert(id)) {
            continue;
        }
        match clean(&folder, older_than, &recorded, &mut report) {
            Ok((count, subfolders)) => {
                entries += count;
                if depth < MAX_DEPTH && entries <= MAX_ENTRIES {
                    queue.extend(subfolders.into_iter().map(|f| (f, depth + 1)));
                } else if !subfolders.is_empty() {
                    report
                        .unreadable
                        .push((folder, "too much below this folder to look at".into()));
                }
            }
            Err(e) => report.unreadable.push((folder, e.to_string())),
        }
    }
    report
}

/// Clean one folder. Returns how many entries it has and its subfolders.
fn clean(
    folder: &Path,
    older_than: Duration,
    recorded: &HashSet<OsString>,
    report: &mut LeftoverReport,
) -> io::Result<(usize, Vec<PathBuf>)> {
    // (kind, hash, random) -> (temporary, lock file)
    type Pair = (Option<PathBuf>, Option<PathBuf>);
    let mut ours: BTreeMap<(Kind, u64, String), Pair> = BTreeMap::new();
    let mut originals: BTreeMap<u64, PathBuf> = BTreeMap::new();
    let mut subfolders = Vec::new();
    let mut count = 0;
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        count += 1;
        let name = entry.file_name();
        // Of the entry itself: a link is neither a file nor a folder here.
        let kind = entry.file_type();
        match parse(&name) {
            Some((kind, hash, random, lock)) => {
                let pair = ours.entry((kind, hash, random.to_owned())).or_default();
                let slot = if lock { &mut pair.1 } else { &mut pair.0 };
                *slot = Some(entry.path());
            }
            None => match kind {
                Ok(t) if t.is_file() => {
                    originals.insert(name_hash(&name), entry.path());
                }
                Ok(t) if t.is_dir() => subfolders.push(entry.path()),
                _ => {}
            },
        }
    }

    // Further names first, so a copy is judged after them.
    let mut order: Vec<_> = ours.into_iter().collect();
    order.sort_by_key(|((kind, ..), _)| std::cmp::Reverse(*kind));
    for ((kind, hash, _), (data, lock_file)) in order {
        let shown = data.clone().or_else(|| lock_file.clone()).expect("a name");
        match judge(
            kind,
            data.as_deref(),
            lock_file.as_deref(),
            originals.get(&hash).map(PathBuf::as_path),
            older_than,
            recorded,
        ) {
            Ok(held) => {
                // `held` keeps others out while the names are removed.
                for path in data.iter().chain(&lock_file) {
                    match std::fs::remove_file(path) {
                        Ok(()) => report.removed.push(path.clone()),
                        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                        Err(e) => report
                            .kept
                            .push((path.clone(), LeftoverKept::Failed(e.to_string()))),
                    }
                }
                drop(held);
            }
            Err(why) => report.kept.push((shown, why)),
        }
    }
    Ok((count, subfolders))
}

/// Whether one temporary may be removed. Returns the held lock if so.
fn judge(
    kind: Kind,
    data: Option<&Path>,
    lock_file: Option<&Path>,
    original: Option<&Path>,
    older_than: Duration,
    recorded: &HashSet<OsString>,
) -> Result<Option<File>, LeftoverKept> {
    let failed = |e: io::Error| LeftoverKept::Failed(e.to_string());
    let now = SystemTime::now();
    for path in data.iter().chain(&lock_file) {
        let metadata = path.symlink_metadata().map_err(failed)?;
        if !metadata.is_file() {
            return Err(LeftoverKept::NotARegularFile);
        }
        let age = metadata
            .modified()
            .ok()
            .and_then(|at| now.duration_since(at).ok());
        if age.is_none_or(|age| age < older_than) {
            return Err(LeftoverKept::TooNew);
        }
    }
    let held = match lock_file {
        None => None,
        Some(path) => {
            if path.file_name().is_some_and(|n| live().contains(n)) {
                return Err(LeftoverKept::InUse);
            }
            let file = OpenOptions::new().write(true).open(path).map_err(failed)?;
            if !lock(&file).unwrap_or(false) {
                return Err(LeftoverKept::InUse);
            }
            // A mark: a recorded save, perhaps in another app's store, is
            // unfinished. Only finishing or closing it removes this.
            if file.metadata().map_err(failed)?.len() != 0 {
                return Err(match kind {
                    Kind::Link => LeftoverKept::PartOfUnfinishedSave,
                    _ => LeftoverKept::NotARegularFile,
                });
            }
            Some(file)
        }
    };
    let Some(data) = data else {
        return Ok(held);
    };
    if data.file_name().is_some_and(|n| recorded.contains(n)) {
        return Err(LeftoverKept::PartOfUnfinishedSave);
    }
    let Some(original) = original else {
        return Err(LeftoverKept::OriginalMissing);
    };
    // 0 names: the drive cannot say, so count on this one alone.
    let (own, names) = stamp(data).map_err(failed)?;
    match kind {
        Kind::Link => {
            if names < 2 {
                return Err(LeftoverKept::OnlyName);
            }
            let (theirs, _) = stamp(original).map_err(failed)?;
            if theirs.identity != own.identity {
                return Err(LeftoverKept::UnfinishedWithoutRecord);
            }
        }
        Kind::Copy | Kind::Kept if names < 2 => {
            let whole = audio_check::read(original).map_err(|_| LeftoverKept::OriginalNotWhole)?;
            // An incomplete copy cannot be read; a redundant one matches.
            if audio_check::read(data).is_ok_and(|copy| !whole.same(&copy)) {
                return Err(LeftoverKept::MayBeOnlyGoodCopy);
            }
        }
        Kind::Copy | Kind::Kept => {}
    }
    Ok(held)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Duration = Duration::ZERO;
    const MEDIA: &[u8] = include_bytes!("../tests/fixtures/silence.m4a");
    const OTHER: &[u8] = include_bytes!("../tests/fixtures/fragmented-relative.m4a");

    struct Folder(tempfile::TempDir, crate::fault::NoProgramStarts);

    impl Folder {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("track.m4a"), MEDIA).unwrap();
            Self(dir, crate::fault::no_program_starts())
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        fn temporary(&self, kind: Kind, of: &str) -> PathBuf {
            let mut scratch = Scratch::new(self.0.path(), kind, OsStr::new(of)).unwrap();
            scratch.keep();
            scratch.path().to_owned()
        }

        fn clean(&self, older_than: Duration) -> LeftoverReport {
            remove_leftover_save_files(&[self.0.path().to_owned()], older_than, None)
        }

        fn names(&self) -> usize {
            std::fs::read_dir(self.0.path()).unwrap().count()
        }
    }

    fn kept(report: &LeftoverReport) -> Vec<LeftoverKept> {
        report.kept.iter().map(|(_, why)| why.clone()).collect()
    }

    #[test]
    fn only_the_exact_pattern_is_ours() {
        let good = ".meedya-save-0123456789abcdef-Ab3dE9.tmp";
        assert!(is_ours(OsStr::new(good)));
        assert!(is_ours(OsStr::new(
            ".meedya-link-0123456789abcdef-Ab3dE9.lock"
        )));
        for other in [
            ".meedya-save-Ab3dE9.tmp",
            "meedya-save-0123456789abcdef-Ab3dE9.tmp",
            ".meedya-save-0123456789abcdef-Ab3dE9.tmp.bak",
            ".meedya-save-0123456789ABCDEF-Ab3dE9.tmp",
            ".meedya-save-0123456789abcdef-Ab3dE.tmp",
            ".meedya-save-0123456789abcdef-Ab3dE!.tmp",
            ".meedya-copy-0123456789abcdef-Ab3dE9.tmp",
            ".meedya-save-0123456789abcdef-Ab3dE9-x.tmp",
            ".meedya-save-0123456789abcdef-Ab3dE9.m4a",
        ] {
            assert!(!is_ours(OsStr::new(other)), "{other}");
        }
    }

    #[test]
    fn an_old_unfinished_copy_of_a_file_that_is_there_is_removed() {
        let f = Folder::new();
        let temporary = f.temporary(Kind::Copy, "track.m4a");
        std::fs::write(&temporary, &MEDIA[..MEDIA.len() / 2]).unwrap();
        let report = f.clean(Duration::from_secs(3600));
        assert_eq!(kept(&report), [LeftoverKept::TooNew]);
        let report = f.clean(NOW);
        assert_eq!(report.removed, [temporary]);
        assert_eq!(f.names(), 1);
        assert_eq!(std::fs::read(f.path("track.m4a")).unwrap(), MEDIA);
    }

    #[test]
    fn a_temporary_in_use_is_left_alone() {
        let f = Folder::new();
        let scratch = Scratch::new(f.0.path(), Kind::Copy, OsStr::new("track.m4a")).unwrap();
        std::fs::write(scratch.path(), b"half").unwrap();
        assert_eq!(kept(&f.clean(NOW)), [LeftoverKept::InUse]);
        // Held by file lock alone, as another process would hold it.
        let name = scratch.lock_path.file_name().unwrap().to_owned();
        live().remove(&name);
        assert_eq!(kept(&f.clean(NOW)), [LeftoverKept::InUse]);
        assert!(Scratch::adopt(scratch.path()).unwrap().is_none());
        drop(scratch);
        assert_eq!(f.names(), 1);
    }

    #[test]
    fn the_only_copy_is_never_removed() {
        let f = Folder::new();
        let temporary = f.temporary(Kind::Copy, "track.m4a");
        std::fs::rename(f.path("track.m4a"), &temporary).unwrap();
        assert_eq!(kept(&f.clean(NOW)), [LeftoverKept::OriginalMissing]);
        assert_eq!(std::fs::read(&temporary).unwrap(), MEDIA);
    }

    #[test]
    fn a_further_name_goes_only_while_the_content_keeps_another() {
        let f = Folder::new();
        let only = f.temporary(Kind::Link, "track.m4a");
        std::fs::write(&only, b"only here").unwrap();
        assert_eq!(kept(&f.clean(NOW)), [LeftoverKept::OnlyName]);
        std::fs::remove_file(&only).unwrap();

        let spare = f.temporary(Kind::Link, "track.m4a");
        std::fs::hard_link(f.path("track.m4a"), &spare).unwrap();
        assert_eq!(f.clean(NOW).removed, [spare]);

        // Content the file does not hold, and no record of why.
        let other = f.path("other");
        std::fs::write(&other, b"new").unwrap();
        let stray = f.temporary(Kind::Link, "track.m4a");
        std::fs::hard_link(&other, &stray).unwrap();
        assert_eq!(kept(&f.clean(NOW)), [LeftoverKept::UnfinishedWithoutRecord]);
    }

    #[test]
    fn other_names_links_and_folders_are_never_touched() {
        let f = Folder::new();
        std::fs::write(f.path(".meedya-save-notours.tmp"), b"x").unwrap();
        let folder = f.temporary(Kind::Copy, "track.m4a");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(kept(&f.clean(NOW)), [LeftoverKept::NotARegularFile]);
        std::fs::remove_dir(&folder).unwrap();
        #[cfg(unix)]
        {
            let link = f.temporary(Kind::Copy, "track.m4a");
            std::os::unix::fs::symlink("track.m4a", &link).unwrap();
            assert_eq!(kept(&f.clean(NOW)), [LeftoverKept::NotARegularFile]);
            assert!(link.symlink_metadata().is_ok());
        }
        assert!(f.path(".meedya-save-notours.tmp").exists());
        assert!(f.path("track.m4a").exists());
    }

    #[test]
    fn an_only_copy_goes_only_when_nothing_could_be_lost() {
        let f = Folder::new();
        let put = |content: &[u8]| {
            let temporary = f.temporary(Kind::Copy, "track.m4a");
            std::fs::write(&temporary, content).unwrap();
            temporary
        };
        // The same audio as the intact file.
        let same = put(MEDIA);
        assert_eq!(f.clean(NOW).removed, [same]);
        // Whole, but different: perhaps the only good copy of it.
        let different = put(OTHER);
        assert_eq!(kept(&f.clean(NOW)), [LeftoverKept::MayBeOnlyGoodCopy]);
        assert!(different.exists());
        std::fs::remove_file(&different).unwrap();
        // The file itself is damaged: even half a copy is kept.
        std::fs::write(f.path("track.m4a"), &MEDIA[..MEDIA.len() / 2]).unwrap();
        let half = put(&MEDIA[..MEDIA.len() / 3]);
        assert_eq!(kept(&f.clean(NOW)), [LeftoverKept::OriginalNotWhole]);
        assert!(half.exists());
    }

    #[test]
    fn subfolders_are_cleaned_and_a_missing_folder_is_reported() {
        let f = Folder::new();
        let inner = f.path("Artist/Album");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("track.m4a"), MEDIA).unwrap();
        let mut scratch = Scratch::new(&inner, Kind::Copy, OsStr::new("track.m4a")).unwrap();
        std::fs::write(scratch.path(), &MEDIA[..40]).unwrap();
        scratch.keep();
        let temporary = scratch.path().to_owned();
        drop(scratch);
        #[cfg(unix)]
        std::os::unix::fs::symlink(f.0.path(), inner.join("loop")).unwrap();
        // The same folder named twice.
        let folders = [f.0.path().into(), inner.clone(), f.path("missing")];
        let report = remove_leftover_save_files(&folders, NOW, None);
        assert_eq!(report.removed, [temporary]);
        assert_eq!(report.unreadable.len(), 1);
    }

    #[test]
    fn names_are_matched_whatever_their_characters() {
        let f = Folder::new();
        for name in ["Caf\u{e9} \u{66f2}.m4a", "Cafe\u{301} 2.m4a", "-a-.tmp"] {
            std::fs::write(f.path(name), MEDIA).unwrap();
            let stored = stored_name(&f.path(name)).unwrap();
            let mut scratch = Scratch::new(f.0.path(), Kind::Copy, &stored).unwrap();
            std::fs::write(scratch.path(), &MEDIA[..40]).unwrap();
            scratch.keep();
            drop(scratch);
            assert_eq!(f.clean(NOW).removed.len(), 1, "{name}");
        }
    }
}
