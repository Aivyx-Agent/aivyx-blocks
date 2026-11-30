//! Replace secret values (and their common encodings) with their handles.

use aho_corasick::{AhoCorasick, MatchKind};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;

use crate::handle::{MIN_VALUE_LEN, handle};

/// RFC 3986 unreserved characters kept raw.
const RFC3986: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');
/// JS `encodeURIComponent`: RFC 3986 plus `! ' ( ) *` kept raw.
const URI_COMPONENT: &AsciiSet = &RFC3986
    .remove(b'!')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b'*');

/// Lowercase the two hex digits after each `%`.
fn lower_hex(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut keep_lower = 0;
    for c in s.chars() {
        if keep_lower > 0 {
            out.push(c.to_ascii_lowercase());
            keep_lower -= 1;
        } else {
            out.push(c);
            if c == '%' {
                keep_lower = 2;
            }
        }
    }
    out
}

/// Replaces secret values, and their common encodings, with `{{secret:NAME}}`
/// handles before tool output reaches the model.
///
/// Covered forms of each value (values shorter than `MIN_VALUE_LEN` chars are
/// ignored): the plain text; base64 (standard and URL-safe alphabets, padded
/// and unpadded); and percent-encodings: every non-alphanumeric byte encoded,
/// RFC 3986 (unreserved raw), and JS `encodeURIComponent`, each also with
/// `%20` as `+` (form encoding) and each with lowercase hex digits.
///
/// All forms of all secrets are matched against the original input in one
/// pass. Overlapping or touching matches are merged into one span replaced by
/// the handles of the secrets involved, so partially overlapping secrets
/// leave no fragment and handles are never rewritten by later matches. A
/// match wholly inside a longer match (of another secret) is covered by the
/// longer one's handle.
///
/// Limits: a value's base64 inside a larger base64 blob (e.g. HTTP Basic auth
/// of `user:pass`) is not caught, and neither is JSON-escaped text (scrub
/// parsed values with [`Scrubber::scrub_value`], not raw JSON strings). When
/// two secrets share a value, the first name's handle is used.
#[derive(Default)]
pub struct Scrubber {
    /// Automaton over all forms; `None` when empty.
    ac: Option<AhoCorasick>,
    /// Handle per pattern index.
    handles: Vec<String>,
}

