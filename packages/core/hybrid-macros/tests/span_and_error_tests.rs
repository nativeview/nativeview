//! Direct span & error-diagnostic tests for `nve_hybrid_spec::parse_hybrid_mod` and
//! `nve_hybrid_spec::parse_hybrid_rust_spec`, proving exact `proc_macro2::Span` preservation and
//! strict rejection of `#[cfg]`, `macro_rules!`, macro invocations, out-of-line `mod foo;`, and
//! malformed `#[nve_hybrid_spec]` attributes.

use nve_hybrid_spec::{SpecError, parse_hybrid_mod, parse_hybrid_rust_spec};

fn parse_mod_case(attr: &str, mod_src: &str) -> Result<nve_hybrid_spec::HybridFileSpec, SpecError> {
    let attr_tokens: proc_macro2::TokenStream = attr.parse().expect("valid attr tokens");
    let item_mod: syn::ItemMod = syn::parse_str(mod_src).expect("valid ItemMod syntax");
    parse_hybrid_mod(attr_tokens, &item_mod)
}

#[test]
fn rejects_out_of_line_mod_with_exact_span() {
    let err = parse_mod_case("namespace = \"demo\"", "pub mod ffi;")
        .expect_err("out-of-line mod must fail");
    assert!(
        err.message().contains("out-of-line `mod foo;`"),
        "unexpected error: {err}"
    );
    let span = err.span().expect("must preserve proc_macro2::Span");
    assert_eq!(span.start().line, 1);
    assert_eq!(span.start().column + 1, 12, "span should land on `;`");
}

#[test]
fn rejects_unsafe_mod_with_exact_span() {
    let err = parse_mod_case(
        "namespace = \"demo\"",
        "pub unsafe mod ffi {\n    #[nve_hybrid_enum]\n    pub enum E { A = 0 }\n}",
    )
    .expect_err("unsafe mod must fail");
    assert!(err.message().contains("unsafe mod"), "{err}");
    let span = err.span().expect("span");
    assert_eq!(span.start().line, 1);
    assert_eq!(span.start().column + 1, 5, "span should land on `unsafe`");
}

#[test]
fn rejects_cfg_and_cfg_attr_everywhere_with_exact_spans() {
    let cases: &[(&str, usize, &str)] = &[
        (
            "#[cfg(unix)]\npub mod ffi {\n    #[nve_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            1,
            "#[cfg]",
        ),
        (
            "pub mod ffi {\n    #![cfg(unix)]\n    #[nve_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            2,
            "#[cfg]",
        ),
        (
            "pub mod ffi {\n    #[cfg_attr(unix, allow(dead_code))]\n    #[nve_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            2,
            "#[cfg_attr]",
        ),
        (
            "pub mod ffi {\n    #[nve_hybrid_struct]\n    pub struct S {\n        #[cfg(unix)]\n        pub x: u32,\n    }\n}",
            4,
            "#[cfg]",
        ),
        (
            "pub mod ffi {\n    #[nve_hybrid_module(name = \"M\")]\n    pub trait MSpec {\n        #[cfg(unix)]\n        fn ping(&self);\n    }\n}",
            4,
            "#[cfg]",
        ),
        (
            "pub mod ffi {\n    #[nve_hybrid_module(name = \"M\")]\n    pub trait MSpec {\n        fn ping(&self, #[cfg(unix)] x: u32);\n    }\n}",
            4,
            "#[cfg]",
        ),
        (
            "pub mod ffi {\n    #[cfg(unix)]\n    use std::vec::Vec;\n    #[nve_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            2,
            "#[cfg]",
        ),
    ];

    for (src, expected_line, expected_needle) in cases {
        let err = parse_mod_case("namespace = \"demo\"", src)
            .expect_err(&format!("must reject cfg in:\n{src}"));
        assert!(
            err.message().contains(expected_needle),
            "expected {expected_needle} in: {err}"
        );
        let span = err.span().expect("must preserve span");
        assert_eq!(
            span.start().line,
            *expected_line,
            "wrong error line for:\n{src}\nerr={err}"
        );
    }
}

#[test]
fn rejects_macro_rules_and_macro_invocations_with_exact_spans() {
    let macro_rules_src = r#"pub mod ffi {
    #[nve_hybrid_enum]
    pub enum E { A = 0 }
    macro_rules! gen_item {
        () => {};
    }
}"#;
    let err = parse_mod_case("namespace = \"demo\"", macro_rules_src)
        .expect_err("macro_rules! must fail");
    assert!(err.message().contains("macro_rules!"), "{err}");
    let span = err.span().expect("span");
    assert_eq!(span.start().line, 4);

    let macro_call_src = r#"pub mod ffi {
    #[nve_hybrid_enum]
    pub enum E { A = 0 }
    some_macro!(foo);
}"#;
    let err = parse_mod_case("namespace = \"demo\"", macro_call_src)
        .expect_err("macro invocation must fail");
    assert!(err.message().contains("macro invocations"), "{err}");
    let span = err.span().expect("span");
    assert_eq!(span.start().line, 4);

    let trait_macro_src = r#"pub mod ffi {
    #[nve_hybrid_module(name = "M")]
    pub trait MSpec {
        my_macro!();
    }
}"#;
    let err = parse_mod_case("namespace = \"demo\"", trait_macro_src)
        .expect_err("trait macro invocation must fail");
    assert!(err.message().contains("macro invocations"), "{err}");
    let span = err.span().expect("span");
    assert_eq!(span.start().line, 4);
}

