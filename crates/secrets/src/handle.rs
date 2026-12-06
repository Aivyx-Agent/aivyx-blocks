//! The handle syntax: `{{secret:NAME}}` inside any JSON string.

use serde_json::Value;

/// The shortest value a secret may have: shorter values can't be scrubbed
/// from output without false matches.
pub const MIN_VALUE_LEN: usize = 6;

const OPEN: &str = "{{secret:";
const CLOSE: &str = "}}";

/// A malformed handle in a tool input.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HandleError {
    #[error("malformed secret handle `{0}`")]
    Malformed(String),
}

/// `[a-z0-9][a-z0-9._-]{0,63}`.
pub fn is_valid_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        })
}

/// The handle text for `name`.
pub fn handle(name: &str) -> String {
    format!("{OPEN}{name}{CLOSE}")
}

/// Cheap test: does any string in `input` contain the handle opener?
pub fn contains_handle(input: &Value) -> bool {
    match input {
        Value::String(s) => s.contains(OPEN),
        Value::Array(a) => a.iter().any(contains_handle),
        Value::Object(o) => o.values().any(contains_handle),
        _ => false,
    }
}

/// Every handle name in `input`'s strings, deduplicated, in first-seen
/// order (object fields in serde_json's sorted key order).
pub fn find_handles(input: &Value) -> Result<Vec<String>, HandleError> {
    let mut out = Vec::new();
    walk(input, &mut out)?;
    Ok(out)
}

fn walk(v: &Value, out: &mut Vec<String>) -> Result<(), HandleError> {
    match v {
        Value::String(s) => scan(s, out),
        Value::Array(a) => a.iter().try_for_each(|x| walk(x, out)),
        Value::Object(o) => o.values().try_for_each(|x| walk(x, out)),
        _ => Ok(()),
    }
}

fn scan(s: &str, out: &mut Vec<String>) -> Result<(), HandleError> {
    let mut rest = s;
    while let Some(i) = rest.find(OPEN) {
        let after = &rest[i + OPEN.len()..];
        let Some(j) = after.find(CLOSE) else {
            return Err(HandleError::Malformed(rest[i..].chars().take(80).collect()));
        };
        let name = &after[..j];
        if !is_valid_name(name) {
            return Err(HandleError::Malformed(format!("{OPEN}{name}{CLOSE}")));
        }
        if !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
        rest = &after[j + CLOSE.len()..];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_follow_the_rule() {
        for ok in ["a", "kvm-admin", "gotify.token", "db_2", &"a".repeat(64)] {
            assert!(is_valid_name(ok), "{ok}");
        }
        for bad in ["", "-a", ".a", "A", "a b", "a/b", &"a".repeat(65)] {
            assert!(!is_valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn handles_are_found_anywhere_once_in_order() {
        let input = json!({
            "url": "https://h/{{secret:b}}",
            "headers": ["Authorization: Bearer {{secret:a}}", "x{{secret:b}}y"],
            "n": 3,
            "nested": {"deep": "{{secret:c}}{{secret:a}}"}
        });
        assert_eq!(find_handles(&input).unwrap(), ["a", "b", "c"]);
        assert!(contains_handle(&input));
    }

    #[test]
    fn no_handles_is_empty() {
        let input = json!({"a": "plain {{text}} and {secret:x}"});
        assert!(find_handles(&input).unwrap().is_empty());
        assert!(!contains_handle(&input));
    }

    #[test]
    fn malformed_handles_are_errors() {
        for s in [
            "{{secret:}}",
            "{{secret:Bad}}",
            "{{secret:a b}}",
            "{{secret:abc",
        ] {
            assert!(find_handles(&json!(s)).is_err(), "{s}");
        }
    }

    #[test]
    fn handle_builds_the_syntax() {
        assert_eq!(handle("kvm-admin"), "{{secret:kvm-admin}}");
    }
}
