# The MeedyaSuite master tag list

The list itself is [`crates/meedya-metadata/tags.toml`](../crates/meedya-metadata/tags.toml).
It is the one list of tag names for every MeedyaSuite app. The tables at the
end of this page are generated from it, and a test fails when they differ.

A tag name is always written in full, group first: `com.apple.iTunes:Name` or
`MeedyaMeta:Name`, the two MP4 freeform groups. In the tables `standard:` means
a standard MP4 atom and `generic:` a free-text field with no group.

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
| The old value is known to be wrong (`MeedyaMeta:AppleLastModified` holding a list of album IDs where a date belongs) | The old name is removed. The value is not carried over. Any other value under that name is left alone. |
| One old name, several new names | Each absent new name is written. The old name is removed only when all of them hold its value. |
| Several old names, one new name | An absent new name is written only if the old values agree. Each old name is removed only if the new names hold its value. |
| An ambiguous old name, written for two different things (`com.apple.iTunes:ArtistID`, `MeedyaMeta:AppleArtistID`, `com.apple.iTunes:IsAppleDigitalMaster` and `MeedyaMeta:IsAppleDigitalMaster`) | Never copied, because its value could mean either. Removed only when every new name it could have meant is already there with exactly that value. |
| A retired song ID (`MeedyaMeta:AppleSongID`) differing from `MeedyaMeta:AppleMusicSongId` | It is added to `MeedyaMeta:AppleMusicFormerSongIds` (once, never the current ID), then removed. |
| A tag holding several values | All values are carried, in order. Two lists match only if identical. |
| A date moved to a date tag (`MeedyaMeta:AppleLastModifiedDate`) | Converted to UTC `YYYY-MM-DDTHH:MM:SSZ` and compared in that form. |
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
| `com.apple.iTunes:Label`, `com.apple.iTunes:Copyright` | `MeedyaMeta:RecordLabel`, `MeedyaMeta:Copyright` | The same list wrote each pair from one value. |
| `com.apple.iTunes:IsCompilation`, `com.apple.iTunes:IsSingle`, `com.apple.iTunes:IsComplete` | the `MeedyaMeta` tag of the same name | Same pair. |
| `com.apple.iTunes:TrackCount`, `com.apple.iTunes:IsAppleDigitalMaster` | the `MeedyaMeta` tag of the same name | Same pair. |
| `com.apple.iTunes:ArtistName` | `MeedyaMeta:AlbumArtistName` | Same pair. |
| `com.apple.iTunes:ArtistID` | `MeedyaMeta:AppleArtistID` | Same pair. |
| `com.apple.iTunes:CatalogID` | `MeedyaMeta:AppleSongID` | Same pair: both held the song ID. |
| `com.apple.iTunes:Barcode` | `MeedyaMeta:AppleUPC` | Every list that wrote `Barcode` wrote `AppleUPC` from the same value. |
| `com.apple.iTunes:AlbumArtistSort` | none possible: never moved | The list that wrote it recorded the value nowhere in `MeedyaMeta`. |
| `com.apple.iTunes:REPLAYGAIN_*` (upper case) | none possible: never moved | No MeedyaSuite release wrote them to MP4; other programs do. |
| `com.apple.iTunes:EditorialNotes` (and `MeedyaMeta:EditorialNotes`) | never moved, by decision | The long write-up. The new names are for the short one. |

Matching values are strong evidence, not certainty: another program could have
written the same text.

### Old names that stay

These are expected, not errors, and readers still accept them:

- An old name whose new name holds a **changed** value (say the service renamed
  the record label) stays for ever: nothing may overwrite either one.
- An ambiguous name stays whenever one of its meanings is not recorded, for
  example `com.apple.iTunes:ArtistID` in a file whose track has no artist ID of its own.
