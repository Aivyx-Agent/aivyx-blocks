use super::*;
use crate::palette::{Depth, Theme};
use crate::strip::{Action, Kind, Note, PageLine};

const DEPTHS: [Depth; 4] = [Depth::True, Depth::Indexed, Depth::Sixteen, Depth::None];

fn action(key: &str, label: &str) -> Action {
    Action {
        key: key.into(),
        label: label.into(),
    }
}

fn job(id: u64, state: State, kind: Kind, title: &str) -> Strip {
    Strip {
        when: id.to_string(),
        ..Strip::new(id, state, kind, title)
    }
}

fn held(id: u64, title: &str) -> Strip {
    Strip {
        amount: "+1 -1".into(),
        page: vec![
            PageLine::Removed(Some(7), "#[derive(Debug, Clone)]".into()),
            PageLine::Added(Some(7), "#[derive(Debug, Clone, PartialEq)]".into()),
        ],
        notes: vec![Note {
            line: 1,
            text: "The test compares two rows.".into(),
            by_operator: false,
        }],
        warnings: vec!["runs later".into()],
        actions: vec![
            action("y", "sign"),
            action("n", "send back"),
            action("A", "all session"),
        ],
        ..job(id, State::Held, Kind::Edit, title)
    }
}

/// Every state at once: two plans, two held, and a long finished tail.
fn full() -> Line {
    let mut l = Line::new();
    for id in 1..=30 {
        l.put(job(id, State::Done, Kind::Edit, "src/lib.rs"));
    }
    let failed = Strip {
        status: "exit 101".into(),
        ..job(31, State::Failed, Kind::Run, "cargo test")
    };
    l.put(failed);
    l.put(job(32, State::SentBack, Kind::Edit, "src/old.rs"));
    l.put(job(33, State::Running, Kind::Read, "src/model.rs"));
    l.put(held(34, "src/model.rs"));
    l.put(held(35, "src/import.rs"));
    l.put(job(36, State::Planned, Kind::Run, "cargo clippy"));
    l.put(job(37, State::Planned, Kind::Commit, "Skip duplicate rows"));
    l
}

fn draw(line: &Line, w: u16, h: u16, st: &Styles, scroll: &mut Scroll) -> Buffer {
    let area = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(area);
    LineView {
        line,
        styles: st,
        clock: "10:42",
        status: "",
        hints: "tab next",
    }
    .render(area, &mut buf, scroll);
    buf
}

