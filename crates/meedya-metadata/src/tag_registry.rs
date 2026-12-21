// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License.
//
// Config-driven tag registry.
// Extracted from MeedyaDL tag_registry.rs and MeedyaManager metadata/tag_registry.rs.
//
// Adding a new metadata tag requires only editing the TOML config —
// zero Rust code changes.
//
// This is the one parser of `tags.toml`; `registry.rs` (the mp4ameta surface)
// builds its types from [`TagRegistry::bundled`].

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use serde::Deserialize;

use crate::error::MetadataError;
use crate::names::{
    ALBUM_ARTIST_ATOM, BPM_ATOM, GENERIC_NAMESPACE, ITUNES_NAMESPACE, LYRICS_ATOM,
    MEEDYA_NAMESPACE, STANDARD_NAMESPACE,
};
use crate::platform::{Platform, BY_NAME, NEUTRAL};

/// The master tag list compiled into the library.
const BUNDLED_TAGS_TOML: &str = include_str!("../tags.toml");

static BUNDLED: LazyLock<TagRegistry> = LazyLock::new(|| {
    TagRegistry::from_toml(BUNDLED_TAGS_TOML).expect("Failed to parse compiled-in tags.toml")
});

// ============================================================
// Public Types
// ============================================================

/// Which scope a tag belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TagScope {
    /// Written to every file in a collection (same value per file).
    Album,
    /// Written per-track (matched by track/disc number).
    Track,
}

/// Complete tag registry containing album-scope and track-scope definitions.
#[derive(Debug, Clone)]
pub struct TagRegistry {
    /// Tags written to every track (same value per file).
    pub album_tags: Vec<TagDefinition>,
    /// Tags written per-track.
    pub track_tags: Vec<TagDefinition>,
    /// `[itunes.*]`: per-track tags from an iTunes Store lookup result.
    pub itunes_tags: Vec<TagDefinition>,
    /// `[platforms]`: platform key → the spelling its tag names begin with.
    pub platforms: BTreeMap<String, String>,
    /// Namespace aliases (e.g., "itunes" -> "com.apple.iTunes").
    pub namespaces: HashMap<String, String>,
    /// `[local.*]` entries: tags not read from the source JSON.
    pub local_tags: Vec<LocalTagDefinition>,
    /// `[registry] schema_version`; 1 when the file does not say.
    pub schema_version: u32,
}

/// A single tag definition.
#[derive(Debug, Clone)]
pub struct TagDefinition {
    /// Unique identifier (e.g., "content_rating", "isrc").
    pub id: String,
    /// Dot-separated path into the source JSON (e.g., "attributes.isrc").
    pub json_path: String,
    /// How to convert the JSON value to a UTF-8 string.
    pub value_type: TagValueType,
    /// Target atoms to write this value to.
    pub atoms: Vec<AtomTarget>,
    /// Paths tried in order when `json_path` gives no value.
    pub fallback_paths: Vec<String>,
    /// `false`: the automatic pass skips this entry; the app writes it.
    pub auto_write: bool,
    /// A standard atom the writer also sets (only `aART` is supported).
    pub writes_standard: Option<String>,
    /// Standard atoms given the same value when the file has none.
    pub fills_standard: Vec<String>,
    /// The list an ID this entry replaces is added to.
    pub former_list: Option<AtomTarget>,
    /// Whose names these are: a `[platforms]` key, "neutral" or "by_name".
    pub platform: Option<String>,
    /// Old names: accepted when reading, never written.
    pub read_aliases: Vec<ReadAlias>,
    /// Standard atoms with the same meaning (documentation only).
    pub standard: Vec<String>,
    /// Documentation only.
    pub description: Option<String>,
}

impl TagDefinition {
    /// The string this entry takes from `json`: `json_path` first, then each
    /// of `fallback_paths`. An empty string counts as no value.
    pub fn value_from(&self, json: &serde_json::Value) -> Option<String> {
        std::iter::once(&self.json_path)
            .chain(&self.fallback_paths)
            .filter_map(|path| crate::json_path::extract_json_value(json, path))
            .filter_map(|value| crate::json_path::value_to_string(&value, &self.value_type))
            .find(|s| !s.is_empty())
    }
}

