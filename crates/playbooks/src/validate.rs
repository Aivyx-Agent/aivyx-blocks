//! Whether a playbook can run here: every rule, every problem reported.

use crate::model::*;
use crate::template::{Kind, placeholders, walk_strings};
use regex::Regex;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Problem {
    #[error("the name must use a-z, 0-9, '.', '_' and '-' and start with a letter or digit")]
    BadName,
    #[error("a playbook needs at least one step")]
    NoSteps,
    #[error("at most 50 steps")]
    TooManySteps,
    #[error("param {0:?}: bad name or duplicate")]
    BadParam(String),
    #[error("param {name:?}: the pattern doesn't compile")]
    BadParamPattern { name: String },
    #[error("step {step}: unknown tool {tool:?}")]
    UnknownTool { step: usize, tool: String },
    #[error("step {step}: the check is still TODO")]
    CheckTodo { step: usize },
    #[error("step {step}: the check is empty (use check = \"none\" to opt out)")]
    EmptyCheck { step: usize },
    #[error("step {step}: output_matches doesn't compile")]
    BadMatch { step: usize },
    #[error("step {step}: {{{{param:{name}}}}} is not a declared param")]
    UndeclaredParam { step: usize, name: String },
    #[error("step {step}: {{{{var:{name}}}}} is not captured by an earlier step")]
    UncapturedVar { step: usize, name: String },
    #[error("step {step}: {{{{note:{body}}}}} must be TARGET.key")]
    BadNote { step: usize, body: String },
    #[error("step {step}: field-note target {target:?} is not visible here")]
    NoteNotVisible { step: usize, target: String },
    #[error(
        "step {step}: capture {name:?} must be \"regex:…\" (that compiles) or \"json:path\", with a slug name"
    )]
    BadCapture { step: usize, name: String },
    #[error("step {step}: at most 10 retries and 600 s of retry waits")]
    TooManyRetries { step: usize },
}

pub fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

pub fn param_regex(p: &Param) -> Result<Regex, regex::Error> {
    match &p.pattern {
        Some(pat) => Regex::new(&format!("^(?:{pat})$")),
        None => Regex::new(&format!(r"^[^\x00-\x1f\x7f]{{1,{MAX_PARAM_CHARS}}}$")),
    }
}

