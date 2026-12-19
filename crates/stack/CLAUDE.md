# aivyx-stack

Writes a machine's compose stack from the model registry and `stack.toml`;
checks and downloads model files. Spec:
`aivyx-ecosystem/docs/superpowers/specs/2026-12-19-aivyx-stack-design.md`.

## Never weaken

- No secret value is written to compose.yml, coder/config.toml, stdout or
  a log; secrets are files (0600, folder 0700), never overwritten.
- `generate` refuses a file without the generated header unless `--force`.
- A download is moved into place only after its sha256 matches; a
  mismatch deletes the `.part` file.
- Downloads come only from registry `source` URLs (https, pinned to a
  commit).
- The output stays within what Podman compose, Docker compose and the
  TrueNAS installer all accept; Podman-only keys only with
  `engine_runtime = "podman"`.
- Golden files change only with a reviewed diff (`UPDATE_GOLDEN=1`).