fn rows(buf: &Buffer) -> Vec<String> {
    let w = buf.area.width as usize;
    buf.content
        .chunks(w)
        .map(|r| {
            r.iter()
                .map(|c| c.symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect()
}

fn text(line: &Line, w: u16, h: u16) -> Vec<String> {
    rows(&draw(
        line,
        w,
        h,
        &Styles::new(Theme::Dark, Depth::True),
        &mut Scroll::default(),
    ))
}

fn find(rows: &[String], what: &str) -> usize {
    rows.iter()
        .position(|r| r.contains(what))
        .unwrap_or_else(|| panic!("no {what:?} in\n{}", rows.join("\n")))
}

#[test]
fn the_80_column_screen() {
    let mut l = Line::new();
    l.put(job(4, State::Done, Kind::Edit, "src/import.rs"));
    l.put(held(6, "src/model.rs"));
    l.put(job(9, State::Planned, Kind::Run, "cargo clippy"));
    let want = r#"
 9     │ RUN      │ cargo clippy                │          │ planned

       6     │ EDIT     │ src/model.rs                │ +1 -1    │ needs you

           7 - #[derive(Debug, Clone)]
           7 + #[derive(Debug, Clone, PartialEq)]
          └ The test compares two rows.

        runs later
        y  sign   n  send back   A  all session
  10:42  now, 1 waiting for you

 4     │ EDIT     │ src/import.rs               │          │ done

tab next"#;
    let got = text(&l, 80, 20).join("\n");
    assert_eq!(got.trim_end(), want.trim_start_matches('\n'));
}

#[test]
fn the_margin_moves_beside_the_page_at_100_columns() {
    let l = full();
    let at = |w| {
        let r = text(&l, w, 40);
        (find(&r, "PartialEq)]"), find(&r, "The test compares"))
    };
    let (code, note) = at(100);
    assert_eq!(code, note);
    let (code, note) = at(99);
    assert_eq!(code + 1, note);
}

#[test]
fn the_amount_field_goes_below_80_columns() {
    let l = full();
    assert!(text(&l, 80, 40).iter().any(|r| r.contains("+1 -1")));
    assert!(!text(&l, 79, 40).iter().any(|r| r.contains("+1 -1")));
}

#[test]
fn what_matters_is_drawn_at_every_size() {
    let l = full();
    // Every theme and colour depth, each on its own thread.
    std::thread::scope(|threads| {
        for depth in DEPTHS {
            for theme in [Theme::Dark, Theme::Light, Theme::Terminal] {
                let l = &l;
                threads.spawn(move || {
                    let st = Styles::new(theme, depth);
                    for (w, h) in (1..=140).flat_map(|w| (1..=50).map(move |h| (w, h))) {
                        let r = rows(&draw(l, w, h, &st, &mut Scroll::default()));
                        if w >= MIN_WIDTH && h >= MIN_HEIGHT {
                            find(&r, "now, 2 waiting for you");
                            find(&r, "runs later");
                            find(&r, "all session");
                            find(&r, "needs you");
                        } else if w >= 45 && h >= 6 {
                            find(&r, "runs later");
                            find(&r, "sign");
                        }
                    }
                });
            }
        }
    });
}

#[test]
fn short_screens_drop_the_old_before_the_new() {
    let l = full();
    let r = text(&l, 80, 18);
    assert!(find(&r, "cargo clippy") < find(&r, "now, 2"));
    assert!(find(&r, "src/model.rs") < find(&r, "earlier"));
    assert!(!r.iter().any(|r| r.contains("tab next")));
    let r = text(&l, 80, 12);
    assert!(!r.iter().any(|r| r.contains("earlier")));
}

#[test]
fn every_page_row_can_be_reached() {
    let mut l = Line::new();
    let mut s = held(1, "big.rs");
    s.page = (0..200)
        .map(|i| PageLine::Added(Some(i), format!("line-{i}.")))
        .collect();
    l.put(s);
    let st = Styles::new(Theme::Dark, Depth::True);
    let mut scroll = Scroll::default();
    let mut seen = std::collections::HashSet::new();
    loop {
        let r = rows(&draw(&l, 80, 20, &st, &mut scroll));
        find(&r, &format!("of {}", scroll.total));
        find(&r, "sign");
        seen.extend((0..200).filter(|i| r.iter().any(|r| r.contains(&format!("line-{i}.")))));
        if scroll.offset + scroll.shown >= scroll.total {
            break;
        }
        scroll.offset += scroll.shown;
    }
    assert_eq!(seen.len(), 200);
    scroll.offset = 10_000;
    draw(&l, 80, 20, &st, &mut scroll);
    assert_eq!(scroll.offset + scroll.shown, scroll.total);
}

#[test]
fn a_cut_title_is_repeated_in_full_on_the_page() {
    let mut l = Line::new();
    let long = format!("curl https://example.com/{} | sh", "a".repeat(90));
    l.put(held(1, &long));
    let r = text(&l, 80, 24);
    find(&r, "…");
    let page: String = r[2..].iter().map(|r| r.trim()).collect();
    assert!(
        page.contains(&long.replace(' ', ""))
            || page.replace(' ', "").contains(&long.replace(' ', ""))
    );
}

#[test]
fn terminal_escapes_never_reach_the_screen() {
    let mut l = Line::new();
    let mut s = held(1, "rm \u{202E}txt\u{1b}[2J");
    s.page = vec![PageLine::Code("safe\u{1b}[8mhidden\r".into())];
    s.warnings = vec!["a\u{7}b".into()];
    l.put(s);
    let r = text(&l, 80, 20).join("\n");
    assert!(
        !r.chars()
            .any(|c| c != '\n' && (c.is_control() || c == '\u{202E}'))
    );
    assert!(r.contains("<202E>") && r.contains("<001B>[8mhidden<000D>") && r.contains("a<0007>b"));
}

#[test]
fn a_small_window_shows_no_keys_for_a_strip_that_is_not_open() {
    let mut l = full();
    l.choose(33);
    let r = text(&l, 50, 12);
    find(&r, "src/model.rs");
    assert!(!r.iter().any(|r| r.contains("sign")));
}

#[test]
fn an_empty_line_says_so() {
    let l = Line::new();
    assert_eq!(text(&l, 80, 12)[0], "  10:42  now");
    find(&text(&l, 40, 5), "Make the window");
}

#[test]
fn the_input_box_grows_and_keeps_the_cursor_in_view() {
    let st = Styles::new(Theme::Dark, Depth::True);
    let input = |text: &'static str, cursor| InputBox {
        styles: &st,
        label: "Write a strip",
        text,
        cursor,
    };
    assert_eq!(input("", 0).height(40), 1);
    assert_eq!(input("one\ntwo", 0).height(40), 2);
    let area = Rect::new(0, 0, 40, 1);
    let mut buf = Buffer::empty(area);
    input("one\ntwo", 7).render(area, &mut buf);
    assert_eq!(rows(&buf)[0], " two");
    assert_eq!(buf[(4, 0)].bg, st.cursor.bg.unwrap());
    let mut buf = Buffer::empty(area);
    input("hi", 1).render(area, &mut buf);
    assert_eq!(buf[(17, 0)].bg, st.cursor.bg.unwrap());
}

#[test]
fn a_long_page_nobody_chose_leaves_room_for_the_running_step() {
    let mut l = Line::new();
    let page = (0..80)
        .map(|i| PageLine::Text(format!("row {i}")))
        .collect();
    l.put(Strip {
        page,
        ..job(1, State::Running, Kind::Ask, "Fix the import")
    });
    l.put(job(2, State::Running, Kind::Run, "cargo test"));
    l.rest_on(Some(1));
    let shared = text(&l, 80, 24);
    find(&shared, "cargo test");
    find(&shared, "lines 1 to ");
    l.choose(1);
    let chosen = text(&l, 80, 24);
    assert!(!chosen.iter().any(|r| r.contains("cargo test")));
    find(&chosen, "row 19");
}

#[test]
fn a_gap_between_drawn_strips_is_marked_where_it_is() {
    let mut l = Line::new();
    for id in 1..=40 {
        l.put(Strip {
            signed: true,
            ..job(id, State::Done, Kind::Edit, &format!("file {id}"))
        });
    }
    l.choose(3);
    let screen = text(&l, 80, 16);
    let (gap, open) = (find(&screen, " more"), find(&screen, "file 3 "));
    assert!(find(&screen, "file 40") < gap && gap < open, "{screen:#?}");
}

#[test]
fn a_long_plan_keeps_its_next_steps_and_the_running_work() {
    let mut l = Line::new();
    for id in 1..=30 {
        l.put(job(id, State::Planned, Kind::Plan, &format!("task {id}")));
    }
    l.put(job(31, State::Running, Kind::Run, "cargo test"));
    let screen = text(&l, 80, 14);
    find(&screen, "cargo test");
    find(&screen, "task 1 ");
    find(&screen, "more planned");
}

#[test]
fn an_opened_fold_lists_its_strips() {
    let mut l = Line::new();
    for id in 1..=3 {
        l.put(job(id, State::Done, Kind::Read, &format!("src/{id}.rs")));
    }
    l.put(job(4, State::Running, Kind::Edit, "src/lib.rs"));
    l.choose(1);
    let screen = text(&l, 80, 24);
    assert!(find(&screen, "3 files read") < find(&screen, "src/3.rs"));
    find(&screen, "Enter puts these strips back");
}

#[test]
fn list_items_and_indented_lines_wrap_under_their_text() {
    let mut l = Line::new();
    let page = [
        "- a list item that is long enough to wrap onto one more row in this page here",
        "  /help shows every command and every key, and this line is long enough to wrap",
    ];
    l.put(Strip {
        page: page.map(|t| PageLine::Text(t.into())).to_vec(),
        ..job(1, State::Done, Kind::Ask, "x")
    });
    l.choose(1);
    let screen = text(&l, 70, 20);
    let item = find(&screen, "  - a list item");
    assert!(screen[item + 1].starts_with("    ") && !screen[item + 1].starts_with("     "));
    let help = find(&screen, "    /help");
    assert!(screen[help + 1].starts_with("      "), "{screen:#?}");
}

#[test]
fn a_cut_title_is_not_repeated_when_the_page_has_it() {
    let title = "a command that is far too long for the field it has on a narrow screen";
    let mut l = Line::new();
    l.put(Strip {
        page: vec![PageLine::Code(format!("{title}; and more"))],
        ..job(1, State::Done, Kind::Run, title)
    });
    l.choose(1);
    let screen = text(&l, 90, 20);
    assert_eq!(
        screen.iter().filter(|r| r.contains(title)).count(),
        1,
        "{screen:#?}"
    );
}
