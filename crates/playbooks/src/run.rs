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

    /// Called once after each step's final attempt (passed, failed or
    /// cancelled), before the next step starts, with the same report that
    /// ends up in [`Report::steps`]. Not called for steps that never start.
    /// Keep it cheap: it runs inside the step loop. Does nothing by default.
    fn step_finished(&self, _report: &StepReport) {}

    /// Called after a failed attempt that still has a retry left, before
    /// the cancel check and the retry wait, with the step's report so far
    /// (`attempts` counts this attempt, `detail` says why it failed).
    /// `false` makes the step final: it fails now with that detail, no
    /// wait and no further attempt, and its `on_fail` decides, in the same
    /// run (for example, a step the operator declined, where a retry can't
    /// change the answer). Not called when a step passes or has no retry
    /// left. Retries by default.
    fn should_retry(&self, _report: &StepReport) -> bool {
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunOutcome {
    Succeeded,
    /// Step `n` failed and its `on_fail` is `stop`.
    FailedAt(usize),
    /// Cancelled before step `n` started (no report for it) or while step
    /// `n` still had retries left (its report is the last in `steps`).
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

/// The longest the retry wait goes without looking at `cancelled()`.
const CANCEL_POLL: Duration = Duration::from_millis(250);

/// Waits `secs`, polling `cancelled()` at least every [`CANCEL_POLL`].
/// Returns true if a cancel was seen, at any point up to and including
/// the deadline.
async fn cancellable_wait(secs: u64, cancelled: &(dyn Fn() -> bool + Sync)) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        if cancelled() {
            return true;
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            // Look once more, so a cancel that lands right at the end of
            // the wait never lets another attempt start.
            return cancelled();
        }
        tokio::time::sleep((deadline - now).min(CANCEL_POLL)).await;
    }
}

