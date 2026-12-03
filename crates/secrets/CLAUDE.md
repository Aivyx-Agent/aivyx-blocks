# CLAUDE.md

> **Part of [aivyx-blocks](../../README.md).** Run commands from the repo root with `-p aivyx-secrets` (e.g. `cargo test -p aivyx-secrets`). CI, LICENSE and `deny.toml` are the workspace's, at the root; this crate has none of its own.

This file provides guidance to Claude Code (claude.ai/code) when working
with code in this repository.

## What this is

`aivyx-secrets` is the shared logic for secret handles in agent tool calls:
the model writes `{{secret:NAME}}`, the product substitutes the value at
dispatch into tools the secret is bound to, and scrubs it from the output.
Used by `aivyx-pa` and `aivyx-coder` (pinned by `rev`). This crate has no
storage, capability or audit model of its own: each product supplies
those and calls `resolve` from its one dispatch point. See `README.md`.

## Build, test, lint

```sh
cargo build -p aivyx-secrets
cargo test -p aivyx-secrets
cargo clippy -p aivyx-secrets --all-targets -- -D warnings
cargo fmt -p aivyx-secrets
```

One crate of the aivyx-blocks workspace. Single test: `cargo test <test_name>`.

## Modules

| module       | role |
|--------------|------|
| `handle`     | handle syntax, name validation, `find_handles`, `MIN_VALUE_LEN` |
| `binding`    | `Binding`, `SecretTarget`, tool/target matching |
| `scrub`      | `Scrubber`: values (and common encodings) back to handles |
| `store`      | `SecretValue`, `SecretInfo`, `SecretStore`, `MemoryStore`, `prompt_block` |
| `substitute` | `resolve`, `Resolved`, `Refusal`: check then substitute |

## Rules

- Unix-first path rules: bindings match POSIX-style paths; path globs are
  segment-aware and non-canonical paths are refused. Do not add path
  normalisation in `resolve`.
- Substitution touches string values only, never object keys.
- Never enable `serde_json`'s `preserve_order` feature.
- Values must never reach `Debug`, `Display` or logs (`Resolved`'s `Debug`
  is hand-written for this reason).
