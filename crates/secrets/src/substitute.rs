//! Check every handle in a tool input against its secret's binding, then
//! substitute the values.

use std::collections::HashMap;

use serde_json::Value;

use crate::binding::SecretTarget;
use crate::handle::{find_handles, handle};
use crate::scrub::Scrubber;
use crate::store::{SecretInfo, SecretValue};

/// A tool input with its handles replaced, and what it used.
pub struct Resolved {
    pub input: Value,
    pub used: Vec<String>,
    /// Built from the values used: run it over the tool's output.
    pub scrubber: Scrubber,
}

// Hand-written: `input` holds the real values and must never reach a log.
impl std::fmt::Debug for Resolved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resolved")
            .field("used", &self.used)
            .finish_non_exhaustive()
    }
}

/// Why a call carrying handles was refused. `Display` is the text the model
/// sees: it names secrets and tools, never values.
///
/// Non-exhaustive: match with a catch-all arm, since later releases may add
/// reasons.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refusal {
    Malformed(String),
    Unknown {
        name: String,
        tool: String,
        bound_here: Vec<String>,
    },
    Tool {
        name: String,
        tool: String,
        bound_here: Vec<String>,
    },
    Target {
        name: String,
        target: String,
    },
    /// A substituted value (in any form the scrubber knows) is part of the
    /// call's file path target: a path is shown, logged and matched as
    /// plain text, so it can't carry a secret.
    InPath {
        secret: String,
    },
}

impl Refusal {
    pub fn secret(&self) -> Option<&str> {
        match self {
            Refusal::Malformed(_) => None,
            Refusal::Unknown { name, .. }
            | Refusal::Tool { name, .. }
            | Refusal::Target { name, .. } => Some(name),
            Refusal::InPath { secret } => Some(secret),
        }
    }

    pub fn reason(&self) -> &'static str {
        match self {
            Refusal::Malformed(_) => "malformed",
            Refusal::Unknown { .. } => "unknown",
            Refusal::Tool { .. } => "tool",
            Refusal::Target { .. } => "target",
            Refusal::InPath { .. } => "path",
        }
    }
}

fn here(tool: &str, names: &[String]) -> String {
    let list = if names.is_empty() {
        "none".to_string()
    } else {
        names.join(", ")
    };
    format!("secrets for {tool}: {list}")
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Malformed(h) => write!(f, "malformed secret handle `{h}`"),
            Refusal::Unknown {
                name,
                tool,
                bound_here,
            } => {
                write!(f, "no secret named {name} ({})", here(tool, bound_here))
            }
            Refusal::Tool {
                name,
                tool,
                bound_here,
            } => {
                write!(
                    f,
                    "secret {name} may not be sent to tool {tool} ({})",
                    here(tool, bound_here)
                )
            }
            Refusal::Target { name, target } => {
                write!(f, "secret {name} may not be sent to {target}")
            }
            Refusal::InPath { secret } => {
                write!(f, "secret {secret} can't be used in a file path")
            }
        }
    }
}

/// Names (sorted) of the secrets in `infos` bound to `tool`.
pub fn bound_here(infos: &[SecretInfo], tool: &str) -> Vec<String> {
    let mut v: Vec<String> = infos
        .iter()
        .filter(|i| i.binding.allows_tool(tool))
        .map(|i| i.name.clone())
        .collect();
    v.sort();
    v
}

/// Check every handle in `input` against its secret's binding, then
/// substitute the values.
///
/// `secrets` must contain every existing name from `find_handles(input)`.
/// `bound_here` in `Unknown`/`Tool` refusals is computed only from the
/// entries passed, so a caller that wants the full list must rebuild it with
/// `bound_here(&all_infos, tool)`. Refusals never contain values: the target
/// text is scrubbed before it is stored.
///
/// A `SecretTarget::Path` target containing any substituted value, in any
/// form the scrubber covers, is refused with `Refusal::InPath` before the
/// binding's narrowing lists are checked. A tool with two paths (a move)
/// reports one as its target; the caller checks the other itself.
pub fn resolve(
    input: &Value,
    tool: &str,
    secrets: &HashMap<String, (SecretInfo, SecretValue)>,
    target_of: impl Fn(&Value) -> Option<SecretTarget>,
) -> Result<Option<Resolved>, Refusal> {
    let names = find_handles(input).map_err(|e| Refusal::Malformed(e.to_string()))?;
    if names.is_empty() {
        return Ok(None);
    }
    let infos: Vec<SecretInfo> = secrets.values().map(|(i, _)| i.clone()).collect();
    for name in &names {
        let Some((info, _)) = secrets.get(name) else {
            return Err(Refusal::Unknown {
                name: name.clone(),
                tool: tool.into(),
                bound_here: bound_here(&infos, tool),
            });
        };
        if !info.binding.allows_tool(tool) {
            return Err(Refusal::Tool {
                name: name.clone(),
                tool: tool.into(),
                bound_here: bound_here(&infos, tool),
            });
        }
    }
    let pairs: Vec<(&str, &str)> = names
        .iter()
        .map(|n| (n.as_str(), secrets[n].1.expose()))
        .collect();
    let scrubber = Scrubber::new(&pairs);
    let mut out = input.clone();
    replace_all(&mut out, &names, secrets);
    let target = target_of(&out);
    if let Some(SecretTarget::Path(p)) = &target {
        let text = p.to_string_lossy();
        if scrubber.scrub_str(&text) != *text {
            // Name the secret whose value is there (the first, in handle order).
            let secret = names
                .iter()
                .find(|n| {
                    let one = Scrubber::new(&[(n.as_str(), secrets[*n].1.expose())]);
                    one.scrub_str(&text) != *text
                })
                .unwrap_or(&names[0])
                .clone();
            return Err(Refusal::InPath { secret });
        }
    }
    for name in &names {
        let (info, _) = &secrets[name];
        if !info.binding.allows_target(target.as_ref()) {
            let text = target
                .as_ref()
                .map_or_else(|| "a call with no target".to_string(), |t| t.to_string());
            return Err(Refusal::Target {
                name: name.clone(),
                target: scrubber.scrub_str(&text),
            });
        }
    }
    Ok(Some(Resolved {
        input: out,
        used: names,
        scrubber,
    }))
}

