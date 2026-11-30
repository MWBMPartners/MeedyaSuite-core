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
moved to its new name. A file the app is not writing is never touched, and no
app may open files only to rename their tags.

| Case | What happens |
|---|---|
| The new name is absent | It is written with the old value. The file is saved and read back, and only then is the old name removed. |
| The new name already holds the same value | The old name is removed. |
| The new name holds a different value | Nothing is overwritten and the old name stays. |
| The old value is known to be wrong (`mm:AppleLastModified` holding a list of album IDs where a date belongs) | The old name is removed. The value is not carried over. Any other value under that name is left alone. |
| One old name, several new names (for example `it:CatalogID`) | Each absent new name is written. The old name is removed only when all of them hold its value. |
| Several old names, one new name (for example the three album artist names) | An absent new name is written only if the old values agree. Each old name is removed only if the new names hold its value. |
| An ambiguous old name: one the older list wrote for two different things (`it:ArtistID`, `mm:AppleArtistID`, `it:` and `mm:IsAppleDigitalMaster`) | It is never copied, because its value could mean either. It is removed only when every new name it could have meant is already in the file with exactly that value. |
| A tag holding several values | All values are carried, in order. Two lists match only if identical. |
| A date moved to a date tag (`mm:AppleLastModifiedDate`) | It is converted to UTC `YYYY-MM-DDTHH:MM:SSZ` and compared in that form. |
| A value that is not text, or not a readable date | Left where it is. |

An old name that stays because of these rules is not an error. Readers still
accept it.

### How to apply it

| The app saves with | Do this |
|---|---|
| `mp4ameta` (`Tag::write_to_path`) | Save with `meedya_metadata::write_migrating(&mut tag, path)` instead. It writes your tags and the missing new names, reads the file back, then removes the old names and saves again. |
| This library's writers (`writer::tag_single_file`, `codec_tags::apply_codec_metadata_tags`, `tag_io::write_tags` and the functions built on it, `tag_io::write_registry_tags`) | Nothing: they do it. |
| Another writer, including `meedya-tags-extended::TagFile::save` | After saving, call `meedya_metadata::migrate_old_names_in_file(path)` for that file. |
| A single save that must not be repeated | `meedya_metadata::migrate_old_names(&mut tag)` just before saving. It cannot confirm against the saved file, so prefer `write_migrating`. |
| Not Rust | Follow the table above, using the old names and targets in `tags.toml`. |

Write your new values first and run the hook last. The caller holds whatever
per-file lock it uses.

`plan_writes`, `plan_removals` and `plan_migration` are pure functions, for
dry runs and tests.

## Known limit

