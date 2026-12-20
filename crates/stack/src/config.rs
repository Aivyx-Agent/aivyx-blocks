use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::StackError;

/// A path as written in `stack.toml`: `~/…` (home), `./…` or `../…`
/// (relative to the stack file), `/…` (absolute), or a bare name (a named
/// compose volume, where a volume is allowed).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct PathSpec(pub String);

impl PathSpec {
    /// The form written into compose, ready to be interpolated: compose
    /// expands `${HOME}`, not `~`, and every other `$` is escaped to `$$`.
    pub fn compose(&self) -> String {
        match self.0.strip_prefix('~') {
            Some(rest) => format!("${{HOME}}{}", rest.replace('$', "$$")),
            None => self.0.replace('$', "$$"),
        }
    }

    /// The form the tool reads and writes on this machine.
    pub fn fs(&self, base: &Path, home: Option<&Path>) -> PathBuf {
        if let (Some(rest), Some(home)) = (self.0.strip_prefix("~/"), home) {
            return home.join(rest);
        }
        let p = Path::new(&self.0);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            base.join(p)
        }
    }

    pub fn is_named_volume(&self) -> bool {
        !self.0.starts_with(['.', '/', '~'])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    #[serde(rename = "llamacpp")]
    LlamaCpp,
    Strata,
}

