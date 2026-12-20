use std::io::Write;
use std::path::{Path, PathBuf};

use crate::StackError;
use crate::compose::{CODER_CONFIG_PATH, HEADER_PREFIX, render_coder_config, render_compose};
use crate::config::{Engine, PathSpec};
use crate::files::locate;
use crate::resolve::Resolved;
use crate::secrets::ensure_secret;

/// Create the generated `coder/` folder (mode 0700) when it does not exist.
/// An existing folder is left as it is.
pub fn ensure_coder_dir(dir: &Path) -> Result<(), StackError> {
    use std::os::unix::fs::DirBuilderExt;
    if dir.exists() {
        return Ok(());
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|source| StackError::Io {
            path: dir.to_path_buf(),
            source,
        })
}

/// Fail closed on a target that was not written by aivyx-stack: a missing
/// file is fine; any read error is an I/O error; a file that does not start
/// with the generated header is refused unless `force`.
pub fn check_writable(path: &Path, force: bool) -> Result<(), StackError> {
    match std::fs::read(path) {
        Ok(bytes) => {
            if !bytes.starts_with(HEADER_PREFIX.as_bytes()) && !force {
                return Err(StackError::HandKept {
                    path: path.to_path_buf(),
                });
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(StackError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Write `content` to `path` atomically (temp file, then rename). Refuses to
/// replace a file that does not start with the generated header unless `force`.
pub fn write_generated(path: &Path, content: &str, force: bool) -> Result<(), StackError> {
    write_generated_mode(path, content, force, 0o644)
}

/// `write_generated` with the file mode (Unix) of the new file; the rename
/// keeps it.
pub fn write_generated_mode(
    path: &Path,
    content: &str,
    force: bool,
    mode: u32,
) -> Result<(), StackError> {
    let io = |source| StackError::Io {
        path: path.to_path_buf(),
        source,
    };
    check_writable(path, force)?;
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(io)?;
    let tmp: PathBuf = dir.join(format!(
        ".{}.aivyx-stack-tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("out")
    ));
    // A stale temp (or a symlink planted at its name) is removed, never followed.
    match std::fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io(e)),
    }
    let written = (|| {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, mode);
        #[cfg(not(unix))]
        let _ = mode;
        let mut f = opts.open(&tmp)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(io(e));
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io(e)
    })
}

pub struct Outputs {
    pub compose: String,
    pub coder_config: Option<String>,
}

pub fn build_outputs(
    r: &Resolved,
    base: &Path,
    home: Option<&Path>,
    stack_file_name: &str,
) -> Result<Outputs, StackError> {
    let c = r.config;
    let models_fs = c.models_dir.fs(base, home);
    let located = locate(&models_fs, r.entry)?;
    let compose = render_compose(
        r,
        &c.models_dir.compose(),
        &models_fs,
        &located,
        stack_file_name,
    );
    let coder_config = match &c.coder {
        None => None,
        Some(cd) => {
            let base_path = cd.base_config.as_ref().map(|p| p.fs(base, home));
            let base_text = match &base_path {
                None => None,
                Some(path) => {
                    Some(
                        std::fs::read_to_string(path).map_err(|source| StackError::Read {
                            path: path.clone(),
                            source,
                        })?,
                    )
                }
            };
            Some(
                render_coder_config(r, base_text.as_deref(), stack_file_name).map_err(
                    |message| StackError::Parse {
                        path: base_path.unwrap_or_default(),
                        message,
                    },
                )?,
            )
        }
    };
    Ok(Outputs {
        compose,
        coder_config,
    })
}

/// Write the generated files and create missing secrets. Returns the lines to
/// print (paths only, never a secret value).
///
/// `volume_exists` answers whether a named volume (its compose name,
/// `<project>_<volume>`) already exists; it is asked only when a new pa
/// passphrase was just created and pa's data is a named volume. Lines that
/// start with `warning: ` belong on stderr.
pub fn generate(
    r: &Resolved,
    base: &Path,
    home: Option<&Path>,
    stack_file_name: &str,
    force: bool,
    volume_exists: &dyn Fn(&str) -> bool,
) -> Result<Vec<String>, StackError> {
    let out = build_outputs(r, base, home, stack_file_name)?;
    let mut lines = Vec::new();
    let compose_path = base.join("compose.yml");
    let coder_path = base.join(CODER_CONFIG_PATH);
    // Check every target before writing any, so a refusal never leaves a
    // half-updated stack.
    check_writable(&compose_path, force)?;
    if out.coder_config.is_some() {
        check_writable(&coder_path, force)?;
    }
    write_generated(&compose_path, &out.compose, force)?;
    lines.push(format!("wrote {}", compose_path.display()));
    if let Some(cfg) = &out.coder_config {
        if let Some(dir) = coder_path.parent() {
            ensure_coder_dir(dir)?;
        }
        write_generated_mode(&coder_path, cfg, force, 0o600)?;
        lines.push(format!("wrote {}", coder_path.display()));
    }
    let mut secrets: Vec<PathSpec> = vec![r.config.pa.passphrase_file.clone()];
    if let Some(st) = r
        .config
        .strata
        .as_ref()
        .filter(|_| r.config.engine == Engine::Strata)
    {
        secrets.push(st.key_file());
    }
    for (i, s) in secrets.into_iter().enumerate() {
        let p = s.fs(base, home);
        if ensure_secret(&p)? {
            lines.push(format!("created secret {}", p.display()));
            if i == 0 && pa_data_exists(r, base, home, volume_exists) {
                lines.push(format!(
                    "warning: created a new pa passphrase at {}, but pa's data ({}) already \
                     exists, and pa cannot open it with a new passphrase. If this stack \
                     replaces an older setup, point [pa] passphrase_file at that setup's \
                     passphrase file and delete the new one.",
                    p.display(),
                    r.config.pa.data.0
                ));
            }
        }
    }
    Ok(lines)
}

/// Whether pa's data is already there: a folder with something in it, or
/// a named volume that exists.
fn pa_data_exists(
    r: &Resolved,
    base: &Path,
    home: Option<&Path>,
    volume_exists: &dyn Fn(&str) -> bool,
) -> bool {
    let data = &r.config.pa.data;
    if data.is_named_volume() {
        return volume_exists(&format!("{}_{}", r.config.project, data.0));
    }
    std::fs::read_dir(data.fs(base, home)).is_ok_and(|mut d| d.next().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_kept_file_is_refused_unless_forced() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("compose.yml");
        std::fs::write(&p, "services: {}\n").unwrap();
        let err = write_generated(
            &p,
            "# Generated by aivyx-stack from s; do not edit.\nx\n",
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("--force"), "{err}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "services: {}\n");
        write_generated(
            &p,
            "# Generated by aivyx-stack from s; do not edit.\nx\n",
            true,
        )
        .unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().ends_with("x\n"));
    }

    #[test]
    fn a_generated_file_is_replaced_without_force() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("compose.yml");
        std::fs::write(&p, "# Generated by aivyx-stack from s; do not edit.\nold\n").unwrap();
        write_generated(
            &p,
            "# Generated by aivyx-stack from s; do not edit.\nnew\n",
            false,
        )
        .unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().ends_with("new\n"));
        let leftovers: Vec<_> = std::fs::read_dir(d.path()).unwrap().collect();
        assert_eq!(leftovers.len(), 1, "no temp file left behind");
    }

    #[test]
    fn a_new_file_and_its_folder_are_created() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("coder/config.toml");
        write_generated(
            &p,
            "# Generated by aivyx-stack from s; do not edit.\n",
            false,
        )
        .unwrap();
        assert!(p.is_file());
    }

    const GEN: &str = "# Generated by aivyx-stack from s; do not edit.\nx\n";

    #[test]
    fn a_non_utf8_hand_kept_file_is_refused_and_left_unchanged() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("compose.yml");
        std::fs::write(&p, [0xff, 0xfe, b'x']).unwrap();
        let err = write_generated(&p, GEN, false).unwrap_err();
        assert!(matches!(err, StackError::HandKept { .. }), "{err}");
        assert_eq!(std::fs::read(&p).unwrap(), [0xff, 0xfe, b'x']);
    }

    #[test]
    fn an_unreadable_target_is_an_io_error_not_an_overwrite() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("compose.yml");
        std::fs::create_dir(&p).unwrap();
        let err = write_generated(&p, GEN, true).unwrap_err();
        assert!(matches!(err, StackError::Io { .. }), "{err}");
        let err = write_generated(&p, GEN, false).unwrap_err();
        assert!(matches!(err, StackError::Io { .. }), "{err}");
        assert!(p.is_dir());
    }

    #[test]
    fn a_stale_temp_file_is_replaced_and_not_left_behind() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("compose.yml");
        let tmp = d.path().join(".compose.yml.aivyx-stack-tmp");
        std::fs::write(&tmp, "junk").unwrap();
        write_generated(&p, GEN, false).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), GEN);
        assert!(!tmp.exists());
    }

    #[test]
    fn a_symlink_at_the_temp_name_is_not_followed() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("compose.yml");
        let victim = d.path().join("victim");
        std::fs::write(&victim, "keep").unwrap();
        std::os::unix::fs::symlink(&victim, d.path().join(".compose.yml.aivyx-stack-tmp")).unwrap();
        write_generated(&p, GEN, false).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
    }

    #[test]
    fn a_hand_kept_coder_config_stops_generate_before_compose_is_written() {
        use aivyx_models::Registry;
        use std::fs::File;
        let d = tempfile::tempdir().unwrap();
        let base = d.path();
        let models = base.join("models");
        std::fs::create_dir(&models).unwrap();
        File::create(models.join("Qwen3.5-9B-Q4_K_M.gguf"))
            .unwrap()
            .set_len(5_680_522_464)
            .unwrap();
        File::create(models.join("Qwen3.5-9B-mmproj-F16.gguf"))
            .unwrap()
            .set_len(918_166_080)
            .unwrap();
        let text = format!(
            "model = \"qwen3.5-9b-q4_k_m\"\nengine = \"llamacpp\"\ncontext = 32768\nmodels_dir = \"{}\"\nengine_runtime = \"podman\"\n[gpu]\ncdi = \"nvidia.com/gpu=all\"\n[ports]\nserver = 8090\nstudio = 7843\n[pa]\nbuild = \"../aivyx-pa\"\npassphrase_file = \"./secrets/passphrase\"\n[coder]\nbuild = \"../aivyx-coder\"\n",
            models.display()
        );
        let sp = base.join("stack.toml");
        let c = crate::config::parse_str(&text, &sp).unwrap();
        let reg = Registry::builtin();
        let r = crate::resolve::resolve(&c, &reg, &sp).unwrap();
        let cfg = base.join(CODER_CONFIG_PATH);
        std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        std::fs::write(&cfg, "mine = true\n").unwrap();
        let err = generate(&r, base, None, "stack.toml", false, &|_| false).unwrap_err();
        assert!(matches!(err, StackError::HandKept { .. }), "{err}");
        assert!(!base.join("compose.yml").exists(), "compose.yml untouched");
        assert!(!base.join("secrets/passphrase").exists());
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "mine = true\n");
    }

    #[cfg(unix)]
    #[test]
    fn the_coder_config_is_owner_only_and_compose_is_not() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let h = "# Generated by aivyx-stack from s; do not edit.\n";
        let coder = d.path().join("coder/config.toml");
        write_generated_mode(&coder, h, false, 0o600).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&coder), 0o600);
        // a rewrite keeps it
        write_generated_mode(&coder, h, false, 0o600).unwrap();
        assert_eq!(mode(&coder), 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn generate_creates_the_coder_folder_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let coder = d.path().join("coder");
        ensure_coder_dir(&coder).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&coder), 0o700);
        // an existing folder keeps its mode
        std::fs::set_permissions(&coder, std::fs::Permissions::from_mode(0o755)).unwrap();
        ensure_coder_dir(&coder).unwrap();
        assert_eq!(mode(&coder), 0o755);
    }

    /// A 9B llama.cpp stack in `base` (sparse model files), with `pa`
    /// lines added to its `[pa]` table.
    fn nine_b(base: &Path, pa: &str) -> crate::config::StackConfig {
        use std::fs::File;
        let models = base.join("models");
        std::fs::create_dir_all(&models).unwrap();
        File::create(models.join("Qwen3.5-9B-Q4_K_M.gguf"))
            .unwrap()
            .set_len(5_680_522_464)
            .unwrap();
        File::create(models.join("Qwen3.5-9B-mmproj-F16.gguf"))
            .unwrap()
            .set_len(918_166_080)
            .unwrap();
        let text = format!(
            "model = \"qwen3.5-9b-q4_k_m\"\nengine = \"llamacpp\"\ncontext = 32768\nmodels_dir = \"{}\"\nengine_runtime = \"podman\"\n[gpu]\ncdi = \"nvidia.com/gpu=all\"\n[pa]\nbuild = \"../aivyx-pa\"\n{pa}\n",
            models.display()
        );
        crate::config::parse_str(&text, &base.join("stack.toml")).unwrap()
    }

    fn warnings(lines: &[String]) -> Vec<&String> {
        lines
            .iter()
            .filter(|l| l.starts_with("warning: "))
            .collect()
    }

    #[test]
    fn a_new_passphrase_beside_existing_pa_data_is_a_warning() {
        let reg = aivyx_models::Registry::builtin();
        let d = tempfile::tempdir().unwrap();
        let base = d.path();
        std::fs::create_dir_all(base.join("pa-data")).unwrap();
        std::fs::write(base.join("pa-data/store.db"), "x").unwrap();
        let c = nine_b(base, "data = \"./pa-data\"");
        let r = crate::resolve::resolve(&c, &reg, &base.join("stack.toml")).unwrap();
        let lines = generate(&r, base, None, "stack.toml", false, &|_| false).unwrap();
        let w = warnings(&lines);
        assert_eq!(w.len(), 1, "{lines:?}");
        assert!(w[0].contains("new pa passphrase"), "{}", w[0]);
        assert!(w[0].contains("passphrase_file"), "{}", w[0]);
        // the passphrase now exists: a second run creates nothing, warns nothing
        let lines = generate(&r, base, None, "stack.toml", false, &|_| false).unwrap();
        assert!(warnings(&lines).is_empty(), "{lines:?}");
    }

    #[test]
    fn a_new_passphrase_beside_an_existing_named_volume_is_a_warning() {
        let reg = aivyx_models::Registry::builtin();
        let d = tempfile::tempdir().unwrap();
        let base = d.path();
        let c = nine_b(base, "");
        let r = crate::resolve::resolve(&c, &reg, &base.join("stack.toml")).unwrap();
        let asked = std::cell::RefCell::new(Vec::new());
        let lines = generate(&r, base, None, "stack.toml", false, &|v| {
            asked.borrow_mut().push(v.to_string());
            true
        })
        .unwrap();
        assert_eq!(asked.into_inner(), ["aivyx_aivyx-pa-data"]);
        assert_eq!(warnings(&lines).len(), 1, "{lines:?}");
    }

    #[test]
    fn a_new_passphrase_for_a_new_store_is_not_a_warning() {
        let reg = aivyx_models::Registry::builtin();
        for data in ["", "data = \"./pa-data\""] {
            let d = tempfile::tempdir().unwrap();
            let base = d.path();
            if !data.is_empty() {
                std::fs::create_dir_all(base.join("pa-data")).unwrap(); // empty
            }
            let c = nine_b(base, data);
            let r = crate::resolve::resolve(&c, &reg, &base.join("stack.toml")).unwrap();
            let lines = generate(&r, base, None, "stack.toml", false, &|_| false).unwrap();
            assert!(warnings(&lines).is_empty(), "{data}: {lines:?}");
            assert!(
                lines.iter().any(|l| l.starts_with("created secret")),
                "{lines:?}"
            );
        }
    }
}
