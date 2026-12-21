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
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::audio_check;
use crate::fsx;
use crate::hard_links::LinkJournal;
use crate::publish::{HoldMethod, WriteJournal, WriteRecord};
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
    /// A copy of a new file made on the destination drive (rule B8), before it
    /// is given its final name. It blocks nothing.
    New,
    /// A copy of a replaced original in the hold folder of another drive
    /// (rule K6), before it is given its hold name. It blocks nothing.
    Hold,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Self::Copy => "save",
            Self::Link => "link",
            Self::Kept => "kept",
            Self::New => "new",
            Self::Hold => "hold",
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
        "new" => Kind::New,
        "hold" => Kind::Hold,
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
            Kind::Kept | Kind::New | Kind::Hold => false,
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
    if is_live(lock_path) {
        return false;
    }
    let Ok(mut file) = OpenOptions::new().read(true).write(true).open(lock_path) else {
        return false;
    };
    lock(&file).unwrap_or(false) && !is_marked(&mut file).unwrap_or(true)
}

/// A lock file's place: its folder's identity (`None` where the drive gives
/// none) and its name.
type LiveKey = (Option<(u64, u64)>, OsString);

/// Lock files held by this process. A file lock alone does not stop the same
/// process on every file system. Told apart by folder as well as name (core
/// #133): a temporary of the same name in another folder is not in use.
static LIVE: LazyLock<Mutex<HashSet<LiveKey>>> = LazyLock::new(Mutex::default);

fn live() -> std::sync::MutexGuard<'static, HashSet<LiveKey>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

fn live_key(lock_path: &Path) -> Option<LiveKey> {
    let name = lock_path.file_name()?.to_owned();
    Some((folder_identity(folder_of(lock_path)).ok(), name))
}

/// Whether this process holds the lock file at `lock_path`. Where a drive
/// cannot identify folders, the name alone decides.
fn is_live(lock_path: &Path) -> bool {
    let Some((identity, name)) = live_key(lock_path) else {
        return false;
    };
    live().iter().any(|(other, n)| {
        *n == name && (identity.is_none() || other.is_none() || *other == identity)
    })
}

fn set_live(key: LiveKey) {
    live().insert(key);
}

fn unset_live(key: &LiveKey) {
    live().remove(key);
}

// ------------------------------------------------------------
// What a lock file holds: who made it, then (once a recorded save of several
// names is unfinished) a note.
// ------------------------------------------------------------

const OWNER_WORD: &str = "owner ";

/// Who owns a temporary: the process, the machine (the app's own name for it)
/// and when the temporary was made.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Owner {
    pub(crate) pid: Option<u32>,
    pub(crate) machine: Option<String>,
    pub(crate) created: Option<u64>,
}

static MACHINE_ID: LazyLock<Mutex<Option<String>>> = LazyLock::new(Mutex::default);

/// Tell the library what this machine is called, so that a temporary's owner
/// record can show whether its process ran on this machine (rule X-06). Any
/// stable text will do; it is written into the lock file of every temporary.
/// Without it, a temporary on a network drive waits the full time.
pub fn set_machine_id(id: &str) {
    let clean: String = id.chars().filter(|c| !c.is_whitespace()).collect();
    *MACHINE_ID.lock().unwrap_or_else(|e| e.into_inner()) = (!clean.is_empty()).then_some(clean);
}

