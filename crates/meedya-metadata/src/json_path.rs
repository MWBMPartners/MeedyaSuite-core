// Copyright (c) 2026 MeedyaSuite
// Licensed under the MIT License.
//
// JSON path extraction and value conversion.
// Extracted from MeedyaDL tag_registry.rs.

use time::format_description::well_known::Rfc3339;
use time::{Date, Month, OffsetDateTime, UtcOffset};

use crate::tag_registry::TagValueType;

/// Extract a value from a `serde_json::Value` using a dot-separated path.
///
/// Supports:
/// - Simple paths: `"attributes.name"` -> `json["attributes"]["name"]`
/// - Nested objects: `"attributes.editorialNotes.short"`
/// - Array indexing: `"attributes.previews[0].url"`
/// - Relationship paths: `"relationships.artists.data[0].id"`
///
/// Returns `None` if any segment is missing or an index is out of bounds.
pub fn extract_json_value(json: &serde_json::Value, path: &str) -> Option<serde_json::Value> {
    let mut current = json;

    for segment in path.split('.') {
        if segment.is_empty() {
            return None;
        }
        if let Some(bracket_pos) = segment.find('[') {
            let key = &segment[..bracket_pos];
            let index_str = segment[bracket_pos + 1..].strip_suffix(']')?;
            let index: usize = index_str.parse().ok()?;

            if !key.is_empty() {
                current = current.get(key)?;
            }
            current = current.as_array()?.get(index)?;
        } else {
            current = current.get(segment)?;
        }
    }

    Some(current.clone())
}

/// Convert a JSON value to a UTF-8 string according to `TagValueType` rules.
///
/// Returns `None` if the value cannot be converted (null, wrong type, empty
/// array). A JSON object or array is never turned into text by the `String`
/// type: a `{"url": ...}` object must not end up in a file as JSON.
pub fn value_to_string(value: &serde_json::Value, value_type: &TagValueType) -> Option<String> {
    match value_type {
        TagValueType::String => match value {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Bool(_) | serde_json::Value::Number(_) => Some(value.to_string()),
            _ => None,
        },
        TagValueType::UtcDateTime => value.as_str().and_then(normalise_utc_datetime),
        TagValueType::Bool => value.as_bool().map(|b| b.to_string()),
        TagValueType::U32 | TagValueType::U64 => value.as_u64().map(|n| n.to_string()),
        TagValueType::Array => {
            let arr = value.as_array()?;
            let items: Vec<&str> = arr.iter().filter_map(serde_json::Value::as_str).collect();
            if items.is_empty() {
                None
            } else {
                Some(items.join(", "))
            }
        }
        TagValueType::FirstOfArray => value
            .as_array()?
            .first()
            .and_then(serde_json::Value::as_str)
            .map(ToString::to_string),
    }
}

/// Turn a date or date-time into UTC `YYYY-MM-DDTHH:MM:SSZ`.
///
/// - A time with an offset is converted to UTC (`T`, `t` or a space may
///   separate the date from the time).
/// - Fractions of a second are dropped.
/// - A date with no time (`YYYY-MM-DD`) becomes midnight UTC.
/// - Anything else, including a time with no offset and a moment whose UTC
///   year falls outside 0000-9999, gives `None`.
pub fn normalise_utc_datetime(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let utc = match raw.as_bytes().get(10) {
        Some(b'T' | b't' | b' ') => OffsetDateTime::parse(raw, &Rfc3339)
            .ok()?
            .checked_to_offset(UtcOffset::UTC)?,
        _ => parse_date_only(raw)?.midnight().assume_utc(),
    };
    if !(0..=9999).contains(&utc.year()) {
        return None;
    }
    Some(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        utc.year(),
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute(),
        utc.second()
    ))
}

