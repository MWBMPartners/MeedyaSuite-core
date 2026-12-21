// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Guards for the master tag list (`tags.toml`).
//
// To accept an intended change to the golden file or to docs/tags.md:
//   UPDATE_GOLDEN=1 cargo test -p meedya-metadata --test registry_guard

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use meedya_metadata::registry;
use meedya_metadata::{AtomTarget, Platform, ReadAlias, TagRegistry};

fn manifest(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn read(path: &str) -> String {
    std::fs::read_to_string(manifest(path))
        .unwrap_or_else(|e| panic!("cannot read {path}: {e}"))
        .replace("\r\n", "\n")
}

fn full(atom: &AtomTarget) -> String {
    format!("{}:{}", atom.namespace, atom.name)
}

fn bundled() -> &'static TagRegistry {
    TagRegistry::bundled()
}

fn live_names() -> BTreeSet<String> {
    bundled()
        .all_atoms()
        .iter()
        .filter(|a| !a.is_alias)
        .map(|a| format!("{}:{}", a.namespace, a.name))
        .collect()
}

fn old_names() -> BTreeSet<String> {
    bundled()
        .all_atoms()
        .iter()
        .filter(|a| a.is_alias)
        .map(|a| format!("{}:{}", a.namespace, a.name))
        .collect()
}

#[test]
fn no_two_entries_write_the_same_tag_ignoring_case() {
    let mut owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut exact: BTreeSet<String> = BTreeSet::new();
    for atom in bundled().all_atoms().iter().filter(|a| !a.is_alias) {
        let name = format!("{}:{}", atom.namespace, atom.name);
        let owner = format!("{:?}.{}", atom.scope, atom.entry_id);
        assert!(exact.insert(name.clone()), "{name} is listed twice");
        owners.entry(name.to_lowercase()).or_default().insert(owner);
    }
    let clashes: Vec<_> = owners.iter().filter(|(_, o)| o.len() > 1).collect();
    assert!(
        clashes.is_empty(),
        "written by more than one entry: {clashes:?}"
    );
}

/// Names differing only in capitals invite mistakes. The only ones allowed
/// are a rename that changes capitals, a name recognised beside the live one,
/// and one old pair that meant two different things.
#[test]
fn no_two_names_differ_only_in_capitals() {
    let aliases: Vec<&ReadAlias> = bundled()
        .album_tags
        .iter()
        .chain(&bundled().track_tags)
        .chain(&bundled().itunes_tags)
        .flat_map(|d| &d.read_aliases)
        .chain(bundled().local_tags.iter().flat_map(|d| &d.read_aliases))
        .collect();
    let mut groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for name in live_names().union(&old_names()) {
        groups
            .entry(name.to_lowercase())
            .or_default()
            .insert(name.clone());
    }
    for (_, group) in groups.into_iter().filter(|(_, g)| g.len() > 1) {
        let old_pair = ["MeedyaMeta:AppleMusicURL", "MeedyaMeta:AppleMusicUrl"];
        if group.iter().eq(old_pair.iter()) {
            assert!(group.iter().all(|n| old_names().contains(n)));
            continue;
        }
        let live: Vec<_> = group.intersection(&live_names()).cloned().collect();
        assert_eq!(live.len(), 1, "{group:?}");
        for old in group.iter().filter(|n| **n != live[0]) {
            let explained = aliases
                .iter()
                .filter(|a| format!("{}:{}", a.namespace, a.name) == *old)
                .all(|a| a.never_move || a.to.iter().any(|t| full(t) == live[0]));
            assert!(explained, "{old} differs from {} only in capitals", live[0]);
        }
    }
}

#[test]
fn no_old_name_equals_a_live_name() {
    let both: Vec<_> = old_names().intersection(&live_names()).cloned().collect();
    assert!(both.is_empty(), "both old and live: {both:?}");
}

#[test]
fn every_old_name_moves_to_a_live_name() {
    let live = live_names();
    let aliases: Vec<&ReadAlias> = bundled()
        .album_tags
        .iter()
        .chain(&bundled().track_tags)
        .chain(&bundled().itunes_tags)
        .flat_map(|d| &d.read_aliases)
        .chain(bundled().local_tags.iter().flat_map(|d| &d.read_aliases))
        .collect();
    assert!(!aliases.is_empty());
    for alias in aliases {
        for target in &alias.to {
            assert!(
                live.contains(&full(target)),
                "{}:{} moves to unlisted {}",
                alias.namespace,
                alias.name,
                full(target)
            );
        }
    }
}