/// An old tag name and what replaced it. See [`crate::migration`].
///
/// Exactly one of `to`, `known_wrong` and `never_move` is set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadAlias {
    /// Full namespace of the old name.
    pub namespace: String,
    /// The old name (case matters).
    pub name: String,
    /// The name(s) that replaced it.
    pub to: Vec<AtomTarget>,
    /// Set when the old value is known to be wrong and is not carried over.
    pub known_wrong: Option<KnownWrong>,
    /// Recognised when reading, but never moved or removed.
    pub never_move: bool,
    /// `MeedyaMeta` names, one of which must already hold the same value to
    /// show that a MeedyaSuite app wrote this name. Required for every
    /// `com.apple.iTunes` old name that moves: other programs use that
    /// namespace too.
    pub proof: Vec<AtomTarget>,
    /// A list name: when the new name already holds a different ID, the old
    /// ID is added to this list instead.
    pub former_ids: Option<AtomTarget>,
    /// Documentation only.
    pub note: Option<String>,
}

/// How to recognise an old value that is known to be wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum KnownWrong {
    /// The value is a JSON array written as text (a list of album IDs stored
    /// where a date belongs).
    JsonList,
}

/// A tag that is not read from the source JSON (`[local.<id>]`).
#[derive(Debug, Clone)]
pub struct LocalTagDefinition {
    pub id: String,
    /// "album" or "track".
    pub scope: TagScope,
    /// Fixed names. Empty when the entry only has a `name_pattern`.
    pub atoms: Vec<AtomTarget>,
    /// A family of names, with a `{Placeholder}` in the name.
    pub name_pattern: Option<AtomTarget>,
    /// What the value looks like.
    pub value: String,
    /// Where the value comes from.
    pub source: String,
    pub description: Option<String>,
    /// Whose names these are: a `[platforms]` key, "neutral" or "by_name".
    pub platform: Option<String>,
    /// Old names: accepted when reading, never written.
    pub read_aliases: Vec<ReadAlias>,
}

/// One name in the master list, for readers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownAtom<'a> {
    pub namespace: &'a str,
    pub name: &'a str,
    /// The id of the entry that lists it.
    pub entry_id: &'a str,
    pub scope: TagScope,
    /// `true` for an old name (read, never written).
    pub is_alias: bool,
}

/// Rules for converting a JSON value to a metadata string.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TagValueType {
    /// Direct string value.
    String,
    /// JSON bool -> "true" or "false".
    Bool,
    /// JSON number -> decimal string (u32 range).
    U32,
    /// JSON number -> decimal string (u64 range).
    U64,
    /// JSON array of strings -> comma-separated.
    Array,
    /// First element of a JSON string array.
    FirstOfArray,
    /// A date or date-time, written as UTC `YYYY-MM-DDTHH:MM:SSZ`. Anything
    /// unreadable gives no value.
    UtcDateTime,
}

/// A target metadata atom/field (namespace + name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtomTarget {
    /// Full namespace string (e.g., "com.apple.iTunes" or "MeedyaMeta").
    pub namespace: String,
    /// Atom/field name (e.g., "ISRC", "AlbumReleaseDate").
    pub name: String,
}

// ============================================================
// TOML deserialization types (private)
// ============================================================

#[derive(Deserialize)]
struct RawTagsToml {
    #[serde(default)]
    registry: RawRegistryTable,
    #[serde(default)]
    namespaces: HashMap<String, String>,
    #[serde(default)]
    platforms: BTreeMap<String, String>,
    #[serde(default)]
    itunes: HashMap<String, RawTagDefinition>,
    #[serde(default)]
    album: HashMap<String, RawTagDefinition>,
    #[serde(default)]
    track: HashMap<String, RawTagDefinition>,
    #[serde(default)]
    local: HashMap<String, RawLocalDefinition>,
}

#[derive(Deserialize, Default)]
struct RawRegistryTable {
    schema_version: Option<u32>,
}

