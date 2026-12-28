# SAFE-FILE-WRITING: which test covers which required outcome

The standard's acceptance table (`SFW-…`) mapped to the tests of this library
(`crates/meedya-metadata`, plus the two writers moved onto the safe route). Test
names are Rust test functions; `K` tests kill a real process at every step.

**Status words.** *Covered*: a test checks the outcome on this machine (macOS).
*Partly*: the outcome is checked but not every case in the row. *App*: the row
describes MeedyaDL or MeedyaManager behaviour; the library supplies the part
named, the app's own tests cover the rest. *NOT RUN*: needs a drive, system or
service this build could not use. *No test*: nothing checks it yet.

No row is claimed as passing on exFAT, SMB, NFS or a cloud drive. Windows is
run by the project's CI on a real Windows machine (the Backend job on
`windows-latest`); a row marked *NOT RUN* below for Windows is one no test
reaches there yet, and a Windows-only behaviour has its own test (a locked
placeholder, a lock that leaves a file readable).

## Every write

| ID | Status | Tests |
|---|---|---|
| G-01 | Covered | `fsx::tests` (exclusive create), `leftovers` tests (a temporary name is never reused) |
| G-02 | Covered | `publish::one_tests::a_shortcut_at_the_name_counts_as_taken_and_is_never_written_through`, `publish::hold_tests::a_shortcut_is_held_as_itself_and_its_target_is_untouched`, `publish::set_tests::a_shortcut_at_the_name_is_kept_and_the_set_is_numbered` |
| G-03 | Covered | `replace_tests::a_symbolic_link_stays_and_the_file_it_points_to_is_replaced`, `tests/damaged_m4a::a_save_through_a_symbolic_link_changes_the_target_and_keeps_the_link`; macOS aliases are followed (D-047): `tests/mac_alias.rs` (target changed, alias kept, hard-linked names changed, missing target refused), `publish::hold_tests::an_alias_is_held_by_renaming_…`. Not run on Linux or Windows |
| G-04 | Covered | `gap_tests::g04_a_cloud_only_file_is_neither_opened_nor_replaced`; real cloud files NOT RUN |
| G-05 | Covered | `publish::one_tests::the_file_is_flushed_before_publishing_and_the_folder_after` |
| G-06 | Covered | `gap_tests::g06_*`, `publish::one_tests::a_full_drive_stops_a_copy_before_it_starts`, `replace_tests::not_enough_space_leaves_the_file_and_is_tried_later` |
| G-07 | Partly | defaults asserted in `gap_tests::l13_…`, `hard_links_tests` (settings); no single test changes every setting |
| G-08 | Partly | `safe_save::tests::extended_attributes_are_kept`, `replace_tests::the_old_files_permissions_are_kept`, `…only_details_the_old_file_had_are_reported`, `hard_links_tests::a_detail_that_cannot_be_kept_is_reported_and_the_file_still_saved`, `gap_tests::a14_the_creation_date_is_kept` (macOS). Windows streams and creation time NOT RUN |
| G-09 | Covered | `tests/platforms::a_standard_atom_already_there_is_never_replaced`, `…standard_atoms_already_set_are_kept_unless_the_app_replaces_them` |
| G-10 | Covered | `gap_tests::g10_with_the_setting_on_a_cloud_only_file_is_saved_by_the_same_rules` |
| G-11 | NOT RUN | Windows junctions (the code is compiled for Windows only) |
| G-12 | Partly | `tests/review2::every_hard_link_gets_the_new_file`, `replace_tests::every_name_is_replaced`; no test goes through a shortcut to a file with several names |

## Changing existing files