#[test]
fn names_that_older_lists_wrote_are_all_still_known() {
    let known: BTreeSet<String> = live_names().union(&old_names()).cloned().collect();
    for fixture in [
        "tests/fixtures/names-core-29eef38.txt",
        "tests/fixtures/names-meedyadl-releases-0a4654ff.txt",
    ] {
        let missing: Vec<String> = read(fixture)
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .filter(|l| !known.contains(*l))
            .map(str::to_owned)
            .collect();
        assert!(missing.is_empty(), "{fixture}: forgotten names {missing:?}");
    }
}

#[test]
fn every_itunes_old_name_says_what_proves_it_or_never_moves() {
    let r = bundled();
    let aliases: Vec<&ReadAlias> = r
        .album_tags
        .iter()
        .chain(&r.track_tags)
        .chain(&r.itunes_tags)
        .flat_map(|d| &d.read_aliases)
        .chain(r.local_tags.iter().flat_map(|d| &d.read_aliases))
        .collect();
    let known: BTreeSet<String> = live_names().union(&old_names()).cloned().collect();
    for alias in aliases {
        let name = format!("{}:{}", alias.namespace, alias.name);
        for proof in &alias.proof {
            assert!(
                known.contains(&full(proof)),
                "{name}: unlisted proof {}",
                full(proof)
            );
        }
        if alias.namespace == "com.apple.iTunes" {
            assert!(alias.never_move || !alias.proof.is_empty(), "{name}");
        }
    }
}

/// The text of each `const` string in a source file, with the const's name.
fn string_consts(source: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in source.lines() {
        let line = line.trim().trim_start_matches("pub ");
        let Some(rest) = line.strip_prefix("const ") else {
            continue;
        };
        let Some((name, rest)) = rest.split_once(": &str = \"") else {
            continue;
        };
        let Some((value, _)) = rest.split_once('"') else {
            continue;
        };
        out.push((name.to_string(), value.to_string()));
    }
    out
}

fn listed_bare_names() -> BTreeSet<String> {
    bundled()
        .all_atoms()
        .iter()
        .map(|a| a.name.to_string())
        .collect()
}

#[test]
fn every_name_constant_is_listed() {
    let consts = string_consts(&read("src/names.rs"));
    assert!(consts.len() > 30, "the scan found too few constants");
    let listed = listed_bare_names();
    let missing: Vec<_> = consts
        .iter()
        .filter(|(name, _)| !name.ends_with("_NAMESPACE") && !name.ends_with("_VALUE"))
        .filter(|(_, value)| !listed.contains(value))
        .collect();
    assert!(missing.is_empty(), "not in tags.toml: {missing:?}");
}

/// Every file under `src`, in folders too.
fn source_files() -> Vec<std::path::PathBuf> {
    let mut folders = vec![manifest("src")];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

#[test]
fn no_source_file_types_a_tag_name_by_hand() {
    for path in source_files() {
        let source = std::fs::read_to_string(&path).unwrap();
        // Code before the unit tests only.
        let code = source.split("#[cfg(test)]").next().unwrap();
        let squashed: String = code.split_whitespace().collect();
        for call in ["FreeformIdent::new_static(", "FreeformIdent::new_borrowed("] {
            for part in squashed.split(call).skip(1) {
                let args = part.split(')').next().unwrap();
                assert!(
                    !args.contains('"'),
                    "{}: use a constant from names.rs, not {args}",
                    path.display()
                );
            }
        }
    }
}

/// `meedya-tags-extended` keeps its own constants; they must be listed too.
#[test]
fn every_extended_crate_meedya_name_is_listed() {
    let listed = listed_bare_names();
    let mut found = 0;
    for entry in std::fs::read_dir(manifest("../meedya-tags-extended/src")).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        for (name, value) in string_consts(&source) {
            let is_tag = (name.starts_with("ATOM_") && name != "ATOM_PREFIX")
                || name.starts_with("GENERIC_")
                || (name.starts_with("MIK_") && name.ends_with("_ATOM"));
            if is_tag {
                found += 1;
                assert!(
                    listed.contains(&value),
                    "{}: {name} = {value} is not in tags.toml",
                    path.display()
                );
            }
        }
    }
    assert!(found >= 25, "the scan found only {found} constants");
    // The one family of names built at run time.
    assert!(bundled().local_tags.iter().any(|t| t
        .name_pattern
        .as_ref()
        .is_some_and(|p| p.name == "QuickTag{Category}")));
}