- The recognised-only and unproven names above.
- An unproven `com.apple.iTunes` name stays even if its `MeedyaMeta` partner has since moved:
  once the partner is gone there is nothing left to prove it with. So if the
  new name is later changed to match the old one, the `com.apple.iTunes` name still stays.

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
  several-value tags such as `MeedyaMeta:AppleMusicFormerAlbumIds`, and nothing can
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
| apple_music_album_id | `MeedyaMeta:AppleMusicAlbumId` | `id` | app | `plID` | - |
| apple_music_former_album_ids | `MeedyaMeta:AppleMusicFormerAlbumIds` | `meta.formerIds` | app | - | - |
| artist_id | `com.apple.iTunes:AlbumArtistID`<br>`MeedyaMeta:AppleMusicAlbumArtistId` | `relationships.artists.data[0].id` | library | - | `com.apple.iTunes:ArtistID` → `com.apple.iTunes:AlbumArtistID`. Proof needed: `MeedyaMeta:AppleArtistID`<br>`MeedyaMeta:AppleArtistID` → `MeedyaMeta:AppleMusicAlbumArtistId` |
| artist_name | `MeedyaMeta:AppleAlbumArtistName` | `attributes.artistName` | library | `aART` | `com.apple.iTunes:AlbumArtistSort`: recognised only, never moved or removed<br>`com.apple.iTunes:ArtistName` → `MeedyaMeta:AppleAlbumArtistName`. Proof needed: `MeedyaMeta:AlbumArtistName`<br>`MeedyaMeta:AlbumArtistName` → `MeedyaMeta:AppleAlbumArtistName` |
| artwork_square_url | `com.apple.iTunes:MotionArtURL`<br>`MeedyaMeta:MotionArtURL` | `attributes.editorialVideo.motionSquareVideo1x1.video`<br>`attributes.editorialVideo.motionSquareVideo1x1.video.url`<br>`attributes.editorialVideo.motionDetailSquare.video`<br>`attributes.editorialVideo.motionDetailSquare.video.url` | library | - | `MeedyaMeta:MotionArtworkSquareURL` → `com.apple.iTunes:MotionArtURL` + `MeedyaMeta:MotionArtURL` |
| artwork_tall_url | `com.apple.iTunes:MotionArtPortraitURL`<br>`MeedyaMeta:MotionArtPortraitURL` | `attributes.editorialVideo.motionTallVideo3x4.video`<br>`attributes.editorialVideo.motionTallVideo3x4.video.url`<br>`attributes.editorialVideo.motionDetailTall.video`<br>`attributes.editorialVideo.motionDetailTall.video.url` | library | - | `MeedyaMeta:MotionArtworkTallURL` → `com.apple.iTunes:MotionArtPortraitURL` + `MeedyaMeta:MotionArtPortraitURL` |
| content_rating | `com.apple.iTunes:AlbumAdvisory`<br>`MeedyaMeta:AppleAlbumContentRating` | `attributes.contentRating` | library | `rtng` | `MeedyaMeta:AlbumContentRating` → `MeedyaMeta:AppleAlbumContentRating` |
| copyright | `com.apple.iTunes:COPYRIGHT`<br>`MeedyaMeta:AppleCopyright` | `attributes.copyright` | library | `cprt` | `com.apple.iTunes:Copyright` → `com.apple.iTunes:COPYRIGHT`. Proof needed: `MeedyaMeta:Copyright`<br>`MeedyaMeta:Copyright` → `MeedyaMeta:AppleCopyright` |
| editorial_notes | `com.apple.iTunes:AlbumEditorialNote`<br>`MeedyaMeta:AppleEditorialNote` | `attributes.editorialNotes.short` | library | - | `com.apple.iTunes:EditorialNotes`: recognised only, never moved or removed<br>`MeedyaMeta:EditorialNotes`: recognised only, never moved or removed |
| genre | `com.apple.iTunes:AlbumGenre`<br>`MeedyaMeta:AppleAlbumGenre` | `attributes.genreNames` | library | `©gen` | `MeedyaMeta:AlbumGenre` → `MeedyaMeta:AppleAlbumGenre` |
| is_compilation | `com.apple.iTunes:COMPILATION`<br>`MeedyaMeta:AppleIsCompilation` | `attributes.isCompilation` | library | `cpil` | `com.apple.iTunes:IsCompilation` → `com.apple.iTunes:COMPILATION`. Proof needed: `MeedyaMeta:IsCompilation`<br>`MeedyaMeta:IsCompilation` → `MeedyaMeta:AppleIsCompilation` |
| is_complete | `com.apple.iTunes:AlbumIsComplete`<br>`MeedyaMeta:AppleIsComplete` | `attributes.isComplete` | library | - | `com.apple.iTunes:IsComplete` → `com.apple.iTunes:AlbumIsComplete`. Proof needed: `MeedyaMeta:IsComplete`<br>`MeedyaMeta:IsComplete` → `MeedyaMeta:AppleIsComplete` |
| is_mastered_for_itunes | `com.apple.iTunes:AlbumMasteredForItunes`<br>`MeedyaMeta:AppleMasteredForItunes` | `attributes.isMasteredForItunes` | library | - | `com.apple.iTunes:IsAppleDigitalMaster` → `com.apple.iTunes:AlbumMasteredForItunes`. Proof needed: `MeedyaMeta:IsAppleDigitalMaster`<br>`MeedyaMeta:IsAppleDigitalMaster` → `MeedyaMeta:AppleMasteredForItunes` |
| is_single | `com.apple.iTunes:AlbumIsSingle`<br>`MeedyaMeta:AppleIsSingle` | `attributes.isSingle` | library | - | `com.apple.iTunes:IsSingle` → `com.apple.iTunes:AlbumIsSingle`. Proof needed: `MeedyaMeta:IsSingle`<br>`MeedyaMeta:IsSingle` → `MeedyaMeta:AppleIsSingle` |
| last_modified_date | `com.apple.iTunes:AlbumLastModified`<br>`MeedyaMeta:LastModified` | `attributes.lastModifiedDate` | app | - | `MeedyaMeta:AppleLastModifiedDate` → `MeedyaMeta:LastModified`<br>`MeedyaMeta:AppleLastModified` → removed, value known wrong |
| record_label | `com.apple.iTunes:LABEL`<br>`MeedyaMeta:AppleRecordLabel` | `attributes.recordLabel` | library | - | `com.apple.iTunes:Label` → `com.apple.iTunes:LABEL`. Proof needed: `MeedyaMeta:RecordLabel`<br>`MeedyaMeta:RecordLabel` → `MeedyaMeta:AppleRecordLabel` |
| release_date | `com.apple.iTunes:AlbumReleaseDate`<br>`MeedyaMeta:AppleAlbumReleaseDate` | `attributes.releaseDate` | library | `©day` | `MeedyaMeta:AlbumReleaseDate` → `MeedyaMeta:AppleAlbumReleaseDate` |
| track_count | `com.apple.iTunes:AlbumTrackCount`<br>`com.apple.iTunes:TOTALTRACKS`<br>`MeedyaMeta:AppleTrackCount` | `attributes.trackCount` | library | `trkn` | `com.apple.iTunes:TrackCount` → `com.apple.iTunes:AlbumTrackCount` + `com.apple.iTunes:TOTALTRACKS`. Proof needed: `MeedyaMeta:TrackCount`<br>`MeedyaMeta:TrackCount` → `MeedyaMeta:AppleTrackCount` |
| upc | `com.apple.iTunes:UPC`<br>`com.apple.iTunes:BARCODE`<br>`MeedyaMeta:AppleUPC` | `attributes.upc` | library | - | `com.apple.iTunes:Barcode` → `com.apple.iTunes:BARCODE`. Proof needed: `MeedyaMeta:AppleUPC` |

