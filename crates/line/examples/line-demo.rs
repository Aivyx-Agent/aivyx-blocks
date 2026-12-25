//! A made-up job to try by hand. Nothing is read, changed or sent.
//!
//! ```sh
//! cargo run -p aivyx-line --features tui --example line-demo -- dark
//! ```
//! The theme is `dark`, `light` or `terminal`. `NO_COLOR=1` works too.

mod shared;

use aivyx_line::palette::{Depth, Theme};
use aivyx_line::tui::{InputBox, LineView, Scroll, Styles};
use aivyx_line::{Line, State};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::layout::Rect;
use ratatui::widgets::Block;

fn answer(line: &mut Line, state: State) {
    if let Some(id) = line.signable().map(|s| s.id) {
        line.update(id, |s| {
            s.state = state;
            s.signed = state == State::Running;
        });
    }
}

/// Opens the row above or below the open one.
fn step(line: &mut Line, by: isize) {
    let ids = line.ids();
    let at = line
        .open()
        .and_then(|s| ids.iter().position(|id| *id == s.id))
        .unwrap_or(0);
    if let Some(id) = at.checked_add_signed(by).and_then(|i| ids.get(i)) {
        line.choose(*id);
    }
}

fn main() -> std::io::Result<()> {
    let theme = std::env::args()
        .nth(1)
        .as_deref()
        .and_then(Theme::parse)
        .unwrap_or_default();
    let var = |name: &str| std::env::var(name).ok();
    let depth = Depth::detect(
        var("NO_COLOR").as_deref(),
        var("COLORTERM").as_deref(),
        var("TERM").as_deref(),
    );
    let styles = Styles::new(theme, depth);
    let mut line = shared::job();
    let mut scroll = Scroll::default();
    let mut terminal = ratatui::init();
    let result = loop {
        let drawn = terminal.draw(|f| {
            let all = f.area();
            f.render_widget(Block::new().style(styles.board), all);
            let inner = Rect::new(2, 1, all.width.saturating_sub(4), all.height.saturating_sub(4));
            let view = LineView {
                line: &line,
                styles: &styles,
                clock: "10:42",
                status: "",
                hints: "tab next waiting   up and down open a strip   esc close   r start again   q quit",
            };
            f.render_stateful_widget(view, inner, &mut scroll);
            let label = if line.open().is_some_and(|s| s.state != State::Held) { "Add to this strip" } else { "Write a strip" };
            let input = InputBox { styles: &styles, label, text: "", cursor: 0 };
            let area = Rect::new(2, all.height.saturating_sub(2), inner.width, 1);
            f.render_widget(input, area.intersection(all));
        });
        if let Err(e) = drawn {
            break Err(e);
        }
        let key = match event::read() {
            Ok(Event::Key(k)) if k.kind == KeyEventKind::Press => k.code,
            Ok(_) => continue,
            Err(e) => break Err(e),
        };
        let before = line.open().map(|s| s.id);
        match key {
            KeyCode::Char('q') => break Ok(()),
            KeyCode::Char('y') => answer(&mut line, State::Running),
            KeyCode::Char('n') => answer(&mut line, State::SentBack),
            KeyCode::Char('r') => line = shared::job(),
            KeyCode::Tab => line.next_held(),
            KeyCode::Up => step(&mut line, -1),
            KeyCode::Down => step(&mut line, 1),
            KeyCode::Esc => line.close(),
            KeyCode::PageDown => scroll.offset += scroll.shown,
            KeyCode::PageUp => scroll.offset = scroll.offset.saturating_sub(scroll.shown),
            _ => {}
        }
        if line.open().map(|s| s.id) != before {
            scroll = Scroll::default();
        }
    };
    ratatui::restore();
    result
}