#[test]
fn both_loaders_load_the_bundled_file_and_agree() {
    let a = bundled();
    let b = registry::load_tag_registry();
    assert_eq!(a.schema_version, 2);

    let pairs = [
        (&a.album_tags, &b.album_tags),
        (&a.track_tags, &b.track_tags),
        (&a.itunes_tags, &b.itunes_tags),
    ];
    for (lofty, mp4) in pairs {
        assert_eq!(lofty.len(), mp4.len());
        for (x, y) in lofty.iter().zip(mp4) {
            assert_eq!(x.id, y.id);
            assert_eq!(x.json_path, y.json_path);
            assert_eq!(x.fallback_paths, y.fallback_paths);
            assert_eq!(x.value_type, y.value_type);
            assert_eq!(x.auto_write, y.auto_write);
            assert_eq!(x.writes_standard, y.writes_standard);
            assert_eq!(x.read_aliases, y.read_aliases);
            assert_eq!(x.standard, y.standard);
            assert_eq!(x.description, y.description);
            assert_eq!(x.platform, y.platform);
            assert_eq!(x.fills_standard, y.fills_standard);
            assert_eq!(x.former_list, y.former_list);
            let xa: Vec<String> = x.atoms.iter().map(full).collect();
            let ya: Vec<String> = y
                .atoms
                .iter()
                .map(|t| format!("{}:{}", t.namespace, t.name))
                .collect();
            assert_eq!(xa, ya);
        }
    }
    assert_eq!(a.local_tags.len(), b.local_tags.len());
    assert_eq!(a.all_atoms(), registry::all_atoms());
}

#[test]
fn only_these_entries_are_left_to_the_app() {
    let app: Vec<&str> = bundled()
        .album_tags
        .iter()
        .chain(&bundled().track_tags)
        .filter(|d| !d.auto_write)
        .map(|d| d.id.as_str())
        .collect();
    assert_eq!(
        app,
        [
            "apple_music_album_id",
            "apple_music_former_album_ids",
            "last_modified_date",
            "apple_music_former_song_ids",
            "apple_music_song_id",
        ]
    );
}

// ------------------------------------------------------------
// Platform names (D-011)
// ------------------------------------------------------------

/// The platform whose prefix a name starts with, longest prefix first
/// (`YouTubeMusic` before `YouTube`). Capitals are ignored.
fn platform_of_name(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    bundled()
        .platforms
        .iter()
        .filter(|(_, prefix)| lower.starts_with(&prefix.to_lowercase()))
        .max_by_key(|(_, prefix)| prefix.len())
        .map(|(key, _)| Platform::from_key(key).expect("a known platform").key())
}

/// (section, id, platform, `MeedyaMeta` names and patterns) of every entry.
fn entries() -> Vec<(&'static str, String, Option<String>, Vec<String>)> {
    let r = bundled();
    let ours = |atoms: &[AtomTarget]| {
        atoms
            .iter()
            .filter(|a| a.namespace == "MeedyaMeta")
            .map(|a| a.name.clone())
            .collect::<Vec<_>>()
    };
    let mut out = Vec::new();
    for (section, defs) in [
        ("album", &r.album_tags),
        ("track", &r.track_tags),
        ("itunes", &r.itunes_tags),
    ] {
        for d in defs {
            out.push((section, d.id.clone(), d.platform.clone(), ours(&d.atoms)));
        }
    }
    for d in &r.local_tags {
        let mut atoms = d.atoms.clone();
        atoms.extend(d.name_pattern.clone());
        out.push(("local", d.id.clone(), d.platform.clone(), ours(&atoms)));
    }
    out
}

