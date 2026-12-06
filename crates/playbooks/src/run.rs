//! The step loop: run, check, retry, capture, report.

use crate::model::*;
use crate::plan::Plan;
use crate::template::{Kind, map_strings, substitute};
use aivyx_secrets::Scrubber;
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub struct StepOutcome {
    pub ok: bool,
    pub exit: Option<i64>,
    pub text: String,
}

#[async_trait::async_trait]
pub trait StepExecutor: Send + Sync {
    async fn execute(&self, tool: &str, input: Value) -> StepOutcome;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    Succeeded,
    FailedAt(usize),
    CancelledAt(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepReport {
    pub n: usize,
    pub tool: String,
    pub input: Value,
    pub passed: bool,
    pub detail: String,
    pub output_tail: String,
    pub captures: BTreeMap<String, String>,
    pub attempts: u32,
    pub millis: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub name: String,
    pub outcome: RunOutcome,
    pub steps: Vec<StepReport>,
}

pub fn json_at<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .filter(|p| !p.is_empty())
        .try_fold(v, |cur, part| match cur {
            Value::Array(a) => a.get(part.parse::<usize>().ok()?),
            Value::Object(o) => o.get(part),
            _ => None,
        })
}

fn tail(s: &str) -> String {
    if s.len() <= OUTPUT_TAIL_BYTES {
        return s.to_string();
    }
    let mut start = s.len() - OUTPUT_TAIL_BYTES;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    s[start..].to_string()
}

/// Whether `out` passes `check`; the detail says why not.
fn evaluate(check: &Check, out: &StepOutcome) -> Result<(), String> {
    if !out.ok {
        return Err("the tool call failed".into());
    }
    let Check::Expect(e) = check else {
        return Ok(());
    };
    if let Some(want) = e.exit
        && out.exit != Some(want)
    {
        return Err(match out.exit {
            Some(got) => format!("exit {got}, wanted {want}"),
            None => format!("no exit status, wanted {want}"),
        });
    }
    if let Some(s) = &e.output_contains
        && !out.text.contains(s.as_str())
    {
        return Err(format!("output doesn't contain {s:?}"));
    }
    if let Some(m) = &e.output_matches {
        let re = Regex::new(m).map_err(|_| "bad output_matches".to_string())?;
        if !re.is_match(&out.text) {
            return Err(format!("output doesn't match /{m}/"));
        }
    }
    if let Some(j) = &e.json {
        let v: Value =
            serde_json::from_str(&out.text).map_err(|_| "output is not JSON".to_string())?;
        match json_at(&v, &j.path) {
            Some(got) if *got == j.equals => {}
            Some(got) => return Err(format!("{} is {got}, wanted {}", j.path, j.equals)),
            None => return Err(format!("no {} in the output", j.path)),
        }
    }
    Ok(())
}

fn capture(spec: &str, text: &str, scrubber: &Scrubber) -> Result<String, String> {
    let value = match spec.split_once(':') {
        Some(("regex", r)) => {
            let re = Regex::new(r).map_err(|_| "bad capture regex".to_string())?;
            let c = re.captures(text).ok_or("the capture regex didn't match")?;
            c.get(1)
                .or_else(|| c.get(0))
                .map(|m| m.as_str().to_string())
                .unwrap_or_default()
        }
        Some(("json", p)) => {
            let v: Value =
                serde_json::from_str(text).map_err(|_| "output is not JSON".to_string())?;
            match json_at(&v, p).ok_or("no value at the capture path")? {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => return Err("the captured value is not a string, number or bool".into()),
            }
        }
        _ => return Err("bad capture spec".into()),
    };
    if value.is_empty()
        || value.chars().count() > MAX_CAPTURE_CHARS
        || value.chars().any(char::is_control)
    {
        return Err("the captured value is empty, too long or not one line".into());
    }
    if value.contains("{{") {
        return Err("the captured value contains \"{{\"".into());
    }
    if !scrubber.is_empty() && scrubber.scrub_str(&value) != value {
        return Err("the captured value contains a secret".into());
    }
    Ok(value)
}

pub async fn run(
    plan: &Plan,
    exec: &dyn StepExecutor,
    scrubber: &Scrubber,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Report {
    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    let mut steps = Vec::new();
    let mut outcome = RunOutcome::Succeeded;
    for p in &plan.steps {
        if cancelled() {
            outcome = RunOutcome::CancelledAt(p.n);
            break;
        }
        let started = Instant::now();
        let input = map_strings(&p.step.input, &mut |s| {
            substitute(s, &[Kind::Var], &mut |_, name| vars.get(name).cloned())
                .map_err(|ph| ph.body)
        });
        let mut report = StepReport {
            n: p.n,
            tool: p.step.tool.clone(),
            input: p.step.input.clone(),
            passed: false,
            detail: String::new(),
            output_tail: String::new(),
            captures: BTreeMap::new(),
            attempts: 0,
            millis: 0,
        };
        match input {
            Err(missing) => report.detail = format!("{{{{var:{missing}}}}} was not captured"),
            Ok(input) => loop {
                report.attempts += 1;
                let out = exec.execute(&p.step.tool, input.clone()).await;
                report.output_tail = tail(&scrubber.scrub_str(&out.text));
                match evaluate(&p.step.check, &out) {
                    Ok(()) => {
                        report.passed = true;
                        report.detail = "passed".into();
                        for (name, spec) in &p.step.capture {
                            match capture(spec, &out.text, scrubber) {
                                Ok(v) => {
                                    report.captures.insert(name.clone(), v.clone());
                                    vars.insert(name.clone(), v);
                                }
                                Err(e) => {
                                    report.passed = false;
                                    report.detail = format!("capture {name}: {e}");
                                }
                            }
                        }
                        break;
                    }
                    Err(e) => {
                        report.detail = e;
                        if report.attempts > p.step.retries || cancelled() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_secs(p.step.retry_delay_secs)).await;
                    }
                }
            },
        }
        report.millis = started.elapsed().as_millis() as u64;
        let failed = !report.passed;
        steps.push(report);
        if failed && p.step.on_fail == OnFail::Stop {
            outcome = RunOutcome::FailedAt(p.n);
            break;
        }
    }
    Report {
        name: plan.name.clone(),
        outcome,
        steps,
    }
}

impl Report {
    pub fn steps_run(&self) -> usize {
        self.steps.len()
    }

