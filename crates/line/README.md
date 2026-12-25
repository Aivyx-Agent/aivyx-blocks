# aivyx-line

The interface model shared by
[aivyx-pa](https://github.com/Aivyx-Agent/aivyx-pa) and
[aivyx-coder](https://github.com/Aivyx-Agent/aivyx-coder).

Every job an agent does is a **strip**. The strips stand around a line that
means *now*: planned jobs above it, running and finished ones below. A job
that needs approval rests on the line, pushed out to the side, and can't
cross until you answer. Opening a strip shows the work itself, with the
conversation about it in the margin.

Source-available under the Business Source License 1.1 (see `LICENSE`).

## Try it

```sh
cargo run -p aivyx-line --features tui --example line-demo -- dark
```

A made-up job: nothing is read, changed or sent. The theme is `dark`,
`light` or `terminal`, and `NO_COLOR=1` works too.

## The model

No dependencies, no I/O, and it builds for wasm32.

```rust
use aivyx_line::{Kind, Line, State, Strip};

let mut line = Line::new();
line.put(Strip::new(1, State::Held, Kind::Edit, "src/import.rs"));
line.put(Strip::new(2, State::Planned, Kind::Run, "cargo test"));

// The oldest held strip opens by itself.
let id = line.signable().unwrap().id;
assert_eq!(id, 1);

// Signed: it crosses the line, and nothing is left to answer.
line.update(id, |s| {
    s.state = State::Running;
    s.signed = true;
});
assert!(line.signable().is_none());
```

Answering one strip opens the next. When the id from `signable` changes,
ignore keys for a moment, so a double press can't answer a strip nobody has
read.

`rest_on` names the strip that is open when nothing waits and nothing was
chosen, such as the reply being written. Choosing a folded row lists its
strips; `unfold` puts them back on the line.

## The widgets

The `tui` feature adds `LineView` and `InputBox` for ratatui 0.30, and
`Styles` for a theme and a terminal's colour depth. They draw; the product
reads the keys. After drawing, `Scroll` says how many page rows there are and
how many fitted: don't take a yes for a page none of which was shown. From 60 columns by 12 rows they show strips. In a smaller
window they show only what is waiting, or ask for more room.
