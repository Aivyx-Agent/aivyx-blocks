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

use aivyx_models::FileRole;

#[test]
fn every_catalog_file_has_a_pinned_source_and_a_size() {
    for e in Registry::builtin().entries() {
        for f in &e.files {
            let src = f
                .source
                .as_deref()
                .unwrap_or_else(|| panic!("{}: no source", f.name));
            assert!(src.starts_with("https://huggingface.co/"), "{src}");
            assert!(!src.contains("/resolve/main/"), "{src}");
            assert!(f.size.is_some(), "{}: no size", f.name);
        }
    }
}

#[test]
fn every_catalog_model_has_a_llamacpp_serving_table() {
    for e in Registry::builtin().entries() {
        let serve = e
            .serve
            .as_ref()
            .unwrap_or_else(|| panic!("{}: no serve", e.id));
        assert!(serve.llamacpp.is_some(), "{}", e.id);
    }
}

#[test]
fn only_qwen4_has_a_strata_table() {
    let r = Registry::builtin();
    let with_strata: Vec<&str> = r
        .entries()
        .iter()
        .filter(|e| e.serve.as_ref().is_some_and(|s| s.strata.is_some()))
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(with_strata, ["qwen4-35b-a3b-ud-q4_k_xl"]);
}

#[test]
fn the_9b_lists_its_vision_projector() {
    let r = Registry::builtin();
    let m = r.get("qwen3.5-9b-q4_k_m").unwrap();
    let mmproj: Vec<&str> = m
        .files
        .iter()
        .filter(|f| f.role == Some(FileRole::Mmproj))
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(mmproj, ["Qwen3.5-9B-mmproj-F16.gguf"]);
}

#[test]
fn resolving_an_effort_twice_is_a_no_op() {
    for e in Registry::builtin().entries() {
        let Some(r) = &e.reasoning else { continue };
        for (level, v) in &r.map {
            if r.values.contains(level) {
                assert_eq!(v, level, "{}: map[{level}] must map to itself", e.id);
            }
        }
        for v in &r.values {
            assert_eq!(&e.reasoning_value(v).unwrap(), v, "{}: {v}", e.id);
        }
    }
}
