# aivyx-models

`cargo test -p aivyx-models`. Spec:
`aivyx-ecosystem/docs/superpowers/specs/2026-12-19-model-registry-design.md`.

Never weaken:
- `tests/catalog.rs` must pass: every built-in `map` covers the whole scale
  with values the template accepts, and no served ID appears twice.
- A catalog fact (context, template values, sha256) comes from the model
  file itself; note the date read in the catalog's header.
- No network, no async: CLIs depend on this crate cheaply.
