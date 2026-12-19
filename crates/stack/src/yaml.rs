//! A small block-style YAML writer for compose files. Every string is
//! written double-quoted with JSON escapes (valid YAML), so no value can
//! be misread as a number, boolean, anchor or comment. That is YAML-level
//! safety only: compose's own `$VAR` interpolation is the caller's job
//! (`compose.rs` escapes `$` in literal values).

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Str(String),
    Int(i64),
    Bool(bool),
    List(Vec<Node>),
    Map(Vec<(String, Node)>),
}

pub fn emit(node: &Node) -> String {
    let mut out = String::new();
    match node {
        Node::Map(entries) => write_map(&mut out, entries, 0),
        Node::List(items) => write_list(&mut out, items, 0),
        scalar => {
            out.push_str(&scalar_text(scalar));
            out.push('\n');
        }
    }
    out
}

fn scalar_text(n: &Node) -> String {
    match n {
        Node::Str(s) => serde_json::to_string(s).expect("a string serializes"),
        Node::Int(i) => i.to_string(),
        Node::Bool(b) => b.to_string(),
        Node::List(l) if l.is_empty() => "[]".into(),
        Node::Map(m) if m.is_empty() => "{}".into(),
        _ => unreachable!("not a scalar"),
    }
}

fn is_inline(n: &Node) -> bool {
    match n {
        Node::List(l) => l.is_empty(),
        Node::Map(m) => m.is_empty(),
        _ => true,
    }
}

fn key_text(k: &str) -> String {
    let plain = !k.is_empty()
        && k.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/'));
    if plain {
        k.to_string()
    } else {
        serde_json::to_string(k).expect("a key serializes")
    }
}

fn write_map(out: &mut String, entries: &[(String, Node)], indent: usize) {
    let pad = " ".repeat(indent);
    for (k, v) in entries {
        out.push_str(&pad);
        out.push_str(&key_text(k));
        out.push(':');
        if is_inline(v) {
            out.push(' ');
            out.push_str(&scalar_text(v));
            out.push('\n');
        } else {
            out.push('\n');
            match v {
                Node::Map(m) => write_map(out, m, indent + 2),
                Node::List(l) => write_list(out, l, indent + 2),
                _ => unreachable!(),
            }
        }
    }
}

fn write_list(out: &mut String, items: &[Node], indent: usize) {
    let pad = " ".repeat(indent);
    for item in items {
        match item {
            Node::Map(m) if !m.is_empty() => {
                // The first key goes on the dash line; the rest line up under it.
                let mut inner = String::new();
                write_map(&mut inner, m, indent + 2);
                out.push_str(&pad);
                out.push_str("- ");
                out.push_str(&inner[indent + 2..]);
            }
            Node::List(l) if !l.is_empty() => unreachable!("compose needs no list of lists"),
            scalar => {
                out.push_str(&pad);
                out.push_str("- ");
                out.push_str(&scalar_text(scalar));
                out.push('\n');
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Node {
        Node::Str(v.into())
    }

    #[test]
    fn maps_lists_and_scalars() {
        let n = Node::Map(vec![
            ("name".into(), s("aivyx")),
            ("n".into(), Node::Int(3)),
            ("on".into(), Node::Bool(true)),
            ("list".into(), Node::List(vec![s("a"), s("b c")])),
            ("empty".into(), Node::Map(vec![])),
            ("nested".into(), Node::Map(vec![("k".into(), s("v"))])),
            (
                "items".into(),
                Node::List(vec![Node::Map(vec![
                    ("a".into(), s("1")),
                    ("b".into(), s("2")),
                ])]),
            ),
        ]);
        assert_eq!(
            emit(&n),
            "name: \"aivyx\"\nn: 3\non: true\nlist:\n  - \"a\"\n  - \"b c\"\nempty: {}\nnested:\n  k: \"v\"\nitems:\n  - a: \"1\"\n    b: \"2\"\n"
        );
    }

    #[test]
    fn strings_are_json_quoted() {
        let n = Node::Map(vec![(
            "k".into(),
            s("{\"reasoning_effort\":\"high\"} ${HOME}"),
        )]);
        assert_eq!(
            emit(&n),
            "k: \"{\\\"reasoning_effort\\\":\\\"high\\\"} ${HOME}\"\n"
        );
    }

    #[test]
    fn keys_that_need_quotes_get_them() {
        let n = Node::Map(vec![("a b".into(), s("x")), ("aivyx-pa".into(), s("y"))]);
        assert_eq!(emit(&n), "\"a b\": \"x\"\naivyx-pa: \"y\"\n");
    }
}
