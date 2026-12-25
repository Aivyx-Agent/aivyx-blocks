//! Terminal widgets.
//!
//! [`LineView`] draws a whole [`Line`] into any area. [`InputBox`] draws the
//! box under it. Neither reads keys: the product does, and asks
//! [`Line::signable`] what a yes or a no would answer.

mod page;
mod style;

pub use style::Styles;

use crate::line::{Fold, Line, Row};
use crate::strip::{Kind, PageLine, State, Strip, visible};
use page::{cut, sheet, wrap};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line as TextLine, Span};
use ratatui::widgets::{StatefulWidget, Widget};
use std::borrow::Cow;
use unicode_width::UnicodeWidthStr;

/// Below this the strips no longer fit, and only what waits is drawn.
pub const MIN_WIDTH: u16 = 60;
pub const MIN_HEIGHT: u16 = 12;

/// Page rows an open strip keeps even when space is short.
const MIN_SHEET: usize = 3;

/// Plans that stay while there are finished strips to drop.
const KEEP_PLANNED: usize = 3;

/// All strips around the now line.
pub struct LineView<'a> {
    pub line: &'a Line,
    pub styles: &'a Styles,
    /// The time, shown at the start of the now line.
    pub clock: &'a str,
    /// Shown after "now" when nothing waits, such as "planning, nothing
    /// will be changed".
    pub status: &'a str,
    /// Key hints under the strips. The first thing to go when space is short.
    pub hints: &'a str,
}

/// How far the open strip is scrolled. Keep it between frames, and set
/// `offset` to 0 when another strip opens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scroll {
    /// First page row shown. Drawing lowers it when it is past the end.
    pub offset: usize,
    /// Set by drawing: page rows in all, and how many of them fitted.
    pub total: usize,
    pub shown: usize,
}

struct Open {
    sheet: Vec<TextLine<'static>>,
    foot: Vec<TextLine<'static>>,
    /// Page rows on screen.
    room: usize,
}

// One screen holds a few dozen of these at most.
#[allow(clippy::large_enum_variant)]
enum Item<'a> {
    Strip(&'a Strip),
    Open(Cow<'a, Strip>, Open),
    Fold(crate::line::Fold<'a>),
    Now,
    /// Stands for strips that did not fit.
    More(String),
}

impl Item<'_> {
    fn height(&self) -> usize {
        match self {
            // One blank row above and below the page.
            Item::Open(_, o) => 1 + 2 + o.room + o.foot.len(),
            _ => 1,
        }
    }
}

/// Takes up to `over` rows from the open page, leaving it at least `least`.
fn shrink<'a>(top: &mut [Item<'a>], below: &mut [Item<'a>], over: usize, least: usize) {
    for i in top.iter_mut().chain(below) {
        if let Item::Open(_, o) = i {
            o.room = o.room.saturating_sub(over).max(least.min(o.room));
        }
    }
}

/// A fold as one open strip that lists what is in it.
fn list(fold: &Fold) -> Strip {
    let line = |s: &&Strip| {
        let kind = s.kind.word();
        PageLine::Text(format!("{:>4}  {kind:<9} {}", s.when, s.title))
    };
    let hint = PageLine::Text("Enter puts these strips back on the line.".into());
    Strip {
        when: fold.strips[fold.strips.len() - 1].when.clone(),
        amount: format!("{} steps", fold.strips.len()),
        status: "folded".into(),
        page: std::iter::once(hint)
            .chain(fold.strips.iter().map(line))
            .collect(),
        ..Strip::new(
            fold.id,
            State::Done,
            Kind::Member(String::new()),
            fold.title(),
        )
    }
}

fn fill(buf: &mut Buffer, area: Rect, style: Style) {
    for y in area.top()..area.bottom() {
        buf.set_string(area.x, y, " ".repeat(area.width as usize), style);
    }
}

