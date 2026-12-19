use std::path::Path;

use aivyx_models::{ModelEntry, Registry};

use crate::StackError;
use crate::config::{Engine, StackConfig};

/// A stack checked against the registry.
#[derive(Debug)]
pub struct Resolved<'r> {
    pub config: &'r StackConfig,
    pub entry: &'r ModelEntry,
    /// The model ID clients send and the server answers to.
    pub served_id: String,
    pub server_effort: Option<String>,
    pub pa_effort: Option<String>,
    pub coder_effort: Option<String>,
}

pub fn resolve<'r>(
    config: &'r StackConfig,
    registry: &'r Registry,
    stack_path: &Path,
) -> Result<Resolved<'r>, StackError> {
    let invalid = |field: &str, message: String| StackError::Invalid {
        path: stack_path.to_path_buf(),
        field: field.into(),
        message,
    };
    let entry = registry.get(&config.model).ok_or_else(|| {
        let ids: Vec<&str> = registry.entries().iter().map(|e| e.id.as_str()).collect();
        invalid(
            "model",
            format!(
                "`{}` is not in the registry ({})",
                config.model,
                ids.join(", ")
            ),
        )
    })?;
    let serve = entry.serve.as_ref();
    let served_id = match config.engine {
        Engine::LlamaCpp => serve.and_then(|s| s.llamacpp.as_ref()).map(|l| {
            l.alias
                .clone()
                .unwrap_or_else(|| entry.served_as[0].clone())
        }),
        Engine::Strata => serve
            .and_then(|s| s.strata.as_ref())
            .map(|_| entry.served_as[0].clone()),
    }
    .ok_or_else(|| {
        invalid(
            "engine",
            format!(
                "`{}` has no serving table for `{}`",
                entry.id,
                config.engine.name()
            ),
        )
    })?;
    if config.context > entry.context_max {
        return Err(invalid(
            "context",
            format!(
                "{} is above `{}`'s maximum of {}",
                config.context, entry.id, entry.context_max
            ),
        ));
    }
    if config.engine == Engine::Strata && config.server_reasoning_effort.is_some() {
        return Err(invalid(
            "server_reasoning_effort",
            "not used by Strata; remove it".into(),
        ));
    }
    let effort = |field: &str, requested: &Option<String>| -> Result<Option<String>, StackError> {
        requested
            .as_deref()
            .map(|r| {
                entry
                    .reasoning_value(r)
                    .map_err(|e| invalid(field, e.to_string()))
            })
            .transpose()
    };
    Ok(Resolved {
        config,
        entry,
        served_id,
        server_effort: effort("server_reasoning_effort", &config.server_reasoning_effort)?,
        pa_effort: effort("pa.reasoning_effort", &config.pa.reasoning_effort)?,
        coder_effort: effort(
            "coder.reasoning_effort",
            &config
                .coder
                .as_ref()
                .and_then(|c| c.reasoning_effort.clone()),
        )?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse_str;
    use aivyx_models::Registry;
    use std::path::Path;

    fn stack(model: &str, engine: &str, extra: &str) -> StackConfig {
        let strata = if engine == "strata" {
            "[strata]\ndata = \"/d\"\n"
        } else {
            ""
        };
        parse_str(
            &format!(
                "model = \"{model}\"\nengine = \"{engine}\"\ncontext = 65536\nmodels_dir = \"/m\"\nengine_runtime = \"podman\"\n{extra}\n[gpu]\ncdi = \"nvidia.com/gpu=all\"\n{strata}[pa]\nimage = \"p\"\nreasoning_effort = \"medium\"\n"
            ),
            Path::new("/s/stack.toml"),
        )
        .unwrap()
    }

    #[test]
    fn qwen4_on_strata_resolves_medium_to_high() {
        let reg = Registry::builtin();
        let c = stack("qwen4-35b-a3b-ud-q4_k_xl", "strata", "");
        let r = resolve(&c, &reg, Path::new("/s/stack.toml")).unwrap();
        assert_eq!(r.served_id, "qwen4-35b-a3b-ud-q4_k_xl");
        assert_eq!(r.pa_effort.as_deref(), Some("high"));
        assert_eq!(r.server_effort, None);
    }

    #[test]
    fn the_served_id_is_the_llamacpp_alias() {
        let reg = Registry::builtin();
        let c = stack(
            "qwen3.8-27b-ud-q4_k_xl",
            "llamacpp",
            "server_reasoning_effort = \"medium\"",
        );
        let r = resolve(&c, &reg, Path::new("/s/stack.toml")).unwrap();
        assert_eq!(r.served_id, "Qwen3.8-27B-UD-Q4_K_XL");
        assert_eq!(r.server_effort.as_deref(), Some("medium"));
    }

    #[test]
    fn an_unknown_model_is_an_error_naming_the_field() {
        let reg = Registry::builtin();
        let err = resolve(
            &stack("nope", "llamacpp", ""),
            &reg,
            Path::new("/s/stack.toml"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("`model`") && err.contains("nope"), "{err}");
    }

    #[test]
    fn an_engine_without_a_serving_table_is_an_error() {
        let reg = Registry::builtin();
        let err = resolve(
            &stack("qwen3.8-27b-ud-q4_k_xl", "strata", ""),
            &reg,
            Path::new("/s/stack.toml"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("`engine`") && err.contains("strata"), "{err}");
    }

    #[test]
    fn a_context_above_the_maximum_is_an_error() {
        let reg = Registry::builtin();
        let mut c = stack("qwen3.5-9b-q4_k_m", "llamacpp", "");
        c.pa.reasoning_effort = None;
        c.context = 300_000;
        let err = resolve(&c, &reg, Path::new("/s/stack.toml"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("`context`") && err.contains("262144"), "{err}");
    }

    #[test]
    fn an_effort_the_model_refuses_is_an_error() {
        let reg = Registry::builtin();
        let mut c = stack("qwen4-35b-a3b-ud-q4_k_xl", "llamacpp", "");
        c.pa.reasoning_effort = Some("extreme".into());
        let err = resolve(&c, &reg, Path::new("/s/stack.toml"))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("`pa.reasoning_effort`") && err.contains("extreme"),
            "{err}"
        );
    }

    #[test]
    fn an_effort_on_a_model_without_reasoning_is_an_error() {
        // In a stack the operator chose the model, so this is a mistake to fix,
        // not a note (pa and coder note it at run time instead).
        let reg = Registry::builtin();
        let err = resolve(
            &stack("qwen3.5-9b-q4_k_m", "llamacpp", ""),
            &reg,
            Path::new("/s/stack.toml"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("`pa.reasoning_effort`"), "{err}");
    }

    #[test]
    fn a_server_effort_with_strata_is_an_error() {
        let reg = Registry::builtin();
        let c = stack(
            "qwen4-35b-a3b-ud-q4_k_xl",
            "strata",
            "server_reasoning_effort = \"medium\"",
        );
        let err = resolve(&c, &reg, Path::new("/s/stack.toml"))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("`server_reasoning_effort`") && err.contains("not used by Strata"),
            "{err}"
        );
    }
}