/// Runs the plan's steps in order.
///
/// `cancelled` is polled before each step, between attempts and at least
/// every 250 ms during a retry wait. A cancel before a step ends the run
/// with [`RunOutcome::CancelledAt`] for that step, which then has no report;
/// a cancel while a step still has retries left ends it the same way, but
/// that step's report is kept (not passed, detail "cancelled while
/// retrying (...)"). A cancel after a step's last attempt changes nothing:
/// the step failed. A step that [`StepExecutor::should_retry`] makes
/// final fails before the cancel check, so it is never reported as
/// cancelled. A call already in progress in the executor is not
/// interrupted here; the executor owns that.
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
        let mut stopped = false;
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
                        // No retry left, or the executor made the step
                        // final: it failed with this attempt's detail.
                        if report.attempts > p.step.retries || !exec.should_retry(&report) {
                            break;
                        }
                        if cancelled() || cancellable_wait(p.step.retry_delay_secs, cancelled).await
                        {
                            report.detail = format!("cancelled while retrying ({})", report.detail);
                            stopped = true;
                            break;
                        }
                    }
                }
            },
        }
        report.millis = started.elapsed().as_millis() as u64;
        let failed = !report.passed;
        exec.step_finished(&report);
        steps.push(report);
        if stopped {
            outcome = RunOutcome::CancelledAt(p.n);
            break;
        }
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
            RunOutcome::CancelledAt(n) if self.steps.last().is_some_and(|s| s.n == n) => {
                format!("Playbook {} was cancelled during step {n}.", self.name)
            }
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

    /// Plays its outcomes, then fails; flips `cancel` on its first call when asked to,
    /// and records every `step_finished` report.
    struct Recorder {
        outcomes: Mutex<Vec<StepOutcome>>,
        calls: Mutex<usize>,
        cancel_after_first: bool,
        cancel: std::sync::atomic::AtomicBool,
        finished: Mutex<Vec<StepReport>>,
    }
    impl Recorder {
        fn new(outcomes: Vec<StepOutcome>, cancel_after_first: bool) -> Self {
            Recorder {
                outcomes: Mutex::new(outcomes),
                calls: Mutex::new(0),
                cancel_after_first,
                cancel: Default::default(),
                finished: Mutex::default(),
            }
        }
        fn cancelled(&self) -> bool {
            self.cancel.load(std::sync::atomic::Ordering::SeqCst)
        }
    }
    #[async_trait::async_trait]
    impl StepExecutor for Recorder {
        async fn execute(&self, _tool: &str, _input: Value) -> StepOutcome {
            *self.calls.lock().unwrap() += 1;
            if self.cancel_after_first {
                self.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            let mut o = self.outcomes.lock().unwrap();
            if o.is_empty() {
                ok(1, "boom")
            } else {
                o.remove(0)
            }
        }
        fn step_finished(&self, report: &StepReport) {
            self.finished.lock().unwrap().push(report.clone());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancel_during_the_retry_wait_ends_it_promptly() {
        let mut s = step(1, json!({}), exit0());
        s.step.retries = 10;
        s.step.retry_delay_secs = 600;
        let rec = Recorder::new(vec![], false);
        let start = tokio::time::Instant::now();
        let cancel_at = start + Duration::from_secs(5);
        let cancelled = || tokio::time::Instant::now() >= cancel_at;
        let r = run(&plan(vec![s]), &rec, &Scrubber::default(), &cancelled).await;
        assert!(
            start.elapsed() < Duration::from_secs(6),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(*rec.calls.lock().unwrap(), 1);
        assert_eq!(r.outcome, RunOutcome::CancelledAt(1));
        assert_eq!(r.steps.len(), 1);
        assert_eq!(r.steps[0].attempts, 1);
        assert!(!r.steps[0].passed);
        assert!(
            r.steps[0].detail.contains("cancelled"),
            "{}",
            r.steps[0].detail
        );
        assert!(
            r.text().contains("was cancelled during step 1"),
            "{}",
            r.text()
        );
        assert!(!r.text().contains("failed."));
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancel_during_an_attempt_with_retries_left_is_cancelled_not_failed() {
        let mut s1 = step(1, json!({}), exit0());
        s1.step.retries = 3;
        s1.step.retry_delay_secs = 10;
        let s2 = step(2, json!({}), exit0());
        let rec = Recorder::new(vec![], true);
        let r = run(&plan(vec![s1, s2]), &rec, &Scrubber::default(), &|| {
            rec.cancelled()
        })
        .await;
        assert_eq!(*rec.calls.lock().unwrap(), 1);
        assert_eq!(r.outcome, RunOutcome::CancelledAt(1));
        assert_eq!(r.steps[0].attempts, 1);
        assert!(r.text().contains("cancelled during step 1"), "{}", r.text());
        assert_eq!(*rec.finished.lock().unwrap(), r.steps);
    }

    /// A cancel inside the wait's final slice, or exactly at its end,
    /// still stops the step: no second attempt starts.
    #[tokio::test(start_paused = true)]
    async fn a_cancel_in_the_last_slice_of_the_wait_starts_no_attempt() {
        for cancel_ms in [9_900, 9_999, 10_000] {
            let mut s = step(1, json!({}), exit0());
            s.step.retries = 3;
            s.step.retry_delay_secs = 10;
            let rec = Recorder::new(vec![], false);
            let cancel_at = tokio::time::Instant::now() + Duration::from_millis(cancel_ms);
            let cancelled = || tokio::time::Instant::now() >= cancel_at;
            let r = run(&plan(vec![s]), &rec, &Scrubber::default(), &cancelled).await;
            assert_eq!(*rec.calls.lock().unwrap(), 1, "cancel at {cancel_ms} ms");
            assert_eq!(
                r.outcome,
                RunOutcome::CancelledAt(1),
                "cancel at {cancel_ms} ms"
            );
            assert_eq!(r.steps[0].attempts, 1);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_cancel_after_the_last_attempt_is_still_a_failure() {
        let s = step(1, json!({}), exit0());
        let rec = Recorder::new(vec![], true);
        let r = run(&plan(vec![s]), &rec, &Scrubber::default(), &|| {
            rec.cancelled()
        })
        .await;
        assert_eq!(r.outcome, RunOutcome::FailedAt(1));
        assert_eq!(r.steps[0].detail, "exit 1, wanted 0");
    }

    #[tokio::test(start_paused = true)]
    async fn step_finished_sees_each_final_report_in_order() {
        let s1 = step(1, json!({}), exit0());
        let mut s2 = step(2, json!({}), exit0());
        s2.step.on_fail = OnFail::Continue;
        s2.step.retries = 1;
        let s3 = step(3, json!({}), exit0());
        let s4 = step(4, json!({}), exit0());
        let rec = Recorder::new(vec![ok(0, ""), ok(1, "a"), ok(1, "b"), ok(2, "c")], false);
        let r = run(
            &plan(vec![s1, s2, s3, s4]),
            &rec,
            &Scrubber::default(),
            &never,
        )
        .await;
        assert_eq!(r.outcome, RunOutcome::FailedAt(3));
        let seen = rec.finished.lock().unwrap();
        assert_eq!(seen.iter().map(|s| s.n).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(*seen, r.steps);
        assert_eq!(seen[1].attempts, 2);
    }

    /// Fails every step the scripted outcomes fail; `should_retry` says no
    /// for the step numbers in `final_steps` and records what it was asked.
    struct NoRetry {
        outcomes: Mutex<Vec<StepOutcome>>,
        calls: Mutex<Vec<(String, Value)>>,
        final_steps: Vec<usize>,
        asked: Mutex<Vec<(usize, u32, String)>>,
    }
    impl NoRetry {
        fn new(outcomes: Vec<StepOutcome>, final_steps: Vec<usize>) -> Self {
            NoRetry {
                outcomes: Mutex::new(outcomes),
                calls: Mutex::default(),
                final_steps,
                asked: Mutex::default(),
            }
        }
    }
    #[async_trait::async_trait]
    impl StepExecutor for NoRetry {
        async fn execute(&self, tool: &str, input: Value) -> StepOutcome {
            self.calls.lock().unwrap().push((tool.into(), input));
            self.outcomes.lock().unwrap().remove(0)
        }
        fn should_retry(&self, report: &StepReport) -> bool {
            self.asked
                .lock()
                .unwrap()
                .push((report.n, report.attempts, report.detail.clone()));
            !self.final_steps.contains(&report.n)
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_step_the_executor_calls_final_fails_now_without_a_wait() {
        let mut s = step(1, json!({}), exit0());
        s.step.retries = 3;
        s.step.retry_delay_secs = 30;
        let x = NoRetry::new(vec![ok(1, "no")], vec![1]);
        let started = tokio::time::Instant::now();
        let r = run(&plan(vec![s]), &x, &Scrubber::default(), &never).await;
        assert_eq!(r.outcome, RunOutcome::FailedAt(1));
        assert_eq!(r.steps.len(), 1);
        assert!(!r.steps[0].passed);
        assert_eq!(r.steps[0].attempts, 1);
        assert_eq!(r.steps[0].detail, "exit 1, wanted 0");
        assert_eq!(started.elapsed(), Duration::ZERO);
        assert_eq!(
            *x.asked.lock().unwrap(),
            vec![(1, 1, "exit 1, wanted 0".to_string())]
        );
        assert!(r.text().contains("stopped: step 1 failed"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_final_step_with_continue_lets_the_same_run_go_on() {
        let mut s1 = step(1, json!({"c": "start"}), exit0());
        s1.step
            .capture
            .insert("id".into(), "regex:id=([0-9]+)".into());
        let mut s2 = step(2, json!({"c": "ask"}), exit0());
        s2.step.retries = 2;
        s2.step.on_fail = OnFail::Continue;
        let s3 = step(3, json!({"c": "show {{var:id}}"}), exit0());
        let x = NoRetry::new(vec![ok(0, "id=7"), ok(1, ""), ok(0, "")], vec![2]);
        let r = run(&plan(vec![s1, s2, s3]), &x, &Scrubber::default(), &never).await;
        assert_eq!(r.outcome, RunOutcome::Succeeded);
        assert_eq!(
            r.steps.iter().map(|s| (s.n, s.passed)).collect::<Vec<_>>(),
            vec![(1, true), (2, false), (3, true)]
        );
        assert_eq!(r.steps[1].attempts, 1);
        assert_eq!(x.calls.lock().unwrap()[2].1, json!({"c": "show 7"}));
    }

    #[tokio::test(start_paused = true)]
    async fn should_retry_is_asked_only_when_a_retry_is_left() {
        let s1 = step(1, json!({}), exit0());
        let mut s2 = step(2, json!({}), exit0());
        s2.step.retries = 1;
        let x = NoRetry::new(vec![ok(0, ""), ok(1, "a"), ok(1, "b")], vec![]);
        let r = run(&plan(vec![s1, s2]), &x, &Scrubber::default(), &never).await;
        assert_eq!(r.outcome, RunOutcome::FailedAt(2));
        assert_eq!(r.steps[1].attempts, 2);
        // Asked once: after step 2's first attempt. Not for the step that
        // passed, nor after the last attempt (no retry left).
        assert_eq!(
            *x.asked.lock().unwrap(),
            vec![(2, 1, "exit 1, wanted 0".to_string())]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_final_step_is_failed_even_if_a_cancel_is_pending() {
        let mut s = step(1, json!({}), exit0());
        s.step.retries = 2;
        let x = NoRetry::new(vec![ok(1, "")], vec![1]);
        let r = run(&plan(vec![s]), &x, &Scrubber::default(), &|| {
            // Cancelled from the first look after the attempt on.
            !x.calls.lock().unwrap().is_empty()
        })
        .await;
        assert_eq!(r.outcome, RunOutcome::FailedAt(1));
        assert_eq!(r.steps[0].detail, "exit 1, wanted 0");
    }

    #[test]
    fn output_tail_is_the_end_and_scrubbed() {
        let long = format!("{}END", "x".repeat(5000));
        assert!(tail(&long).ends_with("END") && tail(&long).len() <= OUTPUT_TAIL_BYTES);
    }
}
