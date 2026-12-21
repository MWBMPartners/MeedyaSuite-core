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
5. **Write a platform's tags only for an item that platform returned** (see
   [Platforms](#platforms)).

## Names

Everything of ours is in one group, `MeedyaMeta`.

- A value that belongs to one platform, or came from it, has a name that
  begins with that platform's spelling: `MeedyaMeta:AppleMusicSongId`,
  `MeedyaMeta:iTunesCountry`.
- A value that means the same everywhere keeps a neutral name:
  `MeedyaMeta:LastModified`, `MeedyaMeta:SpatialType`, the subtitle labels,
  play counts and so on.
- Names we invented that sit in `com.apple.iTunes` (for example
  `com.apple.iTunes:AlbumLastModified` or `com.apple.iTunes:Country`) stay there
  as well as in `MeedyaMeta`. Their spelling is not changed by the platform rule.

### Platforms

| Platform | `platform` key in `tags.toml` | Names begin with | Tags listed today |
|---|---|---|---|
| Apple Music | `apple_music` | `AppleMusic` | the catalogue album and track tags |
| iTunes Store | `itunes_store` | `iTunes` | the lookup tags and former IDs |
| Spotify | `spotify` | `Spotify` | none yet |
| YouTube | `youtube` | `YouTube` | none yet |
| YouTube Music | `youtube_music` | `YouTubeMusic` | none yet |
| BBC iPlayer | `bbc_iplayer` | `BBCiPlayer` | none yet |

The vocabulary is `[platforms]` in `tags.toml`, mirrored by
`meedya_metadata::Platform`. Every entry with a `MeedyaMeta` name says its
platform (or "neutral", or "by_name" for song.link addresses), and a test
fails when a name does not follow it. A new platform tag goes under that
platform's prefix.

**Only for an item the platform returned.** The writers take a `PlatformItem`,
which can only be made from the platform's own answer:

- `PlatformItem::apple_music_album(&album)` and
  `PlatformItem::apple_music_track(&album, &track)`: catalogue objects with an
  `id` and the right `type` (`albums`; `songs` or `music-videos`);
- `PlatformItem::itunes_store_track(&result)`: one lookup result with
  `wrapperType` "track" and a `trackId`.

Anything else, such as an empty result list or one platform's answer offered as
another's, gives `None`, so nothing of that platform is written. When Apple
Music and the iTunes Store both confirm an item, write once with each: the file
gets both sets (`MeedyaMeta:AppleMusicSongId` and `MeedyaMeta:iTunesSongId`).
The library cannot tell where JSON really came from, and cannot stop an app
writing a name by hand: pass only what the platform sent. Matching an iTunes
result to the right file is the app's job.

The Apple Music IDs are written by the app (only into files the current
download saved): take them from `item.app_written_tags(&TAG_REGISTRY)`.

**iTunes Store IDs** are written by the library. When it replaces
`MeedyaMeta:iTunesSongId` or `MeedyaMeta:iTunesAlbumId` with a different ID, the
old one is added to `MeedyaMeta:iTunesFormerSongIds` or
`MeedyaMeta:iTunesFormerAlbumIds` (several values, in the order they were
replaced, never removed). If that list holds something that is not text, the ID
is left as it was.

**Local tags** (`write_local_tags(tag, &item)`): `SourceStore` "Apple Music" is
written only for an Apple Music answer (an iTunes Store lookup does not show
where a file came from, so what is there is left), and
`com.apple.iTunes:iTunesMediaType` "Music" only when the answer says the item is
a song (not for a music video, or an album answer alone).

### song.link addresses

song.link reports where else a release is. Those are its report, not each
service's own answer, so the names say so:
`MeedyaMeta:SongLink<Platform>Url`, from `service_link_name(key)`
(`MeedyaMeta:SongLinkSpotifyUrl`, `MeedyaMeta:SongLinkiTunesUrl`,
`MeedyaMeta:SongLinkTidalUrl`). The names released apps wrote
(`MeedyaMeta:SpotifyUrl`, `MeedyaMeta:ItunesUrl`, `MeedyaMeta:YoutubeMusicUrl`
and the rest, listed in the tables) move to them. A service song.link adds later
gets a `SongLink…Url` name; there is no old name to move for it.

`MeedyaMeta:AppleMusicURL` (an old track address) and
`MeedyaMeta:AppleMusicUrl` (the old song.link address) differ only in capitals.
Both are old names now, and each moves to its own new name. A test refuses any
other names that differ only in capitals, apart from renames that change them
and names recognised beside the live one.

### Standard atoms of a platform

Where a platform has a standard MP4 atom for a value, the writers give it the
same value **when the file has none**. A value someone else set (usually the
download tool's) is kept, unless the app asks to replace it
(`write_tags_from_registry_with(.., StandardAtoms::Replace)`,
`write_registry_tags_with`, `set_standard_atom`).

| Atom | From Apple Music | From the iTunes Store |
|---|---|---|
| `cnID` (song) | app, with `AppleMusicSongId` | `trackId` |
| `plID` (album) | app, with `AppleMusicAlbumId` | `collectionId` |
| `atID` (artist) | track artist ID | `artistId` |
| `cprt`, `©wrt`, `©gen`, `©day`, `cpil` | copyright, composer, album genre, track release date, compilation | - |
| `disk` (disc total only) | - | `discCount` |

`aART` (album artist) follows the same rule, from the Apple Music album artist
name. Not written: `rtng` (published descriptions disagree on the number for
"explicit"), `trkn` (its total counts one disc, the catalogue's the whole
release) and `sfID` (a number the lookup does not give). For an app-written entry
call `writer::fill_standard_atom` or `set_standard_atom`.

### Do the platforms publish tag names of their own?

Looked up on 30 November 2026, in public pages only; no files from these
services were inspected. "None found" means this search found none, not that
none exists.

| Platform | Published embedded tag names or group | What was seen |
|---|---|---|
| Apple Music / iTunes Store | No Apple document defining these was found | The four-letter atoms `cnID`, `plID`, `atID`, `sfID` and others are documented by third-party libraries ([Mutagen](https://mutagen.readthedocs.io/en/latest/api/mp4.html), [libmp4v2 wiki](https://github.com/sergiomb2/libmp4v2/wiki/iTunesMetadata)). Apple's [item list page](https://developer.apple.com/documentation/quicktime-file-format/metadata_item_list_atom) could not be read by the tool used. |
| Spotify | None found | The [Web API track reference](https://developer.spotify.com/documentation/web-api/reference/get-track) describes response fields (`id`, `uri`, `external_ids`), not file tags. The download tool votify writes [ordinary tags](https://github.com/glomatico/votify/blob/main/votify/interface/types.py), with no Spotify group. |
| YouTube | None found | The [Data API video reference](https://developers.google.com/youtube/v3/docs/videos) describes response fields, not file tags. yt-dlp writes [generic tags](https://github.com/yt-dlp/yt-dlp/blob/master/yt_dlp/postprocessor/ffmpeg.py) such as `purl` and `comment`. |
| YouTube Music | None found | No specification turned up for exported or downloaded files. |
| BBC iPlayer | None found from the BBC | The community tool get_iplayer writes [standard atoms](https://github.com/get-iplayer/get_iplayer/wiki/tagging) such as `tvsh`, `tven` and `stik`, with no group of its own. |

So no platform group other than the standard atoms above is written, and no
"official" name is invented for any platform.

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

The names that began with `Apple` alone now begin with `AppleMusic`, and the
animated cover addresses gained that prefix. Their former names move by the
same rule. The proof asked of a `com.apple.iTunes` name has not changed: it is
still the `MeedyaMeta` name that existed when the old name was written, so
`MeedyaMeta:AppleUPC` proves `com.apple.iTunes:Barcode` and
`MeedyaMeta:AppleMusicUPC` alone does not.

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
use meedya_metadata::{edit_tags_with, set_common_tag, CommonTag, SaveFailure};
use meedya_metadata::registry::TAG_REGISTRY;
use meedya_metadata::writer::{write_last_modified, write_local_tags, write_tags_from_registry};
use meedya_metadata::PlatformItem;

// Each is `None` when that platform did not return the item.
let apple = PlatformItem::apple_music_track(&album_json, &track_json);
let store = PlatformItem::itunes_store_track(&lookup_result);

// `settings` is the app's: see "How saving works". `previous` is the pending
// record the app holds for this file, if any.
let result = edit_tags_with(path, &settings, previous, |tag| {
    for item in apple.iter().chain(&store) {
        write_tags_from_registry(tag, &TAG_REGISTRY, item);
    }
    // The platform the file came from.
    if let Some(item) = &apple {
        write_local_tags(tag, item);
    }
    meedya_metadata::codec_tags::write_lossless_tags(tag);
    write_last_modified(tag, last_modified);
    // Only a language value can be refused (it is never guessed).
    let _ = set_common_tag(tag, CommonTag::ReplayGainTrackGain, &gain);
    // ...and any mp4ameta change of the app's own
});
match result {
    Ok(report) => { /* drop any pending record */ }
    Err(SaveFailure::RetryLater { pending, .. }) => { /* store `pending` */ }
    Err(failure @ SaveFailure::Final { .. }) => { /* show it as a warning */ }
    Err(SaveFailure::Cancelled { .. }) => {}
    Err(other) => { /* a kind added later: show it as a warning */ }
}
```

The closure may run more than once (each retry reads the file afresh). Old
names are handled inside the same save.

## How saving works

**Binding for every MeedyaSuite app** (MeedyaDL, MeedyaConverter,
MeedyaManager and any later one): files are changed only through this library's
save, described here. What belongs to the app is: the folders to search, the
retry limits, and storing the records and the pending list.

### What is always true, and what the app may choose

Never switchable:

- an existing file's content is never edited in place, and no backup copy is
  made;
- the new file is published in **one step wherever the drive can; otherwise in
  two steps that never leave the user without a good copy**;
- the last good copy of anything is never deleted.

The app's choices (`SaveSettings`), with their defaults:

| Setting | Default | Meaning |
|---|---|---|
| `link_folders`, `skip_folders` | none | where a file's other names may be; folders not to search |
| `max_search_entries`, `max_search_depth` | 500,000; 32 | limits of one search |
| `cancel` | none | stops a search or a wait |
| `journal` | none | the app's store of unfinished-save records |
| `retries` | 2 at once; 3 later runs | see [Failures and retries](#failures-and-retries) |
| `keep_modification_time` | off | on: the file keeps its modification date; off: it becomes now |
| `two_step_publish` | on | off: a drive without a one-step swap is refused (`SaveError::NoOneStep`) |
| `lock_wait` | 30 seconds | the longest wait for another save of the same file (`SaveError::Busy`) |
| `on_warning` | none | told of a drive's limits (`SaveWarning`) |
| `warned` | none | a durable memory (`WarnedStore`) of the limits the user was already told about, so each is told once, not once per run |
| `refuse_unknown_link_count` | off | on: a file whose drive cannot say how many names it has is left unchanged (`SaveError::StricterSetting`). Can only make saving stricter |
| `refuse_without_locks` | off | on: a file whose drive cannot lock files is left unchanged. Can only make saving stricter |
| `open_cloud_only` | off | on: a file held only by an online service may be opened and replaced; nothing else changes |

The writers also take `StandardAtoms::Keep` (default) or `Replace`.

### Saving a file

`edit_tags_with`:

1. **locks the file** (below), then reads the record store, and notes the file's
   length, modification time, identity (inode, or the Windows volume and file
   index) and number of names;
2. copies it to a temporary file beside it (the same volume);
3. changes the copy and reads it back;
4. checks the copy against the original: the tags are what was meant and the
   audio is unchanged ([below](#how-the-audio-is-checked));
5. flushes it, locks it, looks at the original once more and swaps the copy in
   with one rename.

Any failure removes the copy and leaves the original as it was. The file keeps
the capitals and Unicode form of its name as the folder stores it.

### Room, cloud-only files, aliases and file details

- **Room.** Before the copy is made, the free space of the folder is compared
  with the file's size plus 1 MiB. Too little: nothing starts
  (`SaveError::NotEnoughSpace`, tried again in a later run). A drive that cannot
  say what is free goes ahead and fails cleanly if it is full.
- **Cloud-only files** (listed on this computer but held only by an online
  service) are neither opened nor replaced (`SaveError::CloudOnly`) unless
  `open_cloud_only` is on.
- **A macOS alias** is a small file that points to another one. It is followed
  like a symbolic link (D-047): the file it points to is changed (with its other
  hard-linked names) and the alias stays as it was. An alias whose file cannot
  be found is refused (`SaveError::IsAlias`). Symbolic links are followed, and
  the link stays.
- **A drive that can neither count a file's names nor lock files** leaves the
  file unchanged (`SaveError::CannotCountOrLock`).
- **File details.** Permissions, owner, group, extended attributes (Linux and
  macOS), the access list, the creation date (macOS and Windows) and Windows
  extra data streams go onto the copy. A detail that cannot be carried over is
  reported (`SaveWarning::DetailNotKept`) and the file is still saved.

### One save per file at a time

One exclusive lock per file, by identity, is held from the start of a save (and
of finishing, forcing or discarding a record) to its last rename or restore. It
covers every name of the file and every process:

- Linux and macOS: an advisory lock on the file itself (the old one and the new
  copy).
- Windows: a lock on an empty file in the user's temporary folder, named after
  the file's identity, so it holds between **one user's** processes only.
- A drive that cannot lock: a file with **one** name is saved (threads of one app
  are still kept apart) and `SaveWarning::NotLocked` is reported. A file with
  **several** names is left unchanged (`SaveError::CannotLock`), and an
  unfinished save of such a file is not finished there.

A second save waits up to `lock_wait`, then reads the file the first one left,
so neither change is lost. Programs that do not use this library take no lock:
the checks before each rename are what notice them.

The automatic checks run the saving and replacing tests on Linux and on Windows
(the local drive of a Windows Server machine). Tests that need symbolic links,
Unix permissions or extended attributes do not run on Windows.

**Network drives are not tested.** Locks across two computers depend on the
drive. On Linux NFS in particular, the system may drop such a lock early, as soon
as the same program closes another handle on the file (which a save does); the
checks before each rename are then the only protection. Do not call a
save from inside the closure of another save of the same file.

Apps need not share a record store to be safe: see
[Another app's unfinished save](#another-apps-unfinished-save). Only the app that
holds a save's record can finish it, so a shared store still lets any of them do
so.

### How the audio is checked

| Format | What must be the same in the copy |
|---|---|
| MP4 | the media boxes, and every track's chunk offsets (`stco`, `co64`) still pointing at the same byte of the same box |
| FLAC | stream information, seek table, cue sheet, application blocks and every frame |
| MP3, AAC (ADTS), WavPack, Monkey's Audio, Musepack | everything between the tags at the start and at the end |
| WAV, AIFF | the format and audio chunks (`fmt `, `fact`, `data`; `COMM`, `SSND`) |
| Ogg Vorbis, Opus, Speex | every packet but the comment packet, and each stream's last position |

A file that is none of these, or whose structure does not add up (for example a
cut-off download), is **refused** with the reason, before anything is written.
Tests cover MP4, FLAC, MP3, AAC, WavPack, WAV, AIFF, Vorbis and Opus; Monkey's
Audio, Musepack and Speex have no test file.

A save that would push a 32-bit MP4 offset past its limit is refused, and so is a
fragmented file that records positions which would have to move, or a file that
makes the tag library fail. For formats other than MP4 the written fields must
also read back: a value `lofty` cannot store or read back (a one-digit year in an
MP3, a date given as a track total) fails the save, and a field a format has no
place for at all is skipped without an error. Disc numbers in WavPack are stored
by `lofty` under `Disk`, which it does not read back as a disc number.

### A file with more than one name (hard links)

The new file takes the old one's place under **every** name, or under none.

1. The copy is made and checked as above.
2. Every other name is found by file identity, searching only
   `SaveSettings::link_folders` (the app's output folder and any folders the
   user lists) and their subfolders. `skip_folders` (working and temporary
   folders, which the app names) are not entered. Links to folders are not
   followed, each folder is read once however it is reached (so differently
   spelled paths do not count a name twice), the search stops at its limits, and
   setting `cancel` stops it.
3. Unless the number of names found equals the file's number of names, nothing
   changes: `SaveError::NamesNotAllFound` gives both numbers, the names found
   and why.
4. A **record** (`LinkRecord`) is stored in the app's `LinkJournal`. Without a
   store, nothing changes (`SaveError::NoRecordStore`).
5. A temporary hard link to the new file is made beside every name. If any
   cannot be made, those made are removed and nothing changes
   (`SaveError::Links`).
6. Each is renamed over its name, after checking again that the name still holds
   the old file, that the old file has not changed and that it has gained no
   name. The old content is freed after the last one.

**A part-way failure is undone first.** The names already replaced are put back:
a temporary link to the old content, which a name not yet replaced still holds,
is renamed over each. The save then reports the failure and every name is as
before (including any change another program made to the old file). A name
another program has since replaced with its own file is left to that file.

If putting back also fails, or no name holds the old content any more, the
result is `SaveError::Incomplete`, listing which names hold the new file and
which the old. Every name's content is still whole. The record stays, and
finishing it is what completes the save.

### Another app's unfinished save

A save of several names must never be overtaken by a second save that sees only
some of them: the names would end up on two files for good. Records cannot be
relied on for this, because each app has its own store. So the file system says
it itself:

- beside **every** name, from before the first change until the save is
  finished or closed, there is a lock file of this library's
  (`.meedya-link-….lock`, made for that name). Once the record is stored it is
  **marked** (it holds the save's number and path), and a marked lock file
  stays when its process dies;
- every save, with any store or none, refuses a file with a further-name
  temporary (`.meedya-link-…`) beside the name asked for;
- while searching for the names of a file with several, it refuses if **any**
  temporary of this library's (a copy too) stands beside any name found or asked
  for — except a copy that was **abandoned**: its lock file is there, unmarked,
  and held by nobody. Such a copy is from a save that ended before anything was
  recorded (a recorded save has further names beside every name, which always
  count). It is not removed by the save. A copy with no lock file, a held or
  marked one, and any on a drive that cannot lock still counts
  ([D-034](decisions/034-repair-facts-and-leftovers.md)).

The refusal is `SaveError::OtherUnfinishedSave`, naming the name and the
temporary: start the app that began that save so it can finish, then try again.
Nothing is changed, and the failure is remembered for a later run.

What this means in practice:

- After a crash before the record was stored, the marks are empty and nothing had
  changed: clean-up (any app's) removes them once they are old enough, and saving
  works again. Until then the file is refused.
- An abandoned copy beside a file with several names does not hold that file
  back. Clean-up judges it as any left-over copy.
- Marked lock files are never removed by clean-up. If the record is lost for good
  (its store was deleted), a person has to delete the named `.lock` files after
  checking that every name holds what it should.
- A name renamed or moved by hand after a crash takes its mark out of sight; the
  record and the number of names are then the only checks.

`edit_tags`, `write_tags`, `write_migrating`, `tag_single_file`,
`tag_directory_recursive`, `apply_codec_metadata_tags`, `write_registry_tags`
and the other writers without settings **refuse** a file with more than one name.
Use `edit_tags_with` or `write_tags_with`. `migrate_old_names_in_file` has no
settings either: use `edit_tags_with(path, &settings, None, |_| {})`.

### Drives with limits

**A drive that cannot say how many names a file has** (seen as a possibility on
network and virtual drives): the file is saved as one with a single name, and
`SaveWarning::LinkCountUnknown` is reported once per drive. If it did have other
names, they keep the old content. Where such a drive also gives files no
identity and cannot swap in one step, the save is refused: two steps could not
be repaired safely.

**File details that cannot be carried over** (permissions, owner, group,
extended attributes on Linux, and the modification date when it is to be kept):
the file is saved, and `SaveWarning::DetailNotKept` names the file and the detail,
every time. See [Other limits](#other-limits) for details that are not attempted.

**A drive that cannot swap a file in one step** (a rename over an existing file
fails as unsupported): the one-step swap is always tried first. Otherwise, and
if `two_step_publish` is on:

1. a record is stored (a store is needed, as for hard links);
2. the file is renamed to a temporary name beside it;
3. the new copy is renamed to the file's name;
4. the old file under the temporary name is removed.

A good file is under the name or the temporary name at every moment, but between
steps 2 and 3 the name itself is missing. If step 3 fails, the old file is
renamed straight back. After a crash there, `finish_interrupted_saves` puts the
name back and completes the save; clean-up never removes the temporary while it
may be needed. `SaveWarning::TwoStepPublish` is reported once per drive. No real
drive of this kind has been tested; the failure was simulated. The writers
without settings have no record store, so they refuse a file on such a drive.

Warnings are given once per drive and kind while the app runs, and logged.

### Unfinished saves

At start-up, before saving or cleaning anything, call
`finish_interrupted_saves(&settings)`. For each record it puts back any name a
two-step save had moved aside, then replaces the remaining names with the new
file (or, if that fails, puts the old one back, as above). Otherwise it changes
nothing and returns `SaveError::RecordMismatch` if any name is missing or holds a
different or changed file, if the old file has gained or lost a name, or if the
record is not one the library wrote. `Finished::NothingChanged` means the new
copy is gone and no name needed it.

A record that no longer matches stays until the app, ideally after asking the
user, closes it:

- `discard_interrupted_save`: no name is changed (except putting back one moved
  aside). It is refused (`SaveError::CanStillBeFinished`) while some names are
  replaced and the save still matches its record, since giving up then would
  leave the file under two contents for good;
- `force_finish_interrupted_save`: the names still holding the **unchanged** old
  file get the new one; a name another program changed, replaced or removed is
  left as it is.

Both then remove the record, the marks and the temporaries whose loss costs
nothing. Any that may be the only good copy of something is renamed to
`.meedya-kept-…`, which holds no later save back, and listed in `Closed::kept`.

While a record names a file, that file is not saved again
(`SaveError::UnfinishedSave`), provided the app passes the same store. When a
save is finished, drop its pending retry.

**The app's store** must be durable (`save` must not return before the record is
on disk). Paths that are not valid Unicode cannot be stored by `serde`, and such
a save is then refused.

### Replacing a damaged file

`replace_with_checked(path, new_file, expected, settings, previous)` puts a new
copy, which the app has checked, in the place of a file that failed its check
([D-033](decisions/033-replace-damaged-file.md),
[D-034](decisions/034-repair-facts-and-leftovers.md)). **The old content is not
kept**, so it may be used only for a file that is not a good copy.

1. When the file is checked, the app notes `file_facts(path)`: length,
   modification time, file identity and **change time** (Unix `ctime`, Windows
   `ChangeTime`). It can store them for a later run.
2. The file is locked and refused as for any save (read-only, busy, an
   unfinished save of this file by any app).
3. If its facts are no longer `expected`, nothing changes
   (`ChangedSinceChecked`, never retried). The same where "unchanged" cannot be
   shown: no change time, or neither a modification time nor an identity.
4. `new_file` is copied to a temporary name beside the file, flushed and
   compared byte for byte; it is only read, and stays where it is. It is
   refused if it is the file itself.
5. The copy gets the old file's permissions, owner and group, and on Linux and
   macOS its extended attributes. What the old file had and the copy does not is
   reported (`DetailNotKept`):
   - macOS: the access list and file flags, where there were any; the creation
     date, which nearly every file has, so expect this one each time;
   - Windows: file attributes such as Hidden and extra data streams, where
     there were any; the creation date; and, every time, any access list set on
     the file itself, which is not looked into.
   The modification date follows `keep_modification_time`.
6. The facts, change time included, are looked at once more and the copy is
   swapped in, in one step or safely in two, under every name of a hard-linked
   file or none (this needs the app's record store and the folders holding the
   names). A symbolic link stays, and the file it points to is replaced.

Core does not check media here: the app vouches for `new_file`.

**What counts as a change.** The change time moves with any change to a file,
and on Unix a program cannot set it back. On Windows it can, with a low-level
call made for that (`SetFileInformationByHandle`): an edit of the same length by
a program that then puts every time back is not seen there. Also on Windows,
setting a permission or attribute to what it already is changes nothing and is
not counted. Otherwise an edit that restores the length and the modification
time is seen, and so is the app's own rename, retagging, permission or attribute
change, or new hard link made after the facts were taken. A failed try that renamed the file or one of its names and put it back has moved it too,
and the next try (an immediate retry as well) says `ChangedSinceChecked`. A
drive whose change time does not move with every edit (some network and removable
drives may be such; not tested) leaves only the other facts.

**After `ChangedSinceChecked`, the app must not take new facts.** It treats the
file as changed and leaves it as it is. It cannot tell a change made by core's
own undone try from one made by another program or person (with immediate retries
it sees only the final `ChangedSinceChecked`), and checking the file again does
not help, since a damaged file fails its check either way: repairing it with new
facts could lose somebody's edit. The only exception is a resumed repair whose
file already matches the new copy byte for byte (below). An app takes facts only
after its **own** last change to the file (its renames, retagging and hard links
all count as changes), never in answer to `ChangedSinceChecked`.

`ChangedSinceChecked` covers both "the file changed" and "this drive cannot show
whether it changed". The app can tell the second because
`file_facts(path)?.changed` is `None` (or, rarely, there is neither a
modification time nor an identity), and word its message to suit.

After a crash, finish recorded saves and clean up as for any save. Some things
are worth knowing:

- A copy left by a process stopped before anything was recorded does not stop a
  later save or repair, with one name or several.
- Clean-up **keeps** a whole copy left beside the file while it differs from the
  file (it may be the only good copy), and keeps even a half-written one while
  the file does not read as media. Once the file has been repaired, it judges
  them against a whole file.
- A process stopped just after the swap leaves a file that no longer matches
  `expected`. A caller resuming a repair should first compare the file with its
  new copy; if they match byte for byte, the repair is already done.

### Writing code that lasts

Build the settings from the default, naming only what the app sets:

```rust
let settings = SaveSettings {
    link_folders: vec![output_folder],
    journal: Some(&journal),
    ..Default::default()
};
```

Do the same with `RetrySettings`. Every public enum that can grow is
`#[non_exhaustive]` (`SaveError`, `FailureClass`, `SaveFailure`, `SaveWarning`,
`LeftoverKept`, `Finished`, `MetadataError`, `Platform`, `StandardAtoms`,
`TagScope`, `TagValueType`, `KnownWrong`, `KeptReason`, `TagValues`,
`CommonTag`, `CodecKind`, `TemplateError`), as is `Closed`: later releases may
add cases (for example when publishing new files is added), so every `match` on
them needs a `_` arm. Treat an unknown failure as a warning to show, never as
success.

### Failures and retries

`SaveError::class()` sorts every failure. `RetrySettings` holds the limits
(`immediate`, default 2; `later_runs`, default 3).

| Class | Examples | At once | Later runs |
|---|---|---|---|
| `Temporary` | file in use, sharing violation, drive or network dropped, file changed by another program | up to `immediate` more tries | remembered, up to `later_runs` |
| `Permanent` | damaged, unsupported layout, read-only, no permission, links not possible on the drive, no record store, two-step saving needed but switched off, several names on a drive that cannot lock | none | none: reported once |
| `NoSpace` | not enough disk space | none | remembered, up to `later_runs` |
| `NamesNotFound` | not every name found | none | remembered, up to `later_runs` |
| `Unfinished` | a part-finished recorded save, this app's or another's | none | finish from the record; remembered, up to `later_runs` |
| `Cancelled` | the app stopped it | none | an earlier pending record is unchanged |

A system error not known to pass by itself counts as permanent. The limit counts
runs after the first: with 3, a file is tried in the run where it failed and in
up to three later runs.

`edit_tags_with` and `write_tags_with` return `SaveFailure`:
`RetryLater` carries a `PendingRetry` for the app to store (it replaces any
earlier one for that file); `Final` is the last word, to be shown to the user as
a warning, and ends any pending record. The pending record does not hold the
change itself: in the later run the app supplies it again. In every failure but
`Incomplete`, the file is as it was.

### Left-over temporary files

A killed process can leave temporary names:
`.meedya-save-<16 hex>-<6>.tmp` (a copy), `.meedya-link-<16 hex>-<6>.tmp` (a
further name, or a file moved aside), `.meedya-kept-<16 hex>-<6>.tmp` (kept from
a closed save; treated like a copy), and a `.lock` file of the same name. Call
`remove_leftover_save_files(&folders, older_than, journal)` after finishing
interrupted saves. It looks in the folders named and their subfolders (links to
folders are not followed) and removes a name only if all of these hold:

- it is exactly one of the names above, and a regular file, not a link;
- it is older than the threshold;
- no save holds its lock (if the drive cannot lock, it is kept);
- no unfinished save in the app's store needs it, and its lock file is not
  marked (any app's unfinished save);
- the file it belongs to is still in its folder;
- losing it loses nothing:
  - a further name goes only while its content has another name and its file
    holds that content (otherwise it is the only name, or an unfinished save
    without a record);
  - a copy goes if its content has another name too; if it is the only name,
    only when its file reads as a whole media file **and** the copy is either
    half-written or holds the same audio.

Anything that might be the only good copy is kept and reported. No other name is
ever touched.

### Other limits

- **Another program changing the file:** refused (`SaveError::Changed`), and its
  change stays. A change in the instant between the last look and the rename, or
  one that keeps the length, time and identity, cannot be noticed.
- **Artwork:** a tag read without its pictures, or without any tags, is refused.
  Removing or replacing artwork on purpose works.
- **Permission to write:** the file must be writable by this user. A file the
  owner cannot write is refused even if the group can. The folder, and every
  folder holding another name, must allow new files.
- **Cost:** each save needs free space for a second copy and the time to write
  it and read the media twice (five saves of a 50 MB file took about 1.6 s on a
  Mac's internal drive, measured before the hard-link change). macOS shares the
  unchanged blocks, so it needs less there. Network drives will be much slower.
  Without enough space the save fails and the file is unchanged.
- **Kept:** permissions; owner and group where the system allows an ordinary
  user to set them; extended attributes on Linux and macOS (and on macOS the
  creation time; access lists follow the system's file clone, not tested). A
  symbolic link stays a link.
- **Not carried over deliberately yet, and so not reported (issue #125):** on
  Windows, the file's own access list, alternate data streams, attributes and
  creation time may be replaced by those of a new file (not tested); on Linux the
  creation time is that of the new file, and access lists beyond extended
  attributes are not checked. The modification time becomes now unless
  `keep_modification_time` is set.
- Only tags are saved. Chapter changes made on the tag object are not.
- `edit_tags` cannot remove **every** tag: a result with no tags and no
  pictures at all is refused, because a tag read without its tags looks the
  same. Leave at least one tag, or clear the file with another tool.
- The library needs Rust 1.89 or later.

### Fragmented MP4

A fragmented file keeps its media in many pieces. Where the pieces record their
positions relative to themselves (the CMAF style, `default-base-is-moof`) and
there is no index at the end, tags can be saved. Where they record positions
from the start of the file (`tfhd` base data offset, or an `mfra` index), and a
tag change would move them, the save is **refused**: nothing here rewrites those
positions (issue #124). `ffmpeg`'s fragmented output (without
`default_base_moof`, or with its index) and `MP4Box -frag` are of this kind.

### How to apply it

| The app saves with | Do this |
|---|---|
| `mp4ameta`'s own `Tag::write_to_path` or any other writer that edits in place | Not allowed ([How saving works](#how-saving-works)). Move to `edit_tags_with`. |
| This library's writers | Nothing more: they apply the rule. |
| Not Rust | Follow the tables above using `tags.toml`, and the same saving rules. |

`plan_writes`, `plan_removals` and `plan_migration` are pure functions, for dry
runs and tests.

## How files are saved

Two routes, one standard (SAFE-FILE-WRITING), both in this library:

- **An existing file** (changing tags, replacing a damaged file): the save
  described above. Writers that use a tag library of their own call
  `save_with_change` or `save_tagged_file`; `TagFile::save` and the lyrics embed
  writer do. A tag library that panics on a damaged file refuses the save and
  the file stays as it was.
- **A new file** (`meedya_metadata::publish`): the finished, checked file is
  given its final name without ever overwriting another file. Where the name is
  taken, the next free number is used for the file and all its side files
  together. A replacement holds the original first and never overwrites it.

**At start-up** the app calls `publish::recover_all` once, before any saving,
publishing or clean-up. It finishes or undoes what a crash left half done: saves
of files with several names, reservations of names, unfinished publishes and
unfinished replacements. A taken name keeps both files and is reported. A
replacement that cannot be shown to be complete stays recorded and never
expires.

**Clean-up** (`remove_leftovers`) removes only temporary files with this
library's own names, no live owner and old enough: 24 hours, or 7 days on a
network drive unless the owner record shows a process that ended on this
machine. A temporary that holds the only copy of a missing name is kept and
reported.

## Known limits

- **Any writer that does not go through the checked save is unsafe.** `lofty`
  0.22.4 (this crate's) and 0.21.1 (`meedya-tags-extended`'s) destroy the start of
  the audio of a FLAC file that has **no padding and no seek table**: saving writes
  padding over the first audio bytes, and the file no longer decodes. The checked
  save sees the change and refuses, leaving such a file unchanged (so it cannot be
  tagged until the library is updated). `lofty` 0.25.5 saved the same test file
  with its audio intact (checked 30 November 2026 by decoding it); the update is
  not part of this change.
- `meedya-lyrics::embed_synced` also saves in place through `lofty`.
- `meedya-tags-extended::TagFile::save` still edits files in place through
  `lofty` (issue #121), with none of the safety above. It must move to this
  save before an app uses it on people's files. It can drop values of
  several-value tags such as `MeedyaMeta:AppleMusicFormerAlbumIds`, and nothing can
  restore them afterwards. Do not use it on files MeedyaSuite apps tagged.
- Reading through `tag_io::read_tags` still uses `lofty`, which shows only part
  of some several-value tags. Read with `mp4ameta` when that matters.
- Offsets inside encryption boxes (`saio`) are not checked.
- A crafted or damaged file can make `mp4ameta` panic. The library turns that
  into an error, but the panic message is still printed (and a program's panic
  hook still runs); a program built with `panic = "abort"` stops.

<!-- generated from tags.toml: do not edit below this line -->

## Album tags (Apple Music)

| id | Platform | Written | JSON source | Written by | Standard atom | Old names → new |
|---|---|---|---|---|---|---|
| apple_music_album_id | apple_music | `MeedyaMeta:AppleMusicAlbumId` | `id` | app | `plID` (filled when empty) | - |
| apple_music_former_album_ids | apple_music | `MeedyaMeta:AppleMusicFormerAlbumIds` | `meta.formerIds` | app | - | - |
| artist_id | apple_music | `com.apple.iTunes:AlbumArtistID`<br>`MeedyaMeta:AppleMusicAlbumArtistId` | `relationships.artists.data[0].id` | library | - | `com.apple.iTunes:ArtistID` → `com.apple.iTunes:AlbumArtistID`. Proof needed: `MeedyaMeta:AppleArtistID`<br>`MeedyaMeta:AppleArtistID` → `MeedyaMeta:AppleMusicAlbumArtistId` |
| artist_name | apple_music | `MeedyaMeta:AppleMusicAlbumArtistName` | `attributes.artistName` | library | `aART` (set) | `MeedyaMeta:AppleAlbumArtistName` → `MeedyaMeta:AppleMusicAlbumArtistName`<br>`com.apple.iTunes:AlbumArtistSort`: recognised only, never moved or removed<br>`com.apple.iTunes:ArtistName` → `MeedyaMeta:AppleMusicAlbumArtistName`. Proof needed: `MeedyaMeta:AlbumArtistName`<br>`MeedyaMeta:AlbumArtistName` → `MeedyaMeta:AppleMusicAlbumArtistName` |
| artwork_square_url | apple_music | `com.apple.iTunes:MotionArtURL`<br>`MeedyaMeta:AppleMusicMotionArtURL` | `attributes.editorialVideo.motionSquareVideo1x1.video`<br>`attributes.editorialVideo.motionSquareVideo1x1.video.url`<br>`attributes.editorialVideo.motionDetailSquare.video`<br>`attributes.editorialVideo.motionDetailSquare.video.url` | library | - | `MeedyaMeta:MotionArtURL` → `MeedyaMeta:AppleMusicMotionArtURL`<br>`MeedyaMeta:MotionArtworkSquareURL` → `com.apple.iTunes:MotionArtURL` + `MeedyaMeta:AppleMusicMotionArtURL` |
| artwork_tall_url | apple_music | `com.apple.iTunes:MotionArtPortraitURL`<br>`MeedyaMeta:AppleMusicMotionArtPortraitURL` | `attributes.editorialVideo.motionTallVideo3x4.video`<br>`attributes.editorialVideo.motionTallVideo3x4.video.url`<br>`attributes.editorialVideo.motionDetailTall.video`<br>`attributes.editorialVideo.motionDetailTall.video.url` | library | - | `MeedyaMeta:MotionArtPortraitURL` → `MeedyaMeta:AppleMusicMotionArtPortraitURL`<br>`MeedyaMeta:MotionArtworkTallURL` → `com.apple.iTunes:MotionArtPortraitURL` + `MeedyaMeta:AppleMusicMotionArtPortraitURL` |
| content_rating | apple_music | `com.apple.iTunes:AlbumAdvisory`<br>`MeedyaMeta:AppleMusicAlbumContentRating` | `attributes.contentRating` | library | `rtng` (not written) | `MeedyaMeta:AppleAlbumContentRating` → `MeedyaMeta:AppleMusicAlbumContentRating`<br>`MeedyaMeta:AlbumContentRating` → `MeedyaMeta:AppleMusicAlbumContentRating` |
| copyright | apple_music | `com.apple.iTunes:COPYRIGHT`<br>`MeedyaMeta:AppleMusicCopyright` | `attributes.copyright` | library | `cprt` (filled when empty) | `MeedyaMeta:AppleCopyright` → `MeedyaMeta:AppleMusicCopyright`<br>`com.apple.iTunes:Copyright` → `com.apple.iTunes:COPYRIGHT`. Proof needed: `MeedyaMeta:Copyright`<br>`MeedyaMeta:Copyright` → `MeedyaMeta:AppleMusicCopyright` |
| editorial_notes | apple_music | `com.apple.iTunes:AlbumEditorialNote`<br>`MeedyaMeta:AppleMusicEditorialNote` | `attributes.editorialNotes.short` | library | - | `MeedyaMeta:AppleEditorialNote` → `MeedyaMeta:AppleMusicEditorialNote`<br>`com.apple.iTunes:EditorialNotes`: recognised only, never moved or removed<br>`MeedyaMeta:EditorialNotes`: recognised only, never moved or removed |
| genre | apple_music | `com.apple.iTunes:AlbumGenre`<br>`MeedyaMeta:AppleMusicAlbumGenre` | `attributes.genreNames` | library | `©gen` (filled when empty) | `MeedyaMeta:AppleAlbumGenre` → `MeedyaMeta:AppleMusicAlbumGenre`<br>`MeedyaMeta:AlbumGenre` → `MeedyaMeta:AppleMusicAlbumGenre` |
| is_compilation | apple_music | `com.apple.iTunes:COMPILATION`<br>`MeedyaMeta:AppleMusicIsCompilation` | `attributes.isCompilation` | library | `cpil` (filled when empty) | `MeedyaMeta:AppleIsCompilation` → `MeedyaMeta:AppleMusicIsCompilation`<br>`com.apple.iTunes:IsCompilation` → `com.apple.iTunes:COMPILATION`. Proof needed: `MeedyaMeta:IsCompilation`<br>`MeedyaMeta:IsCompilation` → `MeedyaMeta:AppleMusicIsCompilation` |
| is_complete | apple_music | `com.apple.iTunes:AlbumIsComplete`<br>`MeedyaMeta:AppleMusicIsComplete` | `attributes.isComplete` | library | - | `MeedyaMeta:AppleIsComplete` → `MeedyaMeta:AppleMusicIsComplete`<br>`com.apple.iTunes:IsComplete` → `com.apple.iTunes:AlbumIsComplete`. Proof needed: `MeedyaMeta:IsComplete`<br>`MeedyaMeta:IsComplete` → `MeedyaMeta:AppleMusicIsComplete` |
| is_mastered_for_itunes | apple_music | `com.apple.iTunes:AlbumMasteredForItunes`<br>`MeedyaMeta:AppleMusicMasteredForItunes` | `attributes.isMasteredForItunes` | library | - | `MeedyaMeta:AppleMasteredForItunes` → `MeedyaMeta:AppleMusicMasteredForItunes`<br>`com.apple.iTunes:IsAppleDigitalMaster` → `com.apple.iTunes:AlbumMasteredForItunes`. Proof needed: `MeedyaMeta:IsAppleDigitalMaster`<br>`MeedyaMeta:IsAppleDigitalMaster` → `MeedyaMeta:AppleMusicMasteredForItunes` |
| is_single | apple_music | `com.apple.iTunes:AlbumIsSingle`<br>`MeedyaMeta:AppleMusicIsSingle` | `attributes.isSingle` | library | - | `MeedyaMeta:AppleIsSingle` → `MeedyaMeta:AppleMusicIsSingle`<br>`com.apple.iTunes:IsSingle` → `com.apple.iTunes:AlbumIsSingle`. Proof needed: `MeedyaMeta:IsSingle`<br>`MeedyaMeta:IsSingle` → `MeedyaMeta:AppleMusicIsSingle` |
| last_modified_date | neutral | `com.apple.iTunes:AlbumLastModified`<br>`MeedyaMeta:LastModified` | `attributes.lastModifiedDate` | app | - | `MeedyaMeta:AppleLastModifiedDate` → `MeedyaMeta:LastModified`<br>`MeedyaMeta:AppleLastModified` → removed, value known wrong |
| record_label | apple_music | `com.apple.iTunes:LABEL`<br>`MeedyaMeta:AppleMusicRecordLabel` | `attributes.recordLabel` | library | - | `MeedyaMeta:AppleRecordLabel` → `MeedyaMeta:AppleMusicRecordLabel`<br>`com.apple.iTunes:Label` → `com.apple.iTunes:LABEL`. Proof needed: `MeedyaMeta:RecordLabel`<br>`MeedyaMeta:RecordLabel` → `MeedyaMeta:AppleMusicRecordLabel` |
| release_date | apple_music | `com.apple.iTunes:AlbumReleaseDate`<br>`MeedyaMeta:AppleMusicAlbumReleaseDate` | `attributes.releaseDate` | library | `©day` (not written) | `MeedyaMeta:AppleAlbumReleaseDate` → `MeedyaMeta:AppleMusicAlbumReleaseDate`<br>`MeedyaMeta:AlbumReleaseDate` → `MeedyaMeta:AppleMusicAlbumReleaseDate` |
| track_count | apple_music | `com.apple.iTunes:AlbumTrackCount`<br>`com.apple.iTunes:TOTALTRACKS`<br>`MeedyaMeta:AppleMusicTrackCount` | `attributes.trackCount` | library | `trkn` (not written) | `MeedyaMeta:AppleTrackCount` → `MeedyaMeta:AppleMusicTrackCount`<br>`com.apple.iTunes:TrackCount` → `com.apple.iTunes:AlbumTrackCount` + `com.apple.iTunes:TOTALTRACKS`. Proof needed: `MeedyaMeta:TrackCount`<br>`MeedyaMeta:TrackCount` → `MeedyaMeta:AppleMusicTrackCount` |
| upc | apple_music | `com.apple.iTunes:UPC`<br>`com.apple.iTunes:BARCODE`<br>`MeedyaMeta:AppleMusicUPC` | `attributes.upc` | library | - | `MeedyaMeta:AppleUPC` → `MeedyaMeta:AppleMusicUPC`<br>`com.apple.iTunes:Barcode` → `com.apple.iTunes:BARCODE`. Proof needed: `MeedyaMeta:AppleUPC` |

## Track tags (Apple Music)

| id | Platform | Written | JSON source | Written by | Standard atom | Old names → new |
|---|---|---|---|---|---|---|
| apple_music_former_song_ids | apple_music | `MeedyaMeta:AppleMusicFormerSongIds` | `meta.formerIds` | app | - | - |
| apple_music_song_id | apple_music | `MeedyaMeta:AppleMusicSongId` | `id` | app | `cnID` (filled when empty) | `MeedyaMeta:AppleSongID` → `MeedyaMeta:AppleMusicSongId` (added to `MeedyaMeta:AppleMusicFormerSongIds` if a different ID is already there) |
| artist_id | apple_music | `com.apple.iTunes:iTunesArtistID`<br>`MeedyaMeta:AppleMusicArtistId` | `relationships.artists.data[0].id` | library | `atID` (filled when empty) | `com.apple.iTunes:ArtistID` → `com.apple.iTunes:iTunesArtistID`. Proof needed: `MeedyaMeta:AppleArtistID`<br>`MeedyaMeta:AppleArtistID` → `MeedyaMeta:AppleMusicArtistId` |
| audio_traits | apple_music | `MeedyaMeta:AppleMusicAudioTraits` | `attributes.audioTraits` | library | - | `MeedyaMeta:AppleAudioTraits` → `MeedyaMeta:AppleMusicAudioTraits`<br>`MeedyaMeta:AudioTraits` → `MeedyaMeta:AppleMusicAudioTraits` |
| composer_name | apple_music | `com.apple.iTunes:Composer`<br>`MeedyaMeta:AppleMusicComposerName` | `attributes.composerName` | library | `©wrt` (filled when empty) | `MeedyaMeta:AppleComposerName` → `MeedyaMeta:AppleMusicComposerName`<br>`MeedyaMeta:Composer` → `MeedyaMeta:AppleMusicComposerName` |
| content_rating | apple_music | `com.apple.iTunes:iTunesAdvisory`<br>`MeedyaMeta:AppleMusicContentRating` | `attributes.contentRating` | library | `rtng` (not written) | `MeedyaMeta:AppleContentRating` → `MeedyaMeta:AppleMusicContentRating`<br>`MeedyaMeta:ContentRating` → `MeedyaMeta:AppleMusicContentRating` |
| duration_in_millis | apple_music | `com.apple.iTunes:DurationMs`<br>`MeedyaMeta:AppleMusicDurationMs` | `attributes.durationInMillis` | library | - | `MeedyaMeta:AppleDurationMs` → `MeedyaMeta:AppleMusicDurationMs`<br>`MeedyaMeta:DurationMs` → `MeedyaMeta:AppleMusicDurationMs` |
| genres | apple_music | `com.apple.iTunes:Genre`<br>`MeedyaMeta:AppleMusicGenres` | `attributes.genreNames` | library | `©gen` (not written) | `MeedyaMeta:AppleGenres` → `MeedyaMeta:AppleMusicGenres`<br>`MeedyaMeta:Genres` → `MeedyaMeta:AppleMusicGenres` |
| has_lyrics | apple_music | `com.apple.iTunes:HasLyrics`<br>`MeedyaMeta:AppleMusicHasLyrics` | `attributes.hasLyrics` | library | - | `MeedyaMeta:AppleHasLyrics` → `MeedyaMeta:AppleMusicHasLyrics`<br>`MeedyaMeta:HasLyrics` → `MeedyaMeta:AppleMusicHasLyrics` |
| is_apple_digital_master | apple_music | `com.apple.iTunes:AppleDigitalMaster`<br>`MeedyaMeta:AppleMusicDigitalMaster` | `attributes.isAppleDigitalMaster` | library | - | `MeedyaMeta:AppleDigitalMaster` → `MeedyaMeta:AppleMusicDigitalMaster`<br>`com.apple.iTunes:IsAppleDigitalMaster` → `com.apple.iTunes:AppleDigitalMaster`. Proof needed: `MeedyaMeta:IsAppleDigitalMaster`<br>`MeedyaMeta:IsAppleDigitalMaster` → `MeedyaMeta:AppleMusicDigitalMaster` |
| isrc | neutral | `com.apple.iTunes:ISRC` | `attributes.isrc` | library | - | `MeedyaMeta:ISRC` → `com.apple.iTunes:ISRC` |
| play_params_id | apple_music | `com.apple.iTunes:PlayParamsId`<br>`MeedyaMeta:AppleMusicPlayParamsId` | `attributes.playParams.id` | library | - | `MeedyaMeta:ApplePlayParamsId` → `MeedyaMeta:AppleMusicPlayParamsId`<br>`MeedyaMeta:PlayParamsID` → `MeedyaMeta:AppleMusicPlayParamsId` |
| preview_url | apple_music | `com.apple.iTunes:PreviewUrl`<br>`MeedyaMeta:AppleMusicPreviewUrl` | `attributes.previews[0].url` | library | - | `MeedyaMeta:ApplePreviewUrl` → `MeedyaMeta:AppleMusicPreviewUrl`<br>`MeedyaMeta:PreviewURL` → `MeedyaMeta:AppleMusicPreviewUrl` |
| release_date | apple_music | `com.apple.iTunes:ReleaseDate`<br>`MeedyaMeta:AppleMusicReleaseDate` | `attributes.releaseDate` | library | `©day` (filled when empty) | `MeedyaMeta:AppleReleaseDate` → `MeedyaMeta:AppleMusicReleaseDate`<br>`MeedyaMeta:TrackReleaseDate` → `MeedyaMeta:AppleMusicReleaseDate` |
| song_id | apple_music | `com.apple.iTunes:iTunesCatalogID`<br>`com.apple.iTunes:StoreID/AppleMusic` | `id` | library | `cnID` (not written) | `com.apple.iTunes:CatalogID` → `com.apple.iTunes:iTunesCatalogID` + `com.apple.iTunes:StoreID/AppleMusic`. Proof needed: `MeedyaMeta:AppleSongID` |
| url | apple_music | `com.apple.iTunes:TrackUrl`<br>`MeedyaMeta:AppleMusicTrackUrl` | `attributes.url` | library | - | `MeedyaMeta:AppleTrackUrl` → `MeedyaMeta:AppleMusicTrackUrl`<br>`MeedyaMeta:AppleMusicURL` → `MeedyaMeta:AppleMusicTrackUrl` |

## Track tags (iTunes Store lookup)

| id | Platform | Written | JSON source | Written by | Standard atom | Old names → new |
|---|---|---|---|---|---|---|
| itunes_album_id | itunes_store | `MeedyaMeta:iTunesAlbumId` | `collectionId` | library | `plID` (filled when empty) | - |
| itunes_artist_id | itunes_store | `MeedyaMeta:iTunesArtistId` | `artistId` | library | `atID` (filled when empty) | - |
| itunes_country | itunes_store | `com.apple.iTunes:Country`<br>`MeedyaMeta:iTunesCountry` | `country` | library | - | - |
| itunes_disc_count | itunes_store | `com.apple.iTunes:DiscCount`<br>`MeedyaMeta:iTunesDiscCount` | `discCount` | library | `disk` (filled when empty) | - |
| itunes_song_id | itunes_store | `MeedyaMeta:iTunesSongId` | `trackId` | library | `cnID` (filled when empty) | - |
| itunes_track_url | itunes_store | `com.apple.iTunes:iTunesTrackURL`<br>`MeedyaMeta:iTunesTrackUrl` | `trackViewUrl` | library | - | - |

## Tags not read from the API JSON

| id | Written | Value | Source | Old names → new | Notes |
|---|---|---|---|---|---|
| acoustid_fingerprint | `com.apple.iTunes:Acoustid Fingerprint` | Chromaprint fingerprint | AcoustID | - | Vorbis: ACOUSTID_FINGERPRINT. |
| acoustid_id | `com.apple.iTunes:Acoustid Id` | AcoustID identifier | AcoustID | - | Vorbis: ACOUSTID_ID. |
| ai_enhance_detail | `MeedyaMeta:AIEnhanceDetail`<br>`generic:AI_ENHANCE_DETAIL` | flag or text | AI content | - | - |
| ai_enhanced | `MeedyaMeta:AIEnhanced`<br>`generic:AI_ENHANCED` | flag or text | AI content | - | - |
| ai_used | `MeedyaMeta:AIUsed`<br>`generic:AI_USED` | flag or text | AI content | - | - |
| album_artist | `standard:aART` | full album artist | Apple Music: attributes.artistName | - | - |
| arranger | `com.apple.iTunes:ARRANGER` | text | app | - | - |
| bpm | `standard:tmpo` | beats per minute | audio analysis | - | Listed for completeness; MeedyaDL does not write it yet. |
| catalog_number | `com.apple.iTunes:CATALOGNUMBER` | text | app | - | - |
| channel_config | `com.apple.iTunes:ChannelConfig` | 2.0, 5.1 or 7.1 | ffprobe | - | - |
| conductor | `com.apple.iTunes:CONDUCTOR` | text | app | - | - |
| dj_last_played | `MeedyaMeta:DjLastPlayed` | number or date | play history | - | - |
| dj_play_count | `MeedyaMeta:DjPlayCount` | number or date | play history | - | - |
| encode_source | `com.apple.iTunes:EncodeSource` | Web | app | - | - |
| energy | `MeedyaMeta:Energy` | energy rating | Mixed In Key | - | - |
| engineer | `com.apple.iTunes:ENGINEER` | text | app | - | - |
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
| iswc | `com.apple.iTunes:ISWC` | text | app | - | - |
| itunes_former_album_ids | `MeedyaMeta:iTunesFormerAlbumIds` | several values in one tag: IDs this file held before | iTunes Search API | - | The library only ever adds to it, when it replaces the current ID. |
| itunes_former_song_ids | `MeedyaMeta:iTunesFormerSongIds` | several values in one tag: IDs this file held before | iTunes Search API | - | The library only ever adds to it, when it replaces the current ID. |
| itunes_media_type | `com.apple.iTunes:iTunesMediaType` | Music (songs only) | app | - | - |
| itunes_plain_album | `com.apple.iTunes:ALBUM` | text | app | - | - |
| itunes_plain_albumartist | `com.apple.iTunes:ALBUMARTIST` | text | app | - | - |
| itunes_plain_artist | `com.apple.iTunes:ARTIST` | text | app | - | - |
| itunes_plain_comment | `com.apple.iTunes:COMMENT` | text | app | - | - |
| itunes_plain_date | `com.apple.iTunes:DATE` | text | app | - | - |
| itunes_plain_description | `com.apple.iTunes:DESCRIPTION` | text | app | - | - |
| itunes_plain_discnumber | `com.apple.iTunes:DISCNUMBER` | text | app | - | - |
| itunes_plain_encoder | `com.apple.iTunes:ENCODER` | text | app | - | - |
| itunes_plain_lyrics | `com.apple.iTunes:LYRICS` | text | app | - | - |
| itunes_plain_title | `com.apple.iTunes:TITLE` | text | app | - | - |
| itunes_plain_totaldiscs | `com.apple.iTunes:TOTALDISCS` | text | app | - | - |
| itunes_plain_tracknumber | `com.apple.iTunes:TRACKNUMBER` | text | app | - | - |
| itunes_vendor | `com.apple.iTunes:Vendor` | Label:isrc:CODE | download source | - | Written by the download engine; MeedyaSuite apps only read it. |
| language | `com.apple.iTunes:LANGUAGE` | text | app | - | - |
| last_played | `MeedyaMeta:LastPlayed` | number or date | play history | - | - |
| lyricist | `com.apple.iTunes:LYRICIST` | text | app | - | - |
| lyrics | `standard:©lyr` | lyrics, Enhanced LRC when word timed | lyrics file | - | - |
| mik_source_locations | `MeedyaMeta:MikSourceLocations` | where values were found | Mixed In Key | - | - |
| mixer | `com.apple.iTunes:MIXER` | text | app | - | - |
| musicbrainz_recording_id | `com.apple.iTunes:MusicBrainz Track Id` | text | app | - | - |
| musicbrainz_release_group_id | `com.apple.iTunes:MusicBrainz Release Group Id` | text | app | - | - |
| musicbrainz_release_id | `com.apple.iTunes:MusicBrainz Album Id` | text | app | - | - |
| musicbrainz_work_id | `com.apple.iTunes:MusicBrainz Work Id` | text | app | - | - |
| original_date | `com.apple.iTunes:ORIGINALDATE` | text | app | - | - |
| play_count | `MeedyaMeta:PlayCount` | number or date | play history | - | - |
| playback_start | `MeedyaMeta:PlaybackStart` | HH:MM:SS.mmm | user | - | - |
| playback_start_ms | `MeedyaMeta:PlaybackStartMs` | milliseconds | user | - | - |
| playback_stop | `MeedyaMeta:PlaybackStop` | HH:MM:SS.mmm | user | - | - |
| playback_stop_ms | `MeedyaMeta:PlaybackStopMs` | milliseconds | user | - | - |
| producer | `com.apple.iTunes:PRODUCER` | text | app | - | - |
| quick_tag | `MeedyaMeta:QuickTag{Category}` | comma-separated values | Quick Tag schema | - | One tag per category of the Quick Tag schema. |
| remixer | `com.apple.iTunes:REMIXER` | text | app | - | - |
| replaygain_album_gain | `com.apple.iTunes:replaygain_album_gain` | gain in dB | loudness analysis | `com.apple.iTunes:REPLAYGAIN_ALBUM_GAIN`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_ALBUM_GAIN. |
| replaygain_album_peak | `com.apple.iTunes:replaygain_album_peak` | peak | loudness analysis | `com.apple.iTunes:REPLAYGAIN_ALBUM_PEAK`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_ALBUM_PEAK. |
| replaygain_reference_loudness | `com.apple.iTunes:replaygain_reference_loudness` | loudness in LUFS | loudness analysis | `com.apple.iTunes:REPLAYGAIN_REFERENCE_LOUDNESS`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_REFERENCE_LOUDNESS. |
| replaygain_track_gain | `com.apple.iTunes:replaygain_track_gain` | gain in dB | loudness analysis | `com.apple.iTunes:REPLAYGAIN_TRACK_GAIN`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_TRACK_GAIN. |
| replaygain_track_peak | `com.apple.iTunes:replaygain_track_peak` | peak | loudness analysis | `com.apple.iTunes:REPLAYGAIN_TRACK_PEAK`: recognised only, never moved or removed | Lower case in MP4. Vorbis comments and ID3 TXXX use REPLAYGAIN_TRACK_PEAK. |
| skip_count | `MeedyaMeta:SkipCount` | number or date | play history | - | - |
| song_link_amazon_music | `MeedyaMeta:SongLinkAmazonMusicUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:AmazonMusicUrl` → `MeedyaMeta:SongLinkAmazonMusicUrl` | - |
| song_link_amazon_store | `MeedyaMeta:SongLinkAmazonStoreUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:AmazonStoreUrl` → `MeedyaMeta:SongLinkAmazonStoreUrl` | - |
| song_link_anghami | `MeedyaMeta:SongLinkAnghamiUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:AnghamiUrl` → `MeedyaMeta:SongLinkAnghamiUrl` | - |
| song_link_apple_music | `MeedyaMeta:SongLinkAppleMusicUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:AppleMusicUrl` → `MeedyaMeta:SongLinkAppleMusicUrl` | - |
| song_link_audiomack | `MeedyaMeta:SongLinkAudiomackUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:AudiomackUrl` → `MeedyaMeta:SongLinkAudiomackUrl` | - |
| song_link_audius | `MeedyaMeta:SongLinkAudiusUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:AudiusUrl` → `MeedyaMeta:SongLinkAudiusUrl` | - |
| song_link_bandcamp | `MeedyaMeta:SongLinkBandcampUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:BandcampUrl` → `MeedyaMeta:SongLinkBandcampUrl` | - |
| song_link_boomplay | `MeedyaMeta:SongLinkBoomplayUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:BoomplayUrl` → `MeedyaMeta:SongLinkBoomplayUrl` | - |
| song_link_deezer | `MeedyaMeta:SongLinkDeezerUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:DeezerUrl` → `MeedyaMeta:SongLinkDeezerUrl` | - |
| song_link_google | `MeedyaMeta:SongLinkGoogleUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:GoogleUrl` → `MeedyaMeta:SongLinkGoogleUrl` | - |
| song_link_google_store | `MeedyaMeta:SongLinkGoogleStoreUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:GoogleStoreUrl` → `MeedyaMeta:SongLinkGoogleStoreUrl` | - |
| song_link_itunes | `MeedyaMeta:SongLinkiTunesUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:ItunesUrl` → `MeedyaMeta:SongLinkiTunesUrl` | - |
| song_link_napster | `MeedyaMeta:SongLinkNapsterUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:NapsterUrl` → `MeedyaMeta:SongLinkNapsterUrl` | - |
| song_link_other | `MeedyaMeta:SongLink{Platform}Url` | web address of the release on a service not listed above | song.link (Odesli) | - | Platform is the song.link key with a capital first letter (service_link_name). |
| song_link_pandora | `MeedyaMeta:SongLinkPandoraUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:PandoraUrl` → `MeedyaMeta:SongLinkPandoraUrl` | - |
| song_link_soundcloud | `MeedyaMeta:SongLinkSoundcloudUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:SoundcloudUrl` → `MeedyaMeta:SongLinkSoundcloudUrl` | - |
| song_link_spinrilla | `MeedyaMeta:SongLinkSpinrillaUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:SpinrillaUrl` → `MeedyaMeta:SongLinkSpinrillaUrl` | - |
| song_link_spotify | `MeedyaMeta:SongLinkSpotifyUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:SpotifyUrl` → `MeedyaMeta:SongLinkSpotifyUrl` | - |
| song_link_tidal | `MeedyaMeta:SongLinkTidalUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:TidalUrl` → `MeedyaMeta:SongLinkTidalUrl` | - |
| song_link_yandex | `MeedyaMeta:SongLinkYandexUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:YandexUrl` → `MeedyaMeta:SongLinkYandexUrl` | - |
| song_link_youtube | `MeedyaMeta:SongLinkYouTubeUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:YoutubeUrl` → `MeedyaMeta:SongLinkYouTubeUrl` | - |
| song_link_youtube_music | `MeedyaMeta:SongLinkYouTubeMusicUrl` | web address of the release | song.link (Odesli) | `MeedyaMeta:YoutubeMusicUrl` → `MeedyaMeta:SongLinkYouTubeMusicUrl` | - |
| source_store | `com.apple.iTunes:SourceStore`<br>`MeedyaMeta:SourceStore` | Apple Music (written only for an Apple Music answer) | app | - | - |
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
| subtitle | `com.apple.iTunes:SUBTITLE` | text | app | - | - |
| subtitles_srt | `com.apple.iTunes:subtitles-srt` | subtitle text | lyrics file | - | - |
| subtitles_srt_language | `MeedyaMeta:SubtitlesSrtLanguage` | BCP 47 tag (rules in meedya-lang); und when unknown | lyrics file | - | - |
| subtitles_srt_purpose | `MeedyaMeta:SubtitlesSrtPurpose` | lyrics | app | - | - |
| subtitles_vtt | `com.apple.iTunes:subtitles-vtt` | subtitle text | lyrics file | - | - |
| subtitles_vtt_language | `MeedyaMeta:SubtitlesVttLanguage` | BCP 47 tag (rules in meedya-lang); und when unknown | lyrics file | - | - |
| subtitles_vtt_purpose | `MeedyaMeta:SubtitlesVttPurpose` | lyrics | app | - | - |
