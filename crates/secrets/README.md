# aivyx-secrets

Part of the [Aivyx Ecosystem](https://aivyx-ecosystem.com/building-blocks/): a shared building block of [Aivyx PA](https://aivyx-ecosystem.com/pa/) and [aivyx-coder](https://aivyx-ecosystem.com/coder/).

Secret handles for agent tool calls. The model never sees a credential: it
writes a handle, and the product substitutes the real value at dispatch,
only into tools the secret is bound to, then scrubs the value back out of
whatever the tool returns.

This crate is the logic only. Storage, approval and audit stay in each
product, which calls `resolve` from its single tool-dispatch point.

## Handle syntax

`{{secret:NAME}}`, where `NAME` matches `[a-z0-9][a-z0-9._-]{0,63}`.
Handles are recognised in string *values* anywhere in a tool input
(nested objects and arrays included), never in object keys. A malformed
handle refuses the call. A secret value must be at least 6 characters.

## Bindings

Every secret carries a `Binding`:

| field          | meaning |
|----------------|---------|
| `tools`        | required, non-empty: exact tool names, or a pattern ending in a single `*` |
| `hosts`        | optional: hosts a URL target may point at |
| `url_prefixes` | optional: URL prefixes a target must start with |
| `paths`        | optional: path globs (segment-aware; non-canonical paths are refused) |
| `commands`     | optional: commands a shell target may run |

A call must match at least one entry of every list the binding gives; a
list that cannot apply to the call's target refuses. The target is checked
on the input *after* substitution, so a host assembled from a secret is
checked as the real host.

## API

- `resolve(input, tool, secrets, target_of)` returns `Ok(None)` when the
  input has no handles, `Ok(Some(Resolved))` with the substituted input, the
  names used and a `Scrubber`, or a `Refusal` whose `Display` names secrets
  and tools but never values.
- `Scrubber` replaces known values (plain, URL-encoded, base64 and similar
  encodings) in tool output with their handles.
- `SecretStore` is the storage trait; `MemoryStore` is an in-memory
  implementation. `prompt_block` renders the names (never values) for the
  model's prompt.

## Limits

These are stated, not bugs:

- Output the tool *transforms* (hashed, encrypted, re-encoded in an
  unrecognised way) escapes scrubbing.
- Base64 inside a larger blob, and text that has been JSON-escaped, are not
  caught.
- A secret bound to a file-writing tool lands in the file.

Binding is the control: bind a secret only to the tools and targets that
should see it.

Used by aivyx-pa and aivyx-coder.

## License

BUSL-1.1, like the other shared Aivyx crates. See `LICENSE`.
