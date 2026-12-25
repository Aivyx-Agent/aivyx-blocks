//! The palette as ratatui styles.

use crate::palette::{self as p, Depth, Theme, Token};
use crate::strip::State;
use ratatui::style::{Color, Modifier, Style};

/// Every style the widgets use, worked out once for a theme and a terminal.
#[derive(Debug, Clone, Copy)]
pub struct Styles {
    /// Empty screen. Fill the whole window with it.
    pub board: Style,
    pub heading: Style,
    pub text: Style,
    pub quiet: Style,
    pub well: Style,
    /// The text cursor in the input box.
    pub cursor: Style,
    pub now: Style,
    pub page: Style,
    pub pen: Style,
    pub rule: Style,
    pub added: Style,
    pub removed: Style,
    pub(super) strip: Style,
    pub(super) held: Style,
    /// The first field of a held strip, where yellow alone is too faint.
    pub(super) held_edge: Style,
    pub(super) done: Style,
    pub(super) folded: Style,
    pub(super) fail: Style,
    pub(super) key: Style,
    /// Draw the now line's empty part with this.
    pub(super) now_fill: &'static str,
}

impl Styles {
    pub fn new(theme: Theme, depth: Depth) -> Self {
        let bold = Modifier::BOLD;
        let plain = Style::new();
        let base = |heading, text, quiet| (heading, text, quiet);
        match depth {
            Depth::True | Depth::Indexed => {
                let c = |t: Token| match depth {
                    Depth::True => {
                        let (r, g, b) = t.rgb(theme);
                        Color::Rgb(r, g, b)
                    }
                    _ => Color::Indexed(t.index(theme)),
                };
                let on = |fg: Token, bg: Token| Style::new().fg(c(fg)).bg(c(bg));
                let own = theme == Theme::Terminal;
                let (heading, text, quiet) = if own {
                    base(
                        plain.add_modifier(bold),
                        plain,
                        plain.add_modifier(Modifier::DIM),
                    )
                } else {
                    base(
                        on(p::CHALK, p::BOARD).add_modifier(bold),
                        on(p::CHALK_SOFT, p::BOARD),
                        on(p::CHALK_QUIET, p::BOARD),
                    )
                };
                let held = on(p::INK, p::SIGNAL);
                Self {
                    board: text,
                    heading,
                    text,
                    quiet,
                    well: if own {
                        plain
                    } else {
                        on(p::CHALK_SOFT, p::WELL)
                    },
                    cursor: held,
                    now: on(p::ON_NOW, p::NOW).add_modifier(bold),
                    page: on(p::INK, p::PAGE),
                    pen: on(p::PEN, p::PAGE),
                    rule: on(p::FOLDED, p::PAGE),
                    added: on(p::INK, p::ADDED),
                    removed: on(p::CUT, p::PAGE).add_modifier(Modifier::CROSSED_OUT),
                    strip: on(p::INK, p::STRIP),
                    held,
                    held_edge: if theme == Theme::Dark {
                        held
                    } else {
                        on(p::SIGNAL, p::INK)
                    },
                    done: on(p::INK, p::DONE),
                    folded: on(p::INK, p::FOLDED),
                    fail: on(p::CUT, p::DONE).add_modifier(bold),
                    key: on(p::SIGNAL, p::INK).add_modifier(bold),
                    now_fill: " ",
                }
            }
            Depth::Sixteen => {
                let on = |fg, bg| Style::new().fg(fg).bg(bg);
                let held = on(Color::Black, Color::Yellow);
                let done = on(Color::Black, Color::Cyan);
                Self {
                    board: plain,
                    heading: plain.add_modifier(bold),
                    text: plain,
                    quiet: plain,
                    well: plain,
                    cursor: held,
                    now: on(Color::White, Color::Red).add_modifier(bold),
                    page: plain,
                    pen: Style::new().fg(Color::Cyan),
                    rule: plain,
                    added: plain.add_modifier(bold),
                    removed: Style::new()
                        .fg(Color::Red)
                        .add_modifier(Modifier::CROSSED_OUT),
                    strip: plain.add_modifier(Modifier::REVERSED),
                    held,
                    held_edge: on(Color::Yellow, Color::Black),
                    done,
                    folded: Style::new().fg(Color::Cyan),
                    fail: done.add_modifier(bold | Modifier::UNDERLINED),
                    key: on(Color::Yellow, Color::Black).add_modifier(bold),
                    now_fill: " ",
                }
            }
            Depth::None => {
                let reversed = plain.add_modifier(Modifier::REVERSED);
                Self {
                    board: plain,
                    heading: plain.add_modifier(bold),
                    text: plain,
                    quiet: plain,
                    well: plain,
                    cursor: reversed,
                    now: plain.add_modifier(bold),
                    page: plain,
                    pen: plain.add_modifier(Modifier::ITALIC),
                    rule: plain,
                    added: plain.add_modifier(bold),
                    removed: plain.add_modifier(Modifier::CROSSED_OUT),
                    strip: reversed,
                    held: reversed.add_modifier(bold),
                    held_edge: plain.add_modifier(bold),
                    done: reversed,
                    folded: plain,
                    fail: reversed.add_modifier(bold | Modifier::UNDERLINED),
                    key: plain.add_modifier(bold),
                    now_fill: "═",
                }
            }
        }
    }