/// `YYYY-MM-DD`; month and day may be one or two digits.
fn parse_date_only(s: &str) -> Option<Date> {
    let mut parts = s.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |p: &str, min: usize, max: usize| {
        (min..=max).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())
    };
    if parts.next().is_some() || !digits(y, 4, 4) || !digits(m, 1, 2) || !digits(d, 1, 2) {
        return None;
    }
    let month = Month::try_from(m.parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(y.parse().ok()?, month, d.parse().ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn simple_path() {
        let j = json!({"attributes": {"name": "Midnights"}});
        assert_eq!(
            extract_json_value(&j, "attributes.name"),
            Some(json!("Midnights"))
        );
    }

    #[test]
    fn nested_path() {
        let j = json!({"attributes": {"editorialNotes": {"short": "Brilliant."}}});
        assert_eq!(
            extract_json_value(&j, "attributes.editorialNotes.short"),
            Some(json!("Brilliant."))
        );
    }

    #[test]
    fn array_index() {
        let j = json!({"data": [{"id": "123"}, {"id": "456"}]});
        assert_eq!(extract_json_value(&j, "data[0].id"), Some(json!("123")));
        assert_eq!(extract_json_value(&j, "data[1].id"), Some(json!("456")));
    }

    #[test]
    fn missing_path_returns_none() {
        let j = json!({"attributes": {"name": "Test"}});
        assert!(extract_json_value(&j, "attributes.nonexistent").is_none());
        assert!(extract_json_value(&j, "missing.path").is_none());
    }

    #[test]
    fn out_of_bounds_returns_none() {
        let j = json!({"data": []});
        assert!(extract_json_value(&j, "data[0].id").is_none());
    }

    #[test]
    fn top_level_key() {
        let j = json!({"id": "42"});
        assert_eq!(extract_json_value(&j, "id"), Some(json!("42")));
    }

    #[test]
    fn value_string() {
        assert_eq!(
            value_to_string(&json!("hello"), &TagValueType::String),
            Some("hello".into())
        );
    }

    #[test]
    fn value_null_returns_none() {
        assert!(value_to_string(&json!(null), &TagValueType::String).is_none());
    }

    #[test]
    fn value_bool() {
        assert_eq!(
            value_to_string(&json!(true), &TagValueType::Bool),
            Some("true".into())
        );
        assert_eq!(
            value_to_string(&json!(false), &TagValueType::Bool),
            Some("false".into())
        );
    }

    #[test]
    fn value_u64() {
        assert_eq!(
            value_to_string(&json!(202395), &TagValueType::U64),
            Some("202395".into())
        );
    }

    #[test]
    fn value_array() {
        assert_eq!(
            value_to_string(&json!(["Pop", "Music"]), &TagValueType::Array),
            Some("Pop, Music".into())
        );
    }

    #[test]
    fn value_empty_array_returns_none() {
        assert!(value_to_string(&json!([]), &TagValueType::Array).is_none());
    }

    #[test]
    fn value_first_of_array() {
        assert_eq!(
            value_to_string(&json!(["Pop", "Music"]), &TagValueType::FirstOfArray),
            Some("Pop".into())
        );
    }

    #[test]
    fn string_type_never_writes_json_text() {
        let t = TagValueType::String;
        assert!(value_to_string(&json!({"url": "https://x"}), &t).is_none());
        assert!(value_to_string(&json!(["1"]), &t).is_none());
        assert_eq!(value_to_string(&json!(7), &t), Some("7".into()));
        assert_eq!(value_to_string(&json!(true), &t), Some("true".into()));
    }

    #[test]
    fn utc_datetime_table() {
        let cases: &[(&str, Option<&str>)] = &[
            ("2026-11-17T04:12:35Z", Some("2026-11-17T04:12:35Z")),
            ("2026-11-17t04:12:35z", Some("2026-11-17T04:12:35Z")),
            ("2026-11-17 04:12:35+00:00", Some("2026-11-17T04:12:35Z")),
            // offsets are converted, across a day and a year boundary
            ("2024-03-01T10:00:00+01:00", Some("2024-03-01T09:00:00Z")),
            ("2025-12-31T23:30:00-01:30", Some("2026-01-01T01:00:00Z")),
            // fractions of a second are dropped, not rounded
            (
                "2026-11-17T04:12:35.999999999Z",
                Some("2026-11-17T04:12:35Z"),
            ),
            ("2026-11-17T04:12:35.5+02:00", Some("2026-11-17T02:12:35Z")),
            // date only
            ("2024-03-01", Some("2024-03-01T00:00:00Z")),
            ("2024-3-1", Some("2024-03-01T00:00:00Z")),
            ("  2024-03-01  ", Some("2024-03-01T00:00:00Z")),
            // unreadable
            ("", None),
            ("yesterday", None),
            ("2024-13-01", None),
            ("2024-02-30", None),
            ("2024-03-01T10:00:00", None),
            ("2024-03-01_10:00:00Z", None),
            ("2024-03", None),
            ("24-03-01", None),
            (r#"["123"]"#, None),
            // past the year 9999, as written or once converted
            ("10000-01-01", None),
            ("+10000-01-01T00:00:00Z", None),
            ("9999-12-31T23:30:00-01:00", None),
        ];
        for (input, want) in cases {
            assert_eq!(
                normalise_utc_datetime(input).as_deref(),
                *want,
                "input {input:?}"
            );
        }
        assert!(value_to_string(&json!(20240301), &TagValueType::UtcDateTime).is_none());
    }
}
