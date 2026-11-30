# The MeedyaSuite master tag list

The list itself is [`crates/meedya-metadata/tags.toml`](../crates/meedya-metadata/tags.toml).
It is the one list of tag names for every MeedyaSuite app. The tables at the
end of this page are generated from it, and a test fails when they differ.

In the tables `it:` means the MP4 freeform namespace `com.apple.iTunes`,
`mm:` means `MeedyaMeta`, `standard:` means a standard MP4 atom and
`generic:` means a free-text field with no namespace.

## Rules for apps

1. **Write only the live names.** Take them from the registry or from
   `meedya_metadata::names`; do not type them again.
2. **Accept old names when reading.** `all_atoms()` lists them with
   `is_alias = true`.
3. **Never write an old name.**
4. **Move old names when you write a file anyway** (the rule below). This is
   binding for every MeedyaSuite app.

## Moving old names (binding)

When an app writes to a file anyway, each old name present in that file is
moved to its new name, subject to the table below. A file the app is not
writing is never touched, and no app may open files only to rename their tags.

| Case | What happens |
|---|---|
| The new name is absent | It is written with the old value, read back, and only then is the old name removed. |
| The new name already holds the same value | The old name is removed. |
| The new name holds a different value | Nothing is overwritten and the old name stays. |
| The old value is known to be wrong (`mm:AppleLastModified` holding a list of album IDs where a date belongs) | The old name is removed. The value is not carried over. Any other value under that name is left alone. |
| One old name, several new names | Each absent new name is written. The old name is removed only when all of them hold its value. |
| Several old names, one new name | An absent new name is written only if the old values agree. Each old name is removed only if the new names hold its value. |
| An ambiguous old name, written for two different things (`it:ArtistID`, `mm:AppleArtistID`, `it:` and `mm:IsAppleDigitalMaster`) | Never copied, because its value could mean either. Removed only when every new name it could have meant is already there with exactly that value. |
| A retired song ID (`mm:AppleSongID`) differing from `mm:AppleMusicSongId` | It is added to `mm:AppleMusicFormerSongIds` (once, never the current ID), then removed. |
| A tag holding several values | All values are carried, in order. Two lists match only if identical. |
| A date moved to a date tag (`mm:AppleLastModifiedDate`) | Converted to UTC `YYYY-MM-DDTHH:MM:SSZ` and compared in that form. |
| A value that is empty, not text, or not a readable date | Left where it is. No empty tag is ever created. |
| Standard atoms such as the album artist | A migration never creates or changes one. |

### Other programs' names

`com.apple.iTunes` is shared with other programs. An old name there is acted on
only when the file shows that a MeedyaSuite app wrote it: the `MeedyaMeta` tag
named below already holds exactly the same value **in the file as it was before
this save** (a value the current save is adding proves nothing). Without that
proof the name is neither copied nor removed.

| Old name | Proof needed | Why this proves it |
|---|---|---|
| `it:Label`, `it:Copyright` | `mm:RecordLabel`, `mm:Copyright` | The same list wrote each pair from one value. |
| `it:IsCompilation`, `it:IsSingle`, `it:IsComplete` | the `mm:` tag of the same name | Same pair. |
| `it:TrackCount`, `it:IsAppleDigitalMaster` | the `mm:` tag of the same name | Same pair. |
| `it:ArtistName` | `mm:AlbumArtistName` | Same pair. |
| `it:ArtistID` | `mm:AppleArtistID` | Same pair. |
| `it:CatalogID` | `mm:AppleSongID` | Same pair: both held the song ID. |
| `it:Barcode` | `mm:AppleUPC` | Every list that wrote `Barcode` wrote `AppleUPC` from the same value. |
| `it:AlbumArtistSort` | none possible: never moved | The list that wrote it recorded the value nowhere in `MeedyaMeta`. |
| `it:REPLAYGAIN_*` (upper case) | none possible: never moved | No MeedyaSuite release wrote them to MP4; other programs do. |
| `it:EditorialNotes` (and `mm:EditorialNotes`) | never moved, by decision | The long write-up. The new names are for the short one. |

