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

/// Deepest value of a document a layout record can keep, counting the
/// document itself as one. A sidecar allows 64 levels, and a record's source
/// document sits six levels down in the file.
pub const MAX_STORED_DEPTH: usize = 58;

/// Largest whole number a sidecar holds, 2^53 - 1.
const MAX_STORED_INTEGER: u64 = (1 << 53) - 1;

/// Why a layout record in a sidecar cannot keep a document. Only fields this
/// version does not know can bring this about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unstorable {
    /// A number with a fraction or an exponent.
    Fraction,
    /// A whole number beyond 2^53 - 1.
    IntegerTooLarge,
    /// Nested deeper than [`MAX_STORED_DEPTH`].
    TooDeep,
    /// Over [`MAX_DOCUMENT_BYTES`] once written.
    TooLarge,
}

/// What a sidecar would refuse in `doc`, if anything. The planner and the
/// sidecar writer both ask this, so that a plan never promises a record that
/// cannot be written.
pub fn unstorable(doc: &VideoPresentation) -> Option<Unstorable> {
    fn walk(v: &serde_json::Value, depth: usize) -> Option<Unstorable> {
        use serde_json::Value;
        if depth > MAX_STORED_DEPTH {
            return Some(Unstorable::TooDeep);
        }
        match v {
            Value::Number(n) => match (n.as_u64(), n.as_i64()) {
                (Some(u), _) => (u > MAX_STORED_INTEGER).then_some(Unstorable::IntegerTooLarge),
                (None, Some(i)) => {
                    (i.unsigned_abs() > MAX_STORED_INTEGER).then_some(Unstorable::IntegerTooLarge)
                }
                (None, None) => Some(Unstorable::Fraction),
            },
            Value::Array(a) => a.iter().find_map(|v| walk(v, depth + 1)),
            Value::Object(o) => o.values().find_map(|v| walk(v, depth + 1)),
            _ => None,
        }
    }
    let Ok(text) = serde_json::to_string(doc) else {
        return Some(Unstorable::TooDeep);
    };
    if text.len() > MAX_DOCUMENT_BYTES {
        return Some(Unstorable::TooLarge);
    }
    // The only way reading back fails is the reader's own nesting limit.
    match serde_json::from_str(&text) {
        Ok(value) => walk(&value, 1),
        Err(_) => Some(Unstorable::TooDeep),
    }
}
