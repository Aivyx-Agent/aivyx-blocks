# aivyx-stack

`aivyx-stack` writes the compose stack for one machine: a model server
(llama.cpp or Strata), aivyx-pa and, if you want it, aivyx-coder, all wired
to each other. It reads the model facts (launch flags, samplers, context
limit, reasoning levels, file sizes and hashes) from the `aivyx-models`
registry, and the machine facts (paths, GPU, ports, choices) from one short
`stack.toml`. It also checks that the model files are there and correct,
and downloads the ones that are missing.

It writes plain compose files. You still run `podman compose` or
`docker compose` yourself. The output uses only what Podman compose, Docker
compose and the TrueNAS "Install via YAML" installer all accept.

To switch models, change `model =` (and `engine =`) in `stack.toml` and run
`generate` again.

## Install

```
cargo install --git https://github.com/Aivyx-Agent/aivyx-blocks --tag v1.2.3 aivyx-stack
```

## `stack.toml`

Put it in the folder where you want `compose.yml` written. Paths are
relative to the `stack.toml` file. Values are written literally into the
compose file, and `~` means your home folder.

```toml
project = "aivyx"                    # compose project name; keeps the named volumes (default "aivyx")
model = "qwen4-35b-a3b-ud-q4_k_xl"   # an id from the model registry
engine = "strata"                    # llamacpp or strata
context = 65536                      # working context; must not exceed the model's maximum
models_dir = "~/models"              # where the model files live
engine_runtime = "podman"            # podman or docker; podman adds userns_mode: keep-id for coder
server_reasoning_effort = "high"     # optional server-side default; unset keeps the template's own

[gpu]
cdi = "nvidia.com/gpu=all"           # a CDI device; or use: uuid = "GPU-..." (a deploy.resources reservation)

[ports]                              # the whole section is optional
bind = "127.0.0.1"                   # host address the Studio is published on: an IPv4 or IPv6 address, or "all" for every address in both families (default 127.0.0.1); the model server's port, when set, is always 127.0.0.1. With `"all"` the container publishes the port on IPv6 too, so on a host whose container network has IPv6 (TrueNAS apps, for one) the service inside must listen on `::` as well (for aivyx-pa, `[studio] host = "::"`), or IPv6 connections are reset
server = 8095                        # publish the model server on this host port (default: not published)
studio = 7843                        # the Studio's host port (default 7843; 0 means not published)

[strata]                             # required when engine = "strata"
data = "~/models/strata-state"       # Strata's state folder
key_file = "./secrets/strata_api_key"   # the API key file (the default); a path, never a named volume

[pa]
image = "ghcr.io/aivyx-agent/aivyx-pa:2.4.0"   # or: build = "../aivyx-pa"
reasoning_effort = "high"            # low, medium, high, max or off; mapped to what the model takes
data = "aivyx-pa-data"               # a named volume or a path
work = "./workspace"                 # mounted at /work
passphrase_file = "./secrets/aivyx_pa_passphrase"   # the default
studio_allowed_origins = []          # extra Studio origins, when you need them
extra_volumes = []                   # more src:dst mounts, written as given

[coder]                              # optional; leave it out for no coder service
image = "ghcr.io/aivyx-agent/aivyx-coder:2.4.0"     # or: build = "../aivyx-coder"
reasoning_effort = "high"
workspace = "./workspace"
home = "./coder-home"
base_config = "./coder-home/.config/aivyx-coder/config.toml"   # an existing coder config; its other sections are kept (leave the key out to start fresh)
```

## Commands

Every command reads `stack.toml` in the current folder, or the file named
by `--stack <path>`. On any error the exit code is 1 and the message starts
with `aivyx-stack: `.

- `aivyx-stack check` validates the stack without writing anything. It
  checks that the model exists and has a serving table for the engine, that
  `context` fits, that each `reasoning_effort` resolves, and that each model
  file is present at its recorded size. It prints the resolved settings.
- `aivyx-stack generate` runs the same checks, then writes `compose.yml`,
  `coder/config.toml` and any secret file that is missing. Files are written
  atomically. It refuses to replace a `compose.yml` or coder config that
  was not written by aivyx-stack unless you pass `--force`. `--stdout`
  prints the compose file and writes nothing: it writes no secret files
  either, so create them yourself. It names on stderr each secret file
  that is missing, and warns when a secret path is relative or starts with
  `~`: compose resolves those against the folder it runs in and the HOME
  of whoever runs it, so a file pasted into another
  tool (such as TrueNAS) needs absolute `passphrase_file` and `key_file`
  paths.
- `aivyx-stack models` checks the model files: size first, then sha256.
  `--download` fetches the missing files from the registry's `source` URLs
  (resumable, hashed while it streams, moved into place only when the hash
  matches). `--full` hashes every file again instead of trusting the cache
  in `$XDG_CACHE_HOME/aivyx/stack-verified.toml` (when absolute, else
  `~/.cache/aivyx/stack-verified.toml`).

## The operator registry file

Models you add or override yourself go in `$XDG_CONFIG_HOME/aivyx/models.toml`
when `XDG_CONFIG_HOME` is absolute, else `~/.config/aivyx/models.toml`. The
file is shared with aivyx-pa and aivyx-coder and is merged over the built-in
registry.

## Where model files are found

First `<models_dir>/<family>/<quant>/<name>`, then `<models_dir>/<name>`.
Downloads use the first layout.

## Secrets

Secrets are files, never values in the compose file. `generate` creates
`secrets/aivyx_pa_passphrase` and, for Strata, `secrets/strata_api_key`
(or the files `passphrase_file` and `key_file` name):
32 random bytes, base64, mode 0600, in a folder with mode 0700. An existing
secret file is never overwritten. When `generate` creates a new pa
passphrase while pa's data is already there (a folder with files in it, or
a named volume the container engine already has), it warns on stderr: pa
cannot open existing data with a new passphrase, so a stack that replaces
an older setup should point `passphrase_file` at that setup's passphrase.
No secret is written to `compose.yml` or
the terminal. The tool writes no secret value of its own to
`coder/config.toml`, removes `[backend] api_key`, and writes the file
owner-only (mode 0600) because the other sections of `base_config` are
copied as they are. The generated `coder/` folder (created with mode 0700)
is mounted whole as coder's config folder, so coder's own log (`aivyx.log`)
also lands there.

## Reasoning efforts and paths

The containers do not see the host's `~/.config/aivyx/models.toml`: the
stack resolves each `reasoning_effort` on the host and writes the resolved
values (pa and coder both get the value the model's template accepts). A
leading `~` in a path becomes `${HOME}` in `compose.yml`, which compose
expands in the environment of whoever runs it.

## Strata

The Strata service gets a healthcheck, and aivyx-pa and aivyx-coder wait
until it is healthy before they start.

## Licence

Source-available under the Business Source License 1.1. See `LICENSE` in
the repository root.
