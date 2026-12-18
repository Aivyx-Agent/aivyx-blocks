//! The built-in catalog's own checks: it loads (every entry passes the
//! scale and sha256 rules, no served ID appears twice) and holds the three
//! measured models with their template facts.

use aivyx_models::{Registry, SCALE};

#[test]
fn the_catalog_loads_and_holds_the_three_measured_models() {
    let r = Registry::builtin();
    let ids: Vec<&str> = r.entries().iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "qwen4-35b-a3b-ud-q4_k_xl",
            "qwen3.8-27b-ud-q4_k_xl",
            "qwen3.5-9b-q4_k_m"
        ]
    );
}

#[test]
fn every_reasoning_map_covers_the_scale() {
    for e in Registry::builtin().entries() {
        if let Some(r) = &e.reasoning {
            for level in SCALE {
                let v = e.reasoning_value(level).unwrap();
                assert!(r.values.contains(&v), "{}: {level} -> {v}", e.id);
            }
        }
    }
}

#[test]
fn qwen4_has_no_medium_so_medium_sends_high() {
    let r = Registry::builtin();
    let m = r.lookup("qwen4-35b-a3b-ud-q4_k_xl").unwrap();
    assert_eq!(m.reasoning_value("medium").unwrap(), "high");
    assert_eq!(m.reasoning_value("max").unwrap(), "xhigh");
    assert_eq!(m.context_max, 1_048_576);
}

#[test]
fn the_27b_has_no_high_so_high_sends_xhigh() {
    let r = Registry::builtin();
    let m = r.lookup("Qwen3.8-27B-UD-Q4_K_XL").unwrap();
    assert_eq!(m.reasoning_value("high").unwrap(), "xhigh");
    assert_eq!(m.reasoning_value("off").unwrap(), "low");
    assert_eq!(m.reasoning_value("medium").unwrap(), "medium");
}

#[test]
fn the_9b_takes_no_reasoning_setting() {
    let r = Registry::builtin();
    assert!(r.lookup("Qwen3.5-9B-Q4_K_M").unwrap().reasoning.is_none());
}

#[test]
fn served_ids_include_the_gguf_file_name() {
    let r = Registry::builtin();
    for id in [
        "Qwen3.8-27B-UD-Q4_K_XL.gguf",
        "Qwen3.5-9B-Q4_K_M.gguf",
        "Qwen4-35B-A3B-UD-Q4_K_XL-00001-of-00002.gguf",
    ] {
        assert!(r.lookup(id).is_some(), "{id}");
    }
}