impl Engine {
    /// The compose service name.
    pub fn service(self) -> &'static str {
        match self {
            Engine::LlamaCpp => "llama",
            Engine::Strata => "strata",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Engine::LlamaCpp => "llamacpp",
            Engine::Strata => "strata",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    Podman,
    Docker,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gpu {
    /// A CDI device name (`devices:`), e.g. `nvidia.com/gpu=all`.
    Cdi(String),
    /// A GPU UUID (`deploy.resources` reservation + `NVIDIA_VISIBLE_DEVICES`).
    Uuid(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ports {
    /// Host address the Studio port is published on: an IPv4 or IPv6
    /// address, or `all` (every address, both families); default
    /// 127.0.0.1. The model server's port, when set, is always 127.0.0.1.
    #[serde(default = "default_bind")]
    pub bind: String,
    /// The model server's host port; none means not published.
    pub server: Option<u16>,
    /// The Studio's host port; default 7843, 0 means not published.
    #[serde(default = "default_studio", deserialize_with = "studio_port")]
    pub studio: Option<u16>,
}

fn default_bind() -> String {
    "127.0.0.1".into()
}

fn default_studio() -> Option<u16> {
    Some(7843)
}

/// `studio = 0` in `stack.toml` means the Studio is not published.
fn studio_port<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u16>, D::Error> {
    u16::deserialize(d).map(|port| (port != 0).then_some(port))
}

impl Default for Ports {
    fn default() -> Self {
        Ports {
            bind: default_bind(),
            server: None,
            studio: default_studio(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrataSettings {
    /// Strata's state folder (`/data`).
    pub data: PathSpec,
    /// The API key file; default `./secrets/strata_api_key`, which
    /// `generate` creates when missing.
    pub key_file: Option<PathSpec>,
}

impl StrataSettings {
    pub fn key_file(&self) -> PathSpec {
        self.key_file
            .clone()
            .unwrap_or_else(|| PathSpec("./secrets/strata_api_key".into()))
    }
}

/// Where a service's image comes from: a local build or a published tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSource {
    Build(PathSpec),
    Image(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaSettings {
    pub image: ImageSource,
    pub reasoning_effort: Option<String>,
    /// A named volume or a path, mounted at /root/.aivyx-pa.
    pub data: PathSpec,
    /// Mounted at /work.
    pub work: PathSpec,
    pub passphrase_file: PathSpec,
    pub studio_allowed_origins: Vec<String>,
    /// Extra `src:dst[:opts]` mounts, written as given.
    pub extra_volumes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoderSettings {
    pub image: ImageSource,
    pub reasoning_effort: Option<String>,
    pub workspace: PathSpec,
    pub home: PathSpec,
    /// A coder config whose other sections are kept; `[backend]` is managed.
    pub base_config: Option<PathSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackConfig {
    pub project: String,
    pub model: String,
    pub engine: Engine,
    pub context: u32,
    pub parallel: u32,
    pub models_dir: PathSpec,
    pub runtime: Runtime,
    pub gpu: Gpu,
    pub ports: Ports,
    pub strata: Option<StrataSettings>,
    /// The server-side default effort (llama.cpp `--chat-template-kwargs`);
    /// none leaves the template's own default.
    pub server_reasoning_effort: Option<String>,
    pub pa: PaSettings,
    pub coder: Option<CoderSettings>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGpu {
    cdi: Option<String>,
    uuid: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPa {
    build: Option<PathSpec>,
    image: Option<String>,
    reasoning_effort: Option<String>,
    data: Option<PathSpec>,
    work: Option<PathSpec>,
    passphrase_file: Option<PathSpec>,
    #[serde(default)]
    studio_allowed_origins: Vec<String>,
    #[serde(default)]
    extra_volumes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCoder {
    build: Option<PathSpec>,
    image: Option<String>,
    reasoning_effort: Option<String>,
    workspace: Option<PathSpec>,
    home: Option<PathSpec>,
    base_config: Option<PathSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    project: Option<String>,
    model: String,
    engine: Engine,
    context: u32,
    parallel: Option<u32>,
    models_dir: PathSpec,
    engine_runtime: Runtime,
    server_reasoning_effort: Option<String>,
    gpu: RawGpu,
    #[serde(default)]
    ports: Option<Ports>,
    strata: Option<StrataSettings>,
    pa: RawPa,
    coder: Option<RawCoder>,
}

/// Read and parse `stack.toml`; also returns the folder relative paths
/// resolve against.
pub fn load(path: &Path) -> Result<(StackConfig, PathBuf), StackError> {
    let text = std::fs::read_to_string(path).map_err(|source| StackError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
    Ok((parse_str(&text, path)?, base))
}

pub fn parse_str(text: &str, path: &Path) -> Result<StackConfig, StackError> {
    let invalid = |field: &str, message: &str| StackError::Invalid {
        path: path.to_path_buf(),
        field: field.into(),
        message: message.into(),
    };
    let raw: Raw = toml::from_str(text).map_err(|e| StackError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let one_of = |field: &str, build: Option<PathSpec>, image: Option<String>| match (build, image)
    {
        (Some(b), None) => Ok(ImageSource::Build(b)),
        (None, Some(i)) => Ok(ImageSource::Image(i)),
        _ => Err(invalid(field, "set exactly one of `build` and `image`")),
    };
    let gpu = match (raw.gpu.cdi, raw.gpu.uuid) {
        (Some(c), None) => Gpu::Cdi(c),
        (None, Some(u)) => Gpu::Uuid(u),
        _ => return Err(invalid("gpu", "set exactly one of `cdi` and `uuid`")),
    };
    if let Some(p) = &raw.ports {
        let ok = p.bind == "all" || p.bind.parse::<std::net::IpAddr>().is_ok();
        if !ok {
            return Err(invalid(
                "ports.bind",
                "must be an IP address (127.0.0.1, 0.0.0.0, ::1, ::) or `all`",
            ));
        }
    }
    if let Some(k) = raw.strata.as_ref().and_then(|s| s.key_file.as_ref())
        && k.is_named_volume()
    {
        return Err(invalid(
            "strata.key_file",
            "must be a path (`./…`, `/…` or `~/…`)",
        ));
    }
    if raw.engine == Engine::Strata && raw.strata.is_none() {
        return Err(invalid(
            "strata.data",
            "a strata stack needs Strata's state folder",
        ));
    }
    let pa = PaSettings {
        image: one_of("pa", raw.pa.build, raw.pa.image)?,
        reasoning_effort: raw.pa.reasoning_effort,
        data: raw
            .pa
            .data
            .unwrap_or_else(|| PathSpec("aivyx-pa-data".into())),
        work: raw
            .pa
            .work
            .unwrap_or_else(|| PathSpec("./workspace".into())),
        passphrase_file: raw
            .pa
            .passphrase_file
            .unwrap_or_else(|| PathSpec("./secrets/aivyx_pa_passphrase".into())),
        studio_allowed_origins: raw.pa.studio_allowed_origins,
        extra_volumes: raw.pa.extra_volumes,
    };
    let coder = match raw.coder {
        None => None,
        Some(c) => Some(CoderSettings {
            image: one_of("coder", c.build, c.image)?,
            reasoning_effort: c.reasoning_effort,
            workspace: c
                .workspace
                .unwrap_or_else(|| PathSpec("./workspace".into())),
            home: c.home.unwrap_or_else(|| PathSpec("./coder-home".into())),
            base_config: c.base_config,
        }),
    };
    Ok(StackConfig {
        project: raw.project.unwrap_or_else(|| "aivyx".into()),
        model: raw.model,
        engine: raw.engine,
        context: raw.context,
        parallel: raw.parallel.unwrap_or(1),
        models_dir: raw.models_dir,
        runtime: raw.engine_runtime,
        gpu,
        ports: raw.ports.unwrap_or_default(),
        strata: raw.strata,
        server_reasoning_effort: raw.server_reasoning_effort,
        pa,
        coder,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"
project = "aivyx"
model = "qwen4-35b-a3b-ud-q4_k_xl"
engine = "strata"
context = 65536
models_dir = "~/models"
engine_runtime = "podman"
server_reasoning_effort = "high"

[gpu]
cdi = "nvidia.com/gpu=all"

[ports]
server = 8095
studio = 7843

[strata]
data = "~/models/strata-qwen4"

[pa]
build = "../aivyx-pa"
reasoning_effort = "high"
data = "aivyx-pa-data"
work = "./workspace"
passphrase_file = "./secrets/passphrase"

[coder]
build = "../aivyx-coder"
reasoning_effort = "high"
workspace = "./workspace"
home = "./coder-home"
base_config = "./coder-home/.config/aivyx-coder/config.toml"
"#;

    fn parse(text: &str) -> Result<StackConfig, StackError> {
        parse_str(text, Path::new("/s/stack.toml"))
    }

    #[test]
    fn a_full_stack_file_parses() {
        let c = parse(FULL).unwrap();
        assert_eq!(c.engine, Engine::Strata);
        assert_eq!(c.runtime, Runtime::Podman);
        assert_eq!(c.gpu, Gpu::Cdi("nvidia.com/gpu=all".into()));
        assert_eq!(c.ports.server, Some(8095));
        assert_eq!(c.ports.bind, "127.0.0.1");
        assert_eq!(c.parallel, 1);
        assert_eq!(c.pa.passphrase_file.compose(), "./secrets/passphrase");
        assert!(c.coder.is_some());
    }

    #[test]
    fn defaults_fill_project_parallel_bind_and_passphrase() {
        let c = parse(
            "model = \"m\"\nengine = \"llamacpp\"\ncontext = 8192\nmodels_dir = \"/m\"\nengine_runtime = \"docker\"\n[gpu]\nuuid = \"GPU-1\"\n[pa]\nimage = \"ghcr.io/aivyx-agent/aivyx-pa:2.4.0\"\n",
        )
        .unwrap();
        assert_eq!(c.project, "aivyx");
        assert_eq!(c.parallel, 1);
        assert_eq!(c.gpu, Gpu::Uuid("GPU-1".into()));
        assert_eq!(
            c.pa.passphrase_file.compose(),
            "./secrets/aivyx_pa_passphrase"
        );
        assert_eq!(c.pa.data.compose(), "aivyx-pa-data");
        assert!(c.coder.is_none());
    }

    #[test]
    fn a_strata_stack_needs_a_data_folder() {
        let text = FULL.replace("[strata]\ndata = \"~/models/strata-qwen4\"\n", "");
        let err = parse(&text).unwrap_err().to_string();
        assert!(err.contains("`strata.data`"), "{err}");
    }

    #[test]
    fn pa_needs_exactly_one_of_build_and_image() {
        let both = FULL.replace(
            "build = \"../aivyx-pa\"",
            "build = \"../aivyx-pa\"\nimage = \"x\"",
        );
        let err = parse(&both).unwrap_err().to_string();
        assert!(err.contains("`pa`"), "{err}");
        let neither = FULL.replace("build = \"../aivyx-pa\"\n", "");
        assert!(parse(&neither).is_err());
    }

    #[test]
    fn the_gpu_needs_exactly_one_of_cdi_and_uuid() {
        let both = FULL.replace("cdi = \"nvidia.com/gpu=all\"", "cdi = \"a\"\nuuid = \"b\"");
        let err = parse(&both).unwrap_err().to_string();
        assert!(err.contains("`gpu`"), "{err}");
    }

    #[test]
    fn an_unknown_key_is_refused_with_the_file_and_line() {
        let err = parse(&format!("{FULL}\nmodle = \"x\"\n"))
            .unwrap_err()
            .to_string();
        assert!(err.starts_with("/s/stack.toml"), "{err}");
        assert!(err.contains("modle"), "{err}");
    }

    #[test]
    fn a_ports_section_without_studio_still_publishes_the_studio() {
        let text = FULL.replace(
            "[ports]\nserver = 8095\nstudio = 7843\n",
            "[ports]\nserver = 8095\n",
        );
        let c = parse(&text).unwrap();
        assert_eq!(c.ports.server, Some(8095));
        assert_eq!(c.ports.studio, Some(7843));
    }

    #[test]
    fn studio_zero_means_not_published() {
        let text = FULL.replace("studio = 7843", "studio = 0");
        let c = parse(&text).unwrap();
        assert_eq!(c.ports.studio, None);
    }

    #[test]
    fn a_studio_port_can_be_set() {
        let text = FULL.replace("studio = 7843", "studio = 8000");
        let c = parse(&text).unwrap();
        assert_eq!(c.ports.studio, Some(8000));
    }

    #[test]
    fn paths_keep_home_for_compose_and_expand_for_the_filesystem() {
        let p = PathSpec("~/models".into());
        assert_eq!(p.compose(), "${HOME}/models");
        assert_eq!(
            p.fs(Path::new("/s"), Some(Path::new("/home/u"))),
            PathBuf::from("/home/u/models")
        );
        let r = PathSpec("./workspace".into());
        assert_eq!(r.compose(), "./workspace");
        assert_eq!(r.fs(Path::new("/s"), None), PathBuf::from("/s/./workspace"));
        assert_eq!(PathSpec("~/a$b".into()).compose(), "${HOME}/a$$b");
        assert_eq!(PathSpec("./a$b".into()).compose(), "./a$$b");
        assert!(PathSpec("aivyx-pa-data".into()).is_named_volume());
        assert!(!PathSpec("./x".into()).is_named_volume());
    }

    #[test]
    fn bind_takes_an_ip_address_or_all() {
        for ok in ["127.0.0.1", "0.0.0.0", "::1", "::", "all"] {
            let text = FULL.replace("[ports]", &format!("[ports]\nbind = \"{ok}\""));
            assert_eq!(parse(&text).unwrap().ports.bind, ok);
        }
        for bad in ["localhost", "[::1]", "", "0.0.0.0:80"] {
            let text = FULL.replace("[ports]", &format!("[ports]\nbind = \"{bad}\""));
            let err = parse(&text).unwrap_err().to_string();
            assert!(err.contains("ports.bind"), "{bad}: {err}");
        }
    }

    #[test]
    fn the_strata_key_file_defaults_to_the_secrets_folder_and_must_be_a_path() {
        let c = parse(FULL).unwrap();
        assert_eq!(
            c.strata.as_ref().unwrap().key_file(),
            PathSpec("./secrets/strata_api_key".into())
        );
        let text = FULL.replace(
            "data = \"~/models/strata-qwen4\"",
            "data = \"~/models/strata-qwen4\"\nkey_file = \"/mnt/apps/secrets/strata\"",
        );
        assert_eq!(
            parse(&text).unwrap().strata.unwrap().key_file(),
            PathSpec("/mnt/apps/secrets/strata".into())
        );
        let text = FULL.replace(
            "data = \"~/models/strata-qwen4\"",
            "data = \"~/models/strata-qwen4\"\nkey_file = \"strata_key\"",
        );
        let err = parse(&text).unwrap_err().to_string();
        assert!(err.contains("strata.key_file"), "{err}");
    }
}
