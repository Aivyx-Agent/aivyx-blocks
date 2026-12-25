//! The colours, for each theme and for each kind of terminal.
//!
//! `tokens.md` is a copy of the table in the brand's design tokens; a test
//! keeps this file equal to it.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    /// Keeps the terminal's own background and text colour.
    Terminal,
}

impl Theme {
    /// The value of a `theme` setting.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "dark" => Some(Theme::Dark),
            "light" => Some(Theme::Light),
            "terminal" => Some(Theme::Terminal),
            _ => None,
        }
    }
}

/// How many colours the terminal shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    True,
    Indexed,
    Sixteen,
    None,
}

impl Depth {
    /// From the values of `NO_COLOR`, `COLORTERM` and `TERM`.
    pub fn detect(no_color: Option<&str>, colorterm: Option<&str>, term: Option<&str>) -> Self {
        let term = term.unwrap_or("");
        if no_color.is_some_and(|v| !v.is_empty()) || term == "dumb" {
            Depth::None
        } else if matches!(colorterm, Some("truecolor" | "24bit")) || term.ends_with("-direct") {
            Depth::True
        } else if term.contains("256color") {
            Depth::Indexed
        } else {
            Depth::Sixteen
        }
    }
}

/// One colour: its name, then RGB and 256-colour values for dark and light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub name: &'static str,
    pub dark: u32,
    pub light: u32,
    pub dark256: u8,
    pub light256: u8,
}

impl Token {
    /// RGB in this theme. `Terminal` uses the dark values for its strips.
    pub fn rgb(&self, theme: Theme) -> (u8, u8, u8) {
        let v = if theme == Theme::Light {
            self.light
        } else {
            self.dark
        };
        ((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }

    pub fn index(&self, theme: Theme) -> u8 {
        if theme == Theme::Light {
            self.light256
        } else {
            self.dark256
        }
    }
}

macro_rules! tokens {
    ($($id:ident $name:literal $dark:literal $light:literal $d256:literal $l256:literal;)*) => {
        $(pub const $id: Token = Token {
            name: $name, dark: $dark, light: $light, dark256: $d256, light256: $l256,
        };)*
        pub const ALL: &[Token] = &[$($id),*];
    };
}

tokens! {
    BOARD "board" 0x1b3b42 0xcfdcdd 23 252;
    WELL "well" 0x0f2429 0xffffff 234 231;
    STRIP "strip" 0xe6ebe3 0xffffff 254 231;
    SIGNAL "signal" 0xf2d64b 0xf2d64b 221 221;
    DONE "done" 0xa9c9d2 0xa5c3cb 152 152;
    FOLDED "folded" 0x7fa9b4 0x86a9b3 109 109;
    NOW "now" 0xc92a21 0xc92a21 160 160;
    ON_NOW "on-now" 0xffffff 0xffffff 231 231;
    PAGE "page" 0xf8faf5 0xf8faf5 231 231;
    INK "ink" 0x14262a 0x14262a 235 235;
    PEN "pen" 0x0a4f86 0x0a4f86 24 24;
    ADDED "added" 0xcbe5ef 0xcbe5ef 189 189;
    CUT "cut" 0x94180f 0x94180f 88 88;
    CHALK "chalk" 0xffffff 0x14262a 231 235;
    CHALK_SOFT "chalk-soft" 0xe6ebe3 0x14262a 254 235;
    CHALK_QUIET "chalk-quiet" 0xa3bcc0 0x3d5a60 252 238;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_to_the_design_tokens() {
        let rows: Vec<String> = include_str!("../tokens.md")
            .lines()
            .skip(2)
            .map(|l| {
                let c: Vec<&str> = l.split('|').map(|c| c.trim().trim_matches('`')).collect();
                format!("{} {} {} {} {}", c[1], c[2], c[3], c[5], c[6])
            })
            .collect();
        let ours: Vec<String> = ALL
            .iter()
            .map(|t| {
                format!(
                    "{} #{:06x} #{:06x} {} {}",
                    t.name, t.dark, t.light, t.dark256, t.light256
                )
            })
            .collect();
        assert_eq!(ours, rows);
    }

    #[test]
    fn depth_from_the_environment() {
        let d = Depth::detect;
        assert_eq!(
            d(Some("1"), Some("truecolor"), Some("xterm-256color")),
            Depth::None
        );
        assert_eq!(
            d(Some(""), Some("truecolor"), None),
            Depth::True,
            "an empty NO_COLOR is unset"
        );
        assert_eq!(d(None, None, Some("xterm-256color")), Depth::Indexed);
        assert_eq!(d(None, None, Some("linux")), Depth::Sixteen);
        assert_eq!(d(None, None, Some("dumb")), Depth::None);
        assert_eq!(d(None, None, None), Depth::Sixteen);
    }
}
