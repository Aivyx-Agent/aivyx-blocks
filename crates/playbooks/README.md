# aivyx-playbooks

Playbooks for agents: frozen, checked tool-call sequences that run without
the model. Used by [aivyx-pa](https://github.com/Aivyx-Agent/aivyx-pa) and
[aivyx-coder](https://github.com/Aivyx-Agent/aivyx-coder).

A task the agent has done once — deploy a compose stack, rotate a log, set
up a project — normally has to be reasoned through again by the model next
time. A playbook replays the proven sequence instead: ordered steps, each
with a check, parameters for what changes between runs, and values passed
from step to step through validated captures.

Source-available under the Business Source License 1.1 (see `LICENSE`).

## The format

```toml
name = "deploy-uptime-kuma"            # = the file stem
description = "Deploy Uptime Kuma to a host's compose root"
unattended = false                      # may scheduled / autonomous runs use it?

[[param]]
name = "target"
pattern = "[a-z0-9][a-z0-9._-]{0,63}"   # optional, anchored

[[step]]
tool = "shell.exec"
input = { command = "ssh {{note:target.ssh_user}}@{{note:target.address}} mkdir -p /srv/kuma" }
check = { exit = 0 }

[[step]]
tool = "shell.exec"
input = { command = "ssh {{note:target.address}} docker compose -f /srv/kuma/compose.yml up -d" }
check = { exit = 0, output_contains = "Started" }
capture = { container = "regex:([0-9a-f]{12})" }
retries = 3
retry_delay_secs = 10

[[step]]
tool = "shell.exec"
input = { command = "ssh {{note:target.address}} docker inspect {{var:container}}" }
check = { json = { path = "0.State.Running", equals = true } }
on_fail = "stop"                        # or "continue"
```

**Placeholders** (in input strings):

| Placeholder | Filled from | When |
|---|---|---|
| `{{param:p}}` | a declared `[[param]]`, given at run time | planning |
| `{{note:T.key}}` | a field-note fact; `T` is a param (its value names the target) or a literal target | planning |
| `{{var:v}}` | a value an earlier step captured | just before the step runs |
| `{{secret:NAME}}` | a secret handle — never resolved here | by the product, at dispatch |

A param, note or captured value that contains `{{` is refused, so no
substituted value can bring in a secret handle the operator didn't see.

**Checks:** any of `exit`, `output_contains`, `output_matches` (a regex) and
`json = { path, equals }`; all given must hold. Every step needs one;
`check = "none"` opts out explicitly. A failed tool call fails its step
whatever the check.

**Captures:** `capture = { name = "regex:…" | "json:path" }` (the regex's
first group, or the whole match). A captured value must be one line, at
most 256 characters, free of `{{`, and unchanged by the secret scrubber,
otherwise the step fails.

**Limits:** file ≤ 64 KB, 1–50 steps, `retries` ≤ 10, at most 600 s of
retry waits per step.

## Using it

```rust
let pb = Playbook::from_toml(&text, "deploy-uptime-kuma")?;
let problems = pb.validate(&|tool| known(tool), &|target| visible(target));
let plan = pb.plan(&problems, &params, &|target, key| note(target, key))?;
// Ask the operator once, showing plan.approval_text().
let report = aivyx_playbooks::run(&plan, &executor, &scrubber, &|| cancelled()).await;
println!("{}", report.text());
```

The product implements `StepExecutor`, running each step through its own
normal dispatch (permission checks, audit, sandbox, secret substitution and
scrubbing). The single approval replaces only the per-step prompt.
Its optional `step_finished(&report)` is called once after each step's
final attempt (passed, failed or cancelled), before the next step starts,
with the report that ends up in `Report::steps` — for example to write an
audit event per step as it finishes rather than after the run.
Its optional `should_retry(&report)` is asked after a failed attempt that
still has a retry left; `false` makes the step final, so it fails now with
no wait and its `on_fail` decides, in the same run — for example a step
the operator declined, where a retry can't change the answer.

`cancelled` is checked before each step, between attempts and at least
every 250 ms during a retry wait, so a cancel never waits out a retry
delay. A cancel while a step still has retries left ends the run as
`CancelledAt(n)` with that step's report kept ("cancelled during step
n"); a cancel before a step starts gives `CancelledAt(n)` with no report
for it ("cancelled before step n").

`freeze(name, description, &calls)` turns tool calls a session made into a
draft whose steps all carry `check = "TODO"` — a value that never validates —
so a draft cannot run until someone writes each check.

## Known limitations

- No branching, loops or rollback steps; a playbook can't call another.
- Captures are text; JSON paths support object keys and array indexes only.
- Checks see the output the product hands back, which the product has
  already scrubbed of secrets.
