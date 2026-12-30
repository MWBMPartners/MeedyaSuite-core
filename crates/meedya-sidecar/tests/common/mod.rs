// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Manifests built in the tests.

#![allow(dead_code)]

use std::io::Cursor;

use base64::Engine;
use meedya_sidecar::{FileFault, Manifest, ReadLimits};
use sha2::{Digest, Sha256};

pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x10\0\0\0\x0c\x08\x06\0\0\0\0\0\0\0";

pub fn key(bytes: &[u8]) -> String {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256:{hex}")
}

pub fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn asset(mime: &str, bytes: &[u8]) -> String {
    format!(
        r#""{}":{{"type":"{mime}","bytes":{},"encoding":"base64","data":"{}"}}"#,
        key(bytes),
        bytes.len(),
        b64(bytes)
    )
}

pub const MEDIA: &str = r#"{"fileName":"Clip.mkv","container":"matroska","sizeBytes":1,"durationNs":0,"fingerprint":{"algorithm":"sha256-ht4m","value":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#;

/// An entry; `more` is further members, starting with a comma.
pub fn entry(id: u32, media: &str, more: &str) -> String {
    format!(
        r#"{{"entryId":"{id:032x}","media":{media},"generator":{{"app":"t"}},"written":"2026-12-07T15:00:00Z"{more}}}"#
    )
}

/// A manifest; `more` is further top-level members, starting with a comma.
pub fn manifest(entries: &[String], more: &str) -> String {
    format!(
        r#"{{"format":"meedyameta","schemaVersion":"1.0","generator":{{"app":"t"}},"written":"2026-12-07T15:00:00Z","entries":[{}]{more}}}"#,
        entries.join(",")
    )
}

pub fn read(text: &str) -> Result<Manifest, FileFault> {
    Manifest::read(Cursor::new(text.as_bytes()), &ReadLimits::default())
}

pub fn source(text: &str) -> Cursor<Vec<u8>> {
    Cursor::new(text.as_bytes().to_vec())
}
