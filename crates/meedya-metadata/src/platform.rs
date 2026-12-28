// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Platforms, and proof that a platform returned an item.
//
// Our tags share one group, `MeedyaMeta`. A value that belongs to a platform
// has a name that begins with that platform's spelling (`AppleMusicSongId`,
// `iTunesSongId`). Apps may write a platform's tags only for an item that
// platform returned, so the library's writers take a [`PlatformItem`], which
// can be built only from that platform's own answer.

use serde_json::Value;

use crate::json_path::extract_json_value;
use crate::registry::{AtomTarget, TagRegistry};
use crate::tag_registry::{TagScope, TagValueType};

/// `platform` value for names that mean the same everywhere.
pub(crate) const NEUTRAL: &str = "neutral";
/// `platform` value for a name pattern that begins with `{Platform}`.
pub(crate) const BY_NAME: &str = "by_name";

/// A platform information can come from. The list is `[platforms]` in
/// `tags.toml`; a test keeps the two the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Platform {
    AppleMusic,
    ITunesStore,
    Spotify,
    YouTube,
    YouTubeMusic,
    BbcIPlayer,
}

impl Platform {
    pub const ALL: &'static [Platform] = &[
        Self::AppleMusic,
        Self::ITunesStore,
        Self::Spotify,
        Self::YouTube,
        Self::YouTubeMusic,
        Self::BbcIPlayer,
    ];

    /// Its key in `tags.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Self::AppleMusic => "apple_music",
            Self::ITunesStore => "itunes_store",
            Self::Spotify => "spotify",
            Self::YouTube => "youtube",
            Self::YouTubeMusic => "youtube_music",
            Self::BbcIPlayer => "bbc_iplayer",
        }
    }

    /// What its tag names begin with.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::AppleMusic => "AppleMusic",
            Self::ITunesStore => "iTunes",
            Self::Spotify => "Spotify",
            Self::YouTube => "YouTube",
            Self::YouTubeMusic => "YouTubeMusic",
            Self::BbcIPlayer => "BBCiPlayer",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.key() == key)
    }

    /// Its name as people write it.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::AppleMusic => "Apple Music",
            Self::ITunesStore => "iTunes Store",
            Self::Spotify => "Spotify",
            Self::YouTube => "YouTube",
            Self::YouTubeMusic => "YouTube Music",
            Self::BbcIPlayer => "BBC iPlayer",
        }
    }
}

/// The `MeedyaMeta` name for an address song.link reports, from song.link's
/// key for the service: `youtubeMusic` → `SongLinkYouTubeMusicUrl`, `tidal` →
/// `SongLinkTidalUrl`. The name says the address is song.link's report, not
/// the service's own answer. `None` for a key that is not plain letters and
/// digits.
pub fn service_link_name(key: &str) -> Option<String> {
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let platform = match key {
        "appleMusic" => Some(Platform::AppleMusic),
        "itunes" => Some(Platform::ITunesStore),
        "spotify" => Some(Platform::Spotify),
        "youtube" => Some(Platform::YouTube),
        "youtubeMusic" => Some(Platform::YouTubeMusic),
        _ => None,
    };
    let service = match platform {
        Some(platform) => platform.prefix().to_string(),
        None => key[..1].to_ascii_uppercase() + &key[1..],
    };
    Some(format!("SongLink{service}Url"))
}

#[derive(Debug, Clone, Copy)]
enum Answer<'a> {
    AppleMusic {
        album: &'a Value,
        track: Option<&'a Value>,
    },
    ITunesStore {
        result: &'a Value,
    },
}

/// One item as a platform returned it.
///
/// A constructor returns `None` unless the JSON is that platform's answer and
/// identifies the item. It cannot tell where the JSON really came from: pass
/// only what the platform sent.
#[derive(Debug, Clone, Copy)]
pub struct PlatformItem<'a> {
    answer: Answer<'a>,
}

/// An Apple Music catalogue object: a text `id` and a `type` that is one of
/// `kinds`.
fn is_apple_music(object: &Value, kinds: &[&str]) -> bool {
    let identified = object
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.is_empty());
    let right_kind = object
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|kind| kinds.contains(&kind));
    identified && right_kind
}

impl<'a> PlatformItem<'a> {
    /// An album from the Apple Music catalogue (`data[0]`).
    pub fn apple_music_album(album: &'a Value) -> Option<Self> {
        is_apple_music(album, &["albums"]).then_some(Self {
            answer: Answer::AppleMusic { album, track: None },
        })
    }

