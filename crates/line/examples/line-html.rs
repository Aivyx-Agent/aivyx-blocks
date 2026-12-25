//! Prints the demo screen as HTML, cell by cell, for looking at in a
//! browser: `line-html <width> <height> <theme> <depth> [strip to open]`.

mod shared;

use aivyx_line::palette::{Depth, Theme};
use aivyx_line::tui::{InputBox, LineView, Scroll, Styles};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use ratatui::widgets::{StatefulWidget, Widget};

fn css(c: Color, default: &str) -> String {
    let cube = |i: u8| [0, 95, 135, 175, 215, 255][i as usize];
    match c {
        Color::Rgb(r, g, b) => format!("rgb({r},{g},{b})"),
        Color::Indexed(n) if n >= 232 => format!("rgb({0},{0},{0})", 8 + 10 * (n - 232)),
        Color::Indexed(n) if n >= 16 => {
            let n = n - 16;
            format!("rgb({},{},{})", cube(n / 36), cube(n / 6 % 6), cube(n % 6))
        }
        Color::Black => "#000".into(),
        Color::Red => "#c22".into(),
        Color::Yellow => "#cb2".into(),
        Color::Cyan => "#2ab".into(),
        Color::White => "#eee".into(),
        _ => default.into(),
    }
}

fn main() {
    let arg = |n| std::env::args().nth(n);
    let number = |n, or| arg(n).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (w, h) = (number(1, 80u16), number(2, 30u16));
    let theme = arg(3).as_deref().and_then(Theme::parse).unwrap_or_default();
    let depth = match arg(4).as_deref() {
        Some("256") => Depth::Indexed,
        Some("16") => Depth::Sixteen,
        Some("none") => Depth::None,
        _ => Depth::True,
    };
    let styles = Styles::new(theme, depth);
    let mut line = shared::job();
    if let Some(id) = arg(5).and_then(|a| a.parse().ok()) {
        line.choose(id);
    }
    let all = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(all);
    for y in 0..h {
        buf.set_string(0, y, " ".repeat(w as usize), styles.board);
    }
    let view = LineView {
        line: &line,
        styles: &styles,
        clock: "10:42",
        status: "",
        hints: "tab next waiting   up and down open a strip   esc close",
    };
    let inner = Rect::new(2, 1, w - 4, h - 4);
    view.render(inner, &mut buf, &mut Scroll::default());
    InputBox {
        styles: &styles,
        label: "Write a strip",
        text: "",
        cursor: 0,
    }
    .render(Rect::new(2, h - 2, w - 4, 1), &mut buf);

    let (fg, bg) = ("#ddd", "#111");
    println!(
        "<meta charset=utf-8><body style=\"margin:0\"><pre style=\"margin:0;font:15px/20px 'IBM Plex Mono','DejaVu Sans Mono',monospace;background:{bg}\">"
    );
    for y in 0..h {
        for x in 0..w {
            let c = &buf[(x, y)];
            let (mut f, mut b) = (css(c.fg, fg), css(c.bg, bg));
            if c.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut f, &mut b);
            }
            let has = |m, css| if c.modifier.contains(m) { css } else { "" };
            let text = c.symbol().replace('&', "&amp;").replace('<', "&lt;");
            print!(
                "<span style=\"display:inline-block;width:1ch;height:20px;vertical-align:top;color:{f};background:{b};{}{}{}\">{text}</span>",
                has(Modifier::BOLD, "font-weight:700;"),
                has(Modifier::CROSSED_OUT, "text-decoration:line-through;"),
                has(Modifier::UNDERLINED, "text-decoration:underline;"),
            );
        }
        println!();
    }
    println!("</pre>");
}
