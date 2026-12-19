//! The generated compose file for each catalog model on each engine it
//! has a serving table for, with both GPU styles and both runtimes. Set
//! UPDATE_GOLDEN=1 to rewrite the files, then review the diff by hand.

use std::path::{Path, PathBuf};

use aivyx_models::Registry;
use aivyx_stack::compose::render_compose;
use aivyx_stack::config::parse_str;
use aivyx_stack::files::Located;
use aivyx_stack::resolve::resolve;

struct Case {
    name: &'static str,
    stack: &'static str,
    located: Located,
}

fn cases() -> Vec<Case> {
    let pa = "[pa]\nbuild = \"../aivyx-pa\"\npassphrase_file = \"./secrets/passphrase\"\n";
    let coder = "[coder]\nbuild = \"../aivyx-coder\"\nbase_config = \"./coder-home/.config/aivyx-coder/config.toml\"\n";
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    vec![
        Case {
            name: "qwen35-9b-llamacpp-cdi-podman",
            stack: leak(format!(
                "model = \"qwen3.5-9b-q4_k_m\"\nengine = \"llamacpp\"\ncontext = 32768\nmodels_dir = \"~/models\"\nengine_runtime = \"podman\"\n[gpu]\ncdi = \"nvidia.com/gpu=all\"\n[ports]\nserver = 8090\nstudio = 7843\n{pa}{coder}"
            )),
            located: Located {
                dir: PathBuf::from("/home/u/models"),
                weights: vec!["Qwen3.5-9B-Q4_K_M.gguf".into()],
                mmproj: Some("Qwen3.5-9B-mmproj-F16.gguf".into()),
            },
        },
        Case {
            name: "qwen38-27b-llamacpp-uuid-docker",
            stack: leak(String::from(
                "model = \"qwen3.8-27b-ud-q4_k_xl\"\nengine = \"llamacpp\"\ncontext = 65536\nmodels_dir = \"/mnt/models\"\nengine_runtime = \"docker\"\nserver_reasoning_effort = \"medium\"\n[gpu]\nuuid = \"GPU-00000000-0000-0000-0000-000000000000\"\n[ports]\nbind = \"0.0.0.0\"\nstudio = 7843\n[pa]\nimage = \"ghcr.io/aivyx-agent/aivyx-pa:2.4.0\"\nreasoning_effort = \"medium\"\ndata = \"/mnt/apps/aivyx-pa/home\"\nwork = \"/mnt/apps/aivyx-pa/work\"\nstudio_allowed_origins = [\"http://nas.example:7843\"]\nextra_volumes = [\"/mnt/apps/kvcache:/root/.aivyx-pa/data/aivyx-pa/kvcache\"]\n",
            )),
            located: Located {
                dir: PathBuf::from("/mnt/models"),
                weights: vec!["Qwen3.8-27B-UD-Q4_K_XL.gguf".into()],
                mmproj: None,
            },
        },
        Case {
            name: "qwen4-llamacpp-cdi-podman",
            stack: leak(format!(
                "model = \"qwen4-35b-a3b-ud-q4_k_xl\"\nengine = \"llamacpp\"\ncontext = 65536\nmodels_dir = \"~/models\"\nengine_runtime = \"podman\"\nserver_reasoning_effort = \"high\"\n[gpu]\ncdi = \"nvidia.com/gpu=all\"\n[ports]\nserver = 8090\nstudio = 7843\n{pa}"
            )),
            located: Located {
                dir: PathBuf::from("/home/u/models/qwen4-35b-a3b/UD-Q4_K_XL"),
                weights: vec![
                    "Qwen4-35B-A3B-UD-Q4_K_XL-00001-of-00002.gguf".into(),
                    "Qwen4-35B-A3B-UD-Q4_K_XL-00002-of-00002.gguf".into(),
                ],
                mmproj: None,
            },
        },
        Case {
            name: "qwen4-strata-cdi-podman",
            stack: leak(String::from(
                "model = \"qwen4-35b-a3b-ud-q4_k_xl\"\nengine = \"strata\"\ncontext = 65536\nmodels_dir = \"~/models\"\nengine_runtime = \"podman\"\n[gpu]\ncdi = \"nvidia.com/gpu=all\"\n[ports]\nserver = 8095\nstudio = 7843\n[strata]\ndata = \"~/models/strata-qwen4\"\n[pa]\nbuild = \"../aivyx-pa\"\nreasoning_effort = \"high\"\npassphrase_file = \"./secrets/passphrase\"\n[coder]\nbuild = \"../aivyx-coder\"\nreasoning_effort = \"high\"\n",
            )),
            located: Located {
                dir: PathBuf::from("/home/u/models/qwen4-35b-a3b/UD-Q4_K_XL"),
                weights: vec![
                    "Qwen4-35B-A3B-UD-Q4_K_XL-00001-of-00002.gguf".into(),
                    "Qwen4-35B-A3B-UD-Q4_K_XL-00002-of-00002.gguf".into(),
                ],
                mmproj: None,
            },
        },
    ]
}

#[test]
fn generated_compose_files_match_the_golden_files() {
    let reg = Registry::builtin();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    for case in cases() {
        let path = Path::new("/s/stack.toml");
        let c = parse_str(case.stack, path).unwrap();
        let r = resolve(&c, &reg, path).unwrap();
        let models_fs = if c.models_dir.0.starts_with('~') {
            PathBuf::from("/home/u/models")
        } else {
            PathBuf::from(&c.models_dir.0)
        };
        let out = render_compose(
            &r,
            &c.models_dir.compose(),
            &models_fs,
            &case.located,
            "stack.toml",
        );
        let golden = dir.join(format!("{}.yml", case.name));
        if update {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&golden, &out).unwrap();
            continue;
        }
        let want = std::fs::read_to_string(&golden)
            .unwrap_or_else(|_| panic!("{} missing; run with UPDATE_GOLDEN=1", golden.display()));
        assert_eq!(out, want, "{} differs", case.name);
    }
}
