//! A draft playbook from tool calls a session made.

use crate::model::*;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct RecordedCall {
    pub tool: String,
    pub input: Value,
}

fn drop_nulls(v: &Value) -> Value {
    match v {
        Value::Array(a) => {
            Value::Array(a.iter().filter(|x| !x.is_null()).map(drop_nulls).collect())
        }
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(_, x)| !x.is_null())
                .map(|(k, x)| (k.clone(), drop_nulls(x)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub fn freeze(name: &str, description: &str, calls: &[RecordedCall]) -> String {
    let pb = Playbook {
        name: name.to_string(),
        description: description.to_string(),
        unattended: false,
        params: vec![],
        steps: calls
            .iter()
            .map(|c| Step {
                tool: c.tool.clone(),
                input: drop_nulls(&c.input),
                check: Check::Word(CheckWord::Todo),
                capture: BTreeMap::new(),
                retries: 0,
                retry_delay_secs: 0,
                on_fail: OnFail::Stop,
            })
            .collect(),
    };
    let body = toml::to_string_pretty(&pb).expect("a playbook always serializes");
    format!(
        "# Frozen from a session. Replace every check = \"TODO\" with a real check\n\
         # (or \"none\"), turn fixed values into [[param]]s, then `check` this file.\n{body}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::Problem;
    use serde_json::json;

    #[test]
    fn a_draft_round_trips_keeps_handles_and_needs_checks() {
        let calls = vec![
            RecordedCall {
                tool: "shell.exec".into(),
                input: json!({"command": "curl -u admin:{{secret:pw}} http://nas", "cwd": null}),
            },
            RecordedCall {
                tool: "fs.write".into(),
                input: json!({"path": "a.txt", "content": "hi"}),
            },
        ];
        let text = freeze("probe-nas", "Probe the NAS", &calls);
        assert!(text.starts_with("# Frozen from a session."));
        let pb = Playbook::from_toml(&text, "probe-nas").unwrap();
        assert_eq!(pb.description, "Probe the NAS");
        assert_eq!(pb.steps.len(), 2);
        assert!(
            pb.steps
                .iter()
                .all(|s| s.check == Check::Word(CheckWord::Todo))
        );
        assert_eq!(
            pb.steps[0].input,
            json!({"command": "curl -u admin:{{secret:pw}} http://nas"})
        );
        let known = |t: &str| t == "shell.exec" || t == "fs.write";
        assert_eq!(
            pb.validate(&known, &|_| true),
            vec![
                Problem::CheckTodo { step: 1 },
                Problem::CheckTodo { step: 2 }
            ]
        );
    }
}
