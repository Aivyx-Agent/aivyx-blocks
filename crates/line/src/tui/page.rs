//! The inside of an open strip, laid out for a width.

use super::Styles;
use crate::strip::{Note, PageLine, Strip, visible};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line as TextLine, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Columns for the margin when it sits beside the page.
const MARGIN: usize = 34;

/// Breaks `text` to `width` columns: at spaces when `words`, otherwise
/// anywhere. Nothing is dropped except the space a line breaks at.
pub(super) fn wrap(text: &str, width: usize, words: bool) -> Vec<String> {
    let width = width.max(2);
    let text = visible(text);
    let mut out = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width {
            if words && c == ' ' {
                out.push(std::mem::take(&mut line));
                used = 0;
                continue;
            }
            let tail = match line.rfind(' ') {
                Some(i) if words && !line[..i].trim().is_empty() => {
                    let tail = line[i + 1..].to_string();
                    line.truncate(i);
                    tail
                }
                _ => String::new(),
            };
            out.push(std::mem::replace(&mut line, tail));
            used = line.width();
        }
        line.push(c);
        used += w;
    }
    out.push(line);
    out
}

/// `text` cut to `width` columns, with `…` when something is missing.
pub(super) fn cut(text: &str, width: usize) -> String {
    let text = visible(text);
    if text.width() <= width {
        return text.into_owned();
    }
    let mut out = String::new();
    let mut used = 1;
    for c in text.chars() {
        used += c.width().unwrap_or(0);
        if used > width {
            break;
        }
        out.push(c);
    }
    if width > 0 {
        out.push('…');
    }
    out
}

/// Columns to indent the rows a line of prose wraps onto: under the text of
/// a list item, and a little deeper than an indented line.
fn hang(text: &str) -> usize {
    let lead = text.len() - text.trim_start_matches(' ').len();
    let rest = &text[lead..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    lead + match rest {
        r if r.starts_with("- ") || r.starts_with("* ") => 2,
        r if digits > 0 && r[digits..].starts_with(". ") => digits + 2,
        _ if lead > 0 => 2,
        _ => 0,
    }
}

fn page_line(line: &PageLine, width: usize, st: &Styles) -> Vec<TextLine<'static>> {
    let plain = |text: &str, words: bool, style: Style| {
        let hang = if words { hang(text).min(width / 2) } else { 0 };
        let mut rows = wrap(text, width, words);
        if rows.len() > 1 && hang > 0 {
            let first = rows.remove(0);
            let rest = rows.join(" ");
            rows = vec![first];
            let indent = " ".repeat(hang);
            rows.extend(
                wrap(&rest, width - hang, true)
                    .iter()
                    .map(|r| format!("{indent}{r}")),
            );
        }
        rows.into_iter()
            .map(|t| TextLine::from(Span::styled(t, style)))
            .collect()
    };
    let diff = |n: &Option<u32>, sign: char, text: &str, style: Style| {
        let number = n.map(|n| n.to_string()).unwrap_or_default();
        wrap(text, width.saturating_sub(7), false)
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                let head = if i == 0 {
                    format!("{number:>4} {sign} ")
                } else {
                    " ".repeat(7)
                };
                let fill = " ".repeat(width.saturating_sub(7 + t.width()));
                TextLine::from(vec![
                    Span::styled(head, st.page),
                    Span::styled(t, style),
                    Span::styled(fill, style.remove_modifier(Modifier::CROSSED_OUT)),
                ])
            })
            .collect()
    };
    match line {
        PageLine::Text(t) => plain(t, true, st.page),
        PageLine::Heading(t) => plain(t, true, st.page.add_modifier(Modifier::BOLD)),
        PageLine::Code(t) => plain(t, false, st.page),
        PageLine::Added(n, t) => diff(n, '+', t, st.added),
        PageLine::Removed(n, t) => diff(n, '-', t, st.removed),
        PageLine::Same(n, t) => diff(n, ' ', t, st.page),
    }
}