impl Scrubber {
    pub fn new(values: &[(&str, &str)]) -> Scrubber {
        let mut forms: Vec<(String, String)> = Vec::new();
        for (name, value) in values {
            if value.chars().count() < MIN_VALUE_LEN {
                continue;
            }
            let h = handle(name);
            let mut add = |f: String| {
                if !forms.iter().any(|(x, _)| *x == f) {
                    forms.push((f, h.clone()));
                }
            };
            add(value.to_string());
            for e in [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD] {
                let f = e.encode(value.as_bytes());
                if f != *value {
                    add(f);
                }
            }
            let mut pct = Vec::new();
            for set in [NON_ALPHANUMERIC, RFC3986, URI_COMPONENT] {
                let e = utf8_percent_encode(value, set).to_string();
                pct.push(e.replace("%20", "+"));
                pct.push(e);
            }
            for e in pct.clone() {
                pct.push(lower_hex(&e));
            }
            for e in pct {
                if e != *value {
                    add(e);
                }
            }
        }
        if forms.is_empty() {
            return Scrubber::default();
        }
        let ac = AhoCorasick::builder()
            .match_kind(MatchKind::Standard)
            .build(forms.iter().map(|(f, _)| f.as_bytes()))
            .expect("secret forms build an automaton");
        Scrubber {
            ac: Some(ac),
            handles: forms.into_iter().map(|(_, h)| h).collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.ac.is_none()
    }

    pub fn scrub_str(&self, s: &str) -> String {
        let Some(ac) = &self.ac else {
            return s.to_string();
        };
        // (start, end, pattern index)
        let mut spans: Vec<(usize, usize, usize)> = ac
            .find_overlapping_iter(s)
            .map(|m| (m.start(), m.end(), m.pattern().as_usize()))
            .collect();
        if spans.is_empty() {
            return s.to_string();
        }
        spans.sort();
        // Merge overlapping or touching spans into groups.
        type Span = (usize, usize, usize);
        let mut groups: Vec<(usize, usize, Vec<Span>)> = Vec::new();
        for sp in spans {
            match groups.last_mut() {
                Some((_, end, members)) if sp.0 <= *end => {
                    *end = (*end).max(sp.1);
                    members.push(sp);
                }
                _ => groups.push((sp.0, sp.1, vec![sp])),
            }
        }
        let mut out = String::with_capacity(s.len());
        let mut pos = 0;
        for (start, end, mut members) in groups {
            out.push_str(&s[pos..start]);
            let mut seen: Vec<&str> = Vec::new();
            // Sweep: a match is covered iff an earlier, different span
            // (start <= its start, end >= its end) contains it.
            members.sort_by_key(|&(a, b, _)| (a, std::cmp::Reverse(b)));
            let mut max_end = 0;
            let mut i = 0;
            while i < members.len() {
                let (a, b, _) = members[i];
                let mut j = i;
                while j < members.len() && members[j].0 == a && members[j].1 == b {
                    j += 1;
                }
                if i == 0 || max_end < b {
                    for &(_, _, p) in &members[i..j] {
                        let h = self.handles[p].as_str();
                        if !seen.contains(&h) {
                            seen.push(h);
                            out.push_str(h);
                        }
                    }
                }
                max_end = max_end.max(b);
                i = j;
            }
            pos = end;
        }
        out.push_str(&s[pos..]);
        out
    }

    pub fn scrub_value(&self, v: &mut Value) {
        if self.is_empty() {
            return;
        }
        match v {
            Value::String(s) => *s = self.scrub_str(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.scrub_value(x)),
            Value::Object(o) => {
                let old = std::mem::take(o);
                for (k, mut x) in old {
                    self.scrub_value(&mut x);
                    let base = self.scrub_str(&k);
                    let mut key = base.clone();
                    let mut n = 2;
                    while o.contains_key(&key) {
                        key = format!("{base}#{n}");
                        n += 1;
                    }
                    o.insert(key, x);
                }
            }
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

    #[test]
    fn real_world_percent_encodings() {
        let s = Scrubber::new(&[("p", "my-pass word!x")]);
        for f in [
            "my-pass%20word!x",
            "my-pass+word%21x",
            "my-pass%20word%21x",
            "my%2Dpass%20word%21x",
            "my%2dpass%20word%21x",
        ] {
            assert_eq!(s.scrub_str(&format!("a {f} b")), "a {{secret:p}} b", "{f}");
        }
    }

    #[test]
    fn url_safe_no_pad_form() {
        let v = "hunter2??>>xyz";
        let f = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v);
        let s = Scrubber::new(&[("p", v)]);
        assert_eq!(s.scrub_str(&format!("t={f}")), "t={{secret:p}}");
    }

    #[test]
    fn partial_overlap_is_fully_replaced() {
        let s = Scrubber::new(&[("a", "abcdef"), ("b", "defghi")]);
        let out = s.scrub_str("xabcdefghiy");
        assert_eq!(out, "x{{secret:a}}{{secret:b}}y");
        for frag in ["abc", "def", "ghi"] {
            assert!(!out.contains(frag));
        }
    }

    #[test]
    fn handles_are_never_rewritten() {
        let s = Scrubber::new(&[("n1", "secret"), ("n2", "hunter2xyz")]);
        assert_eq!(
            s.scrub_str("secret and hunter2xyz"),
            "{{secret:n1}} and {{secret:n2}}"
        );
    }

    #[test]
    fn object_keys_are_scrubbed() {
        let s = Scrubber::new(&[("t", "tok-123456")]);
        let mut v = json!({"tok-123456": 1});
        s.scrub_value(&mut v);
        assert_eq!(v, json!({"{{secret:t}}": 1}));
    }

    #[test]
    fn repetitive_value_is_linear() {
        let s = Scrubber::new(&[("z", "000000")]);
        let input = "0".repeat(200_000);
        let t = std::time::Instant::now();
        assert_eq!(s.scrub_str(&input), "{{secret:z}}");
        assert!(t.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn colliding_keys_are_kept() {
        let s = Scrubber::new(&[("t", "tok-123456")]);
        let mut v = json!({"tok-123456": 1, "{{secret:t}}": 2});
        s.scrub_value(&mut v);
        assert_eq!(v.as_object().unwrap().len(), 2);
        let mut vals: Vec<_> = v.as_object().unwrap().values().cloned().collect();
        vals.sort_by_key(|x| x.as_i64());
        assert_eq!(vals, vec![json!(1), json!(2)]);
    }
}