impl LineView<'_> {
    fn indent(width: u16) -> u16 {
        match width {
            0..MIN_WIDTH => 0,
            MIN_WIDTH..100 => 6,
            _ => 10,
        }
    }

    /// The warnings and keys under a held strip's page. Always on screen.
    fn foot(&self, strip: &Strip, width: usize) -> Vec<TextLine<'static>> {
        if strip.state != State::Held {
            return Vec::new();
        }
        let st = self.styles;
        let mut out: Vec<TextLine> = strip
            .warnings
            .iter()
            .flat_map(|w| wrap(w, width.saturating_sub(4), true))
            .map(|w| {
                TextLine::from(Span::styled(
                    format!("  {w}"),
                    st.held.add_modifier(Modifier::BOLD),
                ))
            })
            .collect();
        let mut row: Vec<Span> = vec![Span::styled(" ", st.held)];
        let mut used = 1;
        for a in &strip.actions {
            let (key, label) = (
                format!(" {} ", visible(&a.key)),
                format!(" {}  ", visible(&a.label)),
            );
            let w = key.width() + label.width();
            if used + w > width && used > 1 {
                out.push(TextLine::from(std::mem::replace(
                    &mut row,
                    vec![Span::styled(" ", st.held)],
                )));
                used = 1;
            }
            row.push(Span::styled(key, st.key));
            row.push(Span::styled(label, st.held));
            used += w;
        }
        out.push(TextLine::from(row));
        out
    }

    fn open(&self, strip: &Strip, width: u16) -> Open {
        let w = if strip.state == State::Held {
            width - Self::indent(width)
        } else {
            width
        };
        let title_cut =
            visible(&strip.title).width() > Columns::new(w, width).title.saturating_sub(3) as usize;
        let sheet = sheet(
            strip,
            (w as usize).saturating_sub(4),
            width >= 100,
            title_cut,
            self.styles,
        );
        Open {
            room: sheet.len(),
            sheet,
            foot: self.foot(strip, w as usize),
        }
    }

    /// What to draw, top to bottom, and whether blank rows fit between.
    fn arrange(&self, area: Rect) -> (Vec<Item<'_>>, bool, bool) {
        let open = self.line.open().map(|s| s.id);
        let listed = self.line.listed().map(|f| f.id);
        let item = |s| {
            if Some(s) == self.line.open() {
                Item::Open(Cow::Borrowed(s), self.open(s, area.width))
            } else {
                Item::Strip(s)
            }
        };
        let mut top: Vec<Item> = self.line.planned().into_iter().map(item).collect();
        // The open held strip rests on the line; the others wait above it.
        let (resting, waiting): (Vec<_>, Vec<_>) = self
            .line
            .held()
            .into_iter()
            .partition(|s| Some(s.id) == open);
        let held_from = top.len();
        top.extend(waiting.into_iter().chain(resting).map(item));
        let mut below: Vec<Item> = self
            .line
            .below()
            .into_iter()
            .map(|r| match r {
                Row::Strip(s) => item(s),
                Row::Fold(f) if Some(f.id) == listed => {
                    let strip = list(&f);
                    let open = self.open(&strip, area.width);
                    Item::Open(Cow::Owned(strip), open)
                }
                Row::Fold(f) => Item::Fold(f),
            })
            .collect();

        let room = area.height as usize;
        let sum = |v: &[Item]| v.iter().map(Item::height).sum::<usize>();
        let rows = |t: &[Item], b: &[Item]| sum(t) + 1 + sum(b);
        let gaps = |t: &[Item], b: &[Item]| (t.len() + b.len()).saturating_sub(1);
        let hints = if self.hints.is_empty() { 0 } else { 2 };
        let need = rows(&top, &below);
        let spaced = need + gaps(&top, &below) + hints <= room;
        let with_hints = hints > 0 && need + hints <= room;

        if need > room {
            // A page nobody chose gives way first, down to half the rows.
            let given = !self.line.is_chosen() && self.line.signable().is_none();
            if given {
                shrink(&mut top, &mut below, need - room, room / 2);
            }
            // Then the most distant plans, older finished strips, and the
            // other plans.
            let mut later = 0;
            while rows(&top, &below) + usize::from(later > 0) > room
                && held_from.saturating_sub(later) > KEEP_PLANNED
            {
                top.remove(0);
                later += 1;
            }
            let mut gone = 0;
            let mut between = None;
            while rows(&top, &below) + usize::from(gone > 0) + usize::from(later > 0) > room {
                let Some(i) = below.iter().rposition(|i| !matches!(i, Item::Open(..))) else {
                    break;
                };
                gone += if let Item::Fold(f) = &below[i] {
                    f.strips.len()
                } else {
                    1
                };
                if i + 1 < below.len() {
                    between = Some(i);
                }
                below.remove(i);
            }
            if gone > 0 && rows(&top, &below) < room {
                // In place of the last one that went, so a gap shows.
                let at = between.unwrap_or(below.len());
                let what = if between.is_some() { "more" } else { "earlier" };
                below.insert(at, Item::More(format!("{gone} {what}")));
            }
            while rows(&top, &below) > room && later < held_from {
                top.remove(0);
                later += 1;
            }
            if later > 0 && rows(&top, &below) < room {
                top.insert(0, Item::More(format!("{later} more planned")));
            }
            // Then closed held strips. The line still counts them.
            while rows(&top, &below) > room && top.len() > 1 {
                top.remove(0);
            }
            // Last, the page scrolls.
            let over = rows(&top, &below).saturating_sub(room);
            shrink(&mut top, &mut below, over, MIN_SHEET);
        }
        top.push(Item::Now);
        top.append(&mut below);
        (top, spaced, with_hints)
    }

    fn now(&self, buf: &mut Buffer, area: Rect) {
        let st = self.styles;
        buf.set_string(
            area.x,
            area.y,
            st.now_fill.repeat(area.width as usize),
            st.now,
        );
        let waiting = self.line.held().len();
        let text = match waiting {
            0 if self.status.is_empty() => format!("  {}  now ", self.clock),
            0 => format!("  {}  now, {} ", self.clock, visible(self.status)),
            1 => format!("  {}  now, 1 waiting for you ", self.clock),
            n => format!("  {}  now, {n} waiting for you ", self.clock),
        };
        buf.set_string(area.x, area.y, cut(&text, area.width as usize), st.now);
    }

    fn page(&self, buf: &mut Buffer, area: Rect, open: &Open, scroll: &mut Scroll) {
        let st = self.styles;
        let foot = open.foot.len() as u16;
        let page = Rect {
            height: area.height.saturating_sub(foot),
            ..area
        };
        fill(buf, page, st.page);
        let room = (page.height as usize).saturating_sub(2).min(open.room);
        *scroll = Scroll {
            offset: scroll
                .offset
                .min(open.sheet.len() - room.min(open.sheet.len())),
            total: open.sheet.len(),
            shown: room,
        };
        for (i, line) in open.sheet.iter().skip(scroll.offset).take(room).enumerate() {
            buf.set_line(
                page.x + 2,
                page.y + 1 + i as u16,
                line,
                page.width.saturating_sub(4),
            );
        }
        if room < open.sheet.len() && page.height > 0 {
            let (from, to) = (scroll.offset + 1, scroll.offset + room);
            let text = format!(
                "lines {from} to {to} of {}, more with PgUp and PgDn",
                open.sheet.len()
            );
            let text = cut(&text, page.width.saturating_sub(4) as usize);
            buf.set_string(
                page.x + 2,
                page.bottom() - 1,
                text,
                st.pen.add_modifier(Modifier::BOLD),
            );
        }
        for (i, line) in open.foot.iter().enumerate() {
            let y = page.bottom() + i as u16;
            if y < area.bottom() {
                fill(buf, Rect::new(area.x, y, area.width, 1), st.held);
                buf.set_line(area.x, y, line, area.width);
            }
        }
    }
}

