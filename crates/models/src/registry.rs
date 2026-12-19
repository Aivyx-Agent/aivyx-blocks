use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::entry::{Capability, EffortError, ModelEntry, ModelFile, Reasoning, Samplers};

const BUILTIN: &str = include_str!("catalog.toml");
const BUILTIN_NAME: &str = "<built-in catalog>";

/// The built-in catalog, optionally merged with the operator's file.
#[derive(Debug, Clone, PartialEq)]
pub struct Registry {
    entries: Vec<ModelEntry>,
}

/// What `resolve_effort` found: the entry used (if any) and the value to
/// send (if any).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub entry: Option<String>,
    pub effort: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("cannot read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}: {message}", path.display())]
    Parse { path: PathBuf, message: String },
    #[error("{}: model `{id}`: {message}", path.display())]
    Invalid {
        path: PathBuf,
        id: String,
        message: String,
    },
    #[error("{}: model ID `{served}` is claimed by both `{first}` and `{second}`", path.display())]
    DuplicateServed {
        path: PathBuf,
        served: String,
        first: String,
        second: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("`model_entry = \"{id}\"` names no model in the registry")]
    UnknownEntry { id: String },
    #[error(transparent)]
    Effort(#[from] EffortError),
}

/// An operator-file entry: every field optional, so it can override.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    id: String,
    family: Option<String>,
    quant: Option<String>,
    served_as: Option<Vec<String>>,
    context_max: Option<u32>,
    capabilities: Option<std::collections::BTreeSet<Capability>>,
    reasoning: Option<Reasoning>,
    samplers: Option<Samplers>,
    files: Option<Vec<ModelFile>>,
    serve: Option<crate::entry::Serve>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BuiltinFile {
    #[serde(default)]
    model: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OperatorFile {
    #[serde(default)]
    model: Vec<Patch>,
}

impl Registry {
    /// The built-in catalog. Its tests (`tests/catalog.rs`) guarantee it
    /// loads, so a failure here is a bug in this crate.
    pub fn builtin() -> Registry {
        Registry::from_sources(BUILTIN, None).expect("the built-in catalog is valid")
    }

    /// The built-in catalog merged with `operator_file`. A missing file
    /// gives the built-in catalog.
    pub fn load(operator_file: Option<&Path>) -> Result<Registry, LoadError> {
        let Some(path) = operator_file else {
            return Ok(Registry::builtin());
        };
        match std::fs::read_to_string(path) {
            Ok(text) => Registry::from_sources(BUILTIN, Some((path, &text))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Registry::builtin()),
            Err(source) => Err(LoadError::Read {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    /// `builtin` (catalog TOML) merged with an operator file's `(path, text)`.
    pub fn from_sources(
        builtin: &str,
        operator: Option<(&Path, &str)>,
    ) -> Result<Registry, LoadError> {
        let builtin_path = Path::new(BUILTIN_NAME);
        let parsed: BuiltinFile = toml::from_str(builtin).map_err(|e| LoadError::Parse {
            path: builtin_path.to_path_buf(),
            message: e.to_string(),
        })?;
        let mut entries = parsed.model;
        let mut checked_path = builtin_path;
        if let Some((path, text)) = operator {
            let file: OperatorFile = toml::from_str(text).map_err(|e| LoadError::Parse {
                path: path.to_path_buf(),
                message: e.to_string(),
            })?;
            for patch in file.model {
                apply(&mut entries, patch).map_err(|(id, message)| LoadError::Invalid {
                    path: path.to_path_buf(),
                    id,
                    message,
                })?;
            }
            checked_path = path;
        }
        for e in &entries {
            e.check().map_err(|message| LoadError::Invalid {
                path: checked_path.to_path_buf(),
                id: e.id.clone(),
                message,
            })?;
        }
        let mut owner: std::collections::BTreeMap<&str, &str> = Default::default();
        for e in &entries {
            for served in &e.served_as {
                if let Some(first) = owner.insert(served, &e.id) {
                    return Err(LoadError::DuplicateServed {
                        path: checked_path.to_path_buf(),
                        served: served.clone(),
                        first: first.to_string(),
                        second: e.id.clone(),
                    });
                }
            }
        }
        Ok(Registry { entries })
    }

    pub fn lookup(&self, model_id: &str) -> Option<&ModelEntry> {
        self.entries
            .iter()
            .find(|e| e.served_as.iter().any(|s| s == model_id))
    }

    pub fn get(&self, entry_id: &str) -> Option<&ModelEntry> {
        self.entries.iter().find(|e| e.id == entry_id)
    }

    pub fn entries(&self) -> &[ModelEntry] {
        &self.entries
    }

    /// The entry (`model_entry` if set, else the one serving `model_id`)
    /// and the effort to send for `requested`. No entry: `requested` is
    /// sent verbatim. Nothing requested: nothing is sent.
    pub fn resolve_effort(
        &self,
        model_id: &str,
        model_entry: Option<&str>,
        requested: Option<&str>,
    ) -> Result<Resolution, ResolveError> {
        let entry = match model_entry {
            Some(id) => Some(
                self.get(id)
                    .ok_or_else(|| ResolveError::UnknownEntry { id: id.to_string() })?,
            ),
            None => self.lookup(model_id),
        };
        let effort = match (requested, entry) {
            (None, _) => None,
            (Some(r), None) => Some(r.to_string()),
            (Some(r), Some(e)) => Some(e.reasoning_value(r)?),
        };
        Ok(Resolution {
            entry: entry.map(|e| e.id.clone()),
            effort,
        })
    }
}

/// Apply one operator entry: override an existing entry's set fields, or
/// add a new entry (which must set the required fields).
fn apply(entries: &mut Vec<ModelEntry>, p: Patch) -> Result<(), (String, String)> {
    if let Some(e) = entries.iter_mut().find(|e| e.id == p.id) {
        if let Some(v) = p.family {
            e.family = v;
        }
        if let Some(v) = p.quant {
            e.quant = v;
        }
        if let Some(v) = p.served_as {
            e.served_as = v;
        }
        if let Some(v) = p.context_max {
            e.context_max = v;
        }
        if let Some(v) = p.capabilities {
            e.capabilities = v;
        }
        if let Some(v) = p.reasoning {
            e.reasoning = Some(v);
        }
        if let Some(v) = p.samplers {
            e.samplers = Some(v);
        }
        if let Some(v) = p.files {
            e.files = v;
        }
        if let Some(v) = p.serve {
            e.serve = Some(v);
        }
        return Ok(());
    }
    let missing: Vec<&str> = [
        ("family", p.family.is_none()),
        ("quant", p.quant.is_none()),
        ("served_as", p.served_as.is_none()),
        ("context_max", p.context_max.is_none()),
    ]
    .into_iter()
    .filter_map(|(name, absent)| absent.then_some(name))
    .collect();
    if !missing.is_empty() {
        return Err((p.id, format!("a new model must set {}", missing.join(", "))));
    }
    entries.push(ModelEntry {
        id: p.id,
        family: p.family.unwrap_or_default(),
        quant: p.quant.unwrap_or_default(),
        served_as: p.served_as.unwrap_or_default(),
        context_max: p.context_max.unwrap_or_default(),
        capabilities: p.capabilities.unwrap_or_default(),
        reasoning: p.reasoning,
        samplers: p.samplers,
        files: p.files.unwrap_or_default(),
        serve: p.serve,
    });
    Ok(())
}

/// The operator file's path: `$XDG_CONFIG_HOME/aivyx/models.toml` when
/// `XDG_CONFIG_HOME` is set and absolute, else `$HOME/.config/aivyx/models.toml`.
/// The same rule pa and coder use.
pub fn operator_file_from(
    xdg_config_home: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let base = match xdg_config_home.map(PathBuf::from) {
        Some(x) if x.is_absolute() => x,
        _ => PathBuf::from(home?).join(".config"),
    };
    Some(base.join("aivyx").join("models.toml"))
}

/// [`operator_file_from`] with this process's environment.
pub fn operator_file() -> Option<PathBuf> {
    operator_file_from(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = r#"
[[model]]
id = "qwen4"
family = "qwen4-35b-a3b"
quant = "UD-Q4_K_XL"
served_as = ["qwen4-35b-a3b-ud-q4_k_xl"]
context_max = 1048576
capabilities = ["completion", "tools", "thinking"]
[model.reasoning]
values = ["off", "low", "high", "xhigh"]
default = "high"
map = { off = "off", low = "low", medium = "high", high = "high", max = "xhigh" }
[model.samplers]
temperature = 1.0
top_k = 20

[[model]]
id = "small"
family = "qwen3.5-9b"
quant = "Q4_K_M"
served_as = ["Qwen3.5-9B-Q4_K_M"]
context_max = 262144
"#;

    fn base() -> Registry {
        Registry::from_sources(BASE, None).unwrap()
    }

    fn with_operator(text: &str) -> Result<Registry, LoadError> {
        Registry::from_sources(BASE, Some((Path::new("/cfg/models.toml"), text)))
    }

    #[test]
    fn lookup_finds_an_entry_by_served_id() {
        assert_eq!(
            base().lookup("qwen4-35b-a3b-ud-q4_k_xl").unwrap().id,
            "qwen4"
        );
        assert!(base().lookup("qwen4").is_none());
    }

    #[test]
    fn get_finds_an_entry_by_id() {
        assert_eq!(base().get("small").unwrap().family, "qwen3.5-9b");
        assert!(base().get("nope").is_none());
    }

    #[test]
    fn an_operator_entry_overrides_only_the_fields_it_sets() {
        let r = with_operator("[[model]]\nid = \"qwen4\"\ncontext_max = 65536\n").unwrap();
        let m = r.get("qwen4").unwrap();
        assert_eq!(m.context_max, 65536);
        assert_eq!(m.quant, "UD-Q4_K_XL");
        assert_eq!(m.reasoning.as_ref().unwrap().default, "high");
    }

    #[test]
    fn an_operator_table_replaces_the_built_in_one_whole() {
        let r =
            with_operator("[[model]]\nid = \"qwen4\"\n[model.samplers]\ntop_p = 0.9\n").unwrap();
        let s = r.get("qwen4").unwrap().samplers.as_ref().unwrap();
        assert_eq!(s.top_p, Some(0.9));
        assert_eq!(s.temperature, None);
    }

    #[test]
    fn an_operator_entry_with_a_new_id_adds_a_model() {
        let r = with_operator(
            "[[model]]\nid = \"mine\"\nfamily = \"x\"\nquant = \"Q8_0\"\nserved_as = [\"mine-q8\"]\ncontext_max = 8192\n",
        )
        .unwrap();
        assert_eq!(r.lookup("mine-q8").unwrap().id, "mine");
        assert_eq!(r.entries().len(), 3);
    }

    #[test]
    fn a_new_operator_entry_must_set_the_required_fields() {
        let err = with_operator("[[model]]\nid = \"mine\"\nfamily = \"x\"\n").unwrap_err();
        let text = err.to_string();
        assert!(
            text.contains("/cfg/models.toml") && text.contains("`mine`"),
            "{text}"
        );
        assert!(text.contains("quant"), "{text}");
    }

    #[test]
    fn a_malformed_operator_file_names_the_file_and_line() {
        let err = with_operator("[[model]]\nid = \"qwen4\"\ncontext_max = \"big\"\n").unwrap_err();
        let text = err.to_string();
        assert!(text.starts_with("/cfg/models.toml"), "{text}");
        assert!(text.contains("line 3"), "{text}");
    }

    #[test]
    fn a_served_id_claimed_twice_is_an_error() {
        let err = with_operator(
            "[[model]]\nid = \"small\"\nserved_as = [\"qwen4-35b-a3b-ud-q4_k_xl\"]\n",
        )
        .unwrap_err();
        assert!(matches!(err, LoadError::DuplicateServed { .. }), "{err}");
    }

    #[test]
    fn an_operator_override_that_breaks_the_scale_is_an_error() {
        let err = with_operator(
            "[[model]]\nid = \"qwen4\"\n[model.reasoning]\nvalues = [\"high\"]\ndefault = \"high\"\nmap = { high = \"high\" }\n",
        )
        .unwrap_err();
        assert!(matches!(err, LoadError::Invalid { .. }), "{err}");
    }

    #[test]
    fn a_missing_operator_file_gives_the_built_in_catalog() {
        let r = Registry::load(Some(Path::new("/definitely/not/here/models.toml"))).unwrap();
        assert_eq!(r, Registry::builtin());
    }

    #[test]
    fn resolve_maps_through_the_matching_entry() {
        let r = base()
            .resolve_effort("qwen4-35b-a3b-ud-q4_k_xl", None, Some("medium"))
            .unwrap();
        assert_eq!(r.entry.as_deref(), Some("qwen4"));
        assert_eq!(r.effort.as_deref(), Some("high"));
    }

    #[test]
    fn resolve_sends_the_value_verbatim_without_an_entry() {
        let r = base()
            .resolve_effort("unknown-model", None, Some("medium"))
            .unwrap();
        assert_eq!(
            r,
            Resolution {
                entry: None,
                effort: Some("medium".into())
            }
        );
    }

    #[test]
    fn resolve_sends_nothing_when_nothing_is_requested() {
        let r = base()
            .resolve_effort("qwen4-35b-a3b-ud-q4_k_xl", None, None)
            .unwrap();
        assert_eq!(
            r,
            Resolution {
                entry: Some("qwen4".into()),
                effort: None
            }
        );
    }

    #[test]
    fn an_explicit_entry_wins_over_the_model_id() {
        let r = base()
            .resolve_effort("Qwen3.5-9B-Q4_K_M", Some("qwen4"), Some("max"))
            .unwrap();
        assert_eq!(r.entry.as_deref(), Some("qwen4"));
        assert_eq!(r.effort.as_deref(), Some("xhigh"));
    }

    #[test]
    fn an_unknown_explicit_entry_is_an_error() {
        let err = base().resolve_effort("x", Some("nope"), None).unwrap_err();
        assert_eq!(err, ResolveError::UnknownEntry { id: "nope".into() });
    }

    #[test]
    fn an_effort_the_entry_refuses_is_an_error() {
        let err = base()
            .resolve_effort("Qwen3.5-9B-Q4_K_M", None, Some("low"))
            .unwrap_err();
        assert!(matches!(
            err,
            ResolveError::Effort(EffortError::NotSupported { .. })
        ));
    }

    #[test]
    fn an_operator_serve_table_replaces_the_built_in_one_whole() {
        let base =
            format!("{BASE}\n[model.serve.llamacpp]\nimage = \"old\"\nflags = [\"-fa\", \"on\"]\n");
        // BASE's last model is `small`; the table above belongs to it.
        let r = Registry::from_sources(
            &base,
            Some((
                Path::new("/cfg/models.toml"),
                "[[model]]\nid = \"small\"\n[model.serve.strata]\nimage = \"s\"\n",
            )),
        )
        .unwrap();
        let serve = r.get("small").unwrap().serve.as_ref().unwrap();
        assert!(serve.llamacpp.is_none());
        assert_eq!(serve.strata.as_ref().unwrap().image, "s");
    }

    #[test]
    fn the_operator_file_follows_xdg_then_home() {
        use std::ffi::OsString;
        let p = |x: Option<&str>, h: Option<&str>| {
            operator_file_from(x.map(OsString::from), h.map(OsString::from))
        };
        assert_eq!(
            p(Some("/x"), Some("/home/u")),
            Some(PathBuf::from("/x/aivyx/models.toml"))
        );
        assert_eq!(
            p(Some("rel"), Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/aivyx/models.toml"))
        );
        assert_eq!(
            p(None, Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/aivyx/models.toml"))
        );
        assert_eq!(p(None, None), None);
    }
}
