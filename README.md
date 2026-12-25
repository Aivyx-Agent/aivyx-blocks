# aivyx-blocks

The shared building blocks of [Aivyx PA](https://github.com/Aivyx-Agent/aivyx-pa)
and [aivyx-coder](https://github.com/Aivyx-Agent/aivyx-coder): one Cargo
workspace, one version, one tag.

Source-available under the Business Source License 1.1 (see `LICENSE`).

## Crates

| Directory | Package | What it is |
|---|---|---|
| [`crates/broker`](crates/broker) | `aivyx-broker` | A loopback-only daemon coordinating GPU-slot access across local processes sharing one llama-server |
| [`crates/checkpoint`](crates/checkpoint) | `aivyx-checkpoint` | Git-ref checkpoint and rollback for agent tool calls, without touching HEAD, the index or the worktree |
| [`crates/confine`](crates/confine) | `aivyx-confine` | OS-level confinement (Landlock + seccomp-bpf) for spawned commands |
| [`crates/fieldnotes`](crates/fieldnotes) | `aivyx-fieldnotes` | Operator-approved facts about named targets, proposed by the model with a cited tool output |
| [`crates/injection-guard`](crates/injection-guard) | `aivyx-injection-guard` | A heuristic prompt-injection tripwire for untrusted input |
| [`crates/kvcache`](crates/kvcache) | `aivyx-kvcache` | Local KV-cache persistence and sharing for local LLM serving |
| [`crates/line`](crates/line) | `aivyx-line` | The interface model: jobs as strips around a now line, the palette, terminal widgets |
| [`crates/models`](crates/models) | `aivyx-models` | The model registry: local-model facts and reasoning-effort mapping |
| [`crates/pack`](crates/pack) | `aivyx-pack` | The signed `.aivyxpack` bundle format, and the `aivyx-pack` publisher CLI |
| [`crates/playbooks`](crates/playbooks) | `aivyx-playbooks` | Frozen, checked tool-call sequences that run without the model |
| [`crates/recall`](crates/recall) | `aivyx-recall` | A storage-agnostic cross-session memory substrate |
| [`crates/route`](crates/route) | `aivyx-route` | Task-aware model routing: capability matching, tiering, discovery |
| [`crates/secrets`](crates/secrets) | `aivyx-secrets` | Secret handles (`{{secret:NAME}}`) substituted at dispatch and scrubbed from output |
| [`crates/skills`](crates/skills) | `aivyx-skills` | A default library of `SKILL.md`-format skills |
| [`crates/stack`](crates/stack) | `aivyx-stack` | Writes the local compose stack from the model registry; checks and downloads model files |
| [`crates/stencil`](crates/stencil) | `aivyx-stencil` | Grammar-constrained tool calls for local models |
| [`crates/toolbench`](crates/toolbench) | `toolbench` | A tool-call reliability benchmark for local model servers |
| [`crates/vision-core`](crates/vision-core) | `aivyx-vision-core` | The generation-provider contract of the vision toolset |
| [`crates/vision-mold`](crates/vision-mold) | `aivyx-vision-mold` | Image generation through an operator-run `mold serve` |
| [`crates/vision-svg`](crates/vision-svg) | `aivyx-vision-svg` | LLM-prompted SVG generation, sanitized before return |
| [`crates/yubi`](crates/yubi) | `aivyx-yubi` | Ed25519 signing with a YubiKey's OpenPGP card applet |

The vision and toolbench repos' own guides are in [`docs/repos/`](docs/repos).

## Using a crate

```toml
[dependencies]
aivyx-secrets = { git = "https://github.com/Aivyx-Agent/aivyx-blocks", tag = "v1.0.0" }
```

Every crate in a tag is built and tested together, so pin every block you
use to the same tag.

## Installing the tools

```sh
cargo install --git https://github.com/Aivyx-Agent/aivyx-blocks --tag v1.0.0 aivyx-pack    # pack publisher
cargo install --git https://github.com/Aivyx-Agent/aivyx-blocks --tag v1.0.0 aivyx-broker  # GPU-slot broker
cargo install --git https://github.com/Aivyx-Agent/aivyx-blocks --tag v1.0.0 toolbench     # run it from crates/toolbench
```

## Building

```sh
cargo build --workspace
cargo test --workspace
```

`aivyx-yubi` and `aivyx-pack` need the PC/SC headers (`libpcsclite-dev` on
Debian/Ubuntu, `pcsclite` on Arch). `aivyx-confine`'s sandbox backend is
Linux-only; on other platforms it compiles to a no-op confiner.

## History

Each crate was its own repository until 1.0.0. Their full histories were
imported here (`git log crates/<dir>` reaches back to each crate's first
commit), and their tags kept with a prefix (`secrets-v0.1.1`,
`route-v0.3.1`, …). The old repositories are archived and read-only.