#[derive(Deserialize)]
struct RawTagDefinition {
    json_path: String,
    value_type: String,
    atoms: Vec<RawAtom>,
    #[serde(default)]
    fallback_paths: Vec<String>,
    auto_write: Option<bool>,
    writes_standard: Option<String>,
    #[serde(default)]
    fills_standard: Vec<String>,
    former_list: Option<RawAtom>,
    platform: Option<String>,
    #[serde(default)]
    read_aliases: Vec<RawAlias>,
    #[serde(default)]
    standard: Vec<String>,
    description: Option<String>,
}

#[derive(Deserialize)]
struct RawLocalDefinition {
    scope: String,
    #[serde(default)]
    atoms: Vec<RawAtom>,
    name_pattern: Option<RawAtom>,
    value: String,
    source: String,
    description: Option<String>,
    platform: Option<String>,
    #[serde(default)]
    read_aliases: Vec<RawAlias>,
}

#[derive(Deserialize)]
struct RawAtom {
    namespace: String,
    name: String,
}

#[derive(Deserialize)]
struct RawAlias {
    namespace: String,
    name: String,
    #[serde(default)]
    to: Vec<RawAtom>,
    known_wrong: Option<String>,
    #[serde(default)]
    never_move: bool,
    #[serde(default)]
    proof: Vec<RawAtom>,
    former_ids: Option<RawAtom>,
    note: Option<String>,
}

// ============================================================
// Default namespace aliases
// ============================================================

/// Standard namespace aliases used across MeedyaSuite apps.
fn default_namespaces() -> HashMap<String, String> {
    let mut m = HashMap::new();
    m.insert("itunes".into(), ITUNES_NAMESPACE.into());
    m.insert("meedya".into(), MEEDYA_NAMESPACE.into());
    m
}

// ============================================================
// Loading
// ============================================================

impl TagRegistry {
    /// The master tag list compiled into this library.
    pub fn bundled() -> &'static TagRegistry {
        &BUNDLED
    }

    /// Every name in the list, old names included, for code that reads files.
    /// Families of names (`name_pattern`) are not listed.
    pub fn all_atoms(&self) -> Vec<KnownAtom<'_>> {
        let json = self
            .album_tags
            .iter()
            .map(|d| (TagScope::Album, d))
            .chain(
                self.track_tags
                    .iter()
                    .chain(&self.itunes_tags)
                    .map(|d| (TagScope::Track, d)),
            )
            .map(|(scope, d)| (d.id.as_str(), scope, &d.atoms, &d.read_aliases));
        let local = self
            .local_tags
            .iter()
            .map(|d| (d.id.as_str(), d.scope, &d.atoms, &d.read_aliases));

        let mut out = Vec::new();
        for (entry_id, scope, atoms, aliases) in json.chain(local) {
            out.extend(atoms.iter().map(|a| KnownAtom {
                namespace: &a.namespace,
                name: &a.name,
                entry_id,
                scope,
                is_alias: false,
            }));
            out.extend(aliases.iter().map(|a| KnownAtom {
                namespace: &a.namespace,
                name: &a.name,
                entry_id,
                scope,
                is_alias: true,
            }));
        }
        out
    }

    /// Parse a tag registry from TOML content.
    ///
    /// The TOML should have optional `[namespaces]`, `[album.*]`, and
    /// `[track.*]` sections. See the `tags.toml` bundled with MeedyaDL
    /// for the canonical format.
    pub fn from_toml(toml_content: &str) -> Result<Self, MetadataError> {
        let raw: RawTagsToml = toml::from_str(toml_content)
            .map_err(|e| MetadataError::RegistryParseError(e.to_string()))?;

        // Merge user-defined namespaces with defaults
        let mut namespaces = default_namespaces();
        for (alias, full) in &raw.namespaces {
            namespaces.insert(alias.clone(), full.clone());
        }

        let mut album_tags: Vec<TagDefinition> = raw
            .album
            .into_iter()
            .map(|(id, def)| convert_definition(id, def, &namespaces))
            .collect::<Result<_, _>>()?;
        album_tags.sort_by(|a, b| a.id.cmp(&b.id));

        let mut track_tags: Vec<TagDefinition> = raw
            .track
            .into_iter()
            .map(|(id, def)| convert_definition(id, def, &namespaces))
            .collect::<Result<_, _>>()?;
        track_tags.sort_by(|a, b| a.id.cmp(&b.id));

        let mut itunes_tags: Vec<TagDefinition> = raw
            .itunes
            .into_iter()
            .map(|(id, def)| convert_definition(id, def, &namespaces))
            .collect::<Result<_, _>>()?;
        itunes_tags.sort_by(|a, b| a.id.cmp(&b.id));

        let mut local_tags: Vec<LocalTagDefinition> = raw
            .local
            .into_iter()
            .map(|(id, def)| convert_local(id, def, &namespaces))
            .collect::<Result<_, _>>()?;
        local_tags.sort_by(|a, b| a.id.cmp(&b.id));

        Ok(TagRegistry {
            album_tags,
            track_tags,
            itunes_tags,
            platforms: raw.platforms,
            namespaces,
            local_tags,
            schema_version: raw.registry.schema_version.unwrap_or(1),
        })
    }

    /// Look up a tag definition by ID in either scope.
    pub fn find_tag(&self, id: &str) -> Option<(&TagDefinition, TagScope)> {
        self.album_tags
            .iter()
            .find(|t| t.id == id)
            .map(|t| (t, TagScope::Album))
            .or_else(|| {
                self.track_tags
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| (t, TagScope::Track))
            })
    }

    /// Get all JSON paths defined in the registry.
    ///
    /// Returns sorted `(scope, tag_id, json_path)` tuples.
    pub fn all_known_paths(&self) -> Vec<(TagScope, String, String)> {
        let mut paths = Vec::new();
        for def in &self.album_tags {
            paths.push((TagScope::Album, def.id.clone(), def.json_path.clone()));
        }
        for def in &self.track_tags {
            paths.push((TagScope::Track, def.id.clone(), def.json_path.clone()));
        }
        paths.sort_by(|a, b| a.1.cmp(&b.1));
        paths
    }

    /// Total number of tag definitions.
    pub fn len(&self) -> usize {
        self.album_tags.len() + self.track_tags.len()
    }

    /// Whether the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.album_tags.is_empty() && self.track_tags.is_empty()
    }
}

