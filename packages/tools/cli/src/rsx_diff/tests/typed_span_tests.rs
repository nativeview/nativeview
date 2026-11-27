//! Span-based literal attribute diffs: lowering, kind guards, grouping and coordinates.

use super::super::DiffOutcome;
use super::super::eval::TypedAttrValue as V;
use super::{assert_tier2_reason, diff_rsx_source, element_with, expect_tier1, typed_patch};

#[test]
fn literal_edits_patch_and_lower_like_the_typed_attribute_path() {
    let cases: Vec<(&str, &str, &str, &str, V)> = vec![
        // Floats and integers mirror `apply_numeric_attr` / `apply_int_attr` (f32, clamps).
        (
            "margin: 8.0,",
            "margin: -8.0,",
            "margin",
            "-8px",
            V::Float(-8.0),
        ),
        (
            "padding: 8.0,",
            "padding: -4.5,",
            "padding",
            "0px",
            V::Float(-4.5),
        ),
        (
            "width: 8.0,",
            "width: 120.5,",
            "width",
            "120.5px",
            V::Float(120.5),
        ),
        (
            "\"min-height\": 4.0,",
            "\"min-height\": 6.0,",
            "min-height",
            "6px",
            V::Float(6.0),
        ),
        (
            "font_size: 14.0,",
            "font_size: 0.25,",
            "font-size",
            "1px",
            V::Float(0.25),
        ),
        (
            "opacity: 1.0,",
            "opacity: 1.5,",
            "opacity",
            "1",
            V::Float(1.5),
        ),
        ("flex: 1.0,", "flex: 2.5,", "flex", "2.5", V::Float(2.5)),
        (
            "flex_shrink: 1.0,",
            "flex_shrink: -1.0,",
            "flex-shrink",
            "0",
            V::Float(-1.0),
        ),
        ("z_index: 1,", "z_index: -3,", "z-index", "-3", V::Int(-3)),
        (
            "z_index: 1i32,",
            "z_index: 7i32,",
            "z-index",
            "7",
            V::Int(7),
        ),
        (
            "z_index: 1.0,",
            "z_index: 2.9,",
            "z-index",
            "2",
            V::Float(2.9),
        ),
        (
            "border_radius: 4.0,",
            "border_radius: 6.25,",
            "border-radius",
            "6.25px",
            V::Float(6.25),
        ),
        ("gap: 4.0e0,", "gap: 1.5e1,", "gap", "15px", V::Float(15.0)),
        (
            "padding: 12,",
            "padding: 16,",
            "padding",
            "16px",
            V::Int(16),
        ),
        ("width: 10,", "width: -3,", "width", "0px", V::Int(-3)),
        // Strings pass through to the same CSS parser the compiled app uses.
        (
            "background_color: \"#fff\",",
            "background_color: r#\"#000\"#,",
            "background-color",
            "#000",
            V::String("#000".into()),
        ),
        (
            "color: \"red\",",
            "color: \"#00ff00\",",
            "color",
            "#00ff00",
            V::String("#00ff00".into()),
        ),
        (
            "\"font-weight\": \"400\",",
            "\"font-weight\": \"semibold\",",
            "font-weight",
            "semibold",
            V::String("semibold".into()),
        ),
        (
            "\"line-height\": \"20px\",",
            "\"line-height\": \"1.5\",",
            "line-height",
            "1.5",
            V::String("1.5".into()),
        ),
        (
            "\"display\": \"flex\",",
            "\"display\": \"none\",",
            "display",
            "none",
            V::String("none".into()),
        ),
        (
            "flex_direction: \"row\",",
            "flex_direction: \"column\",",
            "flex-direction",
            "column",
            V::String("column".into()),
        ),
        (
            "style: \"gap: {{1}}px;\",",
            "style: \"gap: 2px; padding: 1px;\",",
            "style",
            "gap: 2px; padding: 1px;",
            V::String("gap: 2px; padding: 1px;".into()),
        ),
    ];
    for (old_attr, new_attr, name, css, typed) in cases {
        let (old, new) = (element_with(old_attr), element_with(new_attr));
        let (patch, messages) = expect_tier1(diff_rsx_source("demo.rs", &old, &new, 7));
        assert_eq!(messages.len(), 1, "{old_attr} -> {new_attr}");
        let msg = &messages[0];
        assert_eq!(
            msg.attr_updates,
            vec![(name.to_owned(), css.to_owned())],
            "{old_attr} -> {new_attr}"
        );
        assert_eq!(msg.target_test_id.as_deref(), Some("box"));
        assert_eq!(msg.node_path, vec![0]);
        assert_eq!((msg.generation, msg.template_id.as_str()), (7, "demo.rs"));
        assert!(msg.text_replacements.is_empty());
        let [change] = patch.attr_changes.as_slice() else {
            panic!("expected one typed change for {old_attr} -> {new_attr}: {patch:?}");
        };
        assert_eq!(change.attr.name, name);
        assert_eq!(change.new, typed, "{old_attr} -> {new_attr}");
    }
}

#[test]
fn literal_kind_or_suffix_changes_rebuild() {
    for (old_attr, new_attr) in [
        ("padding: 8.0,", "padding: 8,"),
        ("padding: 8,", "padding: 8.0,"),
        ("padding: 8.0,", "padding: 8.0f32,"),
        ("z_index: 1,", "z_index: 1i32,"),
        ("padding: 8.0,", "padding: \"8px\","),
        ("background: \"#fff\",", "background: 1.0,"),
    ] {
        assert_tier2_reason(
            &element_with(old_attr),
            &element_with(new_attr),
            "literal kind changed",
        );
    }
}

