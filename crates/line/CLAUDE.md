# CLAUDE.md

> **Part of [aivyx-blocks](../../README.md).** Run commands from the repo root with `-p aivyx-line`. CI, LICENSE and `deny.toml` are the workspace's, at the root; this crate has none of its own.

`aivyx-line`: the interface model of `aivyx-pa` and `aivyx-coder`. Every job
is a strip; the strips stand in order around a now line. Products turn their
own events into strips and read the keys.

```sh
cargo test -p aivyx-line --features tui
cargo clippy -p aivyx-line --all-targets --all-features -- -D warnings
cargo check -p aivyx-line --target wasm32-unknown-unknown
cargo run -p aivyx-line --features tui --example line-demo -- dark
```

| File | Owns |
|---|---|
| `src/strip.rs` | `Strip`, `State`, `Kind`, pages, notes, and `visible` |
| `src/line.rs` | order, which strip is open, `signable`, folding |
| `src/palette.rs`, `tokens.md` | the colours; a test keeps the two equal |
| `src/tui/style.rs` | the palette as ratatui styles |
| `src/tui/page.rs` | wrapping, and the page with its margin |
| `src/tui/mod.rs` | `LineView`, `InputBox`, what goes when space is short |

Never weaken:
- `signable` returns only the open strip, and only when it is held. A yes
  never answers a strip that isn't on the screen.
- All text is drawn through `visible`.
- A held strip's warnings and keys are always drawn. A page that doesn't fit
  says how much is hidden, and every row can be scrolled to. A cut title is
  repeated in full on the page.
- A signed, failed or sent back strip never folds away.
- Yellow (`SIGNAL`) is only for held strips and the text cursor; `NOW` is
  only for the now line. Every text pair is at least 4.5:1.
- The model has no dependencies.

The colours come from the design tokens. To change one, change the tokens
first, then `tokens.md` and `palette.rs`.

Commits signed off (`git commit -s`). Licence wording: source-available,
BUSL-1.1 — never "open source".