/// Columns for each field, its separator and a space on both sides
/// included. The amount goes first when a window gets narrow.
struct Columns {
    when: u16,
    kind: u16,
    title: u16,
    amount: u16,
    status: u16,
}

impl Columns {
    /// For a strip this wide in a window this wide.
    fn new(strip: u16, window: u16) -> Self {
        let (amount, status) = match window {
            0..80 => (0, 15),
            80..90 => (11, 15),
            90..100 => (11, 19),
            _ => (11, 22),
        };
        let (when, kind) = (7, 11);
        let title = strip.saturating_sub(when + kind + amount + status);
        Self {
            when,
            kind,
            title,
            amount,
            status,
        }
    }
}

struct Fields<'a> {
    when: &'a str,
    kind: &'a str,
    title: &'a str,
    amount: &'a str,
    status: &'a str,
}

/// `styles` are for the strip, its first field and its last.
fn strip_row(buf: &mut Buffer, area: Rect, window: u16, f: Fields, styles: [Style; 3]) {
    let [style, edge, status] = styles;
    let rule = Style {
        add_modifier: Modifier::empty(),
        ..style
    };
    fill(buf, area, style);
    let col = Columns::new(area.width, window);
    let mut x = area.x;
    let mut field = |text: &str, width: u16, style: Style, first: bool| {
        let width = width.min(area.right().saturating_sub(x));
        if width == 0 {
            return;
        }
        let plain =
            style.remove_modifier(Modifier::BOLD | Modifier::CROSSED_OUT | Modifier::UNDERLINED);
        fill(buf, Rect::new(x, area.y, width, 1), plain);
        let lead = if first {
            1
        } else {
            buf.set_string(x, area.y, "│ ", plain.patch(rule));
            2
        };
        buf.set_string(
            x + lead,
            area.y,
            cut(text, width.saturating_sub(lead + 1) as usize),
            style,
        );
        x += width;
    };
    field(f.when, col.when, edge, true);
    field(&f.kind.to_uppercase(), col.kind, style, false);
    field(
        f.title,
        col.title,
        style.add_modifier(Modifier::BOLD),
        false,
    );
    field(f.amount, col.amount, style, false);
    field(f.status, col.status, status, false);
}

