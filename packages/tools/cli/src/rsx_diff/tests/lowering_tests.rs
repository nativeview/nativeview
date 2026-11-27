//! Registry and lowering guards: the registry is exactly the CSS-known attribute set, and every
//! lowered number is applied by `nve_components::css` (row-level parity with the typed path lives
//! in `surface_parity_tests.rs`).

use nve_components::{
    CssAttrResult, STYLE_LAYER_ALL, apply_css_attr_layers_status_to_tx, css_key_bits,
};
use nve_store::{NodeId, NodeStore};

use super::super::attrs::{AttrSpec, PATCHABLE_ATTR_NAMES, lookup_patchable_attr};
use super::super::eval::TypedAttrValue as V;
use super::super::patch::css_value;

fn spec(name: &str) -> &'static AttrSpec {
    lookup_patchable_attr(name, true).unwrap_or_else(|| panic!("{name}"))
}

fn apply(name: &str, css: &str) -> CssAttrResult {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let id = tx.create();
    tx.append_child(NodeId::ROOT, id);
    apply_css_attr_layers_status_to_tx(&mut tx, id, name, css, STYLE_LAYER_ALL)
}

/// Canonical (kebab-case) names `css_key_bits` recognizes.
const CSS_KEYS: &[&str] = &[
    "width",
    "height",
    "min-width",
    "min-height",
    "max-width",
    "max-height",
    "display",
    "flex-direction",
    "flex-wrap",
    "justify-content",
    "align-items",
    "flex",
    "flex-grow",
    "flex-shrink",
    "gap",
    "row-gap",
    "column-gap",
    "padding",
    "padding-horizontal",
    "padding-vertical",
    "margin",
    "background",
    "background-color",
    "border-color",
    "border-width",
    "border-radius",
    "opacity",
    "visibility",
    "overflow",
    "overflow-x",
    "overflow-y",
    "box-shadow",
    "z-index",
    "color",
    "overflow-wrap",
    "word-break",
    "white-space",
    "line-height",
    "font-size",
    "font-weight",
    "text-align",
];

#[test]
fn registry_is_exactly_the_css_known_attribute_set() {
    let mut registered: Vec<_> = PATCHABLE_ATTR_NAMES
        .iter()
        .copied()
        .filter(|n| *n != "style")
        .collect();
    let mut known = CSS_KEYS.to_vec();
    registered.sort_unstable();
    known.sort_unstable();
    assert_eq!(registered, known);
    for name in CSS_KEYS {
        assert!(css_key_bits(name).is_some(), "{name}");
        let snake = name.replace('-', "_");
        assert_eq!(
            lookup_patchable_attr(&snake, false).map(|s| s.name),
            Some(*name),
            "{snake}"
        );
        assert!(
            snake == *name || lookup_patchable_attr(&snake, true).is_none(),
            "quoted {snake}"
        );
    }
    for excluded in [
        "test_id",
        "testID",
        "data-testid",
        "key",
        "onclick",
        "href",
        "src",
        "value",
        "id",
        "class",
        "nve_style",
        "nve_table",
        "disabled",
        "padding-top",
        "cursor",
        "font-family",
        "",
        "a_very_long_attribute_name_beyond_the_buffer",
    ] {
        assert!(
            lookup_patchable_attr(excluded, false).is_none(),
            "{excluded}"
        );
    }
}

#[test]
fn every_lowered_number_is_applied_by_the_css_parser() {
    let numbers = [
        V::Float(8.0),
        V::Float(-4.5),
        V::Float(0.25),
        V::Float(33.3),
        V::Float(2.9),
        V::Float(1e30),
        V::Float(-1e30),
        V::Float(3.4e38),
        V::Int(12),
        V::Int(-7),
        V::Int(i64::MIN),
        V::Int(i64::MAX),
    ];
    let mut lowered = 0usize;
    for name in PATCHABLE_ATTR_NAMES {
        let spec = spec(name);
        for value in &numbers {
            match css_value(value, value, spec) {
                Ok(css) => {
                    lowered += 1;
                    assert!(spec.number.is_some(), "{name} lowered {value}");
                    assert!(
                        matches!(apply(name, &css), CssAttrResult::Applied(_)),
                        "{name}: {value} -> {css:?} is not applied by nve_components::css"
                    );
                }
                Err(_) => assert!(spec.number.is_none(), "{name} refused {value}"),
            }
        }
    }
    assert_eq!(lowered, 21 * numbers.len());
}

#[test]
fn strings_lower_only_when_valid_and_style_never_drops_declarations() {
    let s = |v: &str| V::String(v.into());
    assert_eq!(
        css_value(&s("1px"), &s("2px"), spec("padding")).as_deref(),
        Ok("2px")
    );
    assert!(css_value(&s("#fff"), &s("nope"), spec("color")).is_err());
    assert!(css_value(&s("flex"), &s("table"), spec("display")).is_err());
    assert_eq!(
        css_value(&s("gap: 1px;"), &s("gap: 2px; padding: 1px"), spec("style")).as_deref(),
        Ok("gap: 2px; padding: 1px")
    );
    let dropped = css_value(
        &s("gap: 1px; padding: 2px"),
        &s("padding: 2px"),
        spec("style"),
    );
    assert!(dropped.is_err_and(|e| e.contains("drops `gap`")));
    let lowered = [
        ("padding", V::Float(-4.5), "0px"),
        ("margin", V::Float(-4.5), "-4.5px"),
        ("font-size", V::Float(0.25), "1px"),
        ("opacity", V::Float(1.5), "1"),
        ("flex-grow", V::Float(-1.0), "0"),
        ("z-index", V::Float(2.9), "2"),
        ("z-index", V::Int(i64::MAX), "2147483647"),
        ("z-index", V::Int(i64::MIN), "-2147483648"),
        ("width", V::Float(33.3), "33.3px"),
        ("width", V::Int(-3), "0px"),
    ];
    for (name, value, css) in lowered {
        assert_eq!(
            css_value(&value, &value, spec(name)).as_deref(),
            Ok(css),
            "{name}: {value}"
        );
    }
}
