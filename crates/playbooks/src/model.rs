//! The playbook file: what it holds and how it is read.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const MAX_FILE_BYTES: usize = 64 * 1024;
pub const MAX_STEPS: usize = 50;
pub const MAX_RETRIES: u32 = 10;
pub const MAX_RETRY_WAIT_SECS: u64 = 600;
pub const OUTPUT_TAIL_BYTES: usize = 2048;
pub const MAX_CAPTURE_CHARS: usize = 256;
pub const MAX_PARAM_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Playbook {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub unattended: bool,
    #[serde(default, rename = "param", skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<Param>,
    #[serde(rename = "step")]
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnFail {
    #[default]
    Stop,
    Continue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum CheckWord {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "TODO")]
    Todo,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct JsonCheck {
    pub path: String,
    pub equals: Value,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_contains: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_matches: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json: Option<JsonCheck>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Check {
    Word(CheckWord),
    Expect(Expect),
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub tool: String,
    pub input: Value,
    pub check: Check,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub capture: BTreeMap<String, String>,
    #[serde(default)]
    pub retries: u32,
    #[serde(default)]
    pub retry_delay_secs: u64,
    #[serde(default)]
    pub on_fail: OnFail,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("the file is larger than 64 KB")]
    TooLarge,
    #[error("not a playbook: {0}")]
    Toml(String),
    #[error("the name {name:?} doesn't match the file name {stem:?}")]
    NameMismatch { name: String, stem: String },
}

impl Playbook {
    /// Reads a playbook file whose stem (file name without `.toml`) is `stem`.
    pub fn from_toml(text: &str, stem: &str) -> Result<Playbook, ParseError> {
        if text.len() > MAX_FILE_BYTES {
            return Err(ParseError::TooLarge);
        }
        let pb: Playbook =
            toml::from_str(text).map_err(|e| ParseError::Toml(e.message().to_string()))?;
        if pb.name != stem {
            return Err(ParseError::NameMismatch {
                name: pb.name,
                stem: stem.to_string(),
            });
        }
        Ok(pb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
name = "deploy-kuma"
description = "Deploy Uptime Kuma"

[[param]]
name = "target"

[[step]]
tool = "shell.exec"
input = { command = "mkdir -p /srv/kuma" }
check = { exit = 0 }

[[step]]
tool = "shell.exec"
input = { command = "docker compose up -d" }
check = { exit = 0, output_contains = "Started" }
capture = { container = "regex:([0-9a-f]{12})" }
retries = 3
retry_delay_secs = 10

[[step]]
tool = "shell.exec"
input = { command = "true" }
check = "none"
on_fail = "continue"
"#;

    #[test]
    fn parses_the_sample() {
        let pb = Playbook::from_toml(SAMPLE, "deploy-kuma").unwrap();
        assert_eq!(pb.steps.len(), 3);
        assert_eq!(pb.params[0].name, "target");
        assert_eq!(
            pb.steps[0].check,
            Check::Expect(Expect {
                exit: Some(0),
                ..Expect::default()
            })
        );
        assert_eq!(pb.steps[1].capture["container"], "regex:([0-9a-f]{12})");
        assert_eq!(pb.steps[2].check, Check::Word(CheckWord::None));
        assert_eq!(pb.steps[2].on_fail, OnFail::Continue);
        assert!(!pb.unattended);
    }

    #[test]
    fn refuses_bad_files() {
        assert!(matches!(
            Playbook::from_toml(SAMPLE, "other"),
            Err(ParseError::NameMismatch { .. })
        ));
        assert!(matches!(
            Playbook::from_toml("name = 1", "x"),
            Err(ParseError::Toml(_))
        ));
        let big = format!("# {}\n{SAMPLE}", "x".repeat(MAX_FILE_BYTES));
        assert_eq!(
            Playbook::from_toml(&big, "deploy-kuma"),
            Err(ParseError::TooLarge)
        );
        let unknown = SAMPLE.replace("retries = 3", "retries = 3\nsurprise = true");
        assert!(matches!(
            Playbook::from_toml(&unknown, "deploy-kuma"),
            Err(ParseError::Toml(_))
        ));
        let no_check = SAMPLE.replace("check = \"none\"\n", "");
        assert!(matches!(
            Playbook::from_toml(&no_check, "deploy-kuma"),
            Err(ParseError::Toml(_))
        ));
    }

    #[test]
    fn todo_check_parses() {
        let t = SAMPLE.replace("check = \"none\"", "check = \"TODO\"");
        let pb = Playbook::from_toml(&t, "deploy-kuma").unwrap();
        assert_eq!(pb.steps[2].check, Check::Word(CheckWord::Todo));
    }
}