impl StatefulWidget for LineView<'_> {
    type State = Scroll;

    fn render(self, area: Rect, buf: &mut Buffer, scroll: &mut Scroll) {
        let st = self.styles;
        fill(buf, area, st.board);
        if area.is_empty() {
            return;
        }
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            self.small(area, buf, scroll);
            return;
        }
        let indent = Self::indent(area.width);
        let (items, spaced, hints) = self.arrange(area);
        let mut y = area.y;
        for (i, item) in items.iter().enumerate() {
            let height = (item.height() as u16).min(area.bottom().saturating_sub(y));
            if height == 0 {
                break;
            }
            let row = Rect {
                y,
                height: 1,
                ..area
            };
            let left = Rect {
                width: area.width - indent,
                ..row
            };
            let right = Rect {
                x: area.x + indent,
                width: area.width - indent,
                ..row
            };
            match item {
                Item::Now => self.now(buf, row),
                Item::More(text) => {
                    buf.set_string(row.x + 1, y, text, st.quiet);
                }
                Item::Fold(f) => {
                    let (count, title) = (format!("{} steps", f.strips.len()), f.title());
                    let when = &f.strips[f.strips.len() - 1].when;
                    let fields = Fields {
                        when,
                        kind: "",
                        title: &title,
                        amount: &count,
                        status: "folded",
                    };
                    strip_row(buf, left, area.width, fields, [st.folded; 3]);
                }
                Item::Strip(_) | Item::Open(..) => {
                    let s: &Strip = match item {
                        Item::Open(s, _) => s,
                        Item::Strip(s) => s,
                        _ => unreachable!("matched above"),
                    };
                    let held = s.state == State::Held;
                    let open = matches!(item, Item::Open(..));
                    let place = if held {
                        right
                    } else if open {
                        row
                    } else {
                        left
                    };
                    let style = st.of(s.state);
                    let status = match s.state {
                        State::Failed => st.fail,
                        State::SentBack => style.add_modifier(Modifier::CROSSED_OUT),
                        _ => style,
                    };
                    let edge = if held { st.held_edge } else { style };
                    let text = s.status_text();
                    let fields = Fields {
                        when: &s.when,
                        kind: s.kind.word(),
                        title: &s.title,
                        amount: &s.amount,
                        status: &text,
                    };
                    strip_row(buf, place, area.width, fields, [style, edge, status]);
                    if let Item::Open(_, o) = item {
                        let page = Rect {
                            y: y + 1,
                            height: height - 1,
                            ..place
                        };
                        self.page(buf, page, o, scroll);
                    }
                }
            }
            y += height;
            let rests = matches!(item, Item::Open(s, _) if s.state == State::Held)
                && matches!(items.get(i + 1), Some(Item::Now));
            if spaced && !rests {
                y += 1;
            }
        }
        if hints {
            let y = y + u16::from(!spaced);
            if y < area.bottom() {
                let text = cut(self.hints, area.width as usize);
                buf.set_string(area.x, y, text, st.quiet);
            }
        }
    }
}

