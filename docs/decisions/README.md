# Decisions, one file each

**Issue: #115** (where this register was started).

Search this folder before putting any question to the owner. If a decision
covers it, follow it and say so. A record is never edited: a decision taken
again is a new file naming the one it supersedes. Check the records against the
code at every documentation sweep.

Checked for shape by `tools/audit-checks/check_decisions_recorded.py`.

## The register

| No. | Date | Decision | Status |
|---|---|---|---|
| D-001 | 2026-11-30 | [core main's tag list is the master; old names are read, never written](001-master-tag-list.md) | Current |
| D-002 | 2026-11-30 | [Old tag names are moved when an app writes a file anyway](002-move-old-tag-names.md) | Current |
| D-003 | 2026-11-30 | [Three player-facing names are corrected](003-player-names.md) | Current |
| D-004 | 2026-11-30 | [Old long write-ups are recognised and never moved](004-long-editorial-note.md) | Current |
| D-005 | 2026-11-30 | [Files are saved through a confirmed temporary copy](005-safe-saving.md) | Current |
| D-006 | 2026-11-30 | [Only BARCODE is written; Barcode is an old name](006-barcode.md) | Current |
| D-007 | 2026-11-30 | [Names shared with other programs move only with proof](007-other-programs-names.md) | Current |
| D-008 | 2026-11-30 | [Files with several hard links are saved in place](008-hard-links-in-place.md) | Superseded by D-015 |
| D-009 | 2026-11-30 | [Apps save each file once, with all changes together](009-one-save-per-file.md) | Current |
| D-010 | 2026-11-30 | [Tag group names are written in full](010-group-names-in-full.md) | Current |
| D-011 | 2026-11-30 | [Our names begin with the platform they belong to](011-platform-names.md) | Current |
| D-012 | 2026-11-30 | [iTunes Store information has its own names, beside Apple Music's](012-itunes-store-tags.md) | Current |
| D-013 | 2026-11-30 | [A platform's official tags are written as well as ours](013-platform-official-tags.md) | Current |
| D-014 | 2026-11-30 | [Our invented names stay in com.apple.iTunes as well](014-invented-itunes-names-stay.md) | Current |
| D-015 | 2026-11-30 | [No file is ever edited in place, whatever its names](015-never-edit-in-place.md) | Current |
| D-016 | 2026-11-30 | [Which failed saves are tried again](016-save-retries.md) | Current |
| D-017 | 2026-11-30 | [Left-over temporary files are removed, carefully](017-leftover-cleanup.md) | Current |
| D-018 | 2026-11-30 | [This saving is the standard for every MeedyaSuite app](018-saving-standard.md) | Current |
| D-019 | 2026-11-30 | [Addresses from song.link are named for song.link](019-song-link-names.md) | Current |
| D-020 | 2026-11-30 | [Former iTunes Store IDs are kept](020-itunes-former-ids.md) | Current |
| D-021 | 2026-11-30 | [Standard atoms another party set are kept](021-standard-atoms-kept.md) | Current |
| D-022 | 2026-11-30 | [Drives that can do less are saved with a warning](022-drive-limits.md) | Current |
| D-023 | 2026-11-30 | [The modification date becomes now, unless the app keeps it](023-modification-date.md) | Current |
| D-024 | 2026-11-30 | [Three saving rules can never be switched off](024-never-switchable.md) | Current |
| D-025 | 2026-11-30 | [Clean-up may delete a half-written copy of an intact file](025-cleanup-half-written.md) | Current |
| D-026 | 2026-11-30 | [On a drive that cannot lock files, only single-name files are saved](026-drive-without-locks.md) | Current |
| D-027 | 2026-11-30 | [The remaining name questions are agreed](027-neutral-and-apple-music-names.md) | Current |
| D-028 | 2026-11-30 | [A file detail that cannot be carried over is reported, not refused](028-details-not-kept.md) | Current |
| D-029 | 2026-11-30 | [The rating atom and track totals wait for real files](029-rating-and-track-totals-later.md) | Current |
| D-030 | 2026-11-30 | [Saving without settings refuses drives that need two steps](030-no-settings-refuse-two-step.md) | Current |
| D-031 | 2026-11-30 | [Further points are settled from three principles](031-settled-from-principles.md) | Current |
| D-032 | 2026-11-30 | [New files are checked by one shared checker that runs FFmpeg](032-new-file-checks.md) | Current |
| D-033 | 2026-12-01 | [A damaged download is replaced by a checked copy, and not held](033-replace-damaged-file.md) | Superseded in part by D-034 |
| D-034 | 2026-12-01 | [A repair is never locked out, and any change to the file counts](034-repair-facts-and-leftovers.md) | Current |
| D-035 | 2026-12-21 | [New files are published by core, never over another file](035-publish-new-files.md) | Current |
| D-036 | 2026-12-21 | [A cross-drive copy counts as checked when byte-identical; a lone placeholder is never removed by itself](036-cross-drive-and-reservation.md) | Current |
| D-037 | 2026-12-21 | [A replaced original is held first, and the replacement never overwrites](037-replace-and-hold.md) | Current |
| D-038 | 2026-12-21 | [A hold ends after its period; only a confirmed new file lets a held file be deleted](038-hold-expiry.md) | Current |
| D-039 | 2026-12-21 | [A numbered set that later passes replaces the originals, with its side files](039-promote-numbered.md) | Current |
| D-040 | 2026-12-21 | [Twelve MP4 labels are listed in the master tag list, with industry spellings](040-itunes-labels-listed.md) | Superseded in part by D-041 |
| D-041 | 2026-12-21 | [Twelve plain MP4 field names are listed in the master tag list (applied from principles; owner may overrule)](041-plain-itunes-field-names-listed.md) | Superseded in part by D-046 |
| D-042 | 2026-12-21 | [Clean-up of new-file leftovers: own names only, nothing holding the only copy](042-cleanup-of-new-file-leftovers.md) | Current |
| D-043 | 2026-12-21 | [One start-up recovery, `recover_all`, in a fixed order](043-one-startup-recovery.md) | Current |
| D-044 | 2026-12-21 | [Saving an existing file: cloud-only, space, no-lock drives, stricter settings, creation date](044-existing-file-gaps.md) | Superseded in part by D-047 |
| D-045 | 2026-12-21 | [`TagFile::save` and the lyrics embed writer use the one safe route](045-other-writers-use-the-safe-route.md) | Current |
| D-046 | 2026-12-21 | [The master list keeps the existing `Composer` and `Genre` spellings](046-composer-and-genre-spellings.md) | Current |
| D-047 | 2026-12-21 | [A macOS alias is followed to its file when saving tags](047-follow-mac-alias.md) | Current |
| D-048 | 2026-12-21 | [A held original is kept, and reported as needing a person, when the new file changed and there is no Trash](048-hold-kept-when-the-new-file-changed.md) | Current |
| D-049 | 2026-12-21 | [Windows locks leave content readable; a set is never split; recovery goes on past a failed record](049-windows-locks-and-recovery-that-goes-on.md) | Superseded in part by D-050 |
| D-050 | 2026-12-21 | [Undoing a promoted set is honest about several-name originals; recovery counts as called even with a record left](050-set-rollback-and-recovery-called-not-clean.md) | Current |
| D-051 | 2026-12-28 | [The multiview layout model starts as a provisional crate of its own, `meedya-composition`](051-multiview-layout-model-first-slice.md) | Superseded in part by D-055 |
| D-052 | 2026-12-29 | [The MP4/MOV layout reader is read-only, keeps raw numbers, and does not interpret position or flag 0x8](052-mp4-mov-layout-reader-is-read-only-and-never-interprets.md) | Current |
| D-053 | 2026-12-29 | [MP4/MOV position is read exactly or refused, written back to the nearest and reported; rotation and mirroring join the view; nothing is called picture-in-picture](053-mp4-position-translation-exact-or-refused.md) | Superseded in part by D-071 |
| D-054 | 2026-12-29 | [Timing is exact seconds on one shared clock at normal speed; gaps and source ends are worked out, not stored; missing timing is "not stated"; anything but speed 1 is refused](054-exact-timing-one-clock-speed-one.md) | Current |
| D-055 | 2026-12-29 | [Links and labels are stated, never inferred; sound and subtitle tracks live in their own list; "not stated" is not "none"; `meedya-lang` is a dependency](055-links-and-labels-stated-never-inferred.md) | Current |
| D-056 | 2026-12-29 | [Matroska and WebM track facts are read, never turned into a layout, group or link; 3D planes and joined parts are reported apart from the document](056-matroska-track-facts-never-a-layout.md) | Current |
| D-057 | 2026-12-29 | [Output planning accounts for every item once; a blocked plan is the report; nothing is invented, written or promised early](057-output-planning-every-item-accounted-for-blocked-plan-is-the-report.md) | Superseded in part by D-067 |
| D-058 | 2026-12-29 | [Output plan fixes: picture times are read from the file's own tables; a thing is lost only with a name; a plan that cannot be true is refused](058-output-plan-fixes-timing-read-from-the-file-nothing-lost-unnamed.md) | Current |
| D-059 | 2026-12-30 | [The `.meedyameta` reader and writer is a crate of its own, `meedya-sidecar`, with its own strict scanner](059-sidecar-crate-with-its-own-strict-scanner.md) | Current |
| D-060 | 2026-12-30 | [A `.meedyameta` file is written only through the one companion route, which never follows a link or overwrites a changed file](060-sidecars-are-written-through-the-one-companion-route.md) | Current |
| D-061 | 2026-12-30 | [Core never creates a `.meedyameta` entry holding only a layout: it adds to a matched entry, or takes a complete entry from the app](061-core-makes-no-layout-only-sidecar-entry.md) | Current |
| D-062 | 2026-12-30 | [The `.meedyameta` sidecar is a source of its own, ranked last; the old `.meedya.json` is read and kept, no longer written (applied from the plan; owner may overrule)](062-sidecar-ranked-last-old-json-read-only.md) | Current |
| D-063 | 2026-12-30 | [The layout record is the draft entry extension `com.meedyasuite.presentation` (applied from the plan; owner may overrule)](063-layout-record-is-a-draft-suite-extension.md) | Current |
| D-064 | 2026-12-30 | [Layout times stay exact fractions written as text, inside our document only (applied from the plan; owner may overrule)](064-layout-times-are-exact-fractions-as-text.md) | Current |
| D-065 | 2026-12-31 | [The file's own values win, one property group at a time (applied from the plan; owner may overrule)](065-the-files-own-values-win-one-property-group-at-a-time.md) | Superseded in part by D-072 |
| D-066 | 2026-12-30 | [MP4/MOV layout writing changes fixed-size header fields only (applied from the plan; owner may overrule)](066-mp4-layout-writing-changes-fixed-size-header-fields-only.md) | Current |
| D-067 | 2026-12-31 | [An item kept only in the layout record is still a listed loss, and a place that cannot hold the record blocks the plan (applied from the plan; owner may overrule)](067-a-record-keeps-but-the-loss-stays-listed.md) | Current |
| D-068 | 2026-12-30 | [The shared `.meedyameta` example files are copied into Core: the data only, with their origin and a checksum of each](068-shared-sidecar-example-files.md) | Current |
| D-069 | 2026-12-30 | [A linked folder on the way to a companion file is followed, by the check as by the write; a link at the file's own name is not](069-companion-linked-folders-followed.md) | Current |
| D-070 | 2026-12-30 | [A companion file with more than one name is read but never written, and is never saved in two steps](070-companion-with-several-names-refused.md) | Current |
| D-071 | 2026-12-30 | [An MP4/MOV file that marks no track is read by the "on" flag alone](071-files-that-mark-no-track-are-read-by-the-on-flag-alone.md) | Current |
| D-072 | 2026-12-31 | [Each label is chosen on its own: the file wins what it states, the record fills the rest (applied from principles; owner may overrule)](072-each-label-is-chosen-on-its-own.md) | Current |
| D-073 | 2026-12-31 | [A Matroska role flag written as 0 states that the role is absent (applied from principles; owner may overrule)](073-a-matroska-role-flag-of-0-states-the-role-is-absent.md) | Current |
| D-074 | 2026-12-31 | [What a layout record keeps only for reference is in neither worked-out layout (applied from principles; owner may overrule)](074-what-a-record-keeps-only-for-reference-is-in-neither-view.md) | Current |