fn convert_definition(
    id: String,
    raw: RawTagDefinition,
    namespaces: &HashMap<String, String>,
) -> Result<TagDefinition, MetadataError> {
    let value_type = match raw.value_type.as_str() {
        "string" => TagValueType::String,
        "bool" => TagValueType::Bool,
        "u32" => TagValueType::U32,
        "u64" => TagValueType::U64,
        "array" => TagValueType::Array,
        "first_of_array" => TagValueType::FirstOfArray,
        "utc_datetime" => TagValueType::UtcDateTime,
        other => {
            return Err(MetadataError::UnknownValueType {
                tag_id: id,
                value_type: other.into(),
            })
        }
    };

    if let Some(bad) = raw
        .atoms
        .iter()
        .find(|a| a.namespace == STANDARD_NAMESPACE || a.namespace == GENERIC_NAMESPACE)
    {
        return Err(invalid(
            &id,
            format!("'{}' atoms belong in a [local.*] entry", bad.namespace),
        ));
    }
    if let Some(name) = raw.writes_standard.as_deref() {
        if name != ALBUM_ARTIST_ATOM {
            return Err(invalid(&id, format!("writes_standard cannot be '{name}'")));
        }
    }

    if let Some(bad) = raw
        .fills_standard
        .iter()
        .find(|a| !crate::writer::FILLABLE_ATOMS.contains(&a.as_str()))
    {
        return Err(invalid(&id, format!("fills_standard cannot be '{bad}'")));
    }

    Ok(TagDefinition {
        platform: check_platform(&id, raw.platform)?,
        fills_standard: raw.fills_standard,
        former_list: raw.former_list.map(|a| convert_atom(a, namespaces)),
        atoms: convert_atoms(raw.atoms, namespaces),
        read_aliases: convert_aliases(&id, raw.read_aliases, namespaces)?,
        id,
        json_path: raw.json_path,
        value_type,
        fallback_paths: raw.fallback_paths,
        auto_write: raw.auto_write.unwrap_or(true),
        writes_standard: raw.writes_standard,
        standard: raw.standard,
        description: raw.description,
    })
}

