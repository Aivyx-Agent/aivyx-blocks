# aivyx-models

The model registry shared by Aivyx PA, aivyx-coder and coder-bench: one
entry per local model with what it is served as, its maximum context, its
capabilities, the reasoning-effort values its chat template accepts and
how the ecosystem's scale (off, low, medium, high, max) maps onto them,
plus its recommended samplers and files for deployment tooling.

The built-in catalog (`src/catalog.toml`) holds the models the ecosystem
has measured. An operator file, `$XDG_CONFIG_HOME/aivyx/models.toml` by
convention (each product passes its own path), adds models or overrides
fields of built-in ones, in the same format:

    [[model]]
    id = "qwen4-35b-a3b-ud-q4_k_xl"
    context_max = 131072

Source-available under BUSL-1.1 (see the repository's `LICENSE`).
