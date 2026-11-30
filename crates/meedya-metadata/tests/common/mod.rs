// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.
//
// Shared helpers for tests that work on a real MP4 file.

#![allow(dead_code)] // each test binary uses a different part

use std::path::PathBuf;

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
