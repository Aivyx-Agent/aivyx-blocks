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
    /// Deployment half: how each engine serves the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serve: Option<Serve>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<FileRole>,
}

/// Deployment half: how each engine serves this model. Engines are a
/// closed list; `aivyx-stack` knows how to launch each one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Serve {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llamacpp: Option<LlamaCppServe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strata: Option<StrataServe>,
}

/// llama.cpp's `llama-server`. `aivyx-stack` adds the model path, host,
/// port, context, `--jinja`, `-np`, the samplers and the projector; these
/// are the model-specific extras.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LlamaCppServe {
    pub image: String,
    /// `--alias`; defaults to the entry's first `served_as`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
    /// Healthcheck retries (10 s apart) while the model loads; default 30.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_retries: Option<u32>,
}

/// Strata. `aivyx-stack` adds MODEL_PATH, CONTEXT, PARALLEL, VISION,
/// STRATA_UPDATE_CHECK and API_KEY_FILE; these are the model-specific
/// variables (FAMILY, MODEL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrataServe {
    pub image: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

/// What a file is, when it isn't the model's weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileRole {
    /// The vision projector (`--mmproj`).
    Mmproj,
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

    /// The entry's own rules: at least one served ID, none blank or listed
    /// twice, a nonzero context, and a reasoning map that covers the scale
    /// with accepted values, mapping a level the template also takes to
    /// itself (so resolution is idempotent).
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.served_as.is_empty() {
            return Err("`served_as` lists no model IDs".into());
        }
        for (i, served) in self.served_as.iter().enumerate() {
            if served.trim().is_empty() {
                return Err("`served_as` has a blank model ID".into());
            }
            if self.served_as[..i].contains(served) {
                return Err(format!("`served_as` lists `{served}` twice"));
            }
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
                    // A level the template also takes must map to itself, so
                    // a resolved value resolves to itself again.
                    Some(v) if accepted(level) && v != level => {
                        return Err(format!(
                            "reasoning `map.{level}` is `{v}`, but `{level}` is in `values`, \
                             so it must map to itself"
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
            let hex = f.sha256.len() == 64
                && f.sha256
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            if !hex {
                return Err(format!(
                    "file `{}`: sha256 must be 64 lowercase hex characters",
                    f.name
                ));
            }
            if let Some(src) = &f.source {
                if !src.starts_with("https://") {
                    return Err(format!("file `{}`: source must be an https URL", f.name));
                }
                let (host, rest) = src["https://".len()..]
                    .split_once('/')
                    .unwrap_or((&src["https://".len()..], ""));
                let hf = ["huggingface.co", "www.huggingface.co", "hf.co", "www.hf.co"]
                    .iter()
                    .any(|h| host.eq_ignore_ascii_case(h));
                if hf {
                    let pinned = rest.split_once("/resolve/").is_some_and(|(_, tail)| {
                        let rev = tail.split('/').next().unwrap_or("");
                        rev.len() == 40
                            && rev.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                    });
                    if !pinned {
                        return Err(format!(
                            "file `{}`: a huggingface.co source must be pinned to a commit (`/resolve/<40 hex characters>/`)",
                            f.name
                        ));
                    }
                } else if src.contains("/resolve/main/") {
                    return Err(format!(
                        "file `{}`: source must be pinned to a commit, not `main`",
                        f.name
                    ));
                }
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
    fn check_rejects_a_level_that_is_a_value_but_maps_elsewhere() {
        // `low` is one of the template's values, so sending `low` and
        // resolving it again must give `low`: it may only map to itself.
        let mut m = qwen4();
        m.reasoning
            .as_mut()
            .unwrap()
            .map
            .insert("low".into(), "high".into());
        let err = m.check().unwrap_err();
        assert!(err.contains("`map.low`"), "{err}");
    }

    #[test]
    fn resolving_a_resolved_value_again_gives_the_same_value() {
        let m = qwen4();
        for level in SCALE {
            let once = m.reasoning_value(level).unwrap();
            assert_eq!(m.reasoning_value(&once).unwrap(), once, "{level}");
        }
    }

    #[test]
    fn check_rejects_a_blank_served_id() {
        let mut m = qwen4();
        m.served_as.push("  ".into());
        let err = m.check().unwrap_err();
        assert!(err.contains("`served_as`"), "{err}");
    }

    #[test]
    fn check_rejects_a_served_id_listed_twice() {
        let mut m = qwen4();
        m.served_as.push("qwen4-35b-a3b-ud-q4_k_xl".into());
        let err = m.check().unwrap_err();
        assert!(err.contains("`qwen4-35b-a3b-ud-q4_k_xl`"), "{err}");
        assert!(err.contains("twice"), "{err}");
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
            role: None,
        });
        let err = m.check().unwrap_err();
        assert!(err.contains("sha256"), "{err}");
    }

    #[test]
    fn serve_tables_and_file_roles_parse() {
        let m: ModelEntry = toml::from_str(
            r#"
id = "q"
family = "f"
quant = "Q4"
served_as = ["q"]
context_max = 8192
[serve.llamacpp]
image = "ghcr.io/ggml-org/llama.cpp:server-cuda-b13449"
alias = "q-alias"
flags = ["-fa", "on"]
health_retries = 90
[serve.strata]
image = "ghcr.io/niko1221/strata:0.2.33-cuda13"
env = { FAMILY = "f", MODEL = "Q4" }
[[files]]
name = "q.gguf"
sha256 = "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8"
[[files]]
name = "mmproj.gguf"
role = "mmproj"
sha256 = "f70dc3509053962b0d0d3ee8a7eacebf5d60aa560cad78254ae8698516ae029f"
"#,
        )
        .unwrap();
        let serve = m.serve.as_ref().unwrap();
        let l = serve.llamacpp.as_ref().unwrap();
        assert_eq!(l.alias.as_deref(), Some("q-alias"));
        assert_eq!(l.flags, ["-fa", "on"]);
        assert_eq!(l.health_retries, Some(90));
        assert_eq!(serve.strata.as_ref().unwrap().env["FAMILY"], "f");
        assert_eq!(m.files[1].role, Some(FileRole::Mmproj));
        assert_eq!(m.files[0].role, None);
        assert_eq!(m.check(), Ok(()));
    }

    #[test]
    fn an_unknown_engine_or_role_is_refused() {
        let base =
            "id = \"q\"\nfamily = \"f\"\nquant = \"Q4\"\nserved_as = [\"q\"]\ncontext_max = 8192\n";
        let engine = format!("{base}[serve.vllm]\nimage = \"x\"\n");
        assert!(toml::from_str::<ModelEntry>(&engine).is_err());
        let role = format!(
            "{base}[[files]]\nname = \"a\"\nrole = \"draft\"\nsha256 = \"{}\"\n",
            "0".repeat(64)
        );
        assert!(toml::from_str::<ModelEntry>(&role).is_err());
    }

    fn with_source(source: &str) -> ModelEntry {
        let mut m = qwen4();
        m.files.push(ModelFile {
            name: "a.gguf".into(),
            sha256: "0".repeat(64),
            size: None,
            source: Some(source.into()),
            role: None,
        });
        m
    }

    #[test]
    fn check_accepts_a_pinned_https_source() {
        let m = with_source(
            "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/3885219b6810b007914f3a7950a8d1b469d598a5/Qwen3.5-9B-Q4_K_M.gguf",
        );
        assert_eq!(m.check(), Ok(()));
    }

    #[test]
    fn check_rejects_a_plain_http_source() {
        let err = with_source("http://example.org/a.gguf")
            .check()
            .unwrap_err();
        assert!(err.contains("https"), "{err}");
    }

    #[test]
    fn check_rejects_a_source_on_a_moving_branch() {
        let err = with_source("https://huggingface.co/u/r/resolve/main/a.gguf")
            .check()
            .unwrap_err();
        assert!(err.contains("pinned"), "{err}");
    }

    #[test]
    fn check_rejects_an_uppercase_sha256() {
        let mut m = qwen4();
        m.files.push(ModelFile {
            name: "a.gguf".into(),
            sha256: "A".repeat(64),
            size: None,
            source: None,
            role: None,
        });
        let err = m.check().unwrap_err();
        assert!(err.contains("lowercase"), "{err}");
    }

    #[test]
    fn check_rejects_a_huggingface_source_on_a_tag_or_branch() {
        for tail in [
            "v1.0",
            "dev",
            "3885219B6810B007914F3A7950A8D1B469D598A5",
            "3885219",
        ] {
            let err = with_source(&format!("https://huggingface.co/u/r/resolve/{tail}/a.gguf"))
                .check()
                .unwrap_err();
            assert!(err.contains("pinned to a commit"), "{tail}: {err}");
        }
    }

    #[test]
    fn check_applies_the_pin_rule_to_every_spelling_of_the_huggingface_host() {
        let pin = "3885219b6810b007914f3a7950a8d1b469d598a5";
        for host in ["HuggingFace.co", "hf.co", "HF.CO", "www.huggingface.co"] {
            let err = with_source(&format!("https://{host}/u/r/resolve/main/a.gguf"))
                .check()
                .unwrap_err();
            assert!(err.contains("pinned to a commit"), "{host}: {err}");
            let ok = with_source(&format!("https://{host}/u/r/resolve/{pin}/a.gguf"));
            assert_eq!(ok.check(), Ok(()), "{host}");
        }
        let err = with_source("https://HUGGINGFACE.CO/u/r/resolve/v1.0/a.gguf")
            .check()
            .unwrap_err();
        assert!(err.contains("pinned to a commit"), "{err}");
    }

    #[test]
    fn check_leaves_other_hosts_to_the_https_rule() {
        let m = with_source("https://example.org/files/v1/a.gguf");
        assert_eq!(m.check(), Ok(()));
    }
}
