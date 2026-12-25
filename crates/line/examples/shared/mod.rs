//! One made-up job for both examples.

use aivyx_line::{Action, Kind, Line, Note, PageLine, State, Strip};

fn strip(id: u64, state: State, kind: Kind, title: &str, amount: &str, status: &str) -> Strip {
    Strip {
        when: id.to_string(),
        amount: amount.into(),
        status: status.into(),
        phase: (id < 100).then(|| "Read the project".into()),
        ..Strip::new(id, state, kind, title)
    }
}

fn keys() -> Vec<Action> {
    [
        ("y", "sign"),
        ("n", "send back"),
        ("d", "send back with a note"),
        ("A", "all session"),
    ]
    .map(|(key, label)| Action {
        key: key.into(),
        label: label.into(),
    })
    .to_vec()
}

pub fn job() -> Line {
    use State::*;
    let mut l = Line::new();
    for id in 1..100 {
        l.put(strip(
            id,
            Done,
            if id % 4 == 0 { Kind::Run } else { Kind::Read },
            "src/lib.rs",
            "",
            "",
        ));
    }
    for (id, title) in [
        (140, "src/import.rs"),
        (141, "src/model.rs"),
        (142, "tests/import.rs"),
    ] {
        l.put(strip(id, Done, Kind::Read, title, "", ""));
    }
    l.put(Strip {
        signed: true,
        ..strip(143, Done, Kind::Edit, "src/import.rs", "+8 -1", "10:38")
    });
    l.put(strip(
        144,
        Failed,
        Kind::Run,
        "cargo test import",
        "",
        "exit 101",
    ));
    l.put(strip(145, SentBack, Kind::Edit, "src/model.rs", "+12", ""));
    l.put(Strip {
        signed: true,
        ..strip(146, Done, Kind::Edit, "tests/import.rs", "+16", "10:41")
    });
    l.put(strip(147, Running, Kind::Check, "cargo check", "", "4 s"));
    l.put(Strip {
        page: vec![
            PageLine::Same(Some(6), "/// One row of an imported file.".into()),
            PageLine::Removed(Some(7), "#[derive(Debug, Clone)]".into()),
            PageLine::Added(
                Some(7),
                "#[derive(Debug, Clone, PartialEq, Eq, Hash)]".into(),
            ),
            PageLine::Same(Some(8), "pub struct Row {".into()),
        ],
        notes: vec![Note {
            line: 2,
            text: "The import keeps seen rows in a set, so a row needs Eq and Hash.".into(),
            by_operator: false,
        }],
        actions: keys(),
        ..strip(148, Held, Kind::Edit, "src/model.rs", "+1 -1", "")
    });
    l.put(Strip {
        page: vec![PageLine::Code("git push origin import-duplicates".into())],
        warnings: vec!["leaves this machine".into()],
        actions: keys(),
        ..strip(149, Held, Kind::Run, "git push", "", "")
    });
    l.put(strip(150, Planned, Kind::Run, "cargo clippy", "", ""));
    l.put(strip(
        151,
        Planned,
        Kind::Commit,
        "Skip duplicate rows",
        "",
        "last",
    ));
    l
}