impl LineView<'_> {
    /// A window too small for strips: only the strip that waits, in full,
    /// or a request for more room.
    fn small(&self, area: Rect, buf: &mut Buffer, scroll: &mut Scroll) {
        let st = self.styles;
        let Some(s) = self
            .line
            .signable()
            .or_else(|| self.line.held().last().copied())
        else {
            for (i, l) in wrap(
                "Make the window larger to see your strips.",
                area.width as usize,
                true,
            )
            .iter()
            .enumerate()
            {
                if (i as u16) < area.height {
                    buf.set_string(area.x, area.y + i as u16, l, st.text);
                }
            }
            return;
        };
        fill(buf, Rect { height: 1, ..area }, st.held);
        let title = format!(" {} {}", s.kind.word().to_uppercase(), s.title);
        buf.set_string(
            area.x,
            area.y,
            cut(&title, area.width as usize),
            st.held.add_modifier(Modifier::BOLD),
        );
        let width = area.width as usize;
        let title_cut = visible(&title).width() > width;
        // Keys only answer the open strip, so only that one shows them.
        let foot = if self.line.signable().is_some() {
            self.foot(s, width)
        } else {
            Vec::new()
        };
        let sheet = sheet(s, width.saturating_sub(4), false, title_cut, st);
        let open = Open {
            room: sheet.len(),
            sheet,
            foot,
        };
        let height = area.height - 1;
        let page = Rect {
            y: area.y + 1,
            height: height.min((open.room + 2 + open.foot.len()) as u16),
            ..area
        };
        self.page(buf, page, &open, scroll);
    }
}

/// The box under the line. The label says where the text will go.
pub struct InputBox<'a> {
    pub styles: &'a Styles,
    /// "Write a strip" with nothing open, "Add to this strip" otherwise.
    pub label: &'a str,
    pub text: &'a str,
    /// Characters before the cursor.
    pub cursor: usize,
}

impl InputBox<'_> {
    fn lines(&self, width: u16) -> (Vec<Vec<char>>, (usize, usize)) {
        let width = (width as usize).saturating_sub(3).max(2);
        let mut lines = vec![Vec::new()];
        let mut used = 0;
        let mut at = (0, 0);
        let label = format!("{}: ", self.label);
        let skip = label.chars().count();
        for (i, c) in label.chars().chain(self.text.chars()).enumerate() {
            let w = visible(c.encode_utf8(&mut [0; 4])).width();
            let w = if c == '\n' { 0 } else { w };
            if used + w > width {
                lines.push(Vec::new());
                used = 0;
            }
            if i == skip + self.cursor {
                at = (lines.len() - 1, used);
            }
            if c == '\n' {
                lines.push(Vec::new());
                used = 0;
            } else {
                lines.last_mut().expect("never empty").push(c);
                used += w;
            }
        }
        if self.cursor >= self.text.chars().count() {
            at = (lines.len() - 1, used);
        }
        (lines, at)
    }

    /// Rows the box needs at this width.
    pub fn height(&self, width: u16) -> u16 {
        self.lines(width).0.len() as u16
    }
}

impl Widget for InputBox<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        fill(buf, area, self.styles.well);
        if area.is_empty() {
            return;
        }
        let (lines, (row, col)) = self.lines(area.width);
        // Keep the cursor's row in view.
        let first = (row + 1).saturating_sub(area.height as usize);
        for (i, line) in lines
            .iter()
            .skip(first)
            .take(area.height as usize)
            .enumerate()
        {
            let text: String = line.iter().collect();
            buf.set_string(
                area.x + 1,
                area.y + i as u16,
                visible(&text),
                self.styles.well,
            );
        }
        let (x, y) = (area.x + 1 + col as u16, area.y + (row - first) as u16);
        if x < area.right() {
            buf[(x, y)].set_style(self.styles.cursor);
        }
    }
}

#[cfg(test)]
mod tests;