    pub fn text(&self) -> String {
        let head = match self.outcome {
            RunOutcome::Succeeded => format!(
                "Playbook {} succeeded ({} steps).",
                self.name,
                self.steps.len()
            ),
            RunOutcome::FailedAt(n) => format!("Playbook {} stopped: step {n} failed.", self.name),
            RunOutcome::CancelledAt(n) => {
                format!("Playbook {} was cancelled before step {n}.", self.name)
            }
        };
        let mut out = format!("{head}\n");
        for s in &self.steps {
            out.push_str(&format!(
                "{}. {} {} — {} ({}, {} attempt{}, {} ms)\n",
                s.n,
                s.tool,
                s.input,
                if s.passed { "ok" } else { "FAILED" },
                s.detail,
                s.attempts,
                if s.attempts == 1 { "" } else { "s" },
                s.millis
            ));
            for (k, v) in &s.captures {
                out.push_str(&format!("   {k} = {v}\n"));
            }
            if !s.passed && !s.output_tail.is_empty() {
                out.push_str(&format!("   output (end):\n{}\n", s.output_tail));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::PlannedStep;
    use serde_json::json;
    use std::sync::Mutex;

    struct Fake(Mutex<Vec<StepOutcome>>, Mutex<Vec<(String, Value)>>);
    #[async_trait::async_trait]
    impl StepExecutor for Fake {
        async fn execute(&self, tool: &str, input: Value) -> StepOutcome {
            self.1.lock().unwrap().push((tool.into(), input));
            self.0.lock().unwrap().remove(0)
        }
    }
    fn ok(exit: i64, text: &str) -> StepOutcome {
        StepOutcome {
            ok: true,
            exit: Some(exit),
            text: text.into(),
        }
    }
    fn step(n: usize, input: Value, check: Check) -> PlannedStep {
        PlannedStep {
            n,
            step: Step {
                tool: "shell.exec".into(),
                input,
                check,
                capture: BTreeMap::new(),
                retries: 0,
                retry_delay_secs: 0,
                on_fail: OnFail::Stop,
            },
        }
    }
    fn exit0() -> Check {
        Check::Expect(Expect {
            exit: Some(0),
            ..Expect::default()
        })
    }
    fn plan(steps: Vec<PlannedStep>) -> Plan {
        Plan {
            name: "t".into(),
            steps,
            warnings: vec![],
        }
    }
    fn never() -> bool {
        false
    }

    #[tokio::test(start_paused = true)]
    async fn captures_flow_to_later_steps() {
        let mut s1 = step(1, json!({"c": "start"}), exit0());
        s1.step
            .capture
            .insert("id".into(), "regex:id=([0-9]+)".into());
        let s2 = step(2, json!({"c": "show {{var:id}}"}), exit0());
        let f = Fake(
            Mutex::new(vec![ok(0, "id=42 started"), ok(0, "running")]),
            Mutex::default(),
        );
        let r = run(&plan(vec![s1, s2]), &f, &Scrubber::default(), &never).await;
        assert_eq!(r.outcome, RunOutcome::Succeeded);
        assert_eq!(f.1.lock().unwrap()[1].1, json!({"c": "show 42"}));
        assert_eq!(r.steps[0].captures["id"], "42");
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_check_stops_unless_continue() {
        let s1 = step(1, json!({}), exit0());
        let mut s2 = step(2, json!({}), exit0());
        s2.step.on_fail = OnFail::Continue;
        let s3 = step(3, json!({}), exit0());
        let f = Fake(
            Mutex::new(vec![ok(0, ""), ok(1, "boom"), ok(2, "bad")]),
            Mutex::default(),
        );
        let r = run(&plan(vec![s1, s2, s3]), &f, &Scrubber::default(), &never).await;
        assert_eq!(r.outcome, RunOutcome::FailedAt(3));
        assert_eq!(r.steps[1].detail, "exit 1, wanted 0");
        assert_eq!(r.steps_run(), 3);
        assert!(r.text().contains("stopped: step 3 failed"));
    }

    #[tokio::test(start_paused = true)]
    async fn retries_then_passes() {
        let mut s = step(1, json!({}), exit0());
        s.step.retries = 2;
        s.step.retry_delay_secs = 30;
        let f = Fake(
            Mutex::new(vec![ok(1, ""), ok(1, ""), ok(0, "")]),
            Mutex::default(),
        );
        let r = run(&plan(vec![s]), &f, &Scrubber::default(), &never).await;
        assert_eq!(r.outcome, RunOutcome::Succeeded);
        assert_eq!(r.steps[0].attempts, 3);
    }

    #[tokio::test(start_paused = true)]
    async fn every_check_kind() {
        let o = StepOutcome {
            ok: true,
            exit: Some(0),
            text: r#"[{"State":{"Running":true}}]"#.into(),
        };
        let pass = |c: Check| evaluate(&c, &o).is_ok();
        assert!(pass(Check::Word(CheckWord::None)));
        assert!(pass(Check::Expect(Expect {
            output_contains: Some("Running".into()),
            ..Expect::default()
        })));
        assert!(pass(Check::Expect(Expect {
            output_matches: Some("true".into()),
            ..Expect::default()
        })));
        assert!(pass(Check::Expect(Expect {
            json: Some(JsonCheck {
                path: "0.State.Running".into(),
                equals: json!(true)
            }),
            ..Expect::default()
        })));
        assert!(!pass(Check::Expect(Expect {
            json: Some(JsonCheck {
                path: "0.State.Running".into(),
                equals: json!(false)
            }),
            ..Expect::default()
        })));
        let failed = StepOutcome {
            ok: false,
            ..o.clone()
        };
        assert_eq!(
            evaluate(&Check::Word(CheckWord::None), &failed),
            Err("the tool call failed".into())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn captures_refuse_secrets_and_multiline_values() {
        let s = Scrubber::new(&[("pw", "hunter2-secret")]);
        assert_eq!(
            capture("regex:v=(\\S+)", "v={{secret:pw}}", &Scrubber::default()),
            Err("the captured value contains \"{{\"".into())
        );
        assert_eq!(
            capture("regex:pw=(\\S+)", "pw=hunter2-secret", &s),
            Err("the captured value contains a secret".into())
        );
        assert!(capture("regex:(?s)(a.*b)", "a\nb", &Scrubber::default()).is_err());
        assert_eq!(
            capture("json:x.y", r#"{"x":{"y":7}}"#, &Scrubber::default()),
            Ok("7".into())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_stops_before_the_next_step() {
        let f = Fake(Mutex::new(vec![ok(0, "")]), Mutex::default());
        let yes = || true;
        let r = run(
            &plan(vec![step(1, json!({}), exit0())]),
            &f,
            &Scrubber::default(),
            &yes,
        )
        .await;
        assert_eq!(r.outcome, RunOutcome::CancelledAt(1));
        assert!(f.1.lock().unwrap().is_empty());
    }

    #[test]
    fn output_tail_is_the_end_and_scrubbed() {
        let long = format!("{}END", "x".repeat(5000));
        assert!(tail(&long).ends_with("END") && tail(&long).len() <= OUTPUT_TAIL_BYTES);
    }
}