#[test]
fn every_platform_specific_name_begins_with_its_platform() {
    for (section, id, platform, names) in entries() {
        let entry = format!("{section}.{id}");
        if section == "local" && names.is_empty() {
            continue;
        }
        let platform = platform.unwrap_or_else(|| panic!("{entry} does not say its platform"));
        match platform.as_str() {
            "neutral" => {
                for name in &names {
                    assert!(
                        platform_of_name(name).is_none()
                            && !name.to_lowercase().starts_with("apple"),
                        "{entry}: {name} names a platform but is marked neutral"
                    );
                }
            }
            "by_name" => {
                for name in &names {
                    assert!(
                        name.starts_with("SongLink") && name.ends_with("Url"),
                        "{entry}: {name}"
                    );
                }
            }
            key => {
                let prefix = Platform::from_key(key)
                    .unwrap_or_else(|| panic!("{entry}: unknown platform {key}"))
                    .prefix();
                for name in &names {
                    let field = name.strip_prefix(prefix);
                    assert!(
                        field.is_some_and(|f| f.starts_with(|c: char| c.is_ascii_uppercase()))
                            && platform_of_name(name) == Some(key),
                        "{entry}: {name} must be {prefix}<Field>"
                    );
                }
                // The one entry whose MeedyaMeta equivalent is another entry.
                assert!(
                    !names.is_empty() || entry == "track.song_id",
                    "{entry} writes no MeedyaMeta name"
                );
            }
        }
    }
}

#[test]
fn what_a_platform_returns_is_marked_with_it_unless_known_neutral() {
    for (section, id, platform, _) in entries() {
        let platform = platform.unwrap_or_default();
        match section {
            "album" | "track" => {
                let neutral = ["last_modified_date", "isrc"].contains(&id.as_str());
                let wanted = if neutral { "neutral" } else { "apple_music" };
                assert_eq!(platform, wanted, "{section}.{id}");
            }
            "itunes" => assert_eq!(platform, "itunes_store", "{section}.{id}"),
            _ => {}
        }
    }
    assert!(!bundled().itunes_tags.is_empty());
}

#[test]
fn no_live_name_of_ours_begins_with_a_bare_apple() {
    for atom in bundled().all_atoms() {
        if !atom.is_alias && atom.namespace == "MeedyaMeta" && atom.name.starts_with("Apple") {
            assert!(atom.name.starts_with("AppleMusic"), "{}", atom.name);
        }
    }
}

// ------------------------------------------------------------
// Golden file and the generated tables in docs/tags.md
// ------------------------------------------------------------

/// One line per name, so any rename shows up as a reviewed difference.
fn golden() -> String {
    let r = bundled();
    let mut lines = Vec::new();
    let mut add = |entry: String, atoms: &[AtomTarget], aliases: &[ReadAlias]| {
        for a in atoms {
            lines.push(format!("{entry} writes {}", full(a)));
        }
        for a in aliases {
            let to = if a.never_move {
                "(recognised only)".to_string()
            } else if a.to.is_empty() {
                "(removed, value known wrong)".to_string()
            } else {
                a.to.iter().map(full).collect::<Vec<_>>().join(" + ")
            };
            let mut line = format!("{entry} old {}:{} -> {to}", a.namespace, a.name);
            if !a.proof.is_empty() {
                let proof: Vec<_> = a.proof.iter().map(full).collect();
                write!(line, " [proof {}]", proof.join(" or ")).unwrap();
            }
            if let Some(former) = &a.former_ids {
                write!(line, " [else into {}]", full(former)).unwrap();
            }
            lines.push(line);
        }
    };
    for d in &r.album_tags {
        add(format!("album.{}", d.id), &d.atoms, &d.read_aliases);
    }
    for d in &r.track_tags {
        add(format!("track.{}", d.id), &d.atoms, &d.read_aliases);
    }
    for d in &r.itunes_tags {
        add(format!("itunes.{}", d.id), &d.atoms, &d.read_aliases);
    }
    for d in &r.local_tags {
        let mut atoms = d.atoms.clone();
        atoms.extend(d.name_pattern.clone());
        add(format!("local.{}", d.id), &atoms, &d.read_aliases);
    }
    for d in r
        .album_tags
        .iter()
        .chain(&r.track_tags)
        .chain(&r.itunes_tags)
    {
        for standard in &d.fills_standard {
            lines.push(format!("{} fills {standard} when empty", d.id));
        }
    }
    lines.join("\n") + "\n"
}