| ID | Status | Tests |
|---|---|---|
| A-01 | Covered | `safe_save::tests::success_swaps_the_new_content_in`, `gap_tests::k05_…` |
| A-02 | Covered | `safe_save::tests::the_original_is_whole_at_every_moment_before_the_swap`, `a_hard_linked_file_is_never_written_to` |
| A-03 | Covered | `safe_save::tests::a_failed_write_…`, `a_failed_read_back_…`, `a_panic_during_the_write_…`, `a_full_disk_is_named_…` |
| A-04 | Covered | `tests/writing::a_save_that_would_damage_a_flac_without_padding_is_refused`, `hard_links_tests::a_save_that_changes_the_audio_of_another_format_is_refused`, `tests/migration::a_failed_save_changes_nothing_and_leaves_no_copy` |
| A-05 | Covered | `safe_save::tests::another_programs_change_is_never_overwritten`, `replace_tests::a_change_made_while_replacing_is_left_in_place` |
| A-06 | Covered | `tests/writing::a_format_that_cannot_be_verified_is_refused_with_the_reason` |
| A-07 | Covered | `hard_links_tests::every_name_gets_the_new_file_and_the_old_one_is_never_written` |
| A-08 | Covered | `hard_links_tests::a_name_outside_the_folders_searched_stops_everything` |
| A-09 | Covered | `hard_links_tests::a_failed_rename_puts_the_old_file_back_on_every_name` |
| A-10 | Covered | `hard_links_tests::a_save_that_cannot_be_undone_is_reported_and_finished_later` |
| A-11 | Covered | `hard_links_tests::a_crash_at_any_step_is_finished_and_cleaned_by_the_next_run`, `…a_crash_with_one_name_leaves_it_whole`, `hard_links_kill_tests::*` (real kills), `publish::recover_tests::*` |
| A-12 | Covered | `hard_links_tests::a_record_that_no_longer_matches_changes_nothing`, `without_its_record_an_unfinished_save_is_reported_and_left` |
| A-13 | Covered | `replace_tests::a_killed_replacement_*`, `a_repair_killed_while_copying_can_simply_be_run_again`, `clean_up_removes_a_half_written_copy_and_keeps_a_whole_one` |

## Writing new files