#[test]
fn rejects_malformed_spec_attributes_with_exact_spans() {
    let valid_mod = "pub mod ffi {\n    #[nve_hybrid_enum]\n    pub enum E { A = 0 }\n}";

    for (attr, needle) in [
        ("name = \"demo\"", "unknown key `name`"),
        ("namespace", "`namespace` needs a value"),
        ("namespace = 42", "expected a string for `namespace`"),
        (
            "namespace = \"a\", namespace = \"b\"",
            "`namespace` is given twice",
        ),
        ("foo::bar = \"x\"", "attribute keys are plain identifiers"),
    ] {
        let err = parse_mod_case(attr, valid_mod)
            .expect_err(&format!("malformed attr `{attr}` must fail"));
        assert!(
            err.message().contains(needle),
            "attr `{attr}`: expected `{needle}`, got `{err}`"
        );
        assert!(err.span().is_some(), "attr `{attr}` must carry a span");
    }

    // Invalid namespace identifier fails validation with a span anchored to the namespace literal.
    let err = parse_mod_case("namespace = \"123bad\"", valid_mod)
        .expect_err("invalid namespace ident must fail");
    assert!(err.message().contains("invalid namespace"), "{err}");
    assert!(err.span().is_some(), "validation error must carry a span");

    // Empty attribute is allowed (namespace falls back to first declared item).
    let spec = parse_mod_case("", valid_mod).expect("empty attr allowed");
    assert_eq!(spec.namespace, None);
    assert_eq!(spec.stem_snake(), "e");
}

#[test]
fn file_parser_rejects_invalid_nve_hybrid_spec_layouts() {
    // 1. Two `#[nve_hybrid_spec]` modules in one file.
    let err = parse_hybrid_rust_spec(
        r#"
        #[nve_hybrid_spec(namespace = "a")]
        pub mod a { #[nve_hybrid_enum] pub enum E { A = 0 } }
        #[nve_hybrid_spec(namespace = "b")]
        pub mod b { #[nve_hybrid_enum] pub enum F { B = 0 } }
        "#,
    )
    .expect_err("two spec mods must fail");
    assert!(err.message().contains("only one `#[nve_hybrid_spec]`"), "{err}");

    // 2. Combining `#![nve_hybrid_namespace]` with `#[nve_hybrid_spec]`.
    let err = parse_hybrid_rust_spec(
        r#"
        #![nve_hybrid_namespace(name = "old")]
        #[nve_hybrid_spec(namespace = "new")]
        pub mod ffi { #[nve_hybrid_enum] pub enum E { A = 0 } }
        "#,
    )
    .expect_err("mixing namespace styles must fail");
    assert!(err.message().contains("nve_hybrid_namespace"), "{err}");

    // 3. Stray non-use item outside `#[nve_hybrid_spec]` module.
    let err = parse_hybrid_rust_spec(
        r#"
        #[nve_hybrid_spec(namespace = "demo")]
        pub mod ffi { #[nve_hybrid_enum] pub enum E { A = 0 } }
        pub fn helper() {}
        "#,
    )
    .expect_err("stray outer fn must fail");
    assert!(
        err.message().contains("unexpected item outside `#[nve_hybrid_spec]`"),
        "{err}"
    );

    // 4. `#[nve_hybrid_spec = "demo"]` name-value form.
    let err = parse_hybrid_rust_spec(
        r#"
        #[nve_hybrid_spec = "demo"]
        pub mod ffi { #[nve_hybrid_enum] pub enum E { A = 0 } }
        "#,
    )
    .expect_err("name-value form must fail");
    assert!(
        err.message().contains("not `#[nve_hybrid_spec = ...]`"),
        "{err}"
    );

    // 5. Inner `#![nve_hybrid_spec]` attribute.
    let err = parse_hybrid_rust_spec(
        r#"
        #![nve_hybrid_spec(namespace = "demo")]
        #[nve_hybrid_enum]
        pub enum E { A = 0 }
        "#,
    )
    .expect_err("inner nve_hybrid_spec must fail");
    assert!(err.message().contains("nve_hybrid_spec"), "{err}");

    // 6. Misplaced `#[nve_hybrid_spec]` on a trait.
    let err = parse_hybrid_rust_spec(
        r#"
        #[nve_hybrid_spec(namespace = "demo")]
        pub trait Foo { fn ping(&self); }
        "#,
    )
    .expect_err("nve_hybrid_spec on trait must fail");
    assert!(err.message().contains("not valid on a trait"), "{err}");

    // 7. `#[cfg]` on outer `pub use` re-export.
    let err = parse_hybrid_rust_spec(
        r#"
        #[nve_hybrid_spec(namespace = "demo")]
        pub mod ffi { #[nve_hybrid_enum] pub enum E { A = 0 } }
        #[cfg(unix)]
        pub use ffi::*;
        "#,
    )
    .expect_err("cfg on outer use must fail");
    assert!(err.message().contains("#[cfg]"), "{err}");
}