## Track tags

| id | Written | JSON source | Written by | Standard atom | Old names → new |
|---|---|---|---|---|---|
| apple_music_former_song_ids | `MeedyaMeta:AppleMusicFormerSongIds` | `meta.formerIds` | app | - | - |
| apple_music_song_id | `MeedyaMeta:AppleMusicSongId` | `id` | app | `cnID` | `MeedyaMeta:AppleSongID` → `MeedyaMeta:AppleMusicSongId` (added to `MeedyaMeta:AppleMusicFormerSongIds` if a different ID is already there) |
| artist_id | `com.apple.iTunes:iTunesArtistID`<br>`MeedyaMeta:AppleMusicArtistId` | `relationships.artists.data[0].id` | library | `atID` | `com.apple.iTunes:ArtistID` → `com.apple.iTunes:iTunesArtistID`. Proof needed: `MeedyaMeta:AppleArtistID`<br>`MeedyaMeta:AppleArtistID` → `MeedyaMeta:AppleMusicArtistId` |
| audio_traits | `MeedyaMeta:AppleAudioTraits` | `attributes.audioTraits` | library | - | `MeedyaMeta:AudioTraits` → `MeedyaMeta:AppleAudioTraits` |
| composer_name | `com.apple.iTunes:Composer`<br>`MeedyaMeta:AppleComposerName` | `attributes.composerName` | library | `©wrt` | `MeedyaMeta:Composer` → `MeedyaMeta:AppleComposerName` |
| content_rating | `com.apple.iTunes:iTunesAdvisory`<br>`MeedyaMeta:AppleContentRating` | `attributes.contentRating` | library | `rtng` | `MeedyaMeta:ContentRating` → `MeedyaMeta:AppleContentRating` |
| duration_in_millis | `com.apple.iTunes:DurationMs`<br>`MeedyaMeta:AppleDurationMs` | `attributes.durationInMillis` | library | - | `MeedyaMeta:DurationMs` → `MeedyaMeta:AppleDurationMs` |
| genres | `com.apple.iTunes:Genre`<br>`MeedyaMeta:AppleGenres` | `attributes.genreNames` | library | `©gen` | `MeedyaMeta:Genres` → `MeedyaMeta:AppleGenres` |
| has_lyrics | `com.apple.iTunes:HasLyrics`<br>`MeedyaMeta:AppleHasLyrics` | `attributes.hasLyrics` | library | - | `MeedyaMeta:HasLyrics` → `MeedyaMeta:AppleHasLyrics` |
| is_apple_digital_master | `com.apple.iTunes:AppleDigitalMaster`<br>`MeedyaMeta:AppleDigitalMaster` | `attributes.isAppleDigitalMaster` | library | - | `com.apple.iTunes:IsAppleDigitalMaster` → `com.apple.iTunes:AppleDigitalMaster`. Proof needed: `MeedyaMeta:IsAppleDigitalMaster`<br>`MeedyaMeta:IsAppleDigitalMaster` → `MeedyaMeta:AppleDigitalMaster` |
| isrc | `com.apple.iTunes:ISRC` | `attributes.isrc` | library | - | `MeedyaMeta:ISRC` → `com.apple.iTunes:ISRC` |
| play_params_id | `com.apple.iTunes:PlayParamsId`<br>`MeedyaMeta:ApplePlayParamsId` | `attributes.playParams.id` | library | - | `MeedyaMeta:PlayParamsID` → `MeedyaMeta:ApplePlayParamsId` |
| preview_url | `com.apple.iTunes:PreviewUrl`<br>`MeedyaMeta:ApplePreviewUrl` | `attributes.previews[0].url` | library | - | `MeedyaMeta:PreviewURL` → `MeedyaMeta:ApplePreviewUrl` |
| release_date | `com.apple.iTunes:ReleaseDate`<br>`MeedyaMeta:AppleReleaseDate` | `attributes.releaseDate` | library | `©day` | `MeedyaMeta:TrackReleaseDate` → `MeedyaMeta:AppleReleaseDate` |
| song_id | `com.apple.iTunes:iTunesCatalogID`<br>`com.apple.iTunes:StoreID/AppleMusic` | `id` | library | `cnID` | `com.apple.iTunes:CatalogID` → `com.apple.iTunes:iTunesCatalogID` + `com.apple.iTunes:StoreID/AppleMusic`. Proof needed: `MeedyaMeta:AppleSongID` |
| url | `com.apple.iTunes:TrackUrl`<br>`MeedyaMeta:AppleTrackUrl` | `attributes.url` | library | - | `MeedyaMeta:AppleMusicURL` → `MeedyaMeta:AppleTrackUrl` |

