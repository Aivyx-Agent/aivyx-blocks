//! Replace secret values (and their common encodings) with their handles.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;

use crate::handle::{MIN_VALUE_LEN, handle};

/// Built per tool call from the values substituted into it.
#[derive(Default)]
pub struct Scrubber {
    /// (form, handle), longest form first.
    forms: Vec<(String, String)>,
}

impl Scrubber {
    pub fn new(values: &[(&str, &str)]) -> Scrubber {
        let mut forms = Vec::new();
        for (name, value) in values {
            if value.chars().count() < MIN_VALUE_LEN {
                continue;
            }
            let h = handle(name);
            let mut add = |f: String| {
                if !forms.iter().any(|(x, _): &(String, String)| *x == f) {
                    forms.push((f, h.clone()));
                }
            };
            add(value.to_string());
            for e in [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD] {
                add(e.encode(value.as_bytes()));
            }
            add(utf8_percent_encode(value, NON_ALPHANUMERIC).to_string());
        }
        forms.sort_by_key(|f| std::cmp::Reverse(f.0.len()));
        Scrubber { forms }
    }

    pub fn is_empty(&self) -> bool {
        self.forms.is_empty()
    }

    pub fn scrub_str(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (form, h) in &self.forms {
            if out.contains(form.as_str()) {
                out = out.replace(form.as_str(), h);
            }
        }
        out
    }

    pub fn scrub_value(&self, v: &mut Value) {
        if self.is_empty() {
            return;
        }
        match v {
            Value::String(s) => *s = self.scrub_str(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.scrub_value(x)),
            Value::Object(o) => o.values_mut().for_each(|x| self.scrub_value(x)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plain_and_encoded_forms_become_the_handle() {
        let s = Scrubber::new(&[("pw", "hunter2!?xyz")]);
        let b64 = base64::engine::general_purpose::STANDARD.encode("hunter2!?xyz");
        let pct = "hunter2%21%3Fxyz";
        let out = s.scrub_str(&format!("a hunter2!?xyz b {b64} c {pct}"));
        assert_eq!(out, "a {{secret:pw}} b {{secret:pw}} c {{secret:pw}}");
    }

    #[test]
    fn longest_value_wins_on_overlap() {
        let s = Scrubber::new(&[("short", "abcdef"), ("long", "abcdefghij")]);
        assert_eq!(
            s.scrub_str("xabcdefghijx abcdef"),
            "x{{secret:long}}x {{secret:short}}"
        );
    }

    #[test]
    fn values_walk_every_string() {
        let s = Scrubber::new(&[("t", "tok-123456")]);
        let mut v = json!({"a": ["x tok-123456"], "b": {"c": "tok-123456"}, "n": 1});
        s.scrub_value(&mut v);
        assert_eq!(
            v,
            json!({"a": ["x {{secret:t}}"], "b": {"c": "{{secret:t}}"}, "n": 1})
        );
    }

    #[test]
    fn short_values_are_ignored_and_empty_is_noop() {
        let s = Scrubber::new(&[("x", "abc")]);
        assert!(s.is_empty());
        assert_eq!(s.scrub_str("abc"), "abc");
    }
}
