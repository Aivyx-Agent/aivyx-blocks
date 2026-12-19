use std::path::{Path, PathBuf};

use aivyx_models::{FileRole, ModelEntry, ModelFile};

use crate::StackError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileState {
    Present,
    Missing,
    WrongSize { actual: u64 },
}

#[derive(Debug, Clone)]
pub struct FileReport {
    pub file: ModelFile,
    /// Where the file is, or (when missing) where a download puts it.
    pub path: PathBuf,
    pub state: FileState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub dir: PathBuf,
    pub weights: Vec<String>,
    pub mmproj: Option<String>,
}

/// `<models_dir>/<family>/<quant>/<name>`, then `<models_dir>/<name>`.
pub fn candidates(models_dir: &Path, entry: &ModelEntry, name: &str) -> [PathBuf; 2] {
    [
        models_dir.join(&entry.family).join(&entry.quant).join(name),
        models_dir.join(name),
    ]
}

pub fn survey(models_dir: &Path, entry: &ModelEntry) -> Vec<FileReport> {
    entry
        .files
        .iter()
        .map(|f| {
            let [nested, flat] = candidates(models_dir, entry, &f.name);
            let found = [&nested, &flat].into_iter().find(|p| p.is_file()).cloned();
            match found {
                None => FileReport {
                    file: f.clone(),
                    path: nested,
                    state: FileState::Missing,
                },
                Some(path) => {
                    let actual = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    let state = match f.size {
                        Some(s) if s != actual => FileState::WrongSize { actual },
                        _ => FileState::Present,
                    };
                    FileReport {
                        file: f.clone(),
                        path,
                        state,
                    }
                }
            }
        })
        .collect()
}

pub fn locate(models_dir: &Path, entry: &ModelEntry) -> Result<Located, StackError> {
    if !entry.files.iter().any(|f| f.role != Some(FileRole::Mmproj)) {
        return Err(StackError::Invalid {
            path: models_dir.to_path_buf(),
            field: "model".into(),
            message: format!("`{}` lists no model files", entry.id),
        });
    }
    let reports = survey(models_dir, entry);
    let problems: Vec<String> = reports
        .iter()
        .filter_map(|r| match r.state {
            FileState::Present => None,
            FileState::Missing => Some(format!("  {}: missing", r.file.name)),
            FileState::WrongSize { actual } => Some(format!(
                "  {}: {actual} bytes, expected {}",
                r.path.display(),
                r.file.size.unwrap_or(0)
            )),
        })
        .collect();
    if !problems.is_empty() {
        return Err(StackError::MissingFiles { list: problems });
    }
    let dirs: std::collections::BTreeSet<&Path> =
        reports.iter().filter_map(|r| r.path.parent()).collect();
    if dirs.len() > 1 {
        return Err(StackError::Invalid {
            path: models_dir.to_path_buf(),
            field: "models_dir".into(),
            message: format!(
                "`{}`'s files must be in one folder; found them in {}",
                entry.id,
                dirs.iter()
                    .map(|d| d.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    let dir = dirs
        .into_iter()
        .next()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| models_dir.to_path_buf());
    let is_mmproj = |f: &ModelFile| f.role == Some(FileRole::Mmproj);
    Ok(Located {
        dir,
        weights: entry
            .files
            .iter()
            .filter(|f| !is_mmproj(f))
            .map(|f| f.name.clone())
            .collect(),
        mmproj: entry
            .files
            .iter()
            .find(|f| is_mmproj(f))
            .map(|f| f.name.clone()),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use aivyx_models::ModelEntry;

    fn entry(files: &str) -> ModelEntry {
        toml::from_str(&format!(
            "id = \"q\"\nfamily = \"fam\"\nquant = \"Q4\"\nserved_as = [\"q\"]\ncontext_max = 8192\n{files}"
        ))
        .unwrap()
    }

    fn file(name: &str, size: u64, role: &str) -> String {
        format!(
            "[[files]]\nname = \"{name}\"\nsha256 = \"{}\"\nsize = {size}\n{role}",
            "0".repeat(64)
        )
    }

    #[test]
    fn the_family_quant_folder_wins_over_a_flat_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("fam/Q4")).unwrap();
        std::fs::write(d.path().join("fam/Q4/a.gguf"), b"abc").unwrap();
        std::fs::write(d.path().join("a.gguf"), b"abc").unwrap();
        let l = locate(d.path(), &entry(&file("a.gguf", 3, ""))).unwrap();
        assert_eq!(l.dir, d.path().join("fam/Q4"));
        assert_eq!(l.weights, ["a.gguf"]);
    }

    #[test]
    fn a_flat_file_is_found() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.gguf"), b"abc").unwrap();
        std::fs::write(d.path().join("p.gguf"), b"pp").unwrap();
        let e = entry(&format!(
            "{}{}",
            file("a.gguf", 3, ""),
            file("p.gguf", 2, "role = \"mmproj\"\n")
        ));
        let l = locate(d.path(), &e).unwrap();
        assert_eq!(l.dir, d.path());
        assert_eq!(l.mmproj.as_deref(), Some("p.gguf"));
    }

    #[test]
    fn missing_and_wrong_size_files_are_listed() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.gguf"), b"abcd").unwrap();
        let e = entry(&format!(
            "{}{}",
            file("a.gguf", 3, ""),
            file("b.gguf", 3, "")
        ));
        let err = locate(d.path(), &e).unwrap_err().to_string();
        assert!(
            err.contains("a.gguf") && err.contains("4 bytes, expected 3"),
            "{err}"
        );
        assert!(err.contains("b.gguf") && err.contains("missing"), "{err}");
        assert!(err.contains("aivyx-stack models --download"), "{err}");
    }

    #[test]
    fn files_split_across_folders_are_an_error() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("fam/Q4")).unwrap();
        std::fs::write(d.path().join("fam/Q4/a.gguf"), b"abc").unwrap();
        std::fs::write(d.path().join("b.gguf"), b"abc").unwrap();
        let e = entry(&format!(
            "{}{}",
            file("a.gguf", 3, ""),
            file("b.gguf", 3, "")
        ));
        let err = locate(d.path(), &e).unwrap_err().to_string();
        assert!(err.contains("one folder"), "{err}");
    }

    #[test]
    fn an_entry_with_no_weight_files_is_an_error_not_a_panic() {
        let d = tempfile::tempdir().unwrap();
        let err = locate(d.path(), &entry("")).unwrap_err().to_string();
        assert!(
            err.contains("`model`") && err.contains("lists no model files"),
            "{err}"
        );
        let only_proj = entry(&file("p.gguf", 2, "role = \"mmproj\"\n"));
        std::fs::write(d.path().join("p.gguf"), b"pp").unwrap();
        let err = locate(d.path(), &only_proj).unwrap_err().to_string();
        assert!(err.contains("lists no model files"), "{err}");
    }
}