/// A tag name as the tables print it: always with the whole group name.
fn shown(namespace: &str, name: &str) -> String {
    format!("`{namespace}:{name}`")
}

/// No document may shorten a tag group's name (D-010).
#[test]
fn no_document_abbreviates_a_tag_group() {
    let docs = manifest("../../docs");
    let mut files = vec![manifest("../../README.md"), manifest("tags.toml")];
    for folder in [docs.clone(), docs.join("decisions")] {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "md") {
                files.push(path);
            }
        }
    }
    for path in files {
        let text = std::fs::read_to_string(&path).unwrap();
        for short in [["m", "m:"].concat(), ["i", "t:"].concat()] {
            for (at, _) in text.match_indices(&short) {
                let before = text[..at].chars().next_back();
                // Not an abbreviation: part of a longer word ("unit:"), the
                // English word before a space, or a time such as "[mm:ss.xx]".
                let a_word = before.is_some_and(char::is_alphanumeric);
                let after = &text[at + short.len()..];
                let no_name = after.chars().next().is_none_or(char::is_whitespace);
                assert!(
                    a_word || no_name || after.starts_with("ss"),
                    "{}: write the group name in full near {:?}",
                    path.display(),
                    after.chars().take(30).collect::<String>()
                );
            }
        }
    }
}

fn list(items: impl IntoIterator<Item = String>) -> String {
    let joined = items.into_iter().collect::<Vec<_>>().join("<br>");
    if joined.is_empty() {
        "-".into()
    } else {
        joined
    }
}

fn tables() -> String {
    let r = bundled();
    let names = |atoms: &[AtomTarget]| list(atoms.iter().map(|a| shown(&a.namespace, &a.name)));
    let olds = |aliases: &[ReadAlias]| {
        list(aliases.iter().map(|a| {
            let old = shown(&a.namespace, &a.name);
            if a.never_move {
                return format!("{old}: recognised only, never moved or removed");
            }
            let mut to = if a.to.is_empty() {
                "removed, value known wrong".to_string()
            } else {
                a.to.iter()
                    .map(|t| shown(&t.namespace, &t.name))
                    .collect::<Vec<_>>()
                    .join(" + ")
            };
            if let Some(f) = &a.former_ids {
                let former = shown(&f.namespace, &f.name);
                write!(
                    to,
                    " (added to {former} if a different ID is already there)"
                )
                .unwrap();
            }
            if !a.proof.is_empty() {
                let proof: Vec<_> = a
                    .proof
                    .iter()
                    .map(|p| shown(&p.namespace, &p.name))
                    .collect();
                write!(to, ". Proof needed: {}", proof.join(" or ")).unwrap();
            }
            format!("{old} → {to}")
        }))
    };
    let mut out = String::new();
    for (title, defs) in [
        ("Album tags (Apple Music)", &r.album_tags),
        ("Track tags (Apple Music)", &r.track_tags),
        ("Track tags (iTunes Store lookup)", &r.itunes_tags),
    ] {
        writeln!(out, "## {title}\n").unwrap();
        writeln!(
            out,
            "| id | Platform | Written | JSON source | Written by | Standard atom | Old names → new |"
        )
        .unwrap();
        writeln!(out, "|---|---|---|---|---|---|---|").unwrap();
        for d in defs {
            let source = list(
                std::iter::once(&d.json_path)
                    .chain(&d.fallback_paths)
                    .map(|p| format!("`{p}`")),
            );
            writeln!(
                out,
                "| {} | {} | {} | {source} | {} | {} | {} |",
                d.id,
                d.platform.as_deref().unwrap_or("-"),
                names(&d.atoms),
                if d.auto_write { "library" } else { "app" },
                list(
                    d.writes_standard
                        .iter()
                        .map(|s| format!("`{s}` (set)"))
                        .chain(
                            d.fills_standard
                                .iter()
                                .map(|s| format!("`{s}` (filled when empty)"))
                        )
                        .chain(
                            d.standard
                                .iter()
                                .filter(|s| !d.fills_standard.contains(s)
                                    && d.writes_standard.as_ref() != Some(s))
                                .map(|s| format!("`{s}` (not written)"))
                        )
                ),
                olds(&d.read_aliases),
            )
            .unwrap();
        }
        writeln!(out).unwrap();
    }
    writeln!(out, "## Tags not read from the API JSON\n").unwrap();
    writeln!(
        out,
        "| id | Written | Value | Source | Old names → new | Notes |"
    )
    .unwrap();
    writeln!(out, "|---|---|---|---|---|---|").unwrap();
    for d in &r.local_tags {
        let mut atoms = d.atoms.clone();
        atoms.extend(d.name_pattern.clone());
        writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} |",
            d.id,
            names(&atoms),
            d.value,
            d.source,
            olds(&d.read_aliases),
            d.description.as_deref().unwrap_or("-"),
        )
        .unwrap();
    }
    out
}

