# D-071 · An MP4/MOV file that marks no track is read by the "on" flag alone

- **Date:** 2026-12-30
- **Question:** the layout reader counted a picture as shown only with track flags `0x1` (switched on) and `0x2` (part of the movie). Apple's `avconvert` writes `.mp4`/`.m4v` files with no `0x2` or `0x4` (preview) on any track, so they read as having no layout, including a file our writer had just written. What should the reader do?
- **Answer:** applied from principles, not an owner answer; the owner may overrule. When **no** track in the file, of any kind, has `0x2` or `0x4`, flag `0x1` alone means shown: the rule the writer already uses. Otherwise both `0x1` and `0x2` are needed, as before. A track that is not a picture and whose header cannot be read might carry a mark, so such a file is treated as marking.
- **Rules out:** treating `0x1` alone as shown in a file that marks any track; the writer adding `0x2` to a file that marks none.
- **Implemented in:** `crates/meedya-composition/src/isobmff.rs` (`Mp4Layout::marks_tracks`), `mp4_translate.rs`, `mp4_write.rs`.
- **Supersedes:** in part, D-053: its known limit, that a file setting only flag `0x1` gives `no_shown_track`. **Issues:** #203.
- **Not checked:** the ISO 14496-12 text (paid) and any player.