fn convert_local(
    id: String,
    raw: RawLocalDefinition,
    namespaces: &HashMap<String, String>,
) -> Result<LocalTagDefinition, MetadataError> {
    let scope = match raw.scope.as_str() {
        "album" => TagScope::Album,
        "track" => TagScope::Track,
        other => return Err(invalid(&id, format!("unknown scope '{other}'"))),
    };
    let atoms = convert_atoms(raw.atoms, namespaces);
    if atoms.is_empty() && raw.name_pattern.is_none() {
        return Err(invalid(&id, "needs atoms or a name_pattern".into()));
    }
    for atom in &atoms {
        if atom.namespace == STANDARD_NAMESPACE
            && ![ALBUM_ARTIST_ATOM, LYRICS_ATOM, BPM_ATOM].contains(&atom.name.as_str())
        {
            return Err(invalid(
                &id,
                format!("unknown standard atom '{}'", atom.name),
            ));
        }
    }
    Ok(LocalTagDefinition {
        platform: check_platform(&id, raw.platform)?,
        read_aliases: convert_aliases(&id, raw.read_aliases, namespaces)?,
        id,
        scope,
        atoms,
        name_pattern: raw.name_pattern.map(|a| convert_atom(a, namespaces)),
        value: raw.value,
        source: raw.source,
        description: raw.description,
    })
}

fn check_platform(id: &str, value: Option<String>) -> Result<Option<String>, MetadataError> {
    match value.as_deref() {
        None | Some(NEUTRAL) | Some(BY_NAME) => Ok(value),
        Some(key) if Platform::from_key(key).is_some() => Ok(value),
        Some(other) => Err(invalid(id, format!("unknown platform '{other}'"))),
    }
}

fn convert_atom(raw: RawAtom, namespaces: &HashMap<String, String>) -> AtomTarget {
    AtomTarget {
        namespace: namespaces
            .get(&raw.namespace)
            .cloned()
            .unwrap_or(raw.namespace),
        name: raw.name,
    }
}

fn convert_atoms(raw: Vec<RawAtom>, namespaces: &HashMap<String, String>) -> Vec<AtomTarget> {
    raw.into_iter()
        .map(|a| convert_atom(a, namespaces))
        .collect()
}

fn convert_aliases(
    id: &str,
    raw: Vec<RawAlias>,
    namespaces: &HashMap<String, String>,
) -> Result<Vec<ReadAlias>, MetadataError> {
    raw.into_iter()
        .map(|alias| {
            let known_wrong = match alias.known_wrong.as_deref() {
                None => None,
                Some("json_list") => Some(KnownWrong::JsonList),
                Some(other) => return Err(invalid(id, format!("unknown known_wrong '{other}'"))),
            };
            let to = convert_atoms(alias.to, namespaces);
            let proof = convert_atoms(alias.proof, namespaces);
            let former_ids = alias.former_ids.map(|a| convert_atom(a, namespaces));
            let namespace = namespaces
                .get(&alias.namespace)
                .cloned()
                .unwrap_or(alias.namespace);
            let bad = |reason: &str| Err(invalid(id, format!("alias '{}' {reason}", alias.name)));

            let actions = [!to.is_empty(), known_wrong.is_some(), alias.never_move];
            if actions.iter().filter(|set| **set).count() != 1 {
                return bad("needs exactly one of `to`, `known_wrong` and `never_move`");
            }
            if to
                .iter()
                .chain(&former_ids)
                .any(|t| t.namespace == STANDARD_NAMESPACE)
            {
                // A migration never creates a standard atom.
                return bad("cannot move to a standard atom");
            }
            if proof.iter().any(|p| p.namespace != MEEDYA_NAMESPACE) {
                return bad("can only take proof from MeedyaMeta");
            }
            if namespace == ITUNES_NAMESPACE && !alias.never_move && proof.is_empty() {
                return bad("is in com.apple.iTunes, so it needs `proof` or `never_move`");
            }
            if former_ids.is_some() && to.len() != 1 {
                return bad("with `former_ids` needs exactly one name in `to`");
            }
            Ok(ReadAlias {
                namespace,
                name: alias.name,
                to,
                known_wrong,
                never_move: alias.never_move,
                proof,
                former_ids,
                note: alias.note,
            })
        })
        .collect()
}