fn machine_id() -> Option<String> {
    MACHINE_ID.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The first line of a lock file for the running process.
fn owner_line() -> String {
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!(
        "{OWNER_WORD}pid={} machine={} created={created}\n",
        std::process::id(),
        machine_id().unwrap_or_default()
    )
}

/// Split a lock file's text into its owner record and its note.
fn split_owner(text: &str) -> (Owner, &str) {
    let Some(rest) = text.strip_prefix(OWNER_WORD) else {
        return (Owner::default(), text);
    };
    let (line, note) = rest.split_once('\n').unwrap_or((rest, ""));
    let mut owner = Owner::default();
    for part in line.split(' ') {
        match part.split_once('=') {
            Some(("pid", v)) => owner.pid = v.parse().ok(),
            Some(("machine", v)) if !v.is_empty() => owner.machine = Some(v.to_owned()),
            Some(("created", v)) => owner.created = v.parse().ok(),
            _ => {}
        }
    }
    (owner, note)
}

fn read_text(file: &mut File) -> io::Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The owner and note of a lock file whose lock this process holds.
pub(crate) fn read_lock_file(file: &mut File) -> io::Result<(Owner, String)> {
    let text = read_text(file)?;
    let (owner, note) = split_owner(&text);
    Ok((owner, note.to_owned()))
}

/// Whether a lock file carries a note: a recorded save is unfinished.
fn is_marked(file: &mut File) -> io::Result<bool> {
    Ok(!read_lock_file(file)?.1.is_empty())
}

/// Take the lock on a lock file. `Ok(false)`: someone holds it. A file system
/// that cannot lock gives an error.
fn lock(file: &File) -> io::Result<bool> {
    // Where a lock is mandatory (Windows) it must not cover the owner note
    // that another handle reads: `fsx` takes it beside the content.
    crate::fsx::try_lock_file(file)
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
    key: Option<LiveKey>,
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
            let mut file = file;
            // Who owns it, for clean-up. A failure only means no record.
            let _ = file.write_all(owner_line().as_bytes());
            let key = live_key(&lock_path);
            if let Some(key) = key.clone() {
                set_live(key);
            }
            return Ok(Self {
                path,
                lock_path,
                keep: false,
                marked: false,
                lock: file,
                key,
            });
        }
        Err(io::Error::other("could not reserve a temporary name"))
    }

    /// Take over a temporary name recorded earlier (it need not exist).
    /// `None`: it is in use.
    pub(crate) fn adopt(path: &Path) -> io::Result<Option<Self>> {
        let lock_path = path.with_extension(LOCK);
        if lock_path.file_name().is_none() || is_live(&lock_path) {
            return Ok(None);
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)?;
        if !lock(&file).unwrap_or(true) {
            return Ok(None);
        }
        let key = live_key(&lock_path);
        if let Some(key) = key.clone() {
            set_live(key);
        }
        // This process now owns it; the note stays.
        let (_, note) = read_lock_file(&mut file)?;
        let marked = !note.is_empty();
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(format!("{}{note}", owner_line()).as_bytes())?;
        Ok(Some(Self {
            path: path.into(),
            lock_path,
            keep: true,
            marked,
            lock: file,
            key,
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
        self.lock
            .write_all(format!("{}{note}", owner_line()).as_bytes())?;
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

/// Remove the half-made copies of a replaced original that a crash left in a
/// hold folder on another drive (rule K6): temporaries of kind `Hold` made for
/// a file called `original`, whose owner is gone. One still in use by a live
/// save is left alone. Called when the record of a hold shows its copy was
/// never completed, so that the copy does not wait for a clean-up that may
/// never be pointed at the hold folder. Returns what it removed.
pub(crate) fn remove_partial_hold_copies(hold_folder: &Path, original: &OsStr) -> Vec<PathBuf> {
    let wanted = name_hash(original);
    let Ok(entries) = std::fs::read_dir(hold_folder) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((Kind::Hold, hash, _, false)) = parse(&name) else {
            continue;
        };
        let path = entry.path();
        // A plain file only: never something that stands in for another.
        if hash != wanted || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        // In use by a live save of this or another process: left alone.
        if let Ok(Some(mut scratch)) = Scratch::adopt(&path) {
            scratch.discard();
            drop(scratch);
            if path.symlink_metadata().is_err() {
                removed.push(path);
            }
        }
    }
    removed
}

thread_local! {
    /// Temporary copies this thread's saves could not delete when dropped.
    static NOT_DELETED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Forget what earlier saves on this thread could not delete.
pub(crate) fn forget_not_deleted() {
    NOT_DELETED.with(|list| list.borrow_mut().clear());
}

/// The temporary copies that could not be deleted since
/// [`forget_not_deleted`], emptying the list.
pub(crate) fn take_not_deleted() -> Vec<PathBuf> {
    NOT_DELETED.with(|list| std::mem::take(&mut *list.borrow_mut()))
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(key) = &self.key {
            unset_live(key);
        }
        // A simulated crash leaves everything behind, as a real one would.
        if crate::fault::crashed() {
            return;
        }
        if !self.keep {
            match std::fs::remove_file(&self.path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    // Cannot be reported from here: noted, so the save that
                    // fails can name the copy it could not delete.
                    log::warn!(
                        "could not delete the temporary copy {}: {e}",
                        self.path.display()
                    );
                    NOT_DELETED.with(|list| list.borrow_mut().push(self.path.clone()));
                }
            }
        }
        // Released explicitly: closing alone frees a Windows lock at a time
        // the system does not define.
        let _ = crate::fsx::unlock_file(&self.lock);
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
    /// A new file's temporary whose final name is missing: it may be the only
    /// copy of that file's content, and is never removed (rule X-08).
    HoldsMissingName,
    /// On a network drive, where it is treated as in use until its owner
    /// record shows that its process ended on this machine, or until the
    /// longer time (7 days by default) has passed (rule X-06).
    WaitingOnNetworkDrive,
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

/// How long a temporary must be left before clean-up may remove it.
pub const DEFAULT_CLEANUP_AGE: Duration = Duration::from_secs(24 * 3600);
/// The longer time for a temporary on a network drive (rule X-06).
pub const DEFAULT_NETWORK_CLEANUP_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

/// What an app supplies to clean-up. Build it from the default:
/// `CleanupSettings { write_journal: Some(&store), ..Default::default() }`.
#[derive(Clone)]
#[non_exhaustive]
pub struct CleanupSettings<'a> {
    /// How old a temporary must be (default 24 hours).
    pub older_than: Duration,
    /// How old one on a network drive must be, unless its owner record shows a
    /// process of this machine that has ended (default 7 days).
    pub older_than_on_network: Duration,
    /// What this machine is called, to compare with a temporary's owner
    /// record. Default: what [`set_machine_id`] was given.
    pub machine_id: Option<String>,
    /// The app's record store for saves of files with several names.
    pub link_journal: Option<&'a dyn LinkJournal>,
    /// The app's record store for new files. Without it, the temporaries of
    /// new files and of held copies are all left alone, because there is no
    /// way to tell a finished one from an unfinished one.
    pub write_journal: Option<&'a dyn WriteJournal>,
}

impl Default for CleanupSettings<'_> {
    fn default() -> Self {
        Self {
            older_than: DEFAULT_CLEANUP_AGE,
            older_than_on_network: DEFAULT_NETWORK_CLEANUP_AGE,
            machine_id: None,
            link_journal: None,
            write_journal: None,
        }
    }
}

/// Remove temporary names this library left behind in `folders` and their
/// subfolders (links to folders are not followed). The older form: see
/// [`remove_leftovers`], which also covers the temporaries of new files.
///
/// `older_than` applies on local drives; a network drive waits at least 7 days
/// (see [`remove_leftovers`]).
pub fn remove_leftover_save_files(
    folders: &[PathBuf],
    older_than: Duration,
    journal: Option<&dyn LinkJournal>,
) -> LeftoverReport {
    remove_leftovers(
        folders,
        &CleanupSettings {
            older_than,
            older_than_on_network: older_than.max(DEFAULT_NETWORK_CLEANUP_AGE),
            link_journal: journal,
            ..CleanupSettings::default()
        },
    )
}

/// Remove temporary names this library left behind in `folders` and their
/// subfolders (links to folders are not followed). Run the start-up recovery
/// (`publish::recover_all`) first (rule A13).
///
/// A name is removed only if it is exactly one of ours, is a regular file, is
/// older than the age in `settings`, is not in use, is not needed by an
/// unfinished save or write recorded in the app's stores, belongs to a file
/// still in its folder, and losing it loses nothing:
///
/// - a marked lock file, and its temporary, stay: some app's record of an
///   unfinished save needs them;
/// - a further name goes only while its content has another name, and its file
///   holds that content;
/// - a copy goes if its content has another name too; if it is the only name,
///   only when its file is a whole media file and the copy is either
///   incomplete or holds the same audio;
/// - the copy of a new file made on the destination drive goes under the same
///   rule, and is kept for good when its final name is missing (it may be the
///   only copy of that file);
/// - the copy of a replaced original in a hold folder goes once it is old
///   enough and no record of an unfinished hold needs it. A held file itself
///   (it has its hold name, not one of ours) is never touched (rule K8), nor
///   is the empty placeholder of rule L3, which stands under a final name.
///
/// On a network drive (or one that cannot be identified) a temporary waits 7
/// days, unless its owner record shows a process of this machine that has
/// ended (rule X-06). Anything that might be the only good copy is kept and
/// reported. No other name is ever touched. If a record store cannot be read,
/// nothing is removed.
pub fn remove_leftovers(folders: &[PathBuf], settings: &CleanupSettings<'_>) -> LeftoverReport {
    let mut report = LeftoverReport::default();
    let mut recorded: HashSet<OsString> = HashSet::new();
    let mut writes = WriteRecords::default();
    if let Some(journal) = settings.link_journal {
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
    match settings.write_journal {
        Some(journal) => match journal.records() {
            Ok(records) => writes.known = Some(WriteRecords::from_records(&records)),
            Err(e) => {
                report.unreadable.push((PathBuf::new(), e.to_string()));
                return report;
            }
        },
        None => writes.known = None,
    }
    let machine = settings.machine_id.clone().or_else(machine_id);
    let ctx = Ctx {
        settings,
        recorded,
        writes,
        machine,
    };
    let mut seen = HashSet::new();
    let mut queue: Vec<(PathBuf, usize)> = folders.iter().rev().map(|f| (f.clone(), 0)).collect();
    let mut entries = 0;
    while let Some((folder, depth)) = queue.pop() {
        // A folder is cleaned once, however it is reached.
        if folder_identity(&folder).is_ok_and(|id| !seen.insert(id)) {
            continue;
        }
        match clean(&folder, &ctx, &mut report) {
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

/// What the app's stores say about writes of new files.
#[derive(Default)]
struct WriteRecords {
    /// `None`: no store was given.
    known: Option<WriteStore>,
}

#[derive(Default)]
struct WriteStore {
    /// Names of temporaries that records need.
    temporaries: HashSet<OsString>,
    /// Folders in which a held copy is unfinished.
    hold_folders: Vec<(u64, u64)>,
    /// A record of a kind this library cannot read: nothing about new files
    /// can be judged.
    unknown: bool,
}

impl WriteRecords {
    fn from_records(records: &[WriteRecord]) -> WriteStore {
        let mut store = WriteStore::default();
        for record in records {
            match record {
                WriteRecord::Publish(r) => store
                    .temporaries
                    .extend(r.temp.file_name().map(OsStr::to_owned)),
                WriteRecord::Reserve(r) => store
                    .temporaries
                    .extend(r.temp.file_name().map(OsStr::to_owned)),
                WriteRecord::Hold(r) => {
                    store
                        .temporaries
                        .extend(r.new_temp.file_name().map(OsStr::to_owned));
                    if r.method == HoldMethod::Copy {
                        if let Some(id) = r
                            .hold_name
                            .parent()
                            .and_then(|folder| folder_identity(folder).ok())
                        {
                            store.hold_folders.push(id);
                        } else {
                            store.unknown = true;
                        }
                    }
                }
                WriteRecord::Held(_) => {}
                _ => store.unknown = true,
            }
        }
        store
    }
}

/// Everything one clean-up run needs besides the folder.
struct Ctx<'a, 'b> {
    settings: &'a CleanupSettings<'b>,
    recorded: HashSet<OsString>,
    writes: WriteRecords,
    machine: Option<String>,
}

/// Clean one folder. Returns how many entries it has and its subfolders.
fn clean(
    folder: &Path,
    ctx: &Ctx<'_, '_>,
    report: &mut LeftoverReport,
) -> io::Result<(usize, Vec<PathBuf>)> {
    // Where a drive cannot be identified as local, it is treated as a network
    // drive.
    let network =
        crate::fault::network_drive().unwrap_or_else(|| fsx::is_network(folder) != Some(false));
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
            folder,
            network,
            ctx,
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
    folder: &Path,
    network: bool,
    ctx: &Ctx<'_, '_>,
) -> Result<Option<File>, LeftoverKept> {
    let failed = |e: io::Error| LeftoverKept::Failed(e.to_string());
    let now = SystemTime::now();
    let age_of = |path: &Path| -> Result<Option<Duration>, LeftoverKept> {
        let metadata = path.symlink_metadata().map_err(failed)?;
        if !metadata.is_file() {
            return Err(LeftoverKept::NotARegularFile);
        }
        Ok(metadata
            .modified()
            .ok()
            .and_then(|at| now.duration_since(at).ok()))
    };
    // The youngest of the names, against the ordinary age first.
    let mut youngest: Option<Duration> = None;
    for path in data.iter().chain(&lock_file) {
        match age_of(path)? {
            Some(age) if age >= ctx.settings.older_than => {
                youngest = Some(youngest.map_or(age, |y| y.min(age)));
            }
            _ => return Err(LeftoverKept::TooNew),
        }
    }
    let held = match lock_file {
        None => None,
        Some(path) => {
            if is_live(path) {
                return Err(LeftoverKept::InUse);
            }
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(path)
                .map_err(failed)?;
            if !lock(&file).unwrap_or(false) {
                return Err(LeftoverKept::InUse);
            }
            let (owner, note) = read_lock_file(&mut file).map_err(failed)?;
            // A mark: a recorded save, perhaps in another app's store, is
            // unfinished. Only finishing or closing it removes this.
            if !note.is_empty() {
                return Err(match kind {
                    Kind::Link => LeftoverKept::PartOfUnfinishedSave,
                    _ => LeftoverKept::NotARegularFile,
                });
            }
            if network {
                // The longer time, unless the process is known to have ended
                // on this machine (X-06).
                let ended_here = matches!(
                    (&owner.machine, &ctx.machine, owner.pid),
                    (Some(theirs), Some(ours), Some(pid))
                        if theirs == ours && fsx::process_alive(pid) == Some(false)
                );
                let long = ctx.settings.older_than_on_network;
                if !ended_here && youngest.is_none_or(|age| age < long) {
                    return Err(LeftoverKept::WaitingOnNetworkDrive);
                }
            }
            Some(file)
        }
    };
    let Some(data) = data else {
        return Ok(held);
    };
    if network && lock_file.is_none() {
        // Nothing shows who owns it.
        if youngest.is_none_or(|age| age < ctx.settings.older_than_on_network) {
            return Err(LeftoverKept::WaitingOnNetworkDrive);
        }
    }
    if data.file_name().is_some_and(|n| ctx.recorded.contains(n)) {
        return Err(LeftoverKept::PartOfUnfinishedSave);
    }
    // The temporaries of new files and of held copies: only with the app's
    // record of new writes can a finished one be told from an unfinished one.
    if matches!(kind, Kind::New | Kind::Hold) {
        let Some(store) = &ctx.writes.known else {
            return Err(LeftoverKept::PartOfUnfinishedSave);
        };
        if store.unknown
            || data
                .file_name()
                .is_some_and(|n| store.temporaries.contains(n))
        {
            return Err(LeftoverKept::PartOfUnfinishedSave);
        }
        if kind == Kind::Hold {
            // The original is still at its place: a hold copy is made before
            // anything is replaced. A recorded unfinished hold in this folder
            // is left to the recovery step.
            if let Ok(id) = folder_identity(folder) {
                if store.hold_folders.contains(&id) {
                    return Err(LeftoverKept::PartOfUnfinishedSave);
                }
            } else {
                return Err(LeftoverKept::PartOfUnfinishedSave);
            }
            return Ok(held);
        }
    }
    let Some(original) = original else {
        // The content of a missing final name stays (X-08), unless there is
        // none.
        let empty = std::fs::metadata(data).is_ok_and(|m| m.len() == 0);
        return match kind {
            Kind::New if !empty => Err(LeftoverKept::HoldsMissingName),
            Kind::New => Ok(held),
            _ => Err(LeftoverKept::OriginalMissing),
        };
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
        Kind::Copy | Kind::Kept | Kind::New if names < 2 => {
            let whole = audio_check::read(original).map_err(|_| LeftoverKept::OriginalNotWhole)?;
            // An incomplete copy cannot be read; a redundant one matches.
            if audio_check::read(data).is_ok_and(|copy| !whole.same(&copy)) {
                return Err(LeftoverKept::MayBeOnlyGoodCopy);
            }
        }
        Kind::Copy | Kind::Kept | Kind::New | Kind::Hold => {}
    }
    Ok(held)
}

#[cfg(test)]
mod cleanup_tests;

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
        unset_live(&live_key(&scratch.lock_path).unwrap());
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
