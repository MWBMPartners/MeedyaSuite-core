// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Shared helpers for tests that work on a real MP4 file.

#![allow(dead_code)] // each test binary uses a different part

use std::path::PathBuf;

use meedya_metadata::registry::TAG_REGISTRY;
use meedya_metadata::writer::write_tags_from_registry;
use meedya_metadata::{
    write_registry_tags, LinkJournal, LinkRecord, PlatformItem, SaveSettings, TagRegistry, TagScope,
};
use mp4ameta::{Data, FreeformIdent, Tag};

pub const IT: &str = "com.apple.iTunes";
pub const MM: &str = "MeedyaMeta";

/// A 0.1 second silent AAC file with no tags, made with:
/// `ffmpeg -f lavfi -i anullsrc=r=44100:cl=stereo -t 0.1 -c:a aac -b:a 32k
///  -map_metadata -1 -f ipod silence.m4a`
const SILENCE: &[u8] = include_bytes!("../fixtures/silence.m4a");

/// A fresh copy of the silent file, with `values` as freeform atoms.
pub struct TestFile {
    _dir: tempfile::TempDir,
    pub path: PathBuf,
}

impl TestFile {
    pub fn new(values: &[(&str, &str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("track.m4a");
        std::fs::write(&path, SILENCE).unwrap();
        let file = Self { _dir: dir, path };
        if !values.is_empty() {
            let mut tag = file.tag();
            for (namespace, name, value) in values {
                tag.add_data(
                    FreeformIdent::new_borrowed(namespace, name),
                    Data::Utf8(value.to_string()),
                );
            }
            tag.write_to_path(&file.path).unwrap();
        }
        file
    }

    pub fn tag(&self) -> Tag {
        Tag::read_from_path(&self.path).unwrap()
    }

    pub fn values(&self, namespace: &str, name: &str) -> Vec<String> {
        values(&self.tag(), namespace, name)
    }

    pub fn bytes(&self) -> Vec<u8> {
        std::fs::read(&self.path).unwrap()
    }
}

pub fn values(tag: &Tag, namespace: &str, name: &str) -> Vec<String> {
    tag.strings_of(&FreeformIdent::new_borrowed(namespace, name))
        .map(str::to_owned)
        .collect()
}

/// `value` with the `id` and `type` an Apple Music answer carries.
pub fn identified(value: &serde_json::Value, kind: &str) -> serde_json::Value {
    let mut value = value.clone();
    if let Some(object) = value.as_object_mut() {
        object.entry("id").or_insert_with(|| "1".into());
        object.entry("type").or_insert_with(|| kind.into());
    }
    value
}

/// The registry writer, as an app calls it for an Apple Music answer.
pub fn write_apple_music(
    tag: &mut Tag,
    album: &serde_json::Value,
    track: Option<&serde_json::Value>,
) {
    let album = identified(album, "albums");
    let track = track.map(|t| identified(t, "songs"));
    let item = match &track {
        Some(track) => PlatformItem::apple_music_track(&album, track),
        None => PlatformItem::apple_music_album(&album),
    };
    write_tags_from_registry(tag, &TAG_REGISTRY, &item.expect("an Apple Music answer"));
}

/// The path writer, for an Apple Music album.
pub fn write_apple_music_album(path: &std::path::Path, album: &serde_json::Value) {
    let album = identified(album, "albums");
    let item = PlatformItem::apple_music_album(&album).expect("an Apple Music answer");
    write_registry_tags(path, TagRegistry::bundled(), &item, TagScope::Album).unwrap();
}

/// An app's record store, in memory.
#[derive(Default)]
pub struct Journal(std::cell::RefCell<Vec<LinkRecord>>);

impl LinkJournal for Journal {
    fn save(&self, record: &LinkRecord) -> std::io::Result<()> {
        self.remove(record.id())?;
        self.0.borrow_mut().push(record.clone());
        Ok(())
    }
    fn remove(&self, id: &str) -> std::io::Result<()> {
        self.0.borrow_mut().retain(|r| r.id() != id);
        Ok(())
    }
    fn records(&self) -> std::io::Result<Vec<LinkRecord>> {
        Ok(self.0.borrow().clone())
    }
}

/// Settings that find a file's other names in its own folder.
pub fn linked_settings<'a>(file: &std::path::Path, journal: &'a Journal) -> SaveSettings<'a> {
    SaveSettings {
        link_folders: vec![file.parent().unwrap().to_owned()],
        journal: Some(journal),
        ..SaveSettings::default()
    }
}