    /// A song or music video, with its album, from the Apple Music catalogue.
    /// `None` unless both are confirmed.
    pub fn apple_music_track(album: &'a Value, track: &'a Value) -> Option<Self> {
        let confirmed =
            is_apple_music(album, &["albums"]) && is_apple_music(track, &["songs", "music-videos"]);
        confirmed.then_some(Self {
            answer: Answer::AppleMusic {
                album,
                track: Some(track),
            },
        })
    }

    /// One track from an iTunes Store lookup (`results[i]`): `wrapperType`
    /// "track" and a `trackId`.
    pub fn itunes_store_track(result: &'a Value) -> Option<Self> {
        let confirmed = result.get("wrapperType").and_then(Value::as_str) == Some("track")
            && result
                .get("trackId")
                .and_then(Value::as_u64)
                .is_some_and(|id| id > 0);
        confirmed.then_some(Self {
            answer: Answer::ITunesStore { result },
        })
    }

    /// Whether the item is known to be a song (not a video or an album).
    pub(crate) fn is_song(&self) -> bool {
        let says = |object: &Value, key: &str, wanted: &str| {
            object.get(key).and_then(Value::as_str) == Some(wanted)
        };
        match self.answer {
            Answer::AppleMusic { track, .. } => track.is_some_and(|t| says(t, "type", "songs")),
            Answer::ITunesStore { result } => says(result, "kind", "song"),
        }
    }

    pub fn platform(&self) -> Platform {
        match self.answer {
            Answer::AppleMusic { .. } => Platform::AppleMusic,
            Answer::ITunesStore { .. } => Platform::ITunesStore,
        }
    }

    /// The JSON the entries of a scope read.
    pub(crate) fn json(&self, scope: TagScope) -> Option<&'a Value> {
        match (self.answer, scope) {
            (Answer::AppleMusic { album, .. }, TagScope::Album) => Some(album),
            (Answer::AppleMusic { track, .. }, TagScope::Track) => track,
            (Answer::ITunesStore { result }, TagScope::Track) => Some(result),
            (Answer::ITunesStore { .. }, TagScope::Album) => None,
        }
    }

    /// Which of a registry's lists this item's entries are in.
    pub(crate) fn definitions<'d, T>(
        &self,
        scope: TagScope,
        album: &'d [T],
        track: &'d [T],
        itunes: &'d [T],
    ) -> Option<&'d [T]> {
        match (self.platform(), scope) {
            (Platform::ITunesStore, TagScope::Track) => Some(itunes),
            (Platform::AppleMusic, TagScope::Album) => Some(album),
            (Platform::AppleMusic, TagScope::Track) => Some(track),
            _ => None,
        }
    }

    /// The values of this platform's tags that the app writes itself
    /// (`auto_write = false`, for example the Apple Music IDs). Only entries
    /// with a value are listed.
    ///
    /// The app still decides which files get them and how earlier IDs are
    /// kept. `MeedyaMeta:LastModified` has its own writer.
    pub fn app_written_tags<'r>(&self, registry: &'r TagRegistry) -> Vec<AppTag<'r>> {
        let mut out = Vec::new();
        for scope in [TagScope::Album, TagScope::Track] {
            let defs = self.definitions(
                scope,
                &registry.album_tags,
                &registry.track_tags,
                &registry.itunes_tags,
            );
            let (Some(defs), Some(json)) = (defs, self.json(scope)) else {
                continue;
            };
            let key = self.platform().key();
            for def in defs {
                if def.auto_write || def.platform.as_deref() != Some(key) {
                    continue;
                }
                // A list keeps its values apart.
                let values: Vec<String> = if def.value_type == TagValueType::Array {
                    extract_json_value(json, &def.json_path)
                        .and_then(|v| v.as_array().cloned())
                        .unwrap_or_default()
                        .iter()
                        .filter_map(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect()
                } else {
                    def.value_from(json).into_iter().collect()
                };
                if !values.is_empty() {
                    out.push(AppTag {
                        entry_id: &def.id,
                        atoms: &def.atoms,
                        values,
                        fills_standard: &def.fills_standard,
                    });
                }
            }
        }
        out
    }
}

/// A tag the app writes, with the value the platform gave.
#[derive(Debug, Clone)]
pub struct AppTag<'r> {
    pub entry_id: &'r str,
    pub atoms: &'r [AtomTarget],
    pub values: Vec<String>,
    /// Standard atoms to fill as well ([`crate::writer::fill_standard_atom`]).
    pub fills_standard: &'r [String],
}
