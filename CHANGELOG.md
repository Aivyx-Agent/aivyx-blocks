# Changelog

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
