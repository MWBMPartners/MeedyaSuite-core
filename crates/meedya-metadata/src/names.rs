// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Tag name constants shared by this library and the MeedyaSuite apps.
//
// `tags.toml` is the master tag list. Every name here must appear in it; the
// `registry_guard` integration test fails when one does not. Apps should use
// these constants instead of typing a name again.

/// iTunes freeform atom namespace (player-compatible).
pub const ITUNES_NAMESPACE: &str = "com.apple.iTunes";
/// MeedyaSuite-branded freeform atom namespace.
pub const MEEDYA_NAMESPACE: &str = "MeedyaMeta";
/// Pseudo-namespace in `tags.toml` for a standard MP4 atom such as `aART`.
pub const STANDARD_NAMESPACE: &str = "standard";
/// Pseudo-namespace in `tags.toml` for a free-text field with no namespace.
pub const GENERIC_NAMESPACE: &str = "generic";

// Standard MP4 atoms (STANDARD_NAMESPACE)
pub const ALBUM_ARTIST_ATOM: &str = "aART";
pub const LYRICS_ATOM: &str = "©lyr";
pub const BPM_ATOM: &str = "tmpo";

// Written by the app, not by the automatic pass
/// `MeedyaMeta`: when the source service last updated the release (UTC).
pub const LAST_MODIFIED: &str = "LastModified";
/// `com.apple.iTunes`: the same value as [`LAST_MODIFIED`].
pub const ALBUM_LAST_MODIFIED: &str = "AlbumLastModified";
pub const APPLE_MUSIC_ALBUM_ID: &str = "AppleMusicAlbumId";
pub const APPLE_MUSIC_FORMER_ALBUM_IDS: &str = "AppleMusicFormerAlbumIds";
pub const APPLE_MUSIC_SONG_ID: &str = "AppleMusicSongId";
pub const APPLE_MUSIC_FORMER_SONG_IDS: &str = "AppleMusicFormerSongIds";

// Codec identification
pub const IS_LOSSLESS: &str = "isLossless";
pub const SPATIAL_TYPE: &str = "SpatialType";
pub const IS_BINAURAL: &str = "isBinaural";
pub const IS_DOWNMIX: &str = "isDownmix";
pub const SPATIAL_AUDIO_CODEC: &str = "SpatialAudioCodec";

// Source and format
pub const SOURCE_STORE: &str = "SourceStore";
pub const ENCODE_SOURCE: &str = "EncodeSource";
pub const ITUNES_MEDIA_TYPE: &str = "iTunesMediaType";
pub const IS_MEDLEY: &str = "isMedley";
pub const ISRC: &str = "ISRC";
/// Read only: written by the download source.
pub const VENDOR: &str = "Vendor";
pub const CHANNEL_CONFIG: &str = "ChannelConfig";

// Loudness (lower case in MP4)
pub const REPLAYGAIN_TRACK_GAIN: &str = "replaygain_track_gain";
pub const REPLAYGAIN_TRACK_PEAK: &str = "replaygain_track_peak";
pub const REPLAYGAIN_ALBUM_GAIN: &str = "replaygain_album_gain";
pub const REPLAYGAIN_ALBUM_PEAK: &str = "replaygain_album_peak";
pub const REPLAYGAIN_REFERENCE_LOUDNESS: &str = "replaygain_reference_loudness";

// AcoustID
pub const ACOUSTID_ID: &str = "Acoustid Id";
pub const ACOUSTID_FINGERPRINT: &str = "Acoustid Fingerprint";

// Embedded subtitles
pub const SUBTITLES_SRT: &str = "subtitles-srt";
pub const SUBTITLES_VTT: &str = "subtitles-vtt";
pub const SUBTITLES_SRT_LANGUAGE: &str = "SubtitlesSrtLanguage";
pub const SUBTITLES_SRT_PURPOSE: &str = "SubtitlesSrtPurpose";
pub const SUBTITLES_VTT_LANGUAGE: &str = "SubtitlesVttLanguage";
pub const SUBTITLES_VTT_PURPOSE: &str = "SubtitlesVttPurpose";
/// Value of the `Subtitles*Purpose` tags for text made from song lyrics.
/// (A value, not a tag name.)
pub const SUBTITLES_PURPOSE_LYRICS_VALUE: &str = "lyrics";

// iTunes Search API
pub const ITUNES_COUNTRY: &str = "Country";
pub const ITUNES_DISC_COUNT: &str = "DiscCount";
pub const ITUNES_TRACK_URL: &str = "iTunesTrackURL";

// Soft playback bounds
pub const PLAYBACK_START_MS: &str = "PlaybackStartMs";
pub const PLAYBACK_STOP_MS: &str = "PlaybackStopMs";
pub const PLAYBACK_START: &str = "PlaybackStart";
pub const PLAYBACK_STOP: &str = "PlaybackStop";