Matching values are strong evidence, not certainty: another program could have
written the same text.

### Old names that stay

These are expected, not errors, and readers still accept them:

- An old name whose new name holds a **changed** value (say the service renamed
  the record label) stays for ever: nothing may overwrite either one.
- An ambiguous name stays whenever one of its meanings is not recorded, for
  example `it:ArtistID` in a file whose track has no artist ID of its own.
- The recognised-only and unproven names above.
- An unproven `it:` name stays even if its `MeedyaMeta` partner has since moved:
  once the partner is gone there is nothing left to prove it with. So if the
  new name is later changed to match the old one, the `it:` name still stays.

### Making all changes in one save

Saving copies the whole file, so save each file **once**. Do the slow work
first (network requests, fingerprinting, loudness analysis), then make every
change in a single closure:

```rust
use meedya_metadata::{edit_tags, set_common_tag, CommonTag};
use meedya_metadata::registry::TAG_REGISTRY;
use meedya_metadata::writer::{write_last_modified, write_local_tags, write_tags_from_registry};

let report = edit_tags(path, |tag| {
    write_tags_from_registry(tag, &TAG_REGISTRY, &album_json, Some(&track_json));
    write_local_tags(tag);
    meedya_metadata::codec_tags::write_lossless_tags(tag);
    write_last_modified(tag, last_modified);
    set_common_tag(tag, CommonTag::ReplayGainTrackGain, &gain);
    // ...and any mp4ameta change of the app's own
})?;
```

Old names are handled inside the same save. `writer::tag_single_file` is the
same thing with a `String` error. `tag_io::write_tags` also takes a whole list
in one save. `codec_tags::apply_codec_metadata_tags`, `tag_io`'s other writers
and `migrate_old_names_in_file` each make their own save, so do not chain them
on one file.

### How saving works

`edit_tags` notes the file's length, modification time and identity (inode, or
the Windows file index), reads it, applies the changes to a temporary copy
beside it, reads the copy back, checks it, flushes it, looks at the original
once more and swaps the copy in with one rename.

The checks on the copy: the tags are exactly what was meant; the audio and
video data is unchanged; and every track's chunk offsets (`stco`, `co64`) still
point at the same byte of the same media box. A save that would push a 32-bit
offset past its limit is refused, and so is a fragmented file that records
positions which would have to move. A file whose box structure is damaged, or
that makes the tag library fail, gives an error and is left alone.

A failure or crash before the rename leaves the original intact.

- **Another program changed the file** while it was being saved: refused
  (`SaveError::NotConfirmed`), and its change stays. A change in the instant
  between the last look and the rename, or one that keeps the length, time and
  identity, cannot be noticed. Apps still need their own per-file lock.
- **Hard links:** a file with more than one is changed **in place**, so every
  name keeps seeing it. Everything the original can answer is checked first
  (media present, offsets pointing into it and able to move, one `moov`, no
  fragment positions that would move); a refusal then is
  `SaveError::NotConfirmed` with the file untouched. It is written once and read
  back. This has **no crash protection**: a crash, a full disk or any failure
  after writing began can leave it damaged, reported as `SaveError::InPlace`.
- **Artwork:** a tag read without its pictures, or without any tags, is refused.
  Removing or replacing artwork on purpose works.
- **Permission to write:** the file must be writable by this user, as for an
  in-place save. A file the owner cannot write is refused even if the group can.
