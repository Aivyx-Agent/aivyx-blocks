# CLAUDE.md

> **Part of [aivyx-blocks](../../README.md).** Run commands from the repo root with `-p aivyx-playbooks` (e.g. `cargo test -p aivyx-playbooks`). CI, LICENSE and `deny.toml` are the workspace's, at the root; this crate has none of its own.

`aivyx-playbooks`: the playbook format, validation, placeholders, the
approval text, the step loop (checks, retries, captures, reports) and
freezing, shared by `aivyx-pa` and `aivyx-coder` (pinned by rev). No I/O:
products supply the step executor, files, field notes and the scrubber.
Spec: `aivyx-ecosystem/docs/superpowers/specs/2026-12-03-playbooks-design.md`.

```sh
cargo test -p aivyx-playbooks
cargo clippy -p aivyx-playbooks --all-targets -- -D warnings
cargo fmt -p aivyx-playbooks --check
cargo deny check
```

| File | Owns |
|---|---|
| `src/model.rs` | the TOML types, limits, `Playbook::from_toml` |
| `src/template.rs` | `{{kind:body}}` placeholders |
| `src/validate.rs` | `Problem`, `Playbook::validate` |
| `src/plan.rs` | `Plan`, `Refusal`, `Playbook::plan`, `Plan::approval_text` |
| `src/run.rs` | `StepExecutor`, `run`, checks, captures, `Report` |
| `src/freeze.rs` | `freeze` |

Never weaken:
- No secret value in a report: output tails are scrubbed, captures that
  the scrubber would change are refused.
- No substituted value (param, note, capture) may contain `{{`.
- `check = "TODO"` never validates; a step without a check doesn't parse.
- Capture limits (one line, ≤ 256 chars) and retry limits.

Commits signed off (`git commit -s`). Licence wording: source-available,
BUSL-1.1 — never "open source".
