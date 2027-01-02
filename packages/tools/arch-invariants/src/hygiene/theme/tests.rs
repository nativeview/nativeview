use super::*;

fn problems(src: &str) -> Vec<&'static str> {
    token_hygiene_violations(src)
        .expect("valid Rust")
        .into_iter()
        .map(|(_, why)| why)
        .collect()
}

#[test]
fn color_literals_and_patterns_are_classified_via_ast() {
    assert_eq!(problems(r#"fn f() { let _ = "color: #0f172a;"; }"#), vec![MSG_CSS_LITERAL]);
    assert_eq!(problems(r#"fn f() { let _ = "color: #0f18;"; }"#), vec![MSG_CSS_LITERAL]);
    for color in ["#1042", "fill: #1042", "1px #1042", "solid #104", "a #1042ff", "linear-gradient(#1042", "red, #1042", "8px #0008"] {
        assert_eq!(problems(&format!("fn f() {{ let _ = {color:?}; }}")), vec![MSG_CSS_LITERAL], "{color}");
    }
    for number in ["Invoice #1042", "Harbor Roasters · #1042", "see #10425", "issue #1042 is open"] {
        assert_eq!(problems(&format!("fn f() {{ let _ = {number:?}; }}")), Vec::<&str>::new(), "{number}");
    }
    assert_eq!(
        problems(r##"fn f() { let _ = r#"color: rgba(0, 0, 0, 0.5);"#; }"##),
        vec![MSG_CSS_LITERAL]
    );
    assert_eq!(problems(r#"fn f() { let _ = "fill: oklch(0.7 0.1 200);"; }"#), vec![MSG_CSS_LITERAL]);
    assert_eq!(problems("fn f() { let _ = ColorRgba::rgb(1, 2, 3); }"), vec![MSG_RGBA_LITERAL]);
    assert_eq!(problems("fn f() { let _ = Rgba::rgb(1, 2, 3); }"), vec![MSG_RGBA_LITERAL]);
    assert_eq!(problems("fn f() { let _ = Rgba::rgba(1, 2, 3, 255); }"), vec![MSG_RGBA_LITERAL]);
    assert_eq!(problems("fn f() { let _ = ColorRgba::from_u32(0x0f172aff); }"), vec![MSG_RGBA_LITERAL]);
    assert_eq!(problems("fn f() { let _ = ColorRgba { r: 1, g: 2, b: 3, a: 255 }; }"), vec![MSG_RGBA_LITERAL]);
    assert_eq!(problems("fn f() { let _ = nativeview_abi::ColorRgba { a: 28, ..t }; }"), vec![MSG_RGBA_LITERAL]);
    assert_eq!(problems("fn f() { let _ = Rgba { r: 1, g: 2, b: 3, a: 255 }; }"), vec![MSG_RGBA_LITERAL]);
    assert_eq!(problems("fn f() { let _ = t.text.hex().to_string(); }"), vec![MSG_HEX_ALLOC]);
    assert_eq!(problems("fn f() { let _ = t.text.hex().to_owned(); }"), vec![MSG_HEX_ALLOC]);
    assert_eq!(problems("struct DocsTheme;"), vec![MSG_STALE_TYPE]);
}

#[test]
fn destructuring_char_literals_raw_strings_and_comments_do_not_false_positive() {
    let ok_src = r##"
/// Doc comment mentioning #fff and ColorRgba::rgb(1, 2, 3) is ignored.
pub fn destructure_and_literals(c: ColorRgba, bits: u32) -> nativeview_abi::ColorRgba {
    let ColorRgba { r, g, b, a } = c;
    let Rgba { r: _, .. } = c.into();
    let quote_char = '"';
    let quote_byte = b'"';
    let raw_ok = r#"no colors here, just "quotes" and #install and #abcdefg"#;
    let from_var = ColorRgba::from_u32(bits);
    let _ = (r, g, b, a, quote_char, quote_byte, raw_ok, from_var, to_rgb(bits), accent_rgba(x));
    // Trailing comment #0f172a and ColorRgba::rgb(0, 0, 0)
    c
}
pub struct ColorRgba { pub r: u8 }
impl ColorRgba {}
"##;
    assert_eq!(problems(ok_src), Vec::<&str>::new());
}

#[test]
fn cfg_test_predicates_evaluate_boolean_semantics_and_impl_items() {
    let src = r#"
#[cfg(test)]
mod tests {
    fn a() { let _ = Rgba::rgb(1, 2, 3); }
}

#[cfg(all(feature = "x", test))]
fn feature_then_test() {
    let _ = ColorRgba { r: 0, g: 0, b: 0, a: 255 };
}

#[cfg(all(not(target_arch = "wasm32"), test))]
fn not_wasm_then_test() {
    let _ = Rgba::rgb(2, 2, 2);
}

struct Host;
impl Host {
    #[cfg(test)]
    fn test_only_method() {
        let _ = Rgba::rgb(3, 3, 3);
    }

    #[cfg(any(test, feature = "x"))]
    fn prod_when_feature_enabled() {
        let _ = Rgba::rgb(4, 4, 4);
    }
}

#[cfg(any(test, feature = "x"))]
fn any_test_or_feature_is_production() {
    let _ = Rgba::rgb(5, 5, 5);
}
"#;
    let hits = token_hygiene_violations(src).expect("valid Rust");
    assert_eq!(
        hits.len(),
        2,
        "only the two `#[cfg(any(test, feature = \"x\"))]` items may fire, got {hits:?}"
    );
    assert!(hits.iter().all(|&(_, why)| why == MSG_RGBA_LITERAL));
}

#[test]
fn solid_sinks_honors_boolean_cfg_predicates_and_impl_items() {
    let src = r#"
#[cfg(all(feature = "x", test))]
fn skipped_in_test() {
    let _ = style.border(1.0, t.status.accent.solid);
}

#[cfg(all(not(target_arch = "wasm32"), test))]
fn skipped_not_wasm_test() {
    let _ = style.border(1.0, t.status.accent.solid);
}

struct Host;
impl Host {
    #[cfg(test)]
    fn skipped_impl_method() {
        let _ = style.border(1.0, t.status.accent.solid);
    }

    #[cfg(any(test, feature = "x"))]
    fn caught_impl_method() {
        let _ = style.border(1.0, t.status.accent.solid);
    }
}

#[cfg(any(test, feature = "x"))]
fn caught_any_cfg() {
    let _ = style.border(1.0, t.status.accent.solid);
}
"#;
    let lines = solid_sinks::non_fill_solid_lines(src).expect("valid Rust");
    assert_eq!(lines.len(), 2, "only the two `any(test, ...)` items may fire: {lines:?}");
}

#[test]
fn theme_tree_scrapes_handle_multiline_raw_strings_char_quotes_and_cfg_test() {
    let src = r##"
fn safe() {
    let _q = '"';
    let _b = b'"';
    let _id = data_attr_of(store, root, "data-nv-id");
    let _mode = site.theme_mode.get();
}

#[cfg(all(feature = "x", test))]
fn skipped_in_test() {
    let _ = data_attr_of(store, root, "data-theme-mode");
}

#[cfg(any(test, feature = "x"))]
fn caught_in_any_cfg() {
    let _ = data_attr_of(
        store,
        root,
        r#"DATA-THEME-MODE"#,
    );
}

fn caught_method_call() {
    let _ = host.data_attr_of(
        root,
        "ThemeMode",
    );
}
"##;
    let lines = theme_tree_scrape_lines(src).expect("valid Rust");
    assert_eq!(lines.len(), 2, "expected 2 scrape hits (any-cfg + method call): {lines:?}");
}
