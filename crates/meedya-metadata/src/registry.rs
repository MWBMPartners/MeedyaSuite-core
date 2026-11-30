// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Metadata tag registry — config-driven tag definitions from tags.toml
//
// Loads tag definitions from the compiled-in `tags.toml` file and provides
// functions to extract values from raw API JSON responses and convert them
// to MP4 freeform atom strings.
//
// Adding a new metadata tag requires only editing `tags.toml` — zero Rust
// code changes.

use std::sync::LazyLock;

pub use crate::json_path::{extract_json_value, value_to_string};
pub use crate::names::{ITUNES_NAMESPACE, MEEDYA_NAMESPACE};
use crate::tag_registry::{self, KnownAtom};
pub use crate::tag_registry::{KnownWrong, LocalTagDefinition, ReadAlias, TagScope, TagValueType};

/// Lazily-loaded global tag registry. Parsed once on first access.
pub static TAG_REGISTRY: LazyLock<TagRegistry> = LazyLock::new(load_tag_registry);

// ============================================================
// Public Types
// ============================================================

/// Complete tag registry containing album-scope and track-scope definitions.
#[derive(Debug, Clone)]
pub struct TagRegistry {
    /// Tags written to every track in the album (same value per file).
    pub album_tags: Vec<TagDefinition>,
    /// Tags written per-track (matched by track/disc number).
    pub track_tags: Vec<TagDefinition>,
    /// Per-track tags from an iTunes Store lookup result.
    pub itunes_tags: Vec<TagDefinition>,
    /// Tags not read from the API JSON.
    pub local_tags: Vec<LocalTagDefinition>,
}

/// Every name in the master list, old names included, for code that reads
/// files. Families of names (`name_pattern`) are not listed.
pub fn all_atoms() -> Vec<KnownAtom<'static>> {
    tag_registry::TagRegistry::bundled().all_atoms()
}

/// A single tag definition from tags.toml.
#[derive(Debug, Clone)]
pub struct TagDefinition {
    /// Unique identifier (e.g., "content_rating", "isrc").
    pub id: String,
    /// Dot-separated path into the raw API JSON (e.g., "attributes.isrc").
    pub json_path: String,
    /// How to convert the JSON value to a UTF-8 string.
    pub value_type: TagValueType,
    /// Freeform atoms to write this value to.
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
    pub former_list: Option<tag_registry::AtomTarget>,
    /// Whose names these are: a platform key, "neutral" or "by_name".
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
            .filter_map(|path| extract_json_value(json, path))
            .filter_map(|value| value_to_string(&value, &self.value_type))
            .find(|s| !s.is_empty())
    }
}

/// A target freeform atom (namespace + name).
#[derive(Debug, Clone)]
pub struct AtomTarget {
    /// Full namespace string (e.g., "com.apple.iTunes" or "MeedyaMeta").
    pub namespace: &'static str,
    /// Atom name (e.g., "ISRC", "AppleMusicReleaseDate").
    pub name: String,
}

// ============================================================
// Loading
// ============================================================

/// Load the compiled-in tags.toml into a `TagRegistry`.
///
/// Prefer using the `TAG_REGISTRY` static for cached access.
pub fn load_tag_registry() -> TagRegistry {
    let bundled = tag_registry::TagRegistry::bundled();
    TagRegistry {
        album_tags: bundled.album_tags.iter().map(convert_definition).collect(),
        track_tags: bundled.track_tags.iter().map(convert_definition).collect(),
        itunes_tags: bundled.itunes_tags.iter().map(convert_definition).collect(),
        local_tags: bundled.local_tags.clone(),
    }
}

