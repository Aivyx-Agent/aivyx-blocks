use std::path::{Path, PathBuf};
use std::process::ExitCode;

use aivyx_models::{Registry, operator_file};
use aivyx_stack::StackError;
use aivyx_stack::config::{self, Engine, PathSpec, Runtime};
use aivyx_stack::files::{FileState, locate, survey};
use aivyx_stack::generate::{build_outputs, generate};
use aivyx_stack::resolve::resolve;
use aivyx_stack::verify::{VerifyCache, cache_file_from, verify};
use clap::{Parser, Subcommand};

/// Writes the local Aivyx compose stack from the model registry, and
/// checks and downloads model files.
#[derive(Parser)]
#[command(name = "aivyx-stack", version)]
struct Cli {
    /// The stack file.
    #[arg(long, global = true, default_value = "stack.toml")]
    stack: PathBuf,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Validate the stack file, the registry entry and the model files.
    Check,
    /// Write compose.yml, coder/config.toml and any missing secret files.
    Generate {
        /// Replace a compose.yml or coder config not written by aivyx-stack.
        #[arg(long)]
        force: bool,
        /// Print the compose file instead of writing anything.
        #[arg(long)]
        stdout: bool,
    },
    /// Check the model files' sizes and sha256s.
    Models {
        /// Download missing files from their registry source.
        #[arg(long)]
        download: bool,
        /// Hash every file again, ignoring the verify cache.
        #[arg(long)]
        full: bool,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            for line in e.to_string().lines() {
                eprintln!("aivyx-stack: {line}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), StackError> {
    let (cfg, base) = config::load(&cli.stack)?;
    let registry = Registry::load(operator_file().as_deref())?;
    let r = resolve(&cfg, &registry, &cli.stack)?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let home = home.as_deref();
    let name = cli
        .stack
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("stack.toml")
        .to_string();
    let models_fs = cfg.models_dir.fs(&base, home);
    match cli.command {
        Cmd::Check => {
            let located = locate(&models_fs, r.entry)?;
            println!("model:   {} (served as `{}`)", r.entry.id, r.served_id);
            println!("engine:  {} ({})", cfg.engine.name(), image(&r));
            println!("context: {} of {}", cfg.context, r.entry.context_max);
            println!("files:   {}", located.dir.display());
            let show = |label: &str, req: Option<&String>, got: &Option<String>| {
                if let (Some(req), Some(got)) = (req, got) {
                    println!("{label} effort: {req} -> {got}");
                }
            };
            let serve = r.entry.serve.as_ref().expect("resolved");
            let flags = match cfg.engine {
                Engine::LlamaCpp => serve
                    .llamacpp
                    .as_ref()
                    .map(|l| l.flags.join(" "))
                    .filter(|f| !f.is_empty()),
                Engine::Strata => serve
                    .strata
                    .as_ref()
                    .map(|s| {
                        s.env
                            .iter()
                            .map(|(k, v)| format!("{k}={v}"))
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .filter(|f| !f.is_empty()),
            };
            println!("flags:   {}", flags.unwrap_or_else(|| "(none)".into()));
            show(
                "server",
                cfg.server_reasoning_effort.as_ref(),
                &r.server_effort,
            );
            show("pa", cfg.pa.reasoning_effort.as_ref(), &r.pa_effort);
            show(
                "coder",
                cfg.coder.as_ref().and_then(|c| c.reasoning_effort.as_ref()),
                &r.coder_effort,
            );
            Ok(())
        }
        Cmd::Generate { stdout: true, .. } => {
            print!("{}", build_outputs(&r, &base, home, &name)?.compose);
            stdout_secret_notes(r.config, &base, home);
            Ok(())
        }
        Cmd::Generate {
            force,
            stdout: false,
        } => {
            let runtime = r.config.runtime;
            let exists = move |v: &str| volume_exists(runtime, v);
            for line in generate(&r, &base, home, &name, force, &exists)? {
                if line.starts_with("warning: ") {
                    eprintln!("aivyx-stack: {line}");
                } else {
                    println!("{line}");
                }
            }
            Ok(())
        }
        Cmd::Models { download, full } => models(&r, &models_fs, download, full),
    }
}

fn image(r: &aivyx_stack::resolve::Resolved) -> String {
    let serve = r.entry.serve.as_ref().expect("resolved");
    match r.config.engine {
        Engine::LlamaCpp => serve.llamacpp.as_ref().map(|l| l.image.clone()),
        Engine::Strata => serve.strata.as_ref().map(|s| s.image.clone()),
    }
    .unwrap_or_default()
}

fn models(
    r: &aivyx_stack::resolve::Resolved,
    models_fs: &Path,
    download: bool,
    full: bool,
) -> Result<(), StackError> {
    let cache_path = cache_file_from(std::env::var_os("XDG_CACHE_HOME"), std::env::var_os("HOME"));
    let mut cache = cache_path
        .as_deref()
        .map(VerifyCache::load)
        .unwrap_or_default();
    let mut failed = false;
    let mut others = false;
    let mut failed_download = false;
    if download {
        let reports = survey(models_fs, r.entry);
        for (path, res) in aivyx_stack::download::download_missing(&reports, &mut cache) {
            match res {
                Ok(()) => println!("downloaded {}", path.display()),
                Err(e) => {
                    eprintln!("aivyx-stack: {e}");
                    failed = true;
                    failed_download = true;
                }
            }
        }
    }
    let reports = survey(models_fs, r.entry);
    for ((path, res), report) in verify(&reports, &mut cache, full).into_iter().zip(&reports) {
        match res {
            Ok(()) => println!("ok       {}", path.display()),
            Err(e) => {
                eprintln!("aivyx-stack: {e}");
                failed = true;
                others |= report.state != FileState::Missing;
            }
        }
    }
    if let Some(p) = &cache_path
        && let Err(e) = cache.save(p)
    {
        eprintln!("aivyx-stack: warning: could not save the verify cache: {e}");
    }
    let missing = reports
        .iter()
        .filter(|r| r.state == FileState::Missing)
        .count();
    if failed || missing > 0 {
        return Err(if missing > 0 && !download && !others && !failed_download {
            StackError::MissingFiles {
                list: vec![format!("  {missing} file(s) missing")],
            }
        } else {
            StackError::Verify {
                summary: "some files are missing or failed verification (see the messages above)"
                    .into(),
            }
        });
    }
    Ok(())
}

/// `--stdout` writes no secret files: name the ones still missing, and say
/// that relative paths resolve wherever compose runs.
fn stdout_secret_notes(c: &config::StackConfig, base: &Path, home: Option<&Path>) {
    let mut files: Vec<PathSpec> = vec![c.pa.passphrase_file.clone()];
    if let Some(st) = c.strata.as_ref().filter(|_| c.engine == Engine::Strata) {
        files.push(st.key_file());
    }
    let missing: Vec<&PathSpec> = files
        .iter()
        .filter(|f| !f.fs(base, home).exists())
        .collect();
    if !missing.is_empty() {
        let names: Vec<&str> = missing.iter().map(|f| f.0.as_str()).collect();
        eprintln!(
            "aivyx-stack: --stdout writes no secret files; create these yourself: {}",
            names.join(", ")
        );
    }
    if files.iter().any(|f| !f.0.starts_with('/')) {
        eprintln!(
            "aivyx-stack: a relative secret path resolves against the folder compose runs in, \
             and `~` against the HOME of whoever runs it; use absolute paths when another \
             tool (such as TrueNAS) runs this file"
        );
    }
}

/// Whether the container engine has this named volume. No engine on PATH,
/// or any error, counts as no.
fn volume_exists(runtime: Runtime, volume: &str) -> bool {
    let program = match runtime {
        Runtime::Podman => "podman",
        Runtime::Docker => "docker",
    };
    std::process::Command::new(program)
        .args(["volume", "inspect", volume])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
