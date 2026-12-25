//! One job.

use std::borrow::Cow;

/// A strip's identity. The product chooses it and never reuses it.
pub type Id = u64;

/// Where a strip stands. Each state has its own place, colour and word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    Planned,
    /// Waits for the operator. The only state that is ever yellow.
    Held,
    Running,
    Done,
    Failed,
    SentBack,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            State::Planned => "planned",
            State::Held => "needs you",
            State::Running => "running",
            State::Done => "done",
            State::Failed => "failed",
            State::SentBack => "sent back",
        }
    }

    /// Still to come or waiting, so above the now line.
    pub fn above(self) -> bool {
        matches!(self, State::Planned | State::Held)
    }
}

/// What a job does, as one plain verb of eight letters or fewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Ask,
    Read,
    Edit,
    Run,
    Write,
    Mail,
    File,
    Check,
    Compare,
    Remember,
    Fetch,
    Delete,
    Move,
    Commit,
    Plan,
    /// A team member's name, in a team job.
    Member(String),
}

impl Kind {
    pub fn word(&self) -> &str {
        match self {
            Kind::Ask => "ask",
            Kind::Read => "read",
            Kind::Edit => "edit",
            Kind::Run => "run",
            Kind::Write => "write",
            Kind::Mail => "mail",
            Kind::File => "file",
            Kind::Check => "check",
            Kind::Compare => "compare",
            Kind::Remember => "remember",
            Kind::Fetch => "fetch",
            Kind::Delete => "delete",
            Kind::Move => "move",
            Kind::Commit => "commit",
            Kind::Plan => "plan",
            Kind::Member(name) => name,
        }
    }
}

/// One line inside an open strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageLine {
    Text(String),
    Heading(String),
    /// Kept exactly as it is, in the code face.
    Code(String),
    Added(Option<u32>, String),
    Removed(Option<u32>, String),
    /// An unchanged line of a diff.
    Same(Option<u32>, String),
}

/// A remark in the margin, beside the page line it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Index into [`Strip::page`].
    pub line: usize,
    pub text: String,
    pub by_operator: bool,
}

/// A key and what it does, shown on a held strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Strip {
    pub id: Id,
    pub state: State,
    /// A clock time, a day or a step number.
    pub when: String,
    pub kind: Kind,
    pub title: String,
    pub amount: String,
    /// More about the state. Empty shows the state's own word.
    pub status: String,
    /// The operator approved this one. It never folds away.
    pub signed: bool,
    /// The part of a longer job this belongs to. Strips fold by phase.
    pub phase: Option<String>,
    pub page: Vec<PageLine>,
    pub notes: Vec<Note>,
    /// Why to look twice, such as "leaves this machine".
    pub warnings: Vec<String>,
    pub actions: Vec<Action>,
}

impl Strip {
    pub fn new(id: Id, state: State, kind: Kind, title: impl Into<String>) -> Self {
        Self {
            id,
            state,
            when: String::new(),
            kind,
            title: title.into(),
            amount: String::new(),
            status: String::new(),
            signed: false,
            phase: None,
            page: Vec::new(),
            notes: Vec::new(),
            warnings: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// The status field. A failure or a refusal always says so first, so
    /// no detail can hide it.
    pub fn status_text(&self) -> String {
        let word = self.state.word();
        match self.state {
            _ if self.status.is_empty() => word.to_string(),
            State::Failed | State::SentBack => format!("{word}, {}", self.status),
            _ => self.status.clone(),
        }
    }
}

/// `text` with every character that could disguise it written out: control
/// characters (terminal escapes among them), and invisible or
/// direction-changing Unicode. A tab becomes four spaces.
///
/// Everything drawn passes through this. The operator signs what is on the
/// screen, so what is on the screen must be what is there.
pub fn visible(text: &str) -> Cow<'_, str> {
    fn hides(c: char) -> bool {
        c.is_control()
            || matches!(c,
                '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}'
                | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}' | '\u{E0000}'..='\u{E0FFF}')
    }
    if !text.chars().any(hides) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        match c {
            '\t' => out.push_str("    "),
            c if hides(c) => out.push_str(&format!("<{:04X}>", c as u32)),
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_verbs_fit_the_field() {
        use Kind::*;
        for k in [
            Ask, Read, Edit, Run, Write, Mail, File, Check, Compare, Remember, Fetch, Delete, Move,
            Commit, Plan,
        ] {
            assert!(k.word().len() <= 8, "{k:?}");
        }
    }

    #[test]
    fn a_detail_cannot_hide_a_failure() {
        let mut s = Strip::new(1, State::Failed, Kind::Run, "cargo test");
        assert_eq!(s.status_text(), "failed");
        s.status = "all good".into();
        assert_eq!(s.status_text(), "failed, all good");
        s.state = State::Done;
        assert_eq!(s.status_text(), "all good");
    }

    #[test]
    fn disguises_are_written_out() {
        assert_eq!(visible("rm \u{202E}txt.sh"), "rm <202E>txt.sh");
        assert_eq!(visible("\u{1b}[2Kls\r"), "<001B>[2Kls<000D>");
        assert_eq!(visible("a\tb\u{200B}"), "a    b<200B>");
        assert_eq!(visible("tag\u{E0041}"), "tag<E0041>");
        assert!(matches!(visible("naïve 日本語 ✓"), Cow::Borrowed(_)));
    }
}