fn invalid(id: &str, reason: String) -> MetadataError {
    MetadataError::RegistryParseError(format!("tag '{id}': {reason}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_TOML: &str = r#"
[namespaces]
itunes = "com.apple.iTunes"
meedya = "MeedyaMeta"
custom = "com.example.custom"

[album.upc]
json_path = "attributes.upc"
value_type = "string"
atoms = [
    { namespace = "itunes", name = "UPC" },
    { namespace = "itunes", name = "Barcode" },
    { namespace = "meedya", name = "AppleUPC" },
]

[album.genre]
json_path = "attributes.genreNames"
value_type = "first_of_array"
atoms = [
    { namespace = "itunes", name = "AlbumGenre" },
]

[album.track_count]
json_path = "attributes.trackCount"
value_type = "u32"
atoms = [
    { namespace = "itunes", name = "TOTALTRACKS" },
]

[track.isrc]
json_path = "attributes.isrc"
value_type = "string"
atoms = [
    { namespace = "itunes", name = "ISRC" },
]

[track.duration_in_millis]
json_path = "attributes.durationInMillis"
value_type = "u64"
atoms = [
    { namespace = "itunes", name = "DurationMs" },
]

[track.custom_tag]
json_path = "attributes.custom"
value_type = "string"
atoms = [
    { namespace = "custom", name = "MyTag" },
]
"#;

    #[test]
    fn parse_sample_registry() {
        let registry = TagRegistry::from_toml(SAMPLE_TOML).unwrap();
        assert_eq!(registry.album_tags.len(), 3);
        assert_eq!(registry.track_tags.len(), 3);
        assert_eq!(registry.len(), 6);
    }

    #[test]
    fn namespace_resolution() {
        let registry = TagRegistry::from_toml(SAMPLE_TOML).unwrap();
        let (upc, scope) = registry.find_tag("upc").unwrap();
        assert_eq!(scope, TagScope::Album);
        assert_eq!(upc.atoms[0].namespace, "com.apple.iTunes");
        assert_eq!(upc.atoms[2].namespace, "MeedyaMeta");
    }

    #[test]
    fn custom_namespace_resolution() {
        let registry = TagRegistry::from_toml(SAMPLE_TOML).unwrap();
        let (tag, _) = registry.find_tag("custom_tag").unwrap();
        assert_eq!(tag.atoms[0].namespace, "com.example.custom");
    }

    #[test]
    fn upc_has_three_atoms() {
        let registry = TagRegistry::from_toml(SAMPLE_TOML).unwrap();
        let (upc, _) = registry.find_tag("upc").unwrap();
        assert_eq!(upc.atoms.len(), 3);
        assert_eq!(upc.value_type, TagValueType::String);
    }

    #[test]
    fn isrc_is_track_scope() {
        let registry = TagRegistry::from_toml(SAMPLE_TOML).unwrap();
        let (_, scope) = registry.find_tag("isrc").unwrap();
        assert_eq!(scope, TagScope::Track);
    }

    #[test]
    fn all_known_paths_covers_both_scopes() {
        let registry = TagRegistry::from_toml(SAMPLE_TOML).unwrap();
        let paths = registry.all_known_paths();
        assert_eq!(paths.len(), 6);
        assert!(paths.iter().any(|(s, _, _)| *s == TagScope::Album));
        assert!(paths.iter().any(|(s, _, _)| *s == TagScope::Track));
    }

    #[test]
    fn sorted_output() {
        let registry = TagRegistry::from_toml(SAMPLE_TOML).unwrap();
        let ids: Vec<&str> = registry.album_tags.iter().map(|t| t.id.as_str()).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted, "album_tags should be sorted by id");
    }

    #[test]
    fn unknown_value_type_errors() {
        let bad_toml = r#"
[track.bad]
json_path = "x"
value_type = "invalid_type"
atoms = [{ namespace = "itunes", name = "X" }]
"#;
        let result = TagRegistry::from_toml(bad_toml);
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("invalid_type"));
    }
}
