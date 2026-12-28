// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! Reading and writing the document as JSON. Bytes only; no files.

use crate::model::VideoPresentation;
use crate::validate::{ModelError, ModelWarning};
use serde::Deserialize;

/// The schema version this crate reads and writes.
pub const SCHEMA_VERSION: u32 = 1;
/// Largest document, in bytes (1 MiB).
pub const MAX_DOCUMENT_BYTES: usize = 1024 * 1024;

/// Why a document could not be read or written.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DocumentError {
    /// Over [`MAX_DOCUMENT_BYTES`].
    #[error("the document is {found} bytes; at most {max} are allowed")]
    TooLarge {
        /// Size found.
        found: usize,
        /// The limit.
        max: usize,
    },
    /// Not valid JSON, or not the shape this version reads.
    #[error("not a readable document: {0}")]
    Json(#[from] serde_json::Error),
    /// A schema version this crate does not handle (including 0). The caller
    /// should keep the original bytes untouched.
    #[error("schema version {found} is not supported (this version handles {supported})")]
    UnsupportedVersion {
        /// Version found.
        found: u64,
        /// Version supported.
        supported: u32,
    },
    /// The document breaks the rules.
    #[error("the document has {} fault(s); first: {}", .0.len(), .0.first().map(|e| e.to_string()).unwrap_or_default())]
    Invalid(Vec<ModelError>),
}

#[derive(Deserialize)]
struct VersionOnly {
    schema_version: u64,
}

/// Reads without validating (for tools that must show a broken document).
/// Still checks the size and the schema version.
pub fn from_json_unchecked(bytes: &[u8]) -> Result<VideoPresentation, DocumentError> {
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err(DocumentError::TooLarge {
            found: bytes.len(),
            max: MAX_DOCUMENT_BYTES,
        });
    }
    let v: VersionOnly = serde_json::from_slice(bytes)?;
    if v.schema_version != u64::from(SCHEMA_VERSION) {
        return Err(DocumentError::UnsupportedVersion {
            found: v.schema_version,
            supported: SCHEMA_VERSION,
        });
    }
    Ok(serde_json::from_slice(bytes)?)
}

/// Reads and validates. Returns the document and its warnings, or every fault.
pub fn from_json(bytes: &[u8]) -> Result<(VideoPresentation, Vec<ModelWarning>), DocumentError> {
    let doc = from_json_unchecked(bytes)?;
    let v = doc.validate();
    if v.errors.is_empty() {
        Ok((doc, v.warnings))
    } else {
        Err(DocumentError::Invalid(v.errors))
    }
}

/// Writes compact JSON; refuses an invalid or oversized document.
pub fn to_json(doc: &VideoPresentation) -> Result<String, DocumentError> {
    if doc.schema_version != SCHEMA_VERSION {
        return Err(DocumentError::UnsupportedVersion {
            found: u64::from(doc.schema_version),
            supported: SCHEMA_VERSION,
        });
    }
    let v = doc.validate();
    if !v.errors.is_empty() {
        return Err(DocumentError::Invalid(v.errors));
    }
    let text = serde_json::to_string(doc)?;
    if text.len() > MAX_DOCUMENT_BYTES {
        return Err(DocumentError::TooLarge {
            found: text.len(),
            max: MAX_DOCUMENT_BYTES,
        });
    }
    Ok(text)
}
