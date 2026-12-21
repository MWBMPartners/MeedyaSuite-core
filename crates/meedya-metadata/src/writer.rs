// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tag writer — writes metadata tags to M4A files using the tag registry.
//
// Provides config-driven tag writing from API JSON responses, ISRC
// extraction from the Apple Vendor atom, and always-on source/format tags.

use std::path::Path;

use mp4ameta::{Data, Fourcc, FreeformIdent, Tag};

use crate::json_path::normalise_utc_datetime;
use crate::migration::edit_tags;
use crate::names::{self, ITUNES_NAMESPACE, MEEDYA_NAMESPACE};
use crate::platform::{Platform, PlatformItem};
use crate::registry::{TagDefinition, TagRegistry};
use crate::tag_registry::TagScope;

// ============================================================
// Registry-Driven Tag Writing
// ============================================================

/// What to do with a standard MP4 atom that already holds a value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum StandardAtoms {
    /// Leave it: someone else, usually the download tool, set it.
    #[default]
    Keep,
    /// Replace it with the platform's value.
    Replace,
}

/// Write one platform's tags from the registry to an M4A file's metadata.
///
/// `item` is what that platform returned ([`PlatformItem`] cannot be made any
/// other way), so a platform's names are only written for an item it
/// confirmed. When Apple Music and the iTunes Store both confirm an item,
/// call this once with each, and both sets are written.
///
/// Entries with `auto_write = false` are skipped: the app writes those itself
/// (see [`PlatformItem::app_written_tags`] and [`write_last_modified`]). Old
/// names (`read_aliases`) are never written. An ID an entry replaces joins its
/// former-ID list. Where the platform has a standard atom for a value
/// (`fills_standard`, `writes_standard`) it is written too, if the file has
/// none; [`write_tags_from_registry_with`] can replace one instead.
///
/// # Arguments
/// * `tag` — Mutable reference to an open MP4 tag
/// * `registry` — The tag registry (typically `&TAG_REGISTRY`)
/// * `item` — The platform's answer for this file
pub fn write_tags_from_registry(tag: &mut Tag, registry: &TagRegistry, item: &PlatformItem<'_>) {
    write_tags_from_registry_with(tag, registry, item, StandardAtoms::Keep);
}

/// [`write_tags_from_registry`], saying what happens to standard atoms
/// already set.
pub fn write_tags_from_registry_with(
    tag: &mut Tag,
    registry: &TagRegistry,
    item: &PlatformItem<'_>,
    standard: StandardAtoms,
) {
    for scope in [TagScope::Album, TagScope::Track] {
        let defs = item.definitions(
            scope,
            &registry.album_tags,
            &registry.track_tags,
            &registry.itunes_tags,
        );
        if let (Some(defs), Some(json)) = (defs, item.json(scope)) {
            write_definitions(tag, defs, json, standard);
        }
    }
}

fn write_definitions(
    tag: &mut Tag,
    defs: &[TagDefinition],
    json: &serde_json::Value,
    standard: StandardAtoms,
) {
    for def in defs.iter().filter(|d| d.auto_write) {
        let Some(value) = def.value_from(json) else {
            continue;
        };
        let atoms: Vec<(&str, &str)> = def
            .atoms
            .iter()
            .map(|a| (a.namespace, a.name.as_str()))
            .collect();
        let entry = Entry {
            atoms: &atoms,
            former_list: def
                .former_list
                .as_ref()
                .map(|a| (a.namespace.as_str(), a.name.as_str())),
            standard: def.fills_standard.iter().chain(&def.writes_standard),
        };
        write_entry(tag, entry, value, standard);
    }
}

/// What writing one registry entry's value touches.
pub(crate) struct Entry<'a, S: Iterator<Item = &'a String>> {
    pub(crate) atoms: &'a [(&'a str, &'a str)],
    pub(crate) former_list: Option<(&'a str, &'a str)>,
    pub(crate) standard: S,
}