fn convert_definition(def: &tag_registry::TagDefinition) -> TagDefinition {
    let atoms = def
        .atoms
        .iter()
        .map(|atom| AtomTarget {
            namespace: match atom.namespace.as_str() {
                ITUNES_NAMESPACE => ITUNES_NAMESPACE,
                MEEDYA_NAMESPACE => MEEDYA_NAMESPACE,
                other => panic!(
                    "Unknown namespace '{other}' in tags.toml for tag '{}' \
                     (expected 'itunes' or 'meedya')",
                    def.id
                ),
            },
            name: atom.name.clone(),
        })
        .collect();

    TagDefinition {
        id: def.id.clone(),
        json_path: def.json_path.clone(),
        value_type: def.value_type.clone(),
        atoms,
        fallback_paths: def.fallback_paths.clone(),
        auto_write: def.auto_write,
        writes_standard: def.writes_standard.clone(),
        fills_standard: def.fills_standard.clone(),
        former_list: def.former_list.clone(),
        platform: def.platform.clone(),
        read_aliases: def.read_aliases.clone(),
        standard: def.standard.clone(),
        description: def.description.clone(),
    }
}

// ============================================================
// Query Functions
// ============================================================

/// Get all JSON paths defined in the tag registry (for audit diffing).
///
/// Returns a sorted list of `(scope, tag_id, json_path)` tuples.
pub fn all_known_paths(registry: &TagRegistry) -> Vec<(String, String, String)> {
    let mut paths: Vec<(String, String, String)> = Vec::new();

    for def in &registry.album_tags {
        paths.push(("album".to_string(), def.id.clone(), def.json_path.clone()));
    }
    for def in &registry.track_tags {
        paths.push(("track".to_string(), def.id.clone(), def.json_path.clone()));
    }

    paths.sort();
    paths
}

