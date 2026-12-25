# Changelog

## 1.3.0

### aivyx-line
- New crate: the interface model shared by both products. `Line` keeps jobs (`Strip`) in order around now: planned above, waiting for the operator on the line, running and finished below, with finished work folded. `rest_on` names the strip that is open when nothing is chosen (the reply being written); choosing a fold lists its strips, and `unfold` puts them back. No dependencies, no I/O, builds for wasm32.
- `palette`: the colours for dark, light and the terminal's own theme, in true colour and 256 colours, and `Depth::detect` for `NO_COLOR`, `COLORTERM` and `TERM`.
- `tui` feature: `LineView` and `InputBox` for ratatui 0.30. Text is drawn with control, invisible and direction-changing characters written out, so a strip can't look like something it isn't.

## 1.2.5

### aivyx-playbooks
- `StepExecutor::should_retry(&StepReport) -> bool`, `true` by default: asked after a failed attempt that still has a retry left, before the cancel check and the retry wait. `false` makes the step final: it fails now with that attempt's detail, no wait and no further attempt, and its `on_fail` decides in the same run. A product can stop retrying a step whose failure a retry can't change (such as one the operator declined) without ending the run as cancelled.

## 1.2.4

### aivyx-playbooks
- A cancel during a retry wait ends it within 250 ms (it waited out the whole delay, up to 600 s), and no further attempt starts.
- A cancel while a step still has retries left ends the run as `CancelledAt(n)` with that step's report ("cancelled during step n"); it was reported as "step n failed".
- `StepExecutor::step_finished(&StepReport)`, a default no-op: called once after each step's final attempt, before the next step, with the report that ends up in `Report::steps`.

### aivyx-kvcache
- The `rusqlite` range is `>=0.40.2, <0.44`, so a build that needs rusqlite 0.43 (aivyx-pa on matrix-sdk 0.21) resolves with kvcache. The code is unchanged and its tests pass on 0.40.2, 0.41, 0.42 and 0.43.

### aivyx-stack
- A model download that receives no data for 90 s now fails (it hung forever), with an error that names the URL and says the partial file is kept; the next `models --download` resumes from it. There is still no total timeout. `download::STALL_TIMEOUT` and `download_missing_with` (the timeout as a parameter) are new.
- The README says that with `[ports] bind = "all"` the port is published on IPv6 too, so a service on a host whose container network has IPv6 must listen on `::` (for aivyx-pa, `[studio] host = "::"`).

## 1.2.3

### aivyx-stack
- `[strata] key_file` names the Strata API key file (default `./secrets/strata_api_key`), so a stack run by another tool (such as TrueNAS) can use an absolute path.
- `[ports] bind` takes an IPv4 or IPv6 address (IPv6 is bracketed in compose) or `all`, which publishes the Studio on every address in both families; anything else is refused.
- `generate` warns on stderr when it creates a new pa passphrase while pa's data already exists (a folder with files in it, or a named volume the engine has): pa cannot open that data with a new passphrase.
- `generate --stdout` names on stderr each secret file still missing, and warns when a secret path is relative or starts with `~`.

### aivyx-models
- The commit-pin rule for Hugging Face sources matches the host in any case and also covers `hf.co` and `www.`.

## 1.2.2

### aivyx-models
- A reasoning `map` must send a scale level the template also takes to itself (`low = "low"` when `low` is in `values`), so resolving an already-resolved value gives the same value.
- `served_as` refuses a blank model ID and the same ID listed twice in one entry.

### aivyx-route
- `merge_with_registry` documents that registry facts match by model ID on any endpoint.

## 1.2.1

### aivyx-stack
- coder's generated config folder is mounted whole, so coder can write its log there (the single-file mount stopped coder at start-up).
- A download the server ends early keeps its `.part`, so the next `models --download` resumes it (it was deleted and started over).
- A dropped download's error says the partial file is kept and how to resume; a download never writes past the registry size (a longer body is an error and the `.part` is removed).

## 1.2.0

### aivyx-models
- Per-engine serving tables (`[model.serve.llamacpp]`, `[model.serve.strata]`), a file `role` (`mmproj`) and download `source`s, pinned to a commit, for the three catalog models; the 9B lists its vision projector.
- `operator_file()` / `operator_file_from()`: the shared `~/.config/aivyx/models.toml` path rule.
- Clients built on 1.1.x refuse an operator file that uses the new tables; pa and coder take 1.2.0 before their registry release.

### aivyx-stack (new)
- `aivyx-stack check | generate | models`: writes a machine's compose stack (model server, aivyx-pa, aivyx-coder) from the registry and a `stack.toml`; secret files instead of plain environment values; resumable, sha256-verified downloads.
- Secrets are files (the Strata API key and pa's passphrase); the Strata service gets a healthcheck that pa and coder wait for.

## 1.1.1

### aivyx-kvcache

- Accepts rusqlite 0.40 or 0.41 (`>=0.40.2, <0.42`; no code change), so
  aivyx-pa, whose matrix-sdk 0.19 still pins rusqlite 0.40, can take its
  shared crates from aivyx-blocks. Builds without that constraint keep
  0.41.

## 1.1.0

### aivyx-models (new)

- The model registry: entry types, a built-in catalog (Qwen4-35B-A3B
  UD-Q4_K_XL, Qwen3.8-27B UD-Q4_K_XL, Qwen3.5-9B Q4_K_M), an operator file
  that adds or overrides entries, lookup by served model ID, and
  reasoning-effort resolution from the scale (off, low, medium, high, max)
  onto each template's values.

### aivyx-route

- `merge_with_registry`: a model the registry serves takes its context
  window and unsettled capabilities from the registry. `merge` is
  unchanged.

### Dependencies

- serde_json 1.0.157 (RUSTSEC-2026-0649); serde 1.0.230 (1.0.229 was
  yanked).

## 1.0.0

The 15 building-block repositories become one workspace, history
included. No code changes beyond formatting and two collapsed `if`s in
`aivyx-pack`. Every crate is now version 1.0.0; before the move:

| Package | Last version |
|---|---|
| `aivyx-broker` | 0.1.0 |
| `aivyx-checkpoint` | 0.1.0 |
| `aivyx-confine` | 0.1.0 |
| `aivyx-fieldnotes` | 0.1.4 |
| `aivyx-injection-guard` | 0.1.0 |
| `aivyx-kvcache` | 0.1.2 |
| `aivyx-pack` | 0.1.0 |
| `aivyx-playbooks` | 0.1.0 |
| `aivyx-recall` | 0.1.0 |
| `aivyx-route` | 0.3.1 |
| `aivyx-secrets` | 0.1.1 |
| `aivyx-skills` | 0.1.0 |
| `aivyx-stencil` | 0.1.0 |
| `toolbench` | 0.1.0 |
| `aivyx-vision-core` | 0.1.0 |
| `aivyx-vision-mold` | 0.1.1 |
| `aivyx-vision-svg` | 0.1.0 |
| `aivyx-yubi` | 0.1.0 |

What changed in packaging:

- Blocks depend on each other through the workspace, so each is built once:
  `aivyx-pack` used `aivyx-secrets` 32a8852 and `aivyx-yubi` 6dce9d4,
  `aivyx-broker` used `aivyx-kvcache` 7c1e9fb; all now use the current code.
- Minimum Rust version 1.88 for every crate.
- One LICENSE (Licensed Work: Aivyx Blocks), `deny.toml` and CI.
- toolbench's data moved into `crates/toolbench`.

Known: `reqwest` (0.12 and 0.13) and `toml` (0.8 and 0.9) are each built
in two versions across the crates.
