// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License. See LICENSE file in the project root.

//! The reason codes of the draft specification, section 21.
//!
//! Only the specification's own codes belong here, so that every language's
//! tests compare the same text. Codes MeedyaSuite-core adds of its own go in a
//! separate enum (there are none yet), so the two never mix.

/// Why something in a `.meedyameta` file was refused or noted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Reason {
    // File level: nothing from the file is used.
    /// `not-regular-file`: a link, FIFO, device or folder.
    NotRegularFile,
    /// `too-large`: over the whole-file ceiling.
    TooLarge,
    /// `metadata-too-large`: metadata part over 64 MiB.
    MetadataTooLarge,
    /// `bom`: starts with a byte-order mark.
    Bom,
    /// `bad-utf8`: not UTF-8, or a lone surrogate escape.
    BadUtf8,
    /// `bad-json`: empty, cut off, or otherwise not JSON.
    BadJson,
    /// `duplicate-key`: a member name twice in one object.
    DuplicateKey,
    /// `non-finite-number`: NaN or Infinity.
    NonFiniteNumber,
    /// `fraction-number`: a decimal point or exponent.
    FractionNumber,
    /// `integer-too-large`: beyond 2^53 - 1 or more than 16 digits.
    IntegerTooLarge,
    /// `too-deep`: nesting over 64, or chapters over 16 deep.
    TooDeep,
    /// `too-many`: a fixed count limit.
    TooMany,
    /// `not-meedyameta`: not an object, or `format` is not `meedyameta`.
    NotMeedyameta,
    /// `schema-violation`: any other structural fault.
    SchemaViolation,
    /// `path-in-name`: a path form in a file name.
    PathInName,
    // Read-only: the file may be shown but never written.
    /// `newer-major`: unknown major version.
    NewerMajor,
    /// `must-understand`: `mustUnderstand` names something unknown.
    MustUnderstand,
    // Item level: the rest of the file is still used.
    /// `digest-mismatch`: key is not the SHA-256 of the bytes.
    DigestMismatch,
    /// `size-mismatch`: `bytes` or the data length disagree.
    SizeMismatch,
    /// `bad-base64`: data not plain strict base64.
    BadBase64,
    /// `type-mismatch`: claimed type differs from the first bytes.
    TypeMismatch,
    /// `type-not-allowed`: not on the allow-list.
    TypeNotAllowed,
    /// `item-too-large`: over its class ceiling.
    ItemTooLarge,
    /// `picture-too-large`: over the picture header limits.
    PictureTooLarge,
    /// `missing-asset`: a reference to an asset the file does not hold.
    MissingAsset,
    /// `external-not-supported`: the reserved external form.
    ExternalNotSupported,
    /// `svg-cleaned`: an SVG used only in cleaned form.
    SvgCleaned,
    /// `svg-not-supported`: an SVG and no cleaner.
    SvgNotSupported,
    // Notes: information only.
    /// `entries-conflict`: two entries claim the same file.
    EntriesConflict,
    /// `entries-differ`: entries for files of the same name differ.
    EntriesDiffer,
    /// `name-differs`: the same file under another name.
    NameDiffers,
}

impl Reason {
    /// Every code, in the order of the specification's table.
    pub const ALL: &'static [Reason] = &[
        Reason::NotRegularFile,
        Reason::TooLarge,
        Reason::MetadataTooLarge,
        Reason::Bom,
        Reason::BadUtf8,
        Reason::BadJson,
        Reason::DuplicateKey,
        Reason::NonFiniteNumber,
        Reason::FractionNumber,
        Reason::IntegerTooLarge,
        Reason::TooDeep,
        Reason::TooMany,
        Reason::NotMeedyameta,
        Reason::SchemaViolation,
        Reason::PathInName,
        Reason::NewerMajor,
        Reason::MustUnderstand,
        Reason::DigestMismatch,
        Reason::SizeMismatch,
        Reason::BadBase64,
        Reason::TypeMismatch,
        Reason::TypeNotAllowed,
        Reason::ItemTooLarge,
        Reason::PictureTooLarge,
        Reason::MissingAsset,
        Reason::ExternalNotSupported,
        Reason::SvgCleaned,
        Reason::SvgNotSupported,
        Reason::EntriesConflict,
        Reason::EntriesDiffer,
        Reason::NameDiffers,
    ];

    /// The exact text of the code.
    pub const fn code(self) -> &'static str {
        match self {
            Reason::NotRegularFile => "not-regular-file",
            Reason::TooLarge => "too-large",
            Reason::MetadataTooLarge => "metadata-too-large",
            Reason::Bom => "bom",
            Reason::BadUtf8 => "bad-utf8",
            Reason::BadJson => "bad-json",
            Reason::DuplicateKey => "duplicate-key",
            Reason::NonFiniteNumber => "non-finite-number",
            Reason::FractionNumber => "fraction-number",
            Reason::IntegerTooLarge => "integer-too-large",
            Reason::TooDeep => "too-deep",
            Reason::TooMany => "too-many",
            Reason::NotMeedyameta => "not-meedyameta",
            Reason::SchemaViolation => "schema-violation",
            Reason::PathInName => "path-in-name",
            Reason::NewerMajor => "newer-major",
            Reason::MustUnderstand => "must-understand",
            Reason::DigestMismatch => "digest-mismatch",
            Reason::SizeMismatch => "size-mismatch",
            Reason::BadBase64 => "bad-base64",
            Reason::TypeMismatch => "type-mismatch",
            Reason::TypeNotAllowed => "type-not-allowed",
            Reason::ItemTooLarge => "item-too-large",
            Reason::PictureTooLarge => "picture-too-large",
            Reason::MissingAsset => "missing-asset",
            Reason::ExternalNotSupported => "external-not-supported",
            Reason::SvgCleaned => "svg-cleaned",
            Reason::SvgNotSupported => "svg-not-supported",
            Reason::EntriesConflict => "entries-conflict",
            Reason::EntriesDiffer => "entries-differ",
            Reason::NameDiffers => "name-differs",
        }
    }
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_codes_is_fixed() {
        let codes: Vec<&str> = Reason::ALL.iter().map(|r| r.code()).collect();
        assert_eq!(
            codes.join(" "),
            "not-regular-file too-large metadata-too-large bom bad-utf8 bad-json duplicate-key non-finite-number fraction-number integer-too-large too-deep too-many not-meedyameta schema-violation path-in-name newer-major must-understand digest-mismatch size-mismatch bad-base64 type-mismatch type-not-allowed item-too-large picture-too-large missing-asset external-not-supported svg-cleaned svg-not-supported entries-conflict entries-differ name-differs"
        );
        assert_eq!(Reason::BadJson.to_string(), "bad-json");
    }
}