## Tags not read from the API JSON

| id | Written | Value | Source | Old names → new | Notes |
|---|---|---|---|---|---|
| acoustid_fingerprint | `com.apple.iTunes:Acoustid Fingerprint` | Chromaprint fingerprint | AcoustID | - | Vorbis: ACOUSTID_FINGERPRINT. |
| acoustid_id | `com.apple.iTunes:Acoustid Id` | AcoustID identifier | AcoustID | - | Vorbis: ACOUSTID_ID. |
| ai_enhance_detail | `MeedyaMeta:AIEnhanceDetail`<br>`generic:AI_ENHANCE_DETAIL` | flag or text | AI content | - | - |
| ai_enhanced | `MeedyaMeta:AIEnhanced`<br>`generic:AI_ENHANCED` | flag or text | AI content | - | - |
| ai_used | `MeedyaMeta:AIUsed`<br>`generic:AI_USED` | flag or text | AI content | - | - |
| album_artist | `standard:aART` | full album artist | Apple Music: attributes.artistName | - | - |
| bpm | `standard:tmpo` | beats per minute | audio analysis | - | Listed for completeness; MeedyaDL does not write it yet. |
| catalog_number | `com.apple.iTunes:CATALOGNUMBER` | text | app | - | - |
| channel_config | `com.apple.iTunes:ChannelConfig` | 2.0, 5.1 or 7.1 | ffprobe | - | - |
| dj_last_played | `MeedyaMeta:DjLastPlayed` | number or date | play history | - | - |
| dj_play_count | `MeedyaMeta:DjPlayCount` | number or date | play history | - | - |
| encode_source | `com.apple.iTunes:EncodeSource` | Web | app | - | - |
| energy | `MeedyaMeta:Energy` | energy rating | Mixed In Key | - | - |
| first_played | `MeedyaMeta:FirstPlayed` | number or date | play history | - | - |
| genre_full | `MeedyaMeta:GenreFull` | text | genre hierarchy | - | - |
| genre_root | `MeedyaMeta:GenreRoot` | text | genre hierarchy | - | - |
| genre_source | `MeedyaMeta:GenreSource` | text | genre hierarchy | - | - |
| genre_style | `MeedyaMeta:GenreStyle` | text | genre hierarchy | - | - |
| genre_subgenre | `MeedyaMeta:GenreSubgenre` | text | genre hierarchy | - | - |
| is_ai | `MeedyaMeta:IsAI`<br>`generic:IS_AI` | flag or text | AI content | - | - |
| is_binaural | `com.apple.iTunes:isBinaural`<br>`MeedyaMeta:isBinaural` | Y; removed for other codecs | codec | - | - |
| is_downmix | `com.apple.iTunes:isDownmix`<br>`MeedyaMeta:isDownmix` | Y; removed for other codecs | codec | - | - |
| is_lossless | `com.apple.iTunes:isLossless` | Y (ALAC only) | codec | - | - |
| is_medley | `com.apple.iTunes:isMedley` | Y (title contains Medley) | app | - | - |
| itunes_country | `com.apple.iTunes:Country` | country | iTunes Search API: country | - | - |
| itunes_disc_count | `com.apple.iTunes:DiscCount` | number of discs | iTunes Search API: discCount | - | The disk total is the standard place. |
| itunes_media_type | `com.apple.iTunes:iTunesMediaType` | Music | app | - | - |
| itunes_track_url | `com.apple.iTunes:iTunesTrackURL` | web address | iTunes Search API: trackViewUrl | - | - |
| itunes_vendor | `com.apple.iTunes:Vendor` | Label:isrc:CODE | download source | - | Written by the download engine; MeedyaSuite apps only read it. |
| last_played | `MeedyaMeta:LastPlayed` | number or date | play history | - | - |
| lyrics | `standard:©lyr` | lyrics, Enhanced LRC when word timed | lyrics file | - | - |
| mik_source_locations | `MeedyaMeta:MikSourceLocations` | where values were found | Mixed In Key | - | - |
| musicbrainz_recording_id | `com.apple.iTunes:MusicBrainz Track Id` | text | app | - | - |
| musicbrainz_release_id | `com.apple.iTunes:MusicBrainz Album Id` | text | app | - | - |
| original_date | `com.apple.iTunes:ORIGINALDATE` | text | app | - | - |
| play_count | `MeedyaMeta:PlayCount` | number or date | play history | - | - |
| playback_start | `MeedyaMeta:PlaybackStart` | HH:MM:SS.mmm | user | - | - |
| playback_start_ms | `MeedyaMeta:PlaybackStartMs` | milliseconds | user | - | - |
| playback_stop | `MeedyaMeta:PlaybackStop` | HH:MM:SS.mmm | user | - | - |
| playback_stop_ms | `MeedyaMeta:PlaybackStopMs` | milliseconds | user | - | - |
| quick_tag | `MeedyaMeta:QuickTag{Category}` | comma-separated values | Quick Tag schema | - | One tag per category of the Quick Tag schema. |
| replaygain_album_gain | `com.apple.iTunes:replaygain_album_gain` | gain in dB | loudness analysis | `com.apple.iTunes:REPLAYGAIN_ALBUM_GAIN`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_ALBUM_GAIN. |
| replaygain_album_peak | `com.apple.iTunes:replaygain_album_peak` | peak | loudness analysis | `com.apple.iTunes:REPLAYGAIN_ALBUM_PEAK`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_ALBUM_PEAK. |
| replaygain_reference_loudness | `com.apple.iTunes:replaygain_reference_loudness` | loudness in LUFS | loudness analysis | `com.apple.iTunes:REPLAYGAIN_REFERENCE_LOUDNESS`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_REFERENCE_LOUDNESS. |
| replaygain_track_gain | `com.apple.iTunes:replaygain_track_gain` | gain in dB | loudness analysis | `com.apple.iTunes:REPLAYGAIN_TRACK_GAIN`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_TRACK_GAIN. |
| replaygain_track_peak | `com.apple.iTunes:replaygain_track_peak` | peak | loudness analysis | `com.apple.iTunes:REPLAYGAIN_TRACK_PEAK`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_TRACK_PEAK. |
| service_links | `MeedyaMeta:{Platform}Url` | web address of the release on another service | song.link (Odesli) | - | Platform is the service key with a capital first letter, for example SpotifyUrl, YoutubeMusicUrl, AppleMusicUrl. |
| skip_count | `MeedyaMeta:SkipCount` | number or date | play history | - | - |
| source_store | `com.apple.iTunes:SourceStore`<br>`MeedyaMeta:SourceStore` | Apple Music | app | - | - |
| spatial_audio_codec | `MeedyaMeta:SpatialAudioCodec` | atmos, ac3 or aac-binaural | codec | - | - |
| spatial_type | `com.apple.iTunes:SpatialType`<br>`MeedyaMeta:SpatialType` | Dolby Atmos or Dolby Digital | codec | - | - |
| stem_collection_id | `MeedyaMeta:StemCollectionId` | text or number | stems | - | - |
| stem_index | `MeedyaMeta:StemIndex` | text or number | stems | - | - |
| stem_instruments | `MeedyaMeta:StemInstruments` | text or number | stems | - | - |
| stem_model_version | `MeedyaMeta:StemModelVersion` | text or number | stems | - | - |
| stem_parent_track_id | `MeedyaMeta:StemParentTrackId` | text or number | stems | - | - |
| stem_role | `MeedyaMeta:StemRole` | text or number | stems | - | - |
| stem_source | `MeedyaMeta:StemSource` | text or number | stems | - | - |
| stem_total_count | `MeedyaMeta:StemTotalCount` | text or number | stems | - | - |
| subtitles_srt | `com.apple.iTunes:subtitles-srt` | subtitle text | lyrics file | - | - |
| subtitles_srt_language | `MeedyaMeta:SubtitlesSrtLanguage` | BCP 47 tag (rules in meedya-lang); und when unknown | lyrics file | - | - |
| subtitles_srt_purpose | `MeedyaMeta:SubtitlesSrtPurpose` | lyrics | app | - | - |
| subtitles_vtt | `com.apple.iTunes:subtitles-vtt` | subtitle text | lyrics file | - | - |
| subtitles_vtt_language | `MeedyaMeta:SubtitlesVttLanguage` | BCP 47 tag (rules in meedya-lang); und when unknown | lyrics file | - | - |
| subtitles_vtt_purpose | `MeedyaMeta:SubtitlesVttPurpose` | lyrics | app | - | - |