// ============================================================
// Unit Tests
// ============================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_tag_registry_parses_successfully() {
        let registry = load_tag_registry();
        assert!(
            !registry.album_tags.is_empty(),
            "Should have album tag definitions"
        );
        assert!(
            !registry.track_tags.is_empty(),
            "Should have track tag definitions"
        );
    }

    #[test]
    fn album_tags_count() {
        let registry = load_tag_registry();
        assert_eq!(registry.album_tags.len(), 19);
    }

    #[test]
    fn track_tags_count() {
        let registry = load_tag_registry();
        assert_eq!(registry.track_tags.len(), 16);
    }

    #[test]
    fn album_upc_has_three_atoms() {
        let registry = load_tag_registry();
        let upc = registry
            .album_tags
            .iter()
            .find(|t| t.id == "upc")
            .expect("upc tag should exist");
        assert_eq!(upc.atoms.len(), 3);
        assert!(upc.atoms.iter().any(|a| a.name == "BARCODE"));
        assert_eq!(upc.value_type, TagValueType::String);
    }

    #[test]
    fn track_isrc_has_one_atom() {
        let registry = load_tag_registry();
        let isrc = registry
            .track_tags
            .iter()
            .find(|t| t.id == "isrc")
            .expect("isrc tag should exist");
        assert_eq!(isrc.atoms.len(), 1);
        assert_eq!(isrc.atoms[0].namespace, ITUNES_NAMESPACE);
        assert_eq!(isrc.atoms[0].name, "ISRC");
    }

    #[test]
    fn track_song_id_has_two_atoms() {
        let registry = load_tag_registry();
        let song_id = registry
            .track_tags
            .iter()
            .find(|t| t.id == "song_id")
            .expect("song_id tag should exist");
        assert_eq!(song_id.atoms.len(), 2);
    }

    #[test]
    fn album_track_count_has_industry_standard_alt() {
        let registry = load_tag_registry();
        let tc = registry
            .album_tags
            .iter()
            .find(|t| t.id == "track_count")
            .expect("track_count tag should exist");
        assert_eq!(tc.atoms.len(), 3);
        assert!(tc.atoms.iter().any(|a| a.name == "TOTALTRACKS"));
    }

    #[test]
    fn extract_simple_path() {
        let json = serde_json::json!({
            "attributes": {
                "name": "Midnights"
            }
        });
        let result = extract_json_value(&json, "attributes.name");
        assert_eq!(result, Some(serde_json::json!("Midnights")));
    }

    #[test]
    fn extract_nested_path() {
        let json = serde_json::json!({
            "attributes": {
                "editorialNotes": {
                    "short": "A brilliant album."
                }
            }
        });
        let result = extract_json_value(&json, "attributes.editorialNotes.short");
        assert_eq!(result, Some(serde_json::json!("A brilliant album.")));
    }

    #[test]
    fn extract_array_index() {
        let json = serde_json::json!({
            "attributes": {
                "previews": [
                    { "url": "https://example.com/preview.m4a" }
                ]
            }
        });
        let result = extract_json_value(&json, "attributes.previews[0].url");
        assert_eq!(
            result,
            Some(serde_json::json!("https://example.com/preview.m4a"))
        );
    }

    #[test]
    fn extract_relationship_path() {
        let json = serde_json::json!({
            "relationships": {
                "artists": {
                    "data": [
                        { "id": "159260351", "type": "artists" }
                    ]
                }
            }
        });
        let result = extract_json_value(&json, "relationships.artists.data[0].id");
        assert_eq!(result, Some(serde_json::json!("159260351")));
    }

    #[test]
    fn extract_top_level_id() {
        let json = serde_json::json!({
            "id": "1649434005",
            "type": "songs"
        });
        let result = extract_json_value(&json, "id");
        assert_eq!(result, Some(serde_json::json!("1649434005")));
    }

    #[test]
    fn extract_missing_path_returns_none() {
        let json = serde_json::json!({
            "attributes": { "name": "Test" }
        });
        assert!(extract_json_value(&json, "attributes.nonexistent").is_none());
        assert!(extract_json_value(&json, "missing.path").is_none());
    }

    #[test]
    fn extract_array_out_of_bounds_returns_none() {
        let json = serde_json::json!({
            "data": []
        });
        assert!(extract_json_value(&json, "data[0].id").is_none());
    }

    #[test]
    fn value_to_string_string_type() {
        let val = serde_json::json!("hello");
        assert_eq!(
            value_to_string(&val, &TagValueType::String),
            Some("hello".to_string())
        );
    }

    #[test]
    fn value_to_string_null_returns_none() {
        let val = serde_json::json!(null);
        assert!(value_to_string(&val, &TagValueType::String).is_none());
    }

    #[test]
    fn value_to_string_bool_true() {
        let val = serde_json::json!(true);
        assert_eq!(
            value_to_string(&val, &TagValueType::Bool),
            Some("true".to_string())
        );
    }

    #[test]
    fn value_to_string_bool_false() {
        let val = serde_json::json!(false);
        assert_eq!(
            value_to_string(&val, &TagValueType::Bool),
            Some("false".to_string())
        );
    }

    #[test]
    fn value_to_string_u64() {
        let val = serde_json::json!(202395);
        assert_eq!(
            value_to_string(&val, &TagValueType::U64),
            Some("202395".to_string())
        );
    }

    #[test]
    fn value_to_string_u32() {
        let val = serde_json::json!(13);
        assert_eq!(
            value_to_string(&val, &TagValueType::U32),
            Some("13".to_string())
        );
    }

    #[test]
    fn value_to_string_array() {
        let val = serde_json::json!(["Pop", "Music"]);
        assert_eq!(
            value_to_string(&val, &TagValueType::Array),
            Some("Pop, Music".to_string())
        );
    }

    #[test]
    fn value_to_string_empty_array_returns_none() {
        let val = serde_json::json!([]);
        assert!(value_to_string(&val, &TagValueType::Array).is_none());
    }

    #[test]
    fn value_to_string_first_of_array() {
        let val = serde_json::json!(["Pop", "Music"]);
        assert_eq!(
            value_to_string(&val, &TagValueType::FirstOfArray),
            Some("Pop".to_string())
        );
    }

    #[test]
    fn value_to_string_first_of_empty_array_returns_none() {
        let val = serde_json::json!([]);
        assert!(value_to_string(&val, &TagValueType::FirstOfArray).is_none());
    }

    #[test]
    fn all_known_paths_includes_both_scopes() {
        let registry = load_tag_registry();
        let paths = all_known_paths(&registry);
        assert!(paths.iter().any(|(scope, _, _)| scope == "album"));
        assert!(paths.iter().any(|(scope, _, _)| scope == "track"));
        assert_eq!(
            paths.len(),
            registry.album_tags.len() + registry.track_tags.len()
        );
    }
}
