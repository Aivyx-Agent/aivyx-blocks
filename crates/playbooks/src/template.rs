//! `{{kind:body}}` placeholders in step inputs.

use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Param,
    Var,
    Note,
    Secret,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placeholder {
    pub kind: Kind,
    pub body: String,
}

fn re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\{\{(param|var|note|secret):([^{}]*)\}\}").expect("static regex")
    })
}

fn kind_of(s: &str) -> Kind {
    match s {
        "param" => Kind::Param,
        "var" => Kind::Var,
        "note" => Kind::Note,
        _ => Kind::Secret,
    }
}

pub fn placeholders(s: &str) -> Vec<Placeholder> {
    re().captures_iter(s)
        .map(|c| Placeholder {
            kind: kind_of(&c[1]),
            body: c[2].to_string(),
        })
        .collect()
}

pub fn walk_strings(v: &Value, f: &mut dyn FnMut(&str)) {
    match v {
        Value::String(s) => f(s),
        Value::Array(a) => a.iter().for_each(|x| walk_strings(x, f)),
        Value::Object(o) => o.values().for_each(|x| walk_strings(x, f)),
        _ => {}
    }
}

pub fn map_strings<E>(v: &Value, f: &mut dyn FnMut(&str) -> Result<String, E>) -> Result<Value, E> {
    Ok(match v {
        Value::String(s) => Value::String(f(s)?),
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|x| map_strings(x, f))
                .collect::<Result<_, E>>()?,
        ),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| Ok((k.clone(), map_strings(x, f)?)))
                .collect::<Result<_, E>>()?,
        ),
        other => other.clone(),
    })
}

pub fn substitute(
    s: &str,
    kinds: &[Kind],
    lookup: &mut dyn FnMut(Kind, &str) -> Option<String>,
) -> Result<String, Placeholder> {
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for c in re().captures_iter(s) {
        let m = c.get(0).expect("whole match");
        let kind = kind_of(&c[1]);
        out.push_str(&s[last..m.start()]);
        if kinds.contains(&kind) {
            match lookup(kind, &c[2]) {
                Some(v) => out.push_str(&v),
                None => {
                    return Err(Placeholder {
                        kind,
                        body: c[2].to_string(),
                    });
                }
            }
        } else {
            out.push_str(m.as_str());
        }
        last = m.end();
    }
    out.push_str(&s[last..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_and_substitutes_only_the_kinds_asked() {
        let s = "ssh {{note:target.user}}@{{note:target.address}} cat {{var:f}} {{secret:pw}} {{param:x}}";
        let p = placeholders(s);
        assert_eq!(p.len(), 5);
        assert_eq!(
            p[2],
            Placeholder {
                kind: Kind::Var,
                body: "f".into()
            }
        );
        let out = substitute(s, &[Kind::Note, Kind::Param], &mut |k, b| match (k, b) {
            (Kind::Note, "target.user") => Some("ubuntu".into()),
            (Kind::Note, "target.address") => Some("10.0.0.5".into()),
            (Kind::Param, "x") => Some("X".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(out, "ssh ubuntu@10.0.0.5 cat {{var:f}} {{secret:pw}} X");
    }

    #[test]
    fn missing_lookup_is_reported() {
        let e = substitute("a {{param:p}}", &[Kind::Param], &mut |_, _| None).unwrap_err();
        assert_eq!(
            e,
            Placeholder {
                kind: Kind::Param,
                body: "p".into()
            }
        );
    }

    #[test]
    fn walks_and_maps_values_not_keys() {
        let v = json!({"{{param:k}}": ["{{param:a}}", 1, {"x": "{{param:b}}"}]});
        let mut seen = vec![];
        walk_strings(&v, &mut |s| seen.push(s.to_string()));
        assert_eq!(seen, vec!["{{param:a}}", "{{param:b}}"]);
        let m = map_strings::<()>(&v, &mut |s| Ok(s.to_uppercase())).unwrap();
        assert_eq!(
            m,
            json!({"{{param:k}}": ["{{PARAM:A}}", 1, {"x": "{{PARAM:B}}"}]})
        );
    }

    #[test]
    fn unknown_kinds_are_plain_text() {
        assert!(placeholders("{{other:x}} {{param}}").is_empty());
    }
}