fn check_generated(path: &str, wanted: String) {
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(manifest(path), wanted).unwrap();
        return;
    }
    assert!(
        read(path) == wanted,
        "{path} is out of step with tags.toml. If the change is intended run \
         `UPDATE_GOLDEN=1 cargo test -p meedya-metadata --test registry_guard` \
         and review the difference."
    );
}

#[test]
fn golden_file_lists_every_name() {
    check_generated("tests/golden/tag-names.txt", golden());
}

#[test]
fn docs_tables_match_the_list() {
    const PATH: &str = "../../docs/tags.md";
    const MARKER: &str = "<!-- generated from tags.toml: do not edit below this line -->\n";
    let doc = read(PATH);
    let (prose, _) = doc.split_once(MARKER).expect("marker line in docs/tags.md");
    check_generated(PATH, format!("{prose}{MARKER}\n{}", tables()));
}

/// Apps must keep working when a later release adds a case.
#[test]
fn every_public_enum_leaves_room_for_new_cases() {
    for path in source_files() {
        let source = std::fs::read_to_string(&path).unwrap();
        let mut marked = false;
        for line in source.lines() {
            let line = line.trim();
            if line == "#[non_exhaustive]" {
                marked = true;
            } else if line.starts_with("pub enum ") {
                assert!(marked, "{}: {line} needs #[non_exhaustive]", path.display());
                marked = false;
            } else if line.is_empty() {
                marked = false;
            }
        }
    }
}

// ------------------------------------------------------------
// Names written to MP4 files by `itunes_atom_name` (D-040)
// ------------------------------------------------------------

/// Every quoted name in `CommonTag::itunes_atom_name` must be listed in
/// `tags.toml` (in the `itunes` group, spelled exactly the same). A name typed
/// by hand there is a name the master list does not know, which breaks the rule
/// that every label lives in that list.
#[test]
fn no_hand_typed_name_in_itunes_atom_name_is_unlisted() {
    let source = read("src/common_tags.rs");
    let start = source
        .find("pub fn itunes_atom_name")
        .expect("itunes_atom_name moved: update this test");
    let body = &source[start..];
    let end = body.find("pub fn vorbis_comment_name").unwrap();
    let body = &body[..end];
    let listed: BTreeSet<String> = bundled()
        .all_atoms()
        .iter()
        .filter(|a| a.namespace == "com.apple.iTunes" && !a.is_alias)
        .map(|a| a.name.to_string())
        .collect();
    // Plain field names that were typed here before the list covered this
    // function. Not part of the owner's decision of 21 December 2026 (D-040),
    // which listed twelve labels; whether to list these too is an open
    // question. The set may only shrink: a new name is never added to it.
    const LEFT_FOR_NOW: [&str; 14] = [
        "TITLE",
        "ARTIST",
        "ALBUMARTIST",
        "ALBUM",
        "GENRE",
        "DATE",
        "TRACKNUMBER",
        "DISCNUMBER",
        "TOTALDISCS",
        "COMPOSER",
        "COMMENT",
        "LYRICS",
        "DESCRIPTION",
        "ENCODER",
    ];
    let mut unlisted = Vec::new();
    for line in body.lines() {
        let code = line.split("//").next().unwrap();
        let mut parts = code.split('"');
        parts.next();
        while let Some(name) = parts.next() {
            if !listed.contains(name) && !LEFT_FOR_NOW.contains(&name) {
                unlisted.push(name.to_string());
            }
            parts.next();
        }
    }
    assert!(
        unlisted.is_empty(),
        "names typed by hand in itunes_atom_name but not in tags.toml: {unlisted:?}"
    );
}
