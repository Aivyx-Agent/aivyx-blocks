//! A playbook made concrete for one run, and the text the operator approves.

use crate::model::*;
use crate::template::{Kind, map_strings, substitute};
use crate::validate::{Problem, param_regex};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct NoteFact {
    pub value: String,
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("the playbook has problems; run `check` to see them")]
    Invalid,
    #[error("missing param {0:?}")]
    MissingParam(String),
    #[error("unknown param {0:?}")]
    UnknownParam(String),
    #[error("param {0:?} doesn't match its pattern")]
    BadParam(String),
    #[error("no field note {target}.{key}")]
    MissingNote { target: String, key: String },
    #[error("field note {target}.{key} contains \"{{{{\", which a playbook never substitutes")]
    UnsafeNote { target: String, key: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedStep {
    pub n: usize,
    pub step: Step,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub name: String,
    pub steps: Vec<PlannedStep>,
    pub warnings: Vec<String>,
}

impl Playbook {
    pub fn plan(
        &self,
        problems: &[Problem],
        params: &BTreeMap<String, String>,
        note: &dyn Fn(&str, &str) -> Option<NoteFact>,
    ) -> Result<Plan, Refusal> {
        if !problems.is_empty() {
            return Err(Refusal::Invalid);
        }
        if let Some(k) = params
            .keys()
            .find(|k| !self.params.iter().any(|p| &p.name == *k))
        {
            return Err(Refusal::UnknownParam(k.clone()));
        }
        for p in &self.params {
            let v = params
                .get(&p.name)
                .ok_or_else(|| Refusal::MissingParam(p.name.clone()))?;
            // A value holding `{{` could smuggle in a `{{secret:…}}` handle that
            // the product would resolve at dispatch, unseen in the approval.
            if v.contains("{{") || !param_regex(p).map_err(|_| Refusal::Invalid)?.is_match(v) {
                return Err(Refusal::BadParam(p.name.clone()));
            }
        }
        let mut warnings = Vec::new();
        let mut steps = Vec::new();
        for (i, s) in self.steps.iter().enumerate() {
            let mut refusal = None;
            let input = map_strings(&s.input, &mut |text| {
                substitute(
                    text,
                    &[Kind::Param, Kind::Note],
                    &mut |kind, body| match kind {
                        Kind::Param => params.get(body).cloned(),
                        _ => {
                            let (t, k) = body.split_once('.')?;
                            let target = params.get(t).map_or(t, String::as_str);
                            match note(target, k) {
                                Some(f) if f.value.contains("{{") => {
                                    refusal = Some(Refusal::UnsafeNote {
                                        target: target.into(),
                                        key: k.into(),
                                    });
                                    None
                                }
                                Some(f) => {
                                    if f.stale {
                                        warnings
                                            .push(format!("step {}: {target}.{k} is stale", i + 1));
                                    }
                                    Some(f.value)
                                }
                                None => {
                                    refusal = Some(Refusal::MissingNote {
                                        target: target.into(),
                                        key: k.into(),
                                    });
                                    None
                                }
                            }
                        }
                    },
                )
                .map_err(|_| ())
            });
            if let Some(r) = refusal {
                return Err(r);
            }
            let input = input.map_err(|_| Refusal::Invalid)?;
            steps.push(PlannedStep {
                n: i + 1,
                step: Step { input, ..s.clone() },
            });
        }
        warnings.dedup();
        Ok(Plan {
            name: self.name.clone(),
            steps,
            warnings,
        })
    }
}

fn check_text(c: &Check) -> String {
    match c {
        Check::Word(CheckWord::None) => "no check".into(),
        Check::Word(CheckWord::Todo) => "TODO".into(),
        Check::Expect(e) => {
            let mut parts = Vec::new();
            if let Some(x) = e.exit {
                parts.push(format!("exit {x}"));
            }
            if let Some(s) = &e.output_contains {
                parts.push(format!("output contains {s:?}"));
            }
            if let Some(s) = &e.output_matches {
                parts.push(format!("output matches /{s}/"));
            }
            if let Some(j) = &e.json {
                parts.push(format!("{} = {}", j.path, j.equals));
            }
            parts.join(", ")
        }
    }
}

impl Plan {
    pub fn approval_text(&self) -> String {
        let mut out = format!("Run playbook {} ({} steps):\n", self.name, self.steps.len());
        for p in &self.steps {
            out.push_str(&format!(
                "{}. {} {}\n   check: {}",
                p.n,
                p.step.tool,
                p.step.input,
                check_text(&p.step.check)
            ));
            if p.step.retries > 0 {
                out.push_str(&format!(", up to {} retries", p.step.retries));
            }
            if p.step.on_fail == OnFail::Continue {
                out.push_str(", continues on failure");
            }
            out.push('\n');
            for (name, spec) in &p.step.capture {
                out.push_str(&format!("   captures {{{{var:{name}}}}} from {spec}\n"));
            }
        }
        for w in &self.warnings {
            out.push_str(&format!("warning: {w}\n"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pb() -> Playbook {
        toml::from_str(
            r#"
name = "t"
[[param]]
name = "host"
pattern = "[a-z]+"
[[step]]
tool = "shell.exec"
input = { command = "ssh {{note:host.address}} {{secret:pw}} && echo {{note:lab.user}}" }
check = { exit = 0, output_contains = "ok" }
capture = { id = "regex:id=([0-9]+)" }
retries = 2
[[step]]
tool = "shell.exec"
input = { command = "show {{var:id}}" }
check = "none"
on_fail = "continue"
"#,
        )
        .unwrap()
    }

    fn notes(t: &str, k: &str) -> Option<NoteFact> {
        match (t, k) {
            ("vm", "address") => Some(NoteFact {
                value: "10.0.0.5".into(),
                stale: false,
            }),
            ("bad", "address") => Some(NoteFact {
                value: "{{secret:pw}}".into(),
                stale: false,
            }),
            ("lab", "user") => Some(NoteFact {
                value: "ubuntu".into(),
                stale: true,
            }),
            _ => None,
        }
    }

    fn params(v: &[(&str, &str)]) -> BTreeMap<String, String> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn plans_with_params_and_notes() {
        let plan = pb().plan(&[], &params(&[("host", "vm")]), &notes).unwrap();
        assert_eq!(
            plan.steps[0].step.input["command"],
            "ssh 10.0.0.5 {{secret:pw}} && echo ubuntu"
        );
        assert_eq!(plan.steps[1].step.input["command"], "show {{var:id}}");
        assert_eq!(plan.warnings, vec!["step 1: lab.user is stale".to_string()]);
        let text = plan.approval_text();
        for want in [
            "Run playbook t (2 steps)",
            "{{secret:pw}}",
            "exit 0, output contains \"ok\"",
            "up to 2 retries",
            "captures {{var:id}} from regex:id=([0-9]+)",
            "continues on failure",
            "warning: step 1: lab.user is stale",
        ] {
            assert!(text.contains(want), "{want} not in {text}");
        }
    }

    #[test]
    fn refusals() {
        let p = pb();
        assert_eq!(
            p.plan(&[], &params(&[("host", "bad")]), &notes),
            Err(Refusal::UnsafeNote {
                target: "bad".into(),
                key: "address".into()
            })
        );
        let open: Playbook = toml::from_str(
            "name = \"o\"\n[[param]]\nname = \"x\"\n[[step]]\ntool = \"t\"\ninput = { c = \"{{param:x}}\" }\ncheck = \"none\"\n",
        )
        .unwrap();
        assert_eq!(
            open.plan(&[], &params(&[("x", "{{secret:pw}}")]), &notes),
            Err(Refusal::BadParam("x".into()))
        );
        assert!(
            open.plan(&[], &params(&[("x", "plain { text }")]), &notes)
                .is_ok()
        );
        assert_eq!(
            p.plan(&[], &params(&[]), &notes),
            Err(Refusal::MissingParam("host".into()))
        );
        assert_eq!(
            p.plan(&[], &params(&[("host", "VM")]), &notes),
            Err(Refusal::BadParam("host".into()))
        );
        assert_eq!(
            p.plan(&[], &params(&[("host", "vm"), ("x", "1")]), &notes),
            Err(Refusal::UnknownParam("x".into()))
        );
        assert_eq!(
            p.plan(&[], &params(&[("host", "nas")]), &notes),
            Err(Refusal::MissingNote {
                target: "nas".into(),
                key: "address".into()
            })
        );
        assert_eq!(
            p.plan(&[Problem::NoSteps], &params(&[("host", "vm")]), &notes),
            Err(Refusal::Invalid)
        );
    }
}