The `lofty`-based save paths (`tag_io`, `meedya-tags-extended`) read an MP4
file into lofty's general tag model before saving it. That model keeps only one
value of some freeform tags and can change the capitals of a name (issue #102).
Until that is fixed, do not use those paths on files holding several-value tags
such as `mm:AppleMusicFormerAlbumIds`: the migration rule cannot restore a value
the save has already dropped.

<!-- generated from tags.toml: do not edit below this line -->

## Album tags

| id | Written | JSON source | Written by | Standard atom | Old names → new |
|---|---|---|---|---|---|
| apple_music_album_id | `mm:AppleMusicAlbumId` | `id` | app | `plID` | - |
| apple_music_former_album_ids | `mm:AppleMusicFormerAlbumIds` | `meta.formerIds` | app | - | - |
| artist_id | `it:AlbumArtistID`<br>`mm:AppleMusicAlbumArtistId` | `relationships.artists.data[0].id` | library | - | `it:ArtistID` → `it:AlbumArtistID`<br>`mm:AppleArtistID` → `mm:AppleMusicAlbumArtistId` |
| artist_name | `mm:AppleAlbumArtistName` | `attributes.artistName` | library | `aART` | `it:AlbumArtistSort` → `standard:aART` + `mm:AppleAlbumArtistName`<br>`it:ArtistName` → `standard:aART` + `mm:AppleAlbumArtistName`<br>`mm:AlbumArtistName` → `standard:aART` + `mm:AppleAlbumArtistName` |
| artwork_square_url | `it:MotionArtURL`<br>`mm:MotionArtURL` | `attributes.editorialVideo.motionSquareVideo1x1.video`<br>`attributes.editorialVideo.motionSquareVideo1x1.video.url`<br>`attributes.editorialVideo.motionDetailSquare.video`<br>`attributes.editorialVideo.motionDetailSquare.video.url` | library | - | `mm:MotionArtworkSquareURL` → `it:MotionArtURL` + `mm:MotionArtURL` |
| artwork_tall_url | `it:MotionArtPortraitURL`<br>`mm:MotionArtPortraitURL` | `attributes.editorialVideo.motionTallVideo3x4.video`<br>`attributes.editorialVideo.motionTallVideo3x4.video.url`<br>`attributes.editorialVideo.motionDetailTall.video`<br>`attributes.editorialVideo.motionDetailTall.video.url` | library | - | `mm:MotionArtworkTallURL` → `it:MotionArtPortraitURL` + `mm:MotionArtPortraitURL` |
| content_rating | `it:AlbumAdvisory`<br>`mm:AppleAlbumContentRating` | `attributes.contentRating` | library | `rtng` | `mm:AlbumContentRating` → `mm:AppleAlbumContentRating` |
| copyright | `it:COPYRIGHT`<br>`mm:AppleCopyright` | `attributes.copyright` | library | `cprt` | `it:Copyright` → `it:COPYRIGHT`<br>`mm:Copyright` → `mm:AppleCopyright` |
| editorial_notes | `it:AlbumEditorialNote`<br>`mm:AppleEditorialNote` | `attributes.editorialNotes.short` | library | - | `it:EditorialNotes` → `it:AlbumEditorialNote`<br>`mm:EditorialNotes` → `mm:AppleEditorialNote` |
| genre | `it:AlbumGenre`<br>`mm:AppleAlbumGenre` | `attributes.genreNames` | library | `©gen` | `mm:AlbumGenre` → `mm:AppleAlbumGenre` |
| is_compilation | `it:COMPILATION`<br>`mm:AppleIsCompilation` | `attributes.isCompilation` | library | `cpil` | `it:IsCompilation` → `it:COMPILATION`<br>`mm:IsCompilation` → `mm:AppleIsCompilation` |
| is_complete | `it:AlbumIsComplete`<br>`mm:AppleIsComplete` | `attributes.isComplete` | library | - | `it:IsComplete` → `it:AlbumIsComplete`<br>`mm:IsComplete` → `mm:AppleIsComplete` |
| is_mastered_for_itunes | `it:AlbumMasteredForItunes`<br>`mm:AppleMasteredForItunes` | `attributes.isMasteredForItunes` | library | - | `it:IsAppleDigitalMaster` → `it:AlbumMasteredForItunes`<br>`mm:IsAppleDigitalMaster` → `mm:AppleMasteredForItunes` |
| is_single | `it:AlbumIsSingle`<br>`mm:AppleIsSingle` | `attributes.isSingle` | library | - | `it:IsSingle` → `it:AlbumIsSingle`<br>`mm:IsSingle` → `mm:AppleIsSingle` |
| last_modified_date | `it:AlbumLastModified`<br>`mm:LastModified` | `attributes.lastModifiedDate` | app | - | `mm:AppleLastModifiedDate` → `mm:LastModified`<br>`mm:AppleLastModified` → removed, value known wrong |
| record_label | `it:LABEL`<br>`mm:AppleRecordLabel` | `attributes.recordLabel` | library | - | `it:Label` → `it:LABEL`<br>`mm:RecordLabel` → `mm:AppleRecordLabel` |
| release_date | `it:AlbumReleaseDate`<br>`mm:AppleAlbumReleaseDate` | `attributes.releaseDate` | library | `©day` | `mm:AlbumReleaseDate` → `mm:AppleAlbumReleaseDate` |
| track_count | `it:AlbumTrackCount`<br>`it:TOTALTRACKS`<br>`mm:AppleTrackCount` | `attributes.trackCount` | library | `trkn` | `it:TrackCount` → `it:AlbumTrackCount` + `it:TOTALTRACKS`<br>`mm:TrackCount` → `mm:AppleTrackCount` |
| upc | `it:UPC`<br>`it:Barcode`<br>`it:BARCODE`<br>`mm:AppleUPC` | `attributes.upc` | library | - | - |

## Track tags

| id | Written | JSON source | Written by | Standard atom | Old names → new |
|---|---|---|---|---|---|
| apple_music_former_song_ids | `mm:AppleMusicFormerSongIds` | `meta.formerIds` | app | - | - |
| apple_music_song_id | `mm:AppleMusicSongId` | `id` | app | `cnID` | `mm:AppleSongID` → `mm:AppleMusicSongId` |
| artist_id | `it:iTunesArtistID`<br>`mm:AppleMusicArtistId` | `relationships.artists.data[0].id` | library | `atID` | `it:ArtistID` → `it:iTunesArtistID`<br>`mm:AppleArtistID` → `mm:AppleMusicArtistId` |
| audio_traits | `mm:AppleAudioTraits` | `attributes.audioTraits` | library | - | `mm:AudioTraits` → `mm:AppleAudioTraits` |
| composer_name | `it:Composer`<br>`mm:AppleComposerName` | `attributes.composerName` | library | `©wrt` | `mm:Composer` → `mm:AppleComposerName` |
| content_rating | `it:iTunesAdvisory`<br>`mm:AppleContentRating` | `attributes.contentRating` | library | `rtng` | `mm:ContentRating` → `mm:AppleContentRating` |
| duration_in_millis | `it:DurationMs`<br>`mm:AppleDurationMs` | `attributes.durationInMillis` | library | - | `mm:DurationMs` → `mm:AppleDurationMs` |
| genres | `it:Genre`<br>`mm:AppleGenres` | `attributes.genreNames` | library | `©gen` | `mm:Genres` → `mm:AppleGenres` |
| has_lyrics | `it:HasLyrics`<br>`mm:AppleHasLyrics` | `attributes.hasLyrics` | library | - | `mm:HasLyrics` → `mm:AppleHasLyrics` |
| is_apple_digital_master | `it:AppleDigitalMaster`<br>`mm:AppleDigitalMaster` | `attributes.isAppleDigitalMaster` | library | - | `it:IsAppleDigitalMaster` → `it:AppleDigitalMaster`<br>`mm:IsAppleDigitalMaster` → `mm:AppleDigitalMaster` |
| isrc | `it:ISRC` | `attributes.isrc` | library | - | `mm:ISRC` → `it:ISRC` |
| play_params_id | `it:PlayParamsId`<br>`mm:ApplePlayParamsId` | `attributes.playParams.id` | library | - | `mm:PlayParamsID` → `mm:ApplePlayParamsId` |
| preview_url | `it:PreviewUrl`<br>`mm:ApplePreviewUrl` | `attributes.previews[0].url` | library | - | `mm:PreviewURL` → `mm:ApplePreviewUrl` |
| release_date | `it:ReleaseDate`<br>`mm:AppleReleaseDate` | `attributes.releaseDate` | library | `©day` | `mm:TrackReleaseDate` → `mm:AppleReleaseDate` |
| song_id | `it:iTunesCatalogID`<br>`it:StoreID/AppleMusic` | `id` | library | `cnID` | `it:CatalogID` → `it:iTunesCatalogID` + `it:StoreID/AppleMusic` |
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
| play_count | `mm:PlayCount` | number or date | play history | - | - |
| playback_start | `mm:PlaybackStart` | HH:MM:SS.mmm | user | - | - |
| playback_start_ms | `mm:PlaybackStartMs` | milliseconds | user | - | - |
| playback_stop | `mm:PlaybackStop` | HH:MM:SS.mmm | user | - | - |
| playback_stop_ms | `mm:PlaybackStopMs` | milliseconds | user | - | - |
| quick_tag | `mm:QuickTag{Category}` | comma-separated values | Quick Tag schema | - | One tag per category of the Quick Tag schema. |
| replaygain_album_gain | `it:replaygain_album_gain` | gain in dB | loudness analysis | `it:REPLAYGAIN_ALBUM_GAIN` → `it:replaygain_album_gain` | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_ALBUM_GAIN. |
| replaygain_album_peak | `it:replaygain_album_peak` | peak | loudness analysis | `it:REPLAYGAIN_ALBUM_PEAK` → `it:replaygain_album_peak` | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_ALBUM_PEAK. |
| replaygain_reference_loudness | `it:replaygain_reference_loudness` | loudness in LUFS | loudness analysis | `it:REPLAYGAIN_REFERENCE_LOUDNESS` → `it:replaygain_reference_loudness` | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_REFERENCE_LOUDNESS. |
| replaygain_track_gain | `it:replaygain_track_gain` | gain in dB | loudness analysis | `it:REPLAYGAIN_TRACK_GAIN` → `it:replaygain_track_gain` | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_TRACK_GAIN. |
| replaygain_track_peak | `it:replaygain_track_peak` | peak | loudness analysis | `it:REPLAYGAIN_TRACK_PEAK` → `it:replaygain_track_peak` | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_TRACK_PEAK. |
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