impl Playbook {
    pub fn validate(
        &self,
        known_tool: &dyn Fn(&str) -> bool,
        note_target_visible: &dyn Fn(&str) -> bool,
    ) -> Vec<Problem> {
        let mut out = Vec::new();
        if !is_slug(&self.name) {
            out.push(Problem::BadName);
        }
        if self.steps.is_empty() {
            out.push(Problem::NoSteps);
        }
        if self.steps.len() > MAX_STEPS {
            out.push(Problem::TooManySteps);
        }
        let mut params = BTreeSet::new();
        for p in &self.params {
            if !is_slug(&p.name) || !params.insert(p.name.clone()) {
                out.push(Problem::BadParam(p.name.clone()));
            }
            if param_regex(p).is_err() {
                out.push(Problem::BadParamPattern {
                    name: p.name.clone(),
                });
            }
        }
        let mut vars: BTreeSet<String> = BTreeSet::new();
        for (i, s) in self.steps.iter().enumerate() {
            let step = i + 1;
            if !known_tool(&s.tool) {
                out.push(Problem::UnknownTool {
                    step,
                    tool: s.tool.clone(),
                });
            }
            match &s.check {
                Check::Word(CheckWord::Todo) => out.push(Problem::CheckTodo { step }),
                Check::Word(CheckWord::None) => {}
                Check::Expect(e) => {
                    if *e == Expect::default() {
                        out.push(Problem::EmptyCheck { step });
                    }
                    if e.output_matches
                        .as_deref()
                        .is_some_and(|m| Regex::new(m).is_err())
                    {
                        out.push(Problem::BadMatch { step });
                    }
                }
            }
            if s.retries > MAX_RETRIES
                || u64::from(s.retries).saturating_mul(s.retry_delay_secs) > MAX_RETRY_WAIT_SECS
            {
                out.push(Problem::TooManyRetries { step });
            }
            let mut found = Vec::new();
            walk_strings(&s.input, &mut |t| found.extend(placeholders(t)));
            for p in found {
                match p.kind {
                    Kind::Param if !params.contains(&p.body) => {
                        out.push(Problem::UndeclaredParam { step, name: p.body })
                    }
                    Kind::Var if !vars.contains(&p.body) => {
                        out.push(Problem::UncapturedVar { step, name: p.body })
                    }
                    Kind::Note => match p.body.split_once('.') {
                        Some((t, k)) if !t.is_empty() && is_slug(k) => {
                            // A declared param names its target at run time.
                            if !params.contains(t) && !note_target_visible(t) {
                                out.push(Problem::NoteNotVisible {
                                    step,
                                    target: t.to_string(),
                                });
                            }
                        }
                        _ => out.push(Problem::BadNote { step, body: p.body }),
                    },
                    _ => {}
                }
            }
            for (name, spec) in &s.capture {
                let ok = is_slug(name)
                    && match spec.split_once(':') {
                        Some(("regex", r)) => Regex::new(r).is_ok(),
                        Some(("json", p)) => !p.is_empty(),
                        _ => false,
                    };
                if ok {
                    vars.insert(name.clone());
                } else {
                    out.push(Problem::BadCapture {
                        step,
                        name: name.clone(),
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pb(body: &str) -> Playbook {
        toml::from_str(&format!("name = \"t\"\n{body}")).unwrap()
    }
    fn tools(t: &str) -> bool {
        t == "shell.exec"
    }
    fn vis(t: &str) -> bool {
        t == "vm"
    }

    #[test]
    fn a_good_playbook_has_no_problems() {
        let p = pb(r#"
[[param]]
name = "host"
[[step]]
tool = "shell.exec"
input = { command = "ping {{param:host}} {{note:vm.address}} {{note:host.address}} {{secret:pw}}" }
check = { exit = 0 }
capture = { id = "regex:id=([0-9]+)" }
[[step]]
tool = "shell.exec"
input = { command = "show {{var:id}}" }
check = "none"
"#);
        assert_eq!(p.validate(&tools, &vis), vec![]);
    }

    #[test]
    fn every_rule() {
        let p = pb(r#"
[[param]]
name = "Bad"
[[step]]
tool = "nope"
input = { a = "{{param:x}} {{var:y}} {{note:other.k}} {{note:nodot}}" }
check = "TODO"
retries = 11
[[step]]
tool = "shell.exec"
input = {}
check = { output_matches = "(" }
capture = { "Bad" = "regex:x", ok = "glob:*" }
[[step]]
tool = "shell.exec"
input = {}
check = {}
retries = 10
retry_delay_secs = 61
"#);
        let got = p.validate(&tools, &vis);
        for want in [
            Problem::BadParam("Bad".into()),
            Problem::UnknownTool {
                step: 1,
                tool: "nope".into(),
            },
            Problem::CheckTodo { step: 1 },
            Problem::TooManyRetries { step: 1 },
            Problem::UndeclaredParam {
                step: 1,
                name: "x".into(),
            },
            Problem::UncapturedVar {
                step: 1,
                name: "y".into(),
            },
            Problem::NoteNotVisible {
                step: 1,
                target: "other".into(),
            },
            Problem::BadNote {
                step: 1,
                body: "nodot".into(),
            },
            Problem::BadMatch { step: 2 },
            Problem::BadCapture {
                step: 2,
                name: "Bad".into(),
            },
            Problem::BadCapture {
                step: 2,
                name: "ok".into(),
            },
            Problem::EmptyCheck { step: 3 },
            Problem::TooManyRetries { step: 3 },
        ] {
            assert!(got.contains(&want), "missing {want:?} in {got:?}");
        }
    }

    #[test]
    fn a_var_must_be_captured_earlier_not_later() {
        let p = pb(r#"
[[step]]
tool = "shell.exec"
input = { c = "{{var:v}}" }
check = "none"
[[step]]
tool = "shell.exec"
input = {}
check = "none"
capture = { v = "regex:(.*)" }
"#);
        assert_eq!(
            p.validate(&tools, &vis),
            vec![Problem::UncapturedVar {
                step: 1,
                name: "v".into()
            }]
        );
    }

    #[test]
    fn param_patterns_are_anchored() {
        let r = param_regex(&Param {
            name: "p".into(),
            pattern: Some("[a-z]+".into()),
        })
        .unwrap();
        assert!(r.is_match("abc") && !r.is_match("abc1"));
        let d = param_regex(&Param {
            name: "p".into(),
            pattern: None,
        })
        .unwrap();
        assert!(d.is_match("anything ok") && !d.is_match("two\nlines") && !d.is_match(""));
    }
}