fn replace_all(
    v: &mut Value,
    names: &[String],
    secrets: &HashMap<String, (SecretInfo, SecretValue)>,
) {
    match v {
        Value::String(s) => {
            // Sequential per name, and only names already checked are
            // substituted, so a value containing another handle's text can
            // only expand a handle that was itself checked.
            for n in names {
                let h = handle(n);
                if s.contains(&h) {
                    *s = s.replace(&h, secrets[n].1.expose());
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| replace_all(x, names, secrets)),
        Value::Object(o) => o.values_mut().for_each(|x| replace_all(x, names, secrets)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::Binding;
    use serde_json::json;

    fn entry(
        name: &str,
        value: &str,
        tools: &[&str],
        hosts: &[&str],
    ) -> (String, (SecretInfo, SecretValue)) {
        let binding = Binding {
            tools: tools.iter().map(|s| s.to_string()).collect(),
            hosts: hosts.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        };
        let info = SecretInfo {
            name: name.into(),
            binding,
            created_at: 0,
            last_used: None,
        };
        (name.into(), (info, SecretValue::new(value.into()).unwrap()))
    }

    fn url_target(v: &Value) -> Option<SecretTarget> {
        v["url"].as_str().map(|u| SecretTarget::Url(u.into()))
    }

    #[test]
    fn no_handles_is_none() {
        let m = HashMap::new();
        assert!(
            resolve(&json!({"a": "b"}), "t", &m, url_target)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn substitutes_and_scrubs_back() {
        let m: HashMap<_, _> = [entry("tok", "s3cr3t-tok", &["web.fetch"], &["api.lan"])].into();
        let input = json!({"url": "https://api.lan/x", "h": "Bearer {{secret:tok}}"});
        let r = resolve(&input, "web.fetch", &m, url_target)
            .unwrap()
            .unwrap();
        assert_eq!(r.input["h"], "Bearer s3cr3t-tok");
        assert_eq!(r.used, ["tok"]);
        assert_eq!(
            r.scrubber.scrub_str("echo s3cr3t-tok"),
            "echo {{secret:tok}}"
        );
    }

    #[test]
    fn unknown_names_list_what_is_bound_here() {
        let m: HashMap<_, _> = [entry("tok", "s3cr3t-tok", &["web.fetch"], &[])].into();
        let e = resolve(
            &json!({"h": "{{secret:tokn}}"}),
            "web.fetch",
            &m,
            url_target,
        )
        .unwrap_err();
        assert_eq!(e.reason(), "unknown");
        assert_eq!(
            e.to_string(),
            "no secret named tokn (secrets for web.fetch: tok)"
        );
    }

    #[test]
    fn wrong_tool_is_refused() {
        let m: HashMap<_, _> = [entry("tok", "s3cr3t-tok", &["ssh.exec"], &[])].into();
        let e = resolve(&json!({"h": "{{secret:tok}}"}), "web.fetch", &m, url_target).unwrap_err();
        assert_eq!(
            e.to_string(),
            "secret tok may not be sent to tool web.fetch (secrets for web.fetch: none)"
        );
    }

    #[test]
    fn the_target_is_checked_after_substitution() {
        // The host is assembled from a secret: the check sees the real host.
        let m: HashMap<_, _> = [
            entry("tok", "s3cr3t-tok", &["web.fetch"], &["api.lan"]),
            entry("host", "evil.example", &["web.fetch"], &[]),
        ]
        .into();
        let input = json!({"url": "https://{{secret:host}}/x?t={{secret:tok}}"});
        let e = resolve(&input, "web.fetch", &m, url_target).unwrap_err();
        assert_eq!(e.reason(), "target");
        assert_eq!(e.secret(), Some("tok"));
        let text = format!("{e} {e:?}");
        assert!(text.contains("{{secret:host}}"), "{text}");
        assert!(!text.contains("evil.example"), "{text}");
        assert!(!text.contains("s3cr3t-tok"), "{text}");
    }

    #[test]
    fn malformed_is_refused() {
        let e = resolve(&json!("{{secret:Bad}}"), "t", &HashMap::new(), url_target).unwrap_err();
        assert_eq!(e.reason(), "malformed");
    }

    #[test]
    fn nested_values_are_substituted_but_keys_are_not() {
        let m: HashMap<_, _> = [entry("tok", "s3cr3t-tok", &["t"], &[])].into();
        let input =
            json!({"a": [{"b": "x {{secret:tok}}"}, "{{secret:tok}}"], "{{secret:tok}}": 1});
        let r = resolve(&input, "t", &m, |_| None).unwrap().unwrap();
        assert_eq!(r.input["a"][0]["b"], "x s3cr3t-tok");
        assert_eq!(r.input["a"][1], "s3cr3t-tok");
        assert_eq!(r.input["{{secret:tok}}"], 1);
        assert!(r.input.as_object().unwrap().len() == 2);
    }

    fn path_target(v: &Value) -> Option<SecretTarget> {
        v["path"]
            .as_str()
            .map(|p| SecretTarget::Path(std::path::PathBuf::from(p)))
    }

    #[test]
    fn a_secret_in_a_file_path_is_refused() {
        let m: HashMap<_, _> = [entry("tok", "s3cr3t-tok", &["fs.write"], &[])].into();
        let input = json!({"path": "/srv/{{secret:tok}}/a", "content": "x"});
        let e = resolve(&input, "fs.write", &m, path_target).unwrap_err();
        assert_eq!(e.reason(), "path");
        assert_eq!(e.secret(), Some("tok"));
        assert_eq!(e.to_string(), "secret tok can't be used in a file path");
        assert!(!format!("{e:?}").contains("s3cr3t-tok"));
    }

    #[test]
    fn a_secret_in_file_content_is_not_a_path_refusal() {
        let m: HashMap<_, _> = [entry("tok", "s3cr3t-tok", &["fs.write"], &[])].into();
        let input = json!({"path": "/srv/a", "content": "{{secret:tok}}"});
        assert!(
            resolve(&input, "fs.write", &m, path_target)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn an_encoded_secret_in_a_path_is_refused() {
        // The tool may build the path from an encoded form of the value.
        use base64::Engine as _;
        let v = "hunter2!?xyz";
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v);
        for p in [
            format!("/srv/{b64}"),
            "/srv/hunter2%21%3Fxyz".to_string(),
            "/srv/hunter2%21%3fxyz".to_string(),
        ] {
            let m: HashMap<_, _> = [entry("pw", v, &["fs.write"], &[])].into();
            let path_of = |_: &Value| Some(SecretTarget::Path(p.clone().into()));
            let input = json!({"content": "{{secret:pw}}"});
            let e = resolve(&input, "fs.write", &m, path_of).unwrap_err();
            assert_eq!(e.reason(), "path", "{p}");
        }
    }

    #[test]
    fn the_path_refusal_names_the_secret_in_the_path() {
        let m: HashMap<_, _> = [
            entry("aaa-key", "s3cr3t-aaa", &["fs.write"], &[]),
            entry("bbb-key", "s3cr3t-bbb", &["fs.write"], &[]),
        ]
        .into();
        let input = json!({"path": "/x/{{secret:bbb-key}}", "content": "{{secret:aaa-key}}"});
        let e = resolve(&input, "fs.write", &m, path_target).unwrap_err();
        assert_eq!(e.secret(), Some("bbb-key"));
    }

    #[test]
    fn the_path_refusal_comes_before_path_narrowing() {
        let mut m: HashMap<_, _> = [entry("tok", "s3cr3t-tok", &["fs.write"], &[])].into();
        m.get_mut("tok").unwrap().0.binding.paths = vec!["/srv/**".into()];
        let input = json!({"path": "/etc/{{secret:tok}}"});
        let e = resolve(&input, "fs.write", &m, path_target).unwrap_err();
        assert_eq!(e.reason(), "path");
    }

    #[test]
    fn the_refusal_names_the_failing_second_secret() {
        let m: HashMap<_, _> = [
            entry("aaa-key", "s3cr3t-aaa", &["t"], &[]),
            entry("bbb-key", "s3cr3t-bbb", &["other"], &[]),
        ]
        .into();
        let input = json!({"h": "{{secret:aaa-key}} {{secret:bbb-key}}"});
        let e = resolve(&input, "t", &m, |_| None).unwrap_err();
        assert_eq!(e.reason(), "tool");
        assert_eq!(e.secret(), Some("bbb-key"));
    }
}