| ID | Status | Tests |
|---|---|---|
| B-01, B-02 | Covered | `publish::one_tests::the_final_name_appears_only_when_the_file_is_complete`, `a_failure_or_crash_at_each_step_leaves_no_partial_file`, `publish::kill_tests::a_killed_publish_never_leaves_a_partial_file_or_loses_the_song` (real kills) |
| B-03 | Covered | `publish::one_tests::a_taken_name_is_never_overwritten`, `publish::set_tests::a_true_duplicate_is_discarded_only_when_the_existing_file_passed` |
| B-04 | Covered | `publish::set_tests::a_failed_media_file_publishes_nothing_of_the_set` (the caller's check result is `Verdict`) |
| B-05, B-06 | Covered | `publish::set_tests::free_names_are_published_media_first_under_their_real_names`, `a_failed_media_file_publishes_nothing_of_the_set` |
| B-07, B-09 | App | the library never runs a tool; MeedyaDL's staging area holds its output |
| B-08 | Covered | `publish::one_tests::a_file_from_another_drive_is_copied_checked_and_published`, `a_copy_that_differs_from_its_source_is_never_published` |
| B-10 to B-12 | Covered | `publish::set_tests::a_taken_name_numbers_the_whole_set_and_changes_nothing_else`, `the_number_is_free_for_the_media_file_and_every_side_file`, `a_taken_side_name_numbers_the_whole_set` |
| B-13 | Covered | `publish::set_tests::a_side_file_added_later_takes_the_next_number_when_its_name_is_taken`, `publish::hold_tests::a_set_replaces_and_holds_under_overwrite_and_numbers_without_it` |
| B-14 | Covered | `publish::set_tests::a_true_duplicate_is_discarded_only_when_the_existing_file_passed` |
| B-15 to B-20 | App | MeedyaDL's repair and source-deletion behaviour; the library supplies `replace_with_checked` (tests in `replace_tests`) and `file_facts` |

## Holding replaced files and drives with limits

| ID | Status | Tests |
|---|---|---|
| K-01 | Covered | `publish::hold_tests::the_original_is_held_before_the_swap_and_the_name_is_never_absent` |
| K-02 | Covered | `publish::hold_tests::a_killed_replacement_never_loses_either_file_or_leaves_a_partial_one` (real kills), `publish::recover_tests::a_killed_replacement_is_completed_or_undone_by_recovery`, `a_rename_hold_is_finished_when_the_name_is_free` |
| K-03 | Covered | `publish::hold_tests::a_hold_on_another_drive_is_a_confirmed_copy_made_before_the_replacement`, `a_copy_that_fails_or_differs_or_has_no_room_replaces_nothing` |
| K-04 | Covered | `publish::expiry_tests::k04_*`, `k08_a_failed_trash_move_keeps_the_file_and_tries_again`; a real Trash NOT RUN |
| K-05 | Covered | `gap_tests::k05_a_tag_edit_puts_nothing_in_the_hold_folder` (added in this step; it had no test before) |
| K-06, K-07 | App | MeedyaDL cover upgrade, MeedyaManager Test Mode |
| K-08, K-11 | Covered | `publish::expiry_tests::k11_without_a_trash_it_deletes_only_once_the_new_file_is_confirmed`, `an_incomplete_hold_never_expires` |
| K-09 | Covered | `publish::hold_tests::a_killed_replacement_of_a_file_with_several_names_is_finished_or_undone_whole`, `publish::recover_tests::recovery_of_a_file_with_several_names_runs_saves_first` |
| K-10 | Covered | `publish::hold_tests::a_name_taken_between_the_steps_keeps_everything`, `publish::recover_tests::a_rename_hold_whose_name_was_taken_keeps_everything_and_stays_recorded`, `expiry_tests::an_incomplete_hold_never_expires` |
| K-12 | Covered | `publish::hold_tests::a_shortcut_is_held_as_itself_and_its_target_is_untouched` |
| K-13, K-15 | Covered | `publish::expiry_tests::k13_delete_now`, `k04_…` (period 0), `k15_*` |
| K-14, K-16 | Partly | `publish::hold_tests::a_hold_inside_a_synced_library_is_marked_not_to_sync_and_warned` (the fallback inside the library); the move to a place outside the synced folder is the app's `hold_place` choice |
| K-17 | NOT RUN | needs a real cloud-only file in a synced library |
| L-01 | Covered | `hard_links_tests::a_drive_that_cannot_count_names_is_saved_and_reported_once`, `gap_tests::l12_either_one_alone_still_saves_with_a_warning` |
| L-02, L-03 | Covered | `hard_links_tests::a_drive_without_a_one_step_swap_is_saved_in_two_steps`, `a_crash_at_any_two_step_point_leaves_a_good_copy_and_is_repaired`, `…two_step…_kill_tests`; two-step off inside `a_drive_that_cannot_tell_files_apart_never_claims_a_save_it_did_not_make` |
| L-04 | Covered | `publish::reserve_tests::a_name_is_reserved_when_the_drive_allows_it_and_it_is_said`, `reserving_is_refused_when_switched_off_and_the_file_is_kept` |
| L-05 | Covered | `publish::hold_tests::without_hard_links_the_original_is_held_by_renaming` |
| L-06 to L-08, L-11 | Covered | `publish::reserve_tests::*`, `publish::one_tests` (exclusive create), `publish::kill_tests` (Reservation mode) |
| L-09 | Covered | `hard_links_tests::without_locks_one_name_is_saved_with_a_warning_and_several_are_left`, `replace_tests::several_names_on_a_drive_without_locks_are_left_alone` |
| L-10 | Covered | `hard_links_tests::no_folders_or_no_record_store_changes_nothing`, `replace_tests::several_names_need_a_record_store` |
| L-12, L-13 | Covered | `gap_tests::l12_*`, `gap_tests::l13_*` |

## Checking, retries and clean-up

| ID | Status | Tests |
|---|---|---|
| C-01 to C-04 | Covered | `tests/ffmpeg_check::sfw_c_01_*`, `sfw_c_02_*`, `sfw_c_03_*`, `sfw_c_04_*` (needs FFmpeg). One test in that file, `an_empty_final_alac_packet_is_only_a_note`, fails on `main` too (FFmpeg 9.1 reports differently) |
| C-05, C-06 | Covered | `publish::set_tests::a_file_not_fully_checked_is_published_when_free_and_numbered_when_taken`; the stored reason and recheck list are the app's (records survive a restart: `publish::recover_tests::records_survive_a_restart`) |
| C-07, C-08 | Covered | `publish::promote_tests::c07_*`, `c08_overwrite_off_or_no_pass_changes_nothing` |
| R-01, R-02 | Covered | `hard_links_tests::a_temporary_failure_is_tried_again_at_once_then_in_later_runs`, `the_limits_are_the_apps`, `other_failures_are_not_tried_again_at_once`, `a_damaged_file_is_a_final_failure_and_left_unchanged` |
| R-03 | Covered | `publish::recover_tests::records_survive_a_restart`; the pending list is the app's, handed back as `PendingRetry` |
| X-01 | Covered | `leftovers::cleanup_tests::x01_*` |
| X-02 | Covered | `replace_tests::clean_up_removes_a_half_written_copy_and_keeps_a_whole_one` |
| X-03 | Covered | `leftovers::cleanup_tests::x03_*` |
| X-04 | Covered | `leftovers::cleanup_tests::x04_*` |
| X-05 | App | the source's life is the app's; the library never deletes a source |
| X-06 | Covered | `leftovers::cleanup_tests::x06_*`, `publish::cleanup_kill_tests::a_killed_process_leaves_an_owner_record_that_shows_it_ended` (real kill) |
| X-07 | Covered | `leftovers::cleanup_tests::x07_*` |
| X-08 | Covered | `leftovers::cleanup_tests::x08_*`, `publish::cleanup_kill_tests::clean_up_after_a_killed_publish_never_removes_the_only_copy` (real kills) |

Rows marked *No test* : none remain. The rows marked *NOT RUN* and *Partly*
are listed in the release notes and need real drives to close.
