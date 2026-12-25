# CLAUDE.md

`aivyx-blocks`: the shared building blocks of `aivyx-pa` and `aivyx-coder`,
one Cargo workspace with one version. Each crate was its own repository
until 1.0.0 (history imported, old repos archived). Spec:
`aivyx-ecosystem/docs/superpowers/specs/2026-12-04-aivyx-blocks-design.md`.

## Commands

```sh
cargo build --workspace
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all --check
cargo deny check
cargo test -p aivyx-secrets          # one crate
```

Needs `libpcsclite` (yubi, pack's `yubikey` feature). `aivyx-confine`'s
tests bind Unix sockets under `crates/confine/target/`, so a checkout path
longer than about 50 characters makes three of them fail (socket paths are
limited to 108 bytes).

## Crates

Read a crate's own `CLAUDE.md` before changing it; its "never weaken"
rules still apply.

| Crate | Guide |
|---|---|
| `aivyx-broker` | `crates/broker/CLAUDE.md` |
| `aivyx-checkpoint` | `crates/checkpoint/CLAUDE.md` |
| `aivyx-confine` | `crates/confine/CLAUDE.md` |
| `aivyx-fieldnotes` | `crates/fieldnotes/CLAUDE.md` |
| `aivyx-injection-guard` | `crates/injection-guard/CLAUDE.md` |
| `aivyx-kvcache` | `crates/kvcache/CLAUDE.md` |
| `aivyx-line` | `crates/line/CLAUDE.md` |
| `aivyx-models` | `crates/models/CLAUDE.md` |
| `aivyx-pack` | `crates/pack/CLAUDE.md` |
| `aivyx-playbooks` | `crates/playbooks/CLAUDE.md` |
| `aivyx-recall` | `crates/recall/CLAUDE.md` |
| `aivyx-route` | `crates/route/CLAUDE.md` |
| `aivyx-secrets` | `crates/secrets/CLAUDE.md` |
| `aivyx-skills` | `crates/skills/CLAUDE.md` |
| `aivyx-stack` | `crates/stack/CLAUDE.md` |
| `aivyx-stencil`, `toolbench` | `docs/repos/toolbench/CLAUDE.md` |
| `aivyx-vision-core`, `-mold`, `-svg` | `docs/repos/vision/CLAUDE.md` |
| `aivyx-yubi` | `crates/yubi/CLAUDE.md` |

## Rules

- Blocks depend on each other with `{ workspace = true }`, never a git pin:
  each block exists once in any graph.
- One version for every crate (`[workspace.package] version`). Releasing:
  bump it, add a `## X.Y.Z` section to `CHANGELOG.md` with an
  `### aivyx-<crate>` subsection per changed crate, tag `vX.Y.Z`, push.
  Consumers (aivyx-pa, aivyx-coder, the bench) pin the tag for every block.
- This repo MUST stay public: consumers fetch it by git.
- Never rewrite history here (no filter-repo, no force-push; the default
  branch is protected).
- Licence wording: source-available, BUSL-1.1 — never "open source".
- Commits signed off (`git commit -s`).