pub(crate) fn write_entry<'a, S: Iterator<Item = &'a String>>(
    tag: &mut Tag,
    entry: Entry<'a, S>,
    value: String,
    standard: StandardAtoms,
) {
    if let Some(list) = entry.former_list {
        if !retire_ids(tag, entry.atoms, list, &value) {
            return;
        }
    }
    for (namespace, name) in entry.atoms {
        tag.set_data(
            FreeformIdent::new_borrowed(namespace, name),
            Data::Utf8(value.clone()),
        );
    }
    for atom in entry.standard {
        set_standard_atom(tag, atom, &value, standard);
    }
}

/// Add the IDs about to be replaced by `new` to the former-ID list, which is
/// only ever added to. `false`: the list holds something that is not text, so
/// an old ID could not be kept and nothing should be replaced.
fn retire_ids(
    tag: &mut Tag,
    atoms: &[(&str, &str)],
    (namespace, name): (&str, &str),
    new: &str,
) -> bool {
    let replaced: Vec<String> = atoms
        .iter()
        .flat_map(|(ns, n)| {
            let ident = FreeformIdent::new_borrowed(ns, n);
            tag.strings_of(&ident)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|id| !id.is_empty() && id != new)
        .collect();
    if replaced.is_empty() {
        return true;
    }
    let list = FreeformIdent::new_borrowed(namespace, name);
    let mut listed: Vec<String> = tag.strings_of(&list).map(str::to_owned).collect();
    if listed.len() != tag.data_of(&list).count() {
        return false;
    }
    for id in replaced {
        if !listed.contains(&id) {
            tag.add_data(list, Data::Utf8(id.clone()));
            listed.push(id);
        }
    }
    true
}

/// The standard atoms the writers set.
///
/// Not `rtng`: published descriptions disagree on its value for "explicit".
/// Not `trkn`: its total counts one disc, the catalogue's counts the release.
pub const FILLABLE_ATOMS: [&str; 10] = [
    "cnID", "plID", "atID", "cprt", "©wrt", "©gen", "©day", "cpil", "disk", "aART",
];

/// Give a standard MP4 atom a value **only when the file has none**. Returns
/// whether it wrote. See [`set_standard_atom`].
pub fn fill_standard_atom(tag: &mut Tag, atom: &str, value: &str) -> bool {
    set_standard_atom(tag, atom, value, StandardAtoms::Keep)
}

/// Give a standard MP4 atom a value, keeping or replacing one already there as
/// `existing` says. Returns whether it wrote. Nothing is written for an atom
/// not in [`FILLABLE_ATOMS`], or a value it cannot hold.
///
/// `disk` takes the number of discs (the disc total).
pub fn set_standard_atom(tag: &mut Tag, atom: &str, value: &str, existing: StandardAtoms) -> bool {
    if value.is_empty() {
        return false;
    }
    let replace = existing == StandardAtoms::Replace;
    let integer = |tag: &mut Tag, name: &[u8; 4], bytes: Option<Vec<u8>>| match bytes {
        Some(bytes) if replace || tag.data_of(&Fourcc(*name)).next().is_none() => {
            tag.set_data(Fourcc(*name), Data::BeSigned(bytes));
            true
        }
        _ => false,
    };
    let id32 = || {
        let n = value.parse::<u32>().ok().filter(|n| *n > 0)?;
        Some(n.to_be_bytes().to_vec())
    };
    match atom {
        "cnID" => integer(tag, b"cnID", id32()),
        "atID" => integer(tag, b"atID", id32()),
        "plID" => {
            let n = value.parse::<u64>().ok().filter(|n| *n > 0);
            integer(tag, b"plID", n.map(|n| n.to_be_bytes().to_vec()))
        }
        "cpil" => {
            let flag = match value {
                "true" => Some(vec![1]),
                "false" => Some(vec![0]),
                _ => None,
            };
            integer(tag, b"cpil", flag)
        }
        "cprt" if replace || tag.copyright().is_none() => {
            tag.set_copyright(value);
            true
        }
        "©wrt" if replace || tag.composer().is_none() => {
            tag.set_composer(value);
            true
        }
        "©day" if replace || tag.year().is_none() => {
            tag.set_year(value);
            true
        }
        // `genre` also reads the older numbered `gnre` atom.
        "©gen" if replace || tag.genre().is_none() => {
            tag.set_genre(value);
            true
        }
        "aART" if replace || tag.album_artist().is_none() => {
            tag.set_album_artist(value);
            true
        }
        "disk" if replace || tag.total_discs().is_none() => {
            match value.parse::<u16>().ok().filter(|n| *n > 0) {
                Some(n) => {
                    tag.set_total_discs(n);
                    true
                }
                None => false,
            }
        }
        _ => false,
    }
}

// ============================================================
// Last-Modified Date (written by the app)
// ============================================================

/// Write when the source service last updated the release, as
/// `MeedyaMeta:LastModified` and `com.apple.iTunes:AlbumLastModified`, in UTC
/// (`YYYY-MM-DDTHH:MM:SSZ`, see [`normalise_utc_datetime`]).
///
/// Writes nothing, and leaves any date already there alone, when `date` is
/// absent or unreadable. Returns whether it wrote.
///
/// Call this only for files the current download saved: stamping an older
/// file would wrongly mark it as current (#115).
pub fn write_last_modified(tag: &mut Tag, date: Option<&str>) -> bool {
    let Some(value) = date.and_then(normalise_utc_datetime) else {
        return false;
    };
    tag.set_data(
        FreeformIdent::new_static(ITUNES_NAMESPACE, names::ALBUM_LAST_MODIFIED),
        Data::Utf8(value.clone()),
    );
    tag.set_data(
        FreeformIdent::new_static(MEEDYA_NAMESPACE, names::LAST_MODIFIED),
        Data::Utf8(value),
    );
    true
}

// ============================================================
// Always-On Local Tags
// ============================================================

/// Write the local tags for a file that came from a platform, without any
/// API calls of its own.
///
/// `item` is what a platform returned for the file. Tags written:
///   - `SourceStore = Apple Music` (iTunes + MeedyaMeta namespaces), only for an
///     Apple Music answer: an iTunes Store lookup confirms an item but does not
///     show where the file came from, so what is there is left
///   - `EncodeSource = Web`
///   - `iTunesMediaType = Music`, only when the platform says it is a song
///   - `isMedley = Y` (only when title contains "Medley", case-insensitive)
pub fn write_local_tags(tag: &mut Tag, item: &PlatformItem<'_>) {
    let is_medley = tag
        .title()
        .is_some_and(|t| t.to_ascii_lowercase().contains("medley"));
    if item.platform() == Platform::AppleMusic {
        for namespace in [ITUNES_NAMESPACE, MEEDYA_NAMESPACE] {
            tag.set_data(
                FreeformIdent::new_borrowed(namespace, names::SOURCE_STORE),
                Data::Utf8(Platform::AppleMusic.display_name().to_owned()),
            );
        }
    }

    tag.set_data(
        FreeformIdent::new_static(ITUNES_NAMESPACE, names::ENCODE_SOURCE),
        Data::Utf8("Web".to_owned()),
    );

    if item.is_song() {
        tag.set_data(
            FreeformIdent::new_static(ITUNES_NAMESPACE, names::ITUNES_MEDIA_TYPE),
            Data::Utf8("Music".to_owned()),
        );
    }

    if is_medley {
        tag.set_data(
            FreeformIdent::new_static(ITUNES_NAMESPACE, names::IS_MEDLEY),
            Data::Utf8("Y".to_owned()),
        );
    }
}

// ============================================================
// ISRC Vendor Extraction
// ============================================================

/// Reconcile ISRC between the standardised ISRC atom and the Apple Vendor tag.
///
/// Apple Music M4A files contain a freeform atom under `com.apple.iTunes`
/// with the name `Vendor`, whose value follows the pattern
/// `Label:isrc:ISRCCODE` (e.g., `Warner:isrc:USAT22504136`).
///
/// Three cases:
///   1. ISRC blank, Vendor has ISRC → copy Vendor ISRC to standardised tag
///   2. ISRC set, Vendor has ISRC → if different, append Vendor ISRC as
///      additional value; if identical, do nothing
///   3. ISRC set, no Vendor ISRC → do nothing
pub fn extract_isrc_from_vendor(tag: &mut Tag) {
    let vendor_ident = FreeformIdent::new_static(ITUNES_NAMESPACE, names::VENDOR);
    let vendor_value = match tag.strings_of(&vendor_ident).next() {
        Some(v) => v.to_owned(),
        None => return,
    };

    let lower = vendor_value.to_ascii_lowercase();
    let vendor_isrc = match lower.find(":isrc:") {
        Some(pos) => {
            let isrc_start = pos + ":isrc:".len();
            let extracted = vendor_value[isrc_start..].trim();
            if extracted.is_empty() {
                return;
            }
            extracted.to_string()
        }
        None => return,
    };

    let isrc_ident = FreeformIdent::new_static(ITUNES_NAMESPACE, names::ISRC);
    let existing_isrc: Option<String> = tag.strings_of(&isrc_ident).next().map(|s| s.to_owned());

    match existing_isrc {
        None => {
            log::debug!("ISRC empty — setting from Vendor tag: {vendor_isrc}");
            tag.set_data(isrc_ident, Data::Utf8(vendor_isrc));
        }
        Some(ref current) if current == &vendor_isrc => {
            log::debug!("ISRC matches Vendor tag: {vendor_isrc}");
        }
        Some(ref current) => {
            let combined = format!("{current} / {vendor_isrc}");
            log::debug!(
                "ISRC mismatch — API={current}, Vendor={vendor_isrc} — storing both: {combined}"
            );
            tag.set_data(isrc_ident, Data::Utf8(combined));
        }
    }
}

// ============================================================
// File Utilities
// ============================================================

/// Tag a single M4A file by opening it, applying the writer function,
/// and saving the modified metadata back to disk.
///
/// The save goes through [`edit_tags`]: one confirmed save, with old tag
/// names in the file handled at the same time. Put every change to the file
/// into the one `tag_writer`.
pub fn tag_single_file(path: &Path, tag_writer: &dyn Fn(&mut Tag)) -> Result<(), String> {
    let report = edit_tags(path, |tag| tag_writer(tag)).map_err(|e| e.to_string())?;
    if !report.removed.is_empty() {
        log::debug!(
            "Moved {} old tag name(s) in {}",
            report.removed.len(),
            path.display()
        );
    }

    log::debug!("Tagged: {}", path.display());
    Ok(())
}

/// Recursively walk a directory tree and tag all M4A files found.
/// Returns the count of successfully tagged files.
pub fn tag_directory_recursive(dir: &Path, tag_writer: &dyn Fn(&mut Tag)) -> usize {
    let mut count = 0;

    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            log::debug!("Cannot read directory {}: {}", dir.display(), e);
            return 0;
        }
    };

    for entry in entries.flatten() {
        let entry_path = entry.path();

        if entry_path.is_dir() {
            count += tag_directory_recursive(&entry_path, tag_writer);
        } else if is_m4a(&entry_path) {
            match tag_single_file(&entry_path, tag_writer) {
                Ok(()) => count += 1,
                Err(e) => {
                    log::debug!("Skipping {}: {}", entry_path.display(), e);
                }
            }
        }
    }

    count
}

/// Check whether a file path has an `.m4a` extension (case-insensitive).
pub fn is_m4a(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("m4a"))
}

/// Collect all M4A file paths from a path (file or directory, recursive).
pub fn collect_m4a_files(output_path: &str) -> Vec<std::path::PathBuf> {
    let path = Path::new(output_path);
    let mut files = Vec::new();

    if path.is_file() {
        if is_m4a(path) {
            files.push(path.to_path_buf());
        }
    } else if path.is_dir() {
        collect_m4a_recursive(path, &mut files);
    }

    files.sort();
    files
}

fn collect_m4a_recursive(dir: &Path, files: &mut Vec<std::path::PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };

    for entry in entries.flatten() {
        let entry_path = entry.path();
        if entry_path.is_dir() {
            collect_m4a_recursive(&entry_path, files);
        } else if is_m4a(&entry_path) {
            files.push(entry_path);
        }
    }
}