#[test]
fn semantically_identical_rewrites_are_noop() {
    for (old_attr, new_attr) in [
        ("padding: 8.0,", "padding: 8.000 /* same */,"),
        ("padding: /* a */ 8.0,", "padding: 8.0 // b\n,"),
        ("z_index: 0x0F,", "z_index: 15,"),
        ("z_index: 1_000,", "z_index: 1000,"),
        ("color: \"#fff\",", "color: r#\"#fff\"#,"),
        ("margin: -0.0,", "margin: 0.0,"),
    ] {
        assert_eq!(
            diff_rsx_source(
                "demo.rs",
                &element_with(old_attr),
                &element_with(new_attr),
                2
            ),
            DiffOutcome::NoOp,
            "{old_attr} -> {new_attr}"
        );
    }
}

#[test]
fn unhonoured_invalid_or_lossy_values_rebuild() {
    for (old_attr, new_attr, needle) in [
        (
            "\"font-weight\": 400,",
            "\"font-weight\": 700,",
            "`font-weight` ignores 700",
        ),
        (
            "\"line-height\": 1.5,",
            "\"line-height\": 2.0,",
            "`line-height` ignores 2.0",
        ),
        (
            "color: \"#fff\",",
            "color: \"notacolor\",",
            "is not valid CSS",
        ),
        (
            "padding: \"8px\",",
            "padding: \"8pxx\",",
            "is not valid CSS",
        ),
        (
            "style: \"gap: 1px; padding: 2px;\",",
            "style: \"gap: 1px;\",",
            "drops `padding`",
        ),
        // Quoted names are looked up verbatim, as the runtime receives them.
        (
            "\"min_width\": 4.0,",
            "\"min_width\": 5.0,",
            "structural or logic edit",
        ),
        (
            "\"padding-top\": 4.0,",
            "\"padding-top\": 5.0,",
            "structural or logic edit",
        ),
    ] {
        assert_tier2_reason(&element_with(old_attr), &element_with(new_attr), needle);
    }
}

#[test]
fn edits_group_per_element_in_first_appearance_order_with_text_messages_first() {
    let base = r#"pub fn Two() -> Element {
    rsx! {
        view {
            test_id: "outer",
            padding: 8.0,
            view {
                test_id: "inner",
                width: 10.0,
                text { "Inner" }
            }
            gap: 4.0,
        }
    }
}
"#;
    let edited = base
        .replace("padding: 8.0", "padding: 16.0")
        .replace("gap: 4.0", "gap: 6.0")
        .replace("width: 10.0", "width: 25.0")
        .replace("\"Inner\"", "\"Inner text\"");
    let (patch, messages) = expect_tier1(diff_rsx_source("two.rs", base, &edited, 2));
    assert_eq!(patch.attr_changes.len(), 3);
    assert_eq!(messages.len(), 3);
    assert_eq!(
        messages[0].text_replacements,
        vec![("Inner".into(), "Inner text".into())]
    );
    assert_eq!(messages[0].target_test_id.as_deref(), Some("inner"));
    assert_eq!(
        messages[0].node_path,
        vec![0, 0, 0, 0],
        "view > view > text > literal"
    );
    // Parent / child / parent edits: the outer element's two edits merge into one message.
    assert_eq!(
        messages[1].attr_updates,
        vec![
            ("padding".into(), "16px".into()),
            ("gap".into(), "6px".into())
        ]
    );
    assert_eq!(messages[1].target_test_id.as_deref(), Some("outer"));
    assert_eq!(
        messages[2].attr_updates,
        vec![("width".into(), "25px".into())]
    );
    assert_eq!(messages[2].target_test_id.as_deref(), Some("inner"));
    assert_eq!(messages[2].node_path, vec![0, 0]);
}

#[test]
fn template_coordinates_are_call_site_plus_dfs_index() {
    let base = "fn header() -> Element {\n    rsx! { text { \"Head\" } }\n}\n\nfn body(on: bool) -> Element {\n    let inner = rsx! { view { test_id: \"leaf\", padding: 1.0 } };\n    rsx! {\n        view {\n            view { \"x\" }\n            if on {\n                pressable { test_id: \"go\", opacity: 1.0, \"Go\" }\n            }\n        }\n    }\n}\n";
    let edited = base
        .replace("opacity: 1.0", "opacity: 0.25")
        .replace("padding: 1.0", "padding: 2.0");
    let patch = typed_patch(base, &edited)
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("expected a typed patch"));
    let [leaf, go] = patch.attr_changes.as_slice() else {
        panic!("expected two changes: {patch:?}");
    };
    let coord = |c: &super::super::patch::TypedAttrChange| {
        let t = c.target.template;
        (t.line, t.column, t.index)
    };
    assert_eq!(coord(leaf), (6, 17, 0));
    assert_eq!(leaf.target.node_path, vec![0]);
    assert_eq!(
        coord(go),
        (7, 5, 1),
        "the `if` body is template 1 of the `rsx!` at 7:5"
    );
    assert_eq!(go.target.node_path, vec![0]);
    assert_eq!(
        go.to_string(),
        "opacity: 1.0 -> 0.25 (rsx!@7:5#1 path [0] test_id \"go\")"
    );
}