    pub(super) fn of(&self, state: State) -> Style {
        match state {
            State::Planned | State::Running => self.strip,
            State::Held => self.held,
            State::Done | State::Failed | State::SentBack => self.done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast of a style's text on its own ground.
    fn contrast(s: Style) -> f64 {
        fn rgb(c: Color) -> [u8; 3] {
            match c {
                Color::Rgb(r, g, b) => [r, g, b],
                Color::Indexed(n) if n >= 232 => [8 + 10 * (n - 232); 3],
                Color::Indexed(n) => {
                    let l = |i: u8| [0, 95, 135, 175, 215, 255][i as usize];
                    [l((n - 16) / 36), l((n - 16) / 6 % 6), l((n - 16) % 6)]
                }
                other => panic!("{other:?} has no fixed value"),
            }
        }
        let lum = |c: Color| {
            let f = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            let [r, g, b] = rgb(c);
            0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
        };
        let (a, b) = (lum(s.fg.unwrap()), lum(s.bg.unwrap()));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn all_text_is_readable() {
        for theme in [Theme::Dark, Theme::Light] {
            for depth in [Depth::True, Depth::Indexed] {
                let s = Styles::new(theme, depth);
                for (name, style) in [
                    ("heading", s.heading),
                    ("text", s.text),
                    ("quiet", s.quiet),
                    ("well", s.well),
                    ("now", s.now),
                    ("page", s.page),
                    ("pen", s.pen),
                    ("added", s.added),
                    ("removed", s.removed),
                    ("strip", s.strip),
                    ("held", s.held),
                    ("held edge", s.held_edge),
                    ("done", s.done),
                    ("folded", s.folded),
                    ("fail", s.fail),
                    ("key", s.key),
                ] {
                    let r = contrast(style);
                    assert!(r >= 4.5, "{name} in {theme:?} {depth:?}: {r:.2}:1");
                }
            }
        }
    }

    #[test]
    fn no_colour_means_none() {
        let s = Styles::new(Theme::Dark, Depth::None);
        for style in [
            s.board, s.now, s.held, s.done, s.pen, s.removed, s.fail, s.key, s.cursor,
        ] {
            assert_eq!((style.fg, style.bg), (None, None));
        }
    }

    #[test]
    fn the_terminal_theme_leaves_the_ground_alone() {
        let s = Styles::new(Theme::Terminal, Depth::True);
        assert!(s.board.bg.is_none() && s.text.fg.is_none() && s.held.bg.is_some());
    }
}