- **Cost:** each save needs free space for a second copy and the time to write
  it and read the media twice (five saves of a 50 MB file took about 1.6 s on a
  Mac's internal drive). macOS shares the unchanged blocks, so it needs less
  there. Network drives will be much slower. Without enough space the save fails
  with `SaveError::NotEnoughSpace` and the file is unchanged.
- **Kept:** permissions; owner and group where the system allows an ordinary
  user to set them; extended attributes on Linux and macOS (and on macOS the
  creation time; access lists follow the system's file clone, not tested). A
  symbolic link stays a link.
- **Not kept:** on Windows, the file's own access list, alternate data streams,
  attributes and creation time may be replaced by those of a new file (not
  tested). The modification time becomes now.
- A killed process can leave a `.meedya-save-*.tmp` file behind; delete it.
- Only tags are saved. Chapter changes made on the tag object are not.
- `edit_tags` cannot remove **every** tag: a result with no tags and no
  pictures at all is refused, because a tag read without its tags looks the
  same. Leave at least one tag, or clear the file with another tool.

#### Fragmented MP4

A fragmented file keeps its media in many pieces. Where the pieces record their
positions relative to themselves (the CMAF style, `default-base-is-moof`) and
there is no index at the end, tags can be saved. Where they record positions
from the start of the file (`tfhd` base data offset, or an `mfra` index), and a
tag change would move them, the save is **refused**: nothing here rewrites those
positions (issue #124). `ffmpeg`'s fragmented output (without
`default_base_moof`, or with its index) and `MP4Box -frag` are of this kind.

**Other formats** (`tag_io` on FLAC, MP3 and so on) are saved the same way, and
the copy must hold the fields that were written. So a value `lofty` cannot
store or cannot read back (a one-digit year in an MP3, a date given as a track
total) now fails the save instead of damaging the file or vanishing. A field a
format has no place for at all is still skipped without an error. Disc numbers
in WavPack are stored by `lofty` under `Disk`, which it does not read back as a
disc number.

### How to apply it

| The app saves with | Do this |
|---|---|
| `mp4ameta` (`Tag::write_to_path`) | Use `edit_tags`. If the app must read the tag itself, `write_migrating(&mut tag, path)`; a change another program makes between its read and that call is overwritten. |
| This library's writers | Nothing: they apply the rule. |
| Another writer | After saving, call `meedya_metadata::migrate_old_names_in_file(path)` for that file. |
| Not Rust | Follow the tables above, using `tags.toml`. |

The caller holds whatever per-file lock it uses. `plan_writes`, `plan_removals`
and `plan_migration` are pure functions, for dry runs and tests.

## Known limits

- `meedya-tags-extended::TagFile::save` still re-saves MP4 files through `lofty`
  (issue #121), with none of the safety above. It can drop values of
  several-value tags such as `mm:AppleMusicFormerAlbumIds`, and nothing can
  restore them afterwards. Do not use it on files MeedyaSuite apps tagged.
- Reading through `tag_io::read_tags` still uses `lofty`, which shows only part
  of some several-value tags. Read with `mp4ameta` when that matters.
- Offsets inside encryption boxes (`saio`) are not checked.
- A crafted or damaged file can make `mp4ameta` panic. The library turns that
  into an error, but the panic message is still printed (and a program's panic
  hook still runs); a program built with `panic = "abort"` stops.

<!-- generated from tags.toml: do not edit below this line -->

## Album tags

| id | Written | JSON source | Written by | Standard atom | Old names → new |
|---|---|---|---|---|---|
| apple_music_album_id | `mm:AppleMusicAlbumId` | `id` | app | `plID` | - |
| apple_music_former_album_ids | `mm:AppleMusicFormerAlbumIds` | `meta.formerIds` | app | - | - |
| artist_id | `it:AlbumArtistID`<br>`mm:AppleMusicAlbumArtistId` | `relationships.artists.data[0].id` | library | - | `it:ArtistID` → `it:AlbumArtistID`. Proof needed: `mm:AppleArtistID`<br>`mm:AppleArtistID` → `mm:AppleMusicAlbumArtistId` |
| artist_name | `mm:AppleAlbumArtistName` | `attributes.artistName` | library | `aART` | `it:AlbumArtistSort`: recognised only, never moved or removed<br>`it:ArtistName` → `mm:AppleAlbumArtistName`. Proof needed: `mm:AlbumArtistName`<br>`mm:AlbumArtistName` → `mm:AppleAlbumArtistName` |
| artwork_square_url | `it:MotionArtURL`<br>`mm:MotionArtURL` | `attributes.editorialVideo.motionSquareVideo1x1.video`<br>`attributes.editorialVideo.motionSquareVideo1x1.video.url`<br>`attributes.editorialVideo.motionDetailSquare.video`<br>`attributes.editorialVideo.motionDetailSquare.video.url` | library | - | `mm:MotionArtworkSquareURL` → `it:MotionArtURL` + `mm:MotionArtURL` |
| artwork_tall_url | `it:MotionArtPortraitURL`<br>`mm:MotionArtPortraitURL` | `attributes.editorialVideo.motionTallVideo3x4.video`<br>`attributes.editorialVideo.motionTallVideo3x4.video.url`<br>`attributes.editorialVideo.motionDetailTall.video`<br>`attributes.editorialVideo.motionDetailTall.video.url` | library | - | `mm:MotionArtworkTallURL` → `it:MotionArtPortraitURL` + `mm:MotionArtPortraitURL` |
| content_rating | `it:AlbumAdvisory`<br>`mm:AppleAlbumContentRating` | `attributes.contentRating` | library | `rtng` | `mm:AlbumContentRating` → `mm:AppleAlbumContentRating` |
| copyright | `it:COPYRIGHT`<br>`mm:AppleCopyright` | `attributes.copyright` | library | `cprt` | `it:Copyright` → `it:COPYRIGHT`. Proof needed: `mm:Copyright`<br>`mm:Copyright` → `mm:AppleCopyright` |
| editorial_notes | `it:AlbumEditorialNote`<br>`mm:AppleEditorialNote` | `attributes.editorialNotes.short` | library | - | `it:EditorialNotes`: recognised only, never moved or removed<br>`mm:EditorialNotes`: recognised only, never moved or removed |
| genre | `it:AlbumGenre`<br>`mm:AppleAlbumGenre` | `attributes.genreNames` | library | `©gen` | `mm:AlbumGenre` → `mm:AppleAlbumGenre` |
| is_compilation | `it:COMPILATION`<br>`mm:AppleIsCompilation` | `attributes.isCompilation` | library | `cpil` | `it:IsCompilation` → `it:COMPILATION`. Proof needed: `mm:IsCompilation`<br>`mm:IsCompilation` → `mm:AppleIsCompilation` |
| is_complete | `it:AlbumIsComplete`<br>`mm:AppleIsComplete` | `attributes.isComplete` | library | - | `it:IsComplete` → `it:AlbumIsComplete`. Proof needed: `mm:IsComplete`<br>`mm:IsComplete` → `mm:AppleIsComplete` |
| is_mastered_for_itunes | `it:AlbumMasteredForItunes`<br>`mm:AppleMasteredForItunes` | `attributes.isMasteredForItunes` | library | - | `it:IsAppleDigitalMaster` → `it:AlbumMasteredForItunes`. Proof needed: `mm:IsAppleDigitalMaster`<br>`mm:IsAppleDigitalMaster` → `mm:AppleMasteredForItunes` |
| is_single | `it:AlbumIsSingle`<br>`mm:AppleIsSingle` | `attributes.isSingle` | library | - | `it:IsSingle` → `it:AlbumIsSingle`. Proof needed: `mm:IsSingle`<br>`mm:IsSingle` → `mm:AppleIsSingle` |
| last_modified_date | `it:AlbumLastModified`<br>`mm:LastModified` | `attributes.lastModifiedDate` | app | - | `mm:AppleLastModifiedDate` → `mm:LastModified`<br>`mm:AppleLastModified` → removed, value known wrong |
| record_label | `it:LABEL`<br>`mm:AppleRecordLabel` | `attributes.recordLabel` | library | - | `it:Label` → `it:LABEL`. Proof needed: `mm:RecordLabel`<br>`mm:RecordLabel` → `mm:AppleRecordLabel` |
| release_date | `it:AlbumReleaseDate`<br>`mm:AppleAlbumReleaseDate` | `attributes.releaseDate` | library | `©day` | `mm:AlbumReleaseDate` → `mm:AppleAlbumReleaseDate` |
| track_count | `it:AlbumTrackCount`<br>`it:TOTALTRACKS`<br>`mm:AppleTrackCount` | `attributes.trackCount` | library | `trkn` | `it:TrackCount` → `it:AlbumTrackCount` + `it:TOTALTRACKS`. Proof needed: `mm:TrackCount`<br>`mm:TrackCount` → `mm:AppleTrackCount` |
| upc | `it:UPC`<br>`it:BARCODE`<br>`mm:AppleUPC` | `attributes.upc` | library | - | `it:Barcode` → `it:BARCODE`. Proof needed: `mm:AppleUPC` |

## Track tags

| id | Written | JSON source | Written by | Standard atom | Old names → new |
|---|---|---|---|---|---|
| apple_music_former_song_ids | `mm:AppleMusicFormerSongIds` | `meta.formerIds` | app | - | - |
| apple_music_song_id | `mm:AppleMusicSongId` | `id` | app | `cnID` | `mm:AppleSongID` → `mm:AppleMusicSongId` (added to `mm:AppleMusicFormerSongIds` if a different ID is already there) |
| artist_id | `it:iTunesArtistID`<br>`mm:AppleMusicArtistId` | `relationships.artists.data[0].id` | library | `atID` | `it:ArtistID` → `it:iTunesArtistID`. Proof needed: `mm:AppleArtistID`<br>`mm:AppleArtistID` → `mm:AppleMusicArtistId` |
| audio_traits | `mm:AppleAudioTraits` | `attributes.audioTraits` | library | - | `mm:AudioTraits` → `mm:AppleAudioTraits` |
| composer_name | `it:Composer`<br>`mm:AppleComposerName` | `attributes.composerName` | library | `©wrt` | `mm:Composer` → `mm:AppleComposerName` |
| content_rating | `it:iTunesAdvisory`<br>`mm:AppleContentRating` | `attributes.contentRating` | library | `rtng` | `mm:ContentRating` → `mm:AppleContentRating` |
| duration_in_millis | `it:DurationMs`<br>`mm:AppleDurationMs` | `attributes.durationInMillis` | library | - | `mm:DurationMs` → `mm:AppleDurationMs` |
| genres | `it:Genre`<br>`mm:AppleGenres` | `attributes.genreNames` | library | `©gen` | `mm:Genres` → `mm:AppleGenres` |
| has_lyrics | `it:HasLyrics`<br>`mm:AppleHasLyrics` | `attributes.hasLyrics` | library | - | `mm:HasLyrics` → `mm:AppleHasLyrics` |
| is_apple_digital_master | `it:AppleDigitalMaster`<br>`mm:AppleDigitalMaster` | `attributes.isAppleDigitalMaster` | library | - | `it:IsAppleDigitalMaster` → `it:AppleDigitalMaster`. Proof needed: `mm:IsAppleDigitalMaster`<br>`mm:IsAppleDigitalMaster` → `mm:AppleDigitalMaster` |
| isrc | `it:ISRC` | `attributes.isrc` | library | - | `mm:ISRC` → `it:ISRC` |
| play_params_id | `it:PlayParamsId`<br>`mm:ApplePlayParamsId` | `attributes.playParams.id` | library | - | `mm:PlayParamsID` → `mm:ApplePlayParamsId` |
| preview_url | `it:PreviewUrl`<br>`mm:ApplePreviewUrl` | `attributes.previews[0].url` | library | - | `mm:PreviewURL` → `mm:ApplePreviewUrl` |
| release_date | `it:ReleaseDate`<br>`mm:AppleReleaseDate` | `attributes.releaseDate` | library | `©day` | `mm:TrackReleaseDate` → `mm:AppleReleaseDate` |
| song_id | `it:iTunesCatalogID`<br>`it:StoreID/AppleMusic` | `id` | library | `cnID` | `it:CatalogID` → `it:iTunesCatalogID` + `it:StoreID/AppleMusic`. Proof needed: `mm:AppleSongID` |
| url | `it:TrackUrl`<br>`mm:AppleTrackUrl` | `attributes.url` | library | - | `mm:AppleMusicURL` → `mm:AppleTrackUrl` |

## Tags not read from the API JSON

| id | Written | Value | Source | Old names → new | Notes |
|---|---|---|---|---|---|
| acoustid_fingerprint | `it:Acoustid Fingerprint` | Chromaprint fingerprint | AcoustID | - | Vorbis: ACOUSTID_FINGERPRINT. |
| acoustid_id | `it:Acoustid Id` | AcoustID identifier | AcoustID | - | Vorbis: ACOUSTID_ID. |
| ai_enhance_detail | `mm:AIEnhanceDetail`<br>`generic:AI_ENHANCE_DETAIL` | flag or text | AI content | - | - |
| ai_enhanced | `mm:AIEnhanced`<br>`generic:AI_ENHANCED` | flag or text | AI content | - | - |
| ai_used | `mm:AIUsed`<br>`generic:AI_USED` | flag or text | AI content | - | - |
| album_artist | `standard:aART` | full album artist | Apple Music: attributes.artistName | - | - |
| bpm | `standard:tmpo` | beats per minute | audio analysis | - | Listed for completeness; MeedyaDL does not write it yet. |
| catalog_number | `it:CATALOGNUMBER` | text | app | - | - |
| channel_config | `it:ChannelConfig` | 2.0, 5.1 or 7.1 | ffprobe | - | - |
| dj_last_played | `mm:DjLastPlayed` | number or date | play history | - | - |
| dj_play_count | `mm:DjPlayCount` | number or date | play history | - | - |
| encode_source | `it:EncodeSource` | Web | app | - | - |
| energy | `mm:Energy` | energy rating | Mixed In Key | - | - |
| first_played | `mm:FirstPlayed` | number or date | play history | - | - |
| genre_full | `mm:GenreFull` | text | genre hierarchy | - | - |
| genre_root | `mm:GenreRoot` | text | genre hierarchy | - | - |
| genre_source | `mm:GenreSource` | text | genre hierarchy | - | - |
| genre_style | `mm:GenreStyle` | text | genre hierarchy | - | - |
| genre_subgenre | `mm:GenreSubgenre` | text | genre hierarchy | - | - |
| is_ai | `mm:IsAI`<br>`generic:IS_AI` | flag or text | AI content | - | - |
| is_binaural | `it:isBinaural`<br>`mm:isBinaural` | Y; removed for other codecs | codec | - | - |
| is_downmix | `it:isDownmix`<br>`mm:isDownmix` | Y; removed for other codecs | codec | - | - |
| is_lossless | `it:isLossless` | Y (ALAC only) | codec | - | - |
| is_medley | `it:isMedley` | Y (title contains Medley) | app | - | - |
| itunes_country | `it:Country` | country | iTunes Search API: country | - | - |
| itunes_disc_count | `it:DiscCount` | number of discs | iTunes Search API: discCount | - | The disk total is the standard place. |
| itunes_media_type | `it:iTunesMediaType` | Music | app | - | - |
| itunes_track_url | `it:iTunesTrackURL` | web address | iTunes Search API: trackViewUrl | - | - |
| itunes_vendor | `it:Vendor` | Label:isrc:CODE | download source | - | Written by the download engine; MeedyaSuite apps only read it. |
| last_played | `mm:LastPlayed` | number or date | play history | - | - |
| lyrics | `standard:©lyr` | lyrics, Enhanced LRC when word timed | lyrics file | - | - |
| mik_source_locations | `mm:MikSourceLocations` | where values were found | Mixed In Key | - | - |
| musicbrainz_recording_id | `it:MusicBrainz Track Id` | text | app | - | - |
| musicbrainz_release_id | `it:MusicBrainz Album Id` | text | app | - | - |
| original_date | `it:ORIGINALDATE` | text | app | - | - |
| play_count | `mm:PlayCount` | number or date | play history | - | - |
| playback_start | `mm:PlaybackStart` | HH:MM:SS.mmm | user | - | - |
| playback_start_ms | `mm:PlaybackStartMs` | milliseconds | user | - | - |
| playback_stop | `mm:PlaybackStop` | HH:MM:SS.mmm | user | - | - |
| playback_stop_ms | `mm:PlaybackStopMs` | milliseconds | user | - | - |
| quick_tag | `mm:QuickTag{Category}` | comma-separated values | Quick Tag schema | - | One tag per category of the Quick Tag schema. |
| replaygain_album_gain | `it:replaygain_album_gain` | gain in dB | loudness analysis | `it:REPLAYGAIN_ALBUM_GAIN`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_ALBUM_GAIN. |
| replaygain_album_peak | `it:replaygain_album_peak` | peak | loudness analysis | `it:REPLAYGAIN_ALBUM_PEAK`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_ALBUM_PEAK. |
| replaygain_reference_loudness | `it:replaygain_reference_loudness` | loudness in LUFS | loudness analysis | `it:REPLAYGAIN_REFERENCE_LOUDNESS`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_REFERENCE_LOUDNESS. |
| replaygain_track_gain | `it:replaygain_track_gain` | gain in dB | loudness analysis | `it:REPLAYGAIN_TRACK_GAIN`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_TRACK_GAIN. |
| replaygain_track_peak | `it:replaygain_track_peak` | peak | loudness analysis | `it:REPLAYGAIN_TRACK_PEAK`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_TRACK_PEAK. |
| service_links | `mm:{Platform}Url` | web address of the release on another service | song.link (Odesli) | - | Platform is the service key with a capital first letter, for example SpotifyUrl, YoutubeMusicUrl, AppleMusicUrl. |
| skip_count | `mm:SkipCount` | number or date | play history | - | - |
| source_store | `it:SourceStore`<br>`mm:SourceStore` | Apple Music | app | - | - |
| spatial_audio_codec | `mm:SpatialAudioCodec` | atmos, ac3 or aac-binaural | codec | - | - |
| spatial_type | `it:SpatialType`<br>`mm:SpatialType` | Dolby Atmos or Dolby Digital | codec | - | - |
| stem_collection_id | `mm:StemCollectionId` | text or number | stems | - | - |
| stem_index | `mm:StemIndex` | text or number | stems | - | - |
| stem_instruments | `mm:StemInstruments` | text or number | stems | - | - |
| stem_model_version | `mm:StemModelVersion` | text or number | stems | - | - |
| stem_parent_track_id | `mm:StemParentTrackId` | text or number | stems | - | - |
| stem_role | `mm:StemRole` | text or number | stems | - | - |
| stem_source | `mm:StemSource` | text or number | stems | - | - |
| stem_total_count | `mm:StemTotalCount` | text or number | stems | - | - |
| subtitles_srt | `it:subtitles-srt` | subtitle text | lyrics file | - | - |
| subtitles_srt_language | `mm:SubtitlesSrtLanguage` | BCP 47 tag (rules in meedya-lang); und when unknown | lyrics file | - | - |
| subtitles_srt_purpose | `mm:SubtitlesSrtPurpose` | lyrics | app | - | - |
| subtitles_vtt | `it:subtitles-vtt` | subtitle text | lyrics file | - | - |
| subtitles_vtt_language | `mm:SubtitlesVttLanguage` | BCP 47 tag (rules in meedya-lang); und when unknown | lyrics file | - | - |
| subtitles_vtt_purpose | `mm:SubtitlesVttPurpose` | lyrics | app | - | - |
