use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The ecosystem's reasoning-effort scale, lowest first. Products accept
/// these words for every model; each entry maps them onto its template.
pub const SCALE: [&str; 5] = ["off", "low", "medium", "high", "max"];

/// A technical capability. Same names as aivyx-route's `Capability`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Completion,
    Tools,
    Vision,
    Thinking,
    Audio,
    Embedding,
}

/// One model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelEntry {
    /// Registry key, unique.
    pub id: String,
    pub family: String,
    pub quant: String,
    /// The model IDs a server may report or a config may name for it.
    pub served_as: Vec<String>,
    /// The model's maximum context, from the GGUF's `<arch>.context_length`.
    pub context_max: u32,
    #[serde(default)]
    pub capabilities: BTreeSet<Capability>,
    /// Absent: the model takes no reasoning-effort setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<Reasoning>,
    /// Deployment half: the server's recommended samplers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub samplers: Option<Samplers>,
    /// Deployment half: the model's files.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ModelFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reasoning {
    /// The values the chat template accepts.
    pub values: Vec<String>,
    /// The template's default.
    pub default: String,
    /// Every `SCALE` level to one of `values`.
    pub map: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Samplers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_p: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelFile {
    pub name: String,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// A reasoning-effort request the model can't take.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EffortError {
    #[error(
        "model `{model}` takes no reasoning-effort setting, so `{requested}` can't be sent; \
         remove `reasoning_effort`"
    )]
    NotSupported { model: String, requested: String },
    #[error(
        "model `{model}` doesn't accept reasoning effort `{requested}`: use off, low, medium, \
         high or max, or one of the model's own values ({})",
        values.join(", ")
    )]
    Unknown {
        model: String,
        requested: String,
        values: Vec<String>,
    },
}

impl ModelEntry {
    /// The value to send for `requested`: a `SCALE` level goes through the
    /// entry's map, one of the template's own values goes through as is.
    pub fn reasoning_value(&self, requested: &str) -> Result<String, EffortError> {
        let Some(r) = &self.reasoning else {
            return Err(EffortError::NotSupported {
                model: self.id.clone(),
                requested: requested.to_string(),
            });
        };
        if let Some(value) = r.map.get(requested) {
            return Ok(value.clone());
        }
        if r.values.iter().any(|v| v == requested) {
            return Ok(requested.to_string());
        }
        Err(EffortError::Unknown {
            model: self.id.clone(),
            requested: requested.to_string(),
            values: r.values.clone(),
        })
    }

    /// The entry's own rules: at least one served ID, a nonzero context,
    /// and a reasoning map that covers the scale with accepted values.
    // Called by the registry loader in a later task; tests use it now.
    #[allow(dead_code)]
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.served_as.is_empty() {
            return Err("`served_as` lists no model IDs".into());
        }
        if self.context_max == 0 {
            return Err("`context_max` is 0".into());
        }
        if let Some(r) = &self.reasoning {
            let accepted = |v: &str| r.values.iter().any(|a| a == v);
            if !accepted(&r.default) {
                return Err(format!(
                    "reasoning `default` `{}` is not in `values`",
                    r.default
                ));
            }
            for level in SCALE {
                match r.map.get(level) {
                    None => return Err(format!("reasoning `map` has no `{level}`")),
                    Some(v) if !accepted(v) => {
                        return Err(format!(
                            "reasoning `map.{level}` is `{v}`, which is not in `values`"
                        ));
                    }
                    Some(_) => {}
                }
            }
            if let Some(extra) = r.map.keys().find(|k| !SCALE.contains(&k.as_str())) {
                return Err(format!(
                    "reasoning `map` has `{extra}`, which is not a scale level"
                ));
            }
        }
        for f in &self.files {
            let hex = f.sha256.len() == 64 && f.sha256.bytes().all(|b| b.is_ascii_hexdigit());
            if !hex {
                return Err(format!(
                    "file `{}`: sha256 must be 64 hex characters",
                    f.name
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn qwen4() -> ModelEntry {
        toml::from_str(
            r#"
id = "qwen4"
family = "qwen4-35b-a3b"
quant = "UD-Q4_K_XL"
served_as = ["qwen4-35b-a3b-ud-q4_k_xl"]
context_max = 1048576
capabilities = ["completion", "tools", "thinking"]
[reasoning]
values = ["off", "low", "high", "xhigh"]
default = "high"
map = { off = "off", low = "low", medium = "high", high = "high", max = "xhigh" }
"#,
        )
        .unwrap()
    }

    #[test]
    fn a_scale_level_goes_through_the_map() {
        assert_eq!(qwen4().reasoning_value("medium").unwrap(), "high");
        assert_eq!(qwen4().reasoning_value("max").unwrap(), "xhigh");
    }

    #[test]
    fn a_template_value_goes_through_as_is() {
        assert_eq!(qwen4().reasoning_value("xhigh").unwrap(), "xhigh");
    }

    #[test]
    fn an_unknown_value_names_the_choices() {
        let err = qwen4().reasoning_value("extreme").unwrap_err();
        let text = err.to_string();
        assert!(text.contains("`extreme`"), "{text}");
        assert!(text.contains("off, low, medium, high or max"), "{text}");
        assert!(text.contains("off, low, high, xhigh"), "{text}");
    }

    #[test]
    fn a_model_without_reasoning_refuses_any_value() {
        let mut m = qwen4();
        m.reasoning = None;
        assert!(matches!(
            m.reasoning_value("low"),
            Err(EffortError::NotSupported { .. })
        ));
    }

    #[test]
    fn check_accepts_a_complete_entry() {
        assert_eq!(qwen4().check(), Ok(()));
    }

    #[test]
    fn check_rejects_a_map_with_a_gap() {
        let mut m = qwen4();
        m.reasoning.as_mut().unwrap().map.remove("medium");
        let err = m.check().unwrap_err();
        assert!(err.contains("medium"), "{err}");
    }

    #[test]
    fn check_rejects_a_mapped_value_the_template_refuses() {
        let mut m = qwen4();
        m.reasoning
            .as_mut()
            .unwrap()
            .map
            .insert("medium".into(), "medium".into());
        let err = m.check().unwrap_err();
        assert!(err.contains("`medium`"), "{err}");
    }

    #[test]
    fn check_rejects_a_default_the_template_refuses() {
        let mut m = qwen4();
        m.reasoning.as_mut().unwrap().default = "medium".into();
        assert!(m.check().is_err());
    }

    #[test]
    fn check_rejects_no_served_ids_and_zero_context() {
        let mut m = qwen4();
        m.served_as.clear();
        assert!(m.check().is_err());
        let mut m = qwen4();
        m.context_max = 0;
        assert!(m.check().is_err());
    }

    #[test]
    fn check_rejects_a_bad_sha256() {
        let mut m = qwen4();
        m.files.push(ModelFile {
            name: "a.gguf".into(),
            sha256: "abc".into(),
            size: None,
            source: None,
        });
        let err = m.check().unwrap_err();
        assert!(err.contains("sha256"), "{err}");
    }
}