fn note_lines(note: &Note, width: usize, st: &Styles) -> Vec<TextLine<'static>> {
    let style = if note.by_operator {
        st.page.add_modifier(Modifier::BOLD)
    } else {
        st.pen
    };
    let text = if note.by_operator {
        format!("You: {}", note.text)
    } else {
        note.text.clone()
    };
    wrap(&text, width, true)
        .into_iter()
        .map(|t| TextLine::from(Span::styled(t, style)))
        .collect()
}

/// The page and its margin as lines of at most `width` columns. `title` is
/// repeated on top when the strip's own field had to cut it.
pub(super) fn sheet(
    strip: &Strip,
    width: usize,
    beside: bool,
    title_cut: bool,
    st: &Styles,
) -> Vec<TextLine<'static>> {
    let beside = beside && !strip.notes.is_empty();
    let page_width = if beside {
        width.saturating_sub(MARGIN + 3)
    } else {
        width
    };
    let mut left: Vec<TextLine> = Vec::new();
    let mut right: Vec<TextLine> = Vec::new();
    // A title that didn't fit is on the page, unless the page says it anyway.
    let title = strip.title.trim_end_matches([' ', '…']);
    let said = strip.page.iter().any(|l| match l {
        PageLine::Text(t) | PageLine::Heading(t) | PageLine::Code(t) => t.contains(title),
        _ => false,
    });
    if title_cut && !said {
        left.extend(page_line(
            &PageLine::Heading(strip.title.clone()),
            page_width,
            st,
        ));
        left.push(TextLine::default());
    }
    let last = strip.page.len().saturating_sub(1);
    let empty = PageLine::Text(String::new());
    let lines = if strip.page.is_empty() {
        std::slice::from_ref(&empty)
    } else {
        &strip.page[..]
    };
    for (i, line) in lines.iter().enumerate() {
        if beside && strip.notes.iter().any(|n| n.line.min(last) == i) {
            right.resize(right.len().max(left.len()), TextLine::default());
        }
        left.extend(page_line(line, page_width, st));
        for note in strip.notes.iter().filter(|n| n.line.min(last) == i) {
            if beside {
                right.extend(note_lines(note, MARGIN, st));
            } else {
                for (n, line) in note_lines(note, width.saturating_sub(4), st)
                    .into_iter()
                    .enumerate()
                {
                    let mut spans =
                        vec![Span::styled(if n == 0 { "  └ " } else { "    " }, st.pen)];
                    spans.extend(line.spans);
                    left.push(TextLine::from(spans));
                }
            }
        }
    }
    if !beside {
        return left;
    }
    let rows = left.len().max(right.len());
    left.resize(rows, TextLine::default());
    right.resize(rows, TextLine::default());
    left.into_iter()
        .zip(right)
        .map(|(l, r)| {
            let gap = page_width.saturating_sub(l.width());
            let mut spans = l.spans;
            spans.push(Span::styled(" ".repeat(gap), st.page));
            spans.push(Span::styled(" │ ", st.rule));
            spans.extend(r.spans);
            TextLine::from(spans)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_loses_nothing() {
        let text = "one two  three-and-a-very-long-word 日本語テキスト end";
        for width in 2..40 {
            for words in [true, false] {
                let out = wrap(text, width, words);
                assert!(out.iter().all(|l| l.width() <= width), "{width} {out:?}");
                let squeeze = |s: &str| s.replace(' ', "");
                assert_eq!(squeeze(&out.concat()), squeeze(text), "{width}");
            }
        }
        assert_eq!(wrap("one two three", 8, true), ["one two", "three"]);
        assert_eq!(wrap("    indented code", 40, false), ["    indented code"]);
        assert_eq!(wrap("", 10, true), [""]);
    }

    #[test]
    fn cutting_says_so() {
        assert_eq!(cut("src/import.rs", 13), "src/import.rs");
        assert_eq!(cut("src/import.rs", 8), "src/imp…");
        assert_eq!(cut("日本語", 4), "日…");
        assert_eq!(cut("abc", 0), "");
    }
}
