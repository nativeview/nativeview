//! Direct span & error-diagnostic tests for `nativeview_hybrid_spec::parse_hybrid_mod` and
//! `nativeview_hybrid_spec::parse_hybrid_rust_spec`, proving exact `proc_macro2::Span` preservation and
//! strict rejection of `#[cfg]`, `macro_rules!`, macro invocations, out-of-line `mod foo;`, and
//! malformed `#[nativeview_hybrid_spec]` attributes.

use nativeview_hybrid_spec::{SpecError, parse_hybrid_mod, parse_hybrid_rust_spec};

fn parse_mod_case(attr: &str, mod_src: &str) -> Result<nativeview_hybrid_spec::HybridFileSpec, SpecError> {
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
        "pub unsafe mod ffi {\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}",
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
            "#[cfg(unix)]\npub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            1,
            "#[cfg]",
        ),
        (
            "pub mod ffi {\n    #![cfg(unix)]\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            2,
            "#[cfg]",
        ),
        (
            "pub mod ffi {\n    #[cfg_attr(unix, allow(dead_code))]\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            2,
            "#[cfg_attr]",
        ),
        (
            "pub mod ffi {\n    #[nv_hybrid_struct]\n    pub struct S {\n        #[cfg(unix)]\n        pub x: u32,\n    }\n}",
            4,
            "#[cfg]",
        ),
        (
            "pub mod ffi {\n    #[nv_hybrid_module(name = \"M\")]\n    pub trait MSpec {\n        #[cfg(unix)]\n        fn ping(&self);\n    }\n}",
            4,
            "#[cfg]",
        ),
        (
            "pub mod ffi {\n    #[nv_hybrid_module(name = \"M\")]\n    pub trait MSpec {\n        fn ping(&self, #[cfg(unix)] x: u32);\n    }\n}",
            4,
            "#[cfg]",
        ),
        (
            "pub mod ffi {\n    #[cfg(unix)]\n    use std::vec::Vec;\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}",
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
    #[nv_hybrid_enum]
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
    #[nv_hybrid_enum]
    pub enum E { A = 0 }
    some_macro!(foo);
}"#;
    let err = parse_mod_case("namespace = \"demo\"", macro_call_src)
        .expect_err("macro invocation must fail");
    assert!(err.message().contains("macro invocations"), "{err}");
    let span = err.span().expect("span");
    assert_eq!(span.start().line, 4);

    let trait_macro_src = r#"pub mod ffi {
    #[nv_hybrid_module(name = "M")]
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
    let valid_mod = "pub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}";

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
fn file_parser_rejects_invalid_nv_hybrid_spec_layouts() {
    // 1. Two `#[nativeview_hybrid_spec]` modules in one file.
    let err = parse_hybrid_rust_spec(
        r#"
        #[nativeview_hybrid_spec(namespace = "a")]
        pub mod a { #[nv_hybrid_enum] pub enum E { A = 0 } }
        #[nativeview_hybrid_spec(namespace = "b")]
        pub mod b { #[nv_hybrid_enum] pub enum F { B = 0 } }
        "#,
    )
    .expect_err("two spec mods must fail");
    assert!(err.message().contains("only one `#[nativeview_hybrid_spec]`"), "{err}");

    // 2. Combining `#![nv_hybrid_namespace]` with `#[nativeview_hybrid_spec]`.
    let err = parse_hybrid_rust_spec(
        r#"
        #![nv_hybrid_namespace(name = "old")]
        #[nativeview_hybrid_spec(namespace = "new")]
        pub mod ffi { #[nv_hybrid_enum] pub enum E { A = 0 } }
        "#,
    )
    .expect_err("mixing namespace styles must fail");
    assert!(err.message().contains("nv_hybrid_namespace"), "{err}");

    // 3. Stray non-use item outside `#[nativeview_hybrid_spec]` module.
    let err = parse_hybrid_rust_spec(
        r#"
        #[nativeview_hybrid_spec(namespace = "demo")]
        pub mod ffi { #[nv_hybrid_enum] pub enum E { A = 0 } }
        pub fn helper() {}
        "#,
    )
    .expect_err("stray outer fn must fail");
    assert!(
        err.message().contains("unexpected item outside `#[nativeview_hybrid_spec]`"),
        "{err}"
    );

    // 4. `#[nativeview_hybrid_spec = "demo"]` name-value form.
    let err = parse_hybrid_rust_spec(
        r#"
        #[nativeview_hybrid_spec = "demo"]
        pub mod ffi { #[nv_hybrid_enum] pub enum E { A = 0 } }
        "#,
    )
    .expect_err("name-value form must fail");
    assert!(
        err.message().contains("not `#[nativeview_hybrid_spec = ...]`"),
        "{err}"
    );

    // 5. Inner `#![nativeview_hybrid_spec]` attribute.
    let err = parse_hybrid_rust_spec(
        r#"
        #![nativeview_hybrid_spec(namespace = "demo")]
        #[nv_hybrid_enum]
        pub enum E { A = 0 }
        "#,
    )
    .expect_err("inner nativeview_hybrid_spec must fail");
    assert!(err.message().contains("nativeview_hybrid_spec"), "{err}");

    // 6. Misplaced `#[nativeview_hybrid_spec]` on a trait.
    let err = parse_hybrid_rust_spec(
        r#"
        #[nativeview_hybrid_spec(namespace = "demo")]
        pub trait Foo { fn ping(&self); }
        "#,
    )
    .expect_err("nativeview_hybrid_spec on trait must fail");
    assert!(err.message().contains("not valid on a trait"), "{err}");

    // 7. `#[cfg]` on outer `pub use` re-export.
    let err = parse_hybrid_rust_spec(
        r#"
        #[nativeview_hybrid_spec(namespace = "demo")]
        pub mod ffi { #[nv_hybrid_enum] pub enum E { A = 0 } }
        #[cfg(unix)]
        pub use ffi::*;
        "#,
    )
    .expect_err("cfg on outer use must fail");
    assert!(err.message().contains("#[cfg]"), "{err}");
}

#[test]
fn rejects_expression_level_cfg_and_attrs_with_exact_spans() {
    let cases: &[(&str, &str, usize, &str)] = &[
        (
            "namespace = #[cfg(unix)] \"demo\"",
            "pub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            1,
            "#[cfg]",
        ),
        (
            "namespace = \"demo\"",
            "pub mod ffi {\n    #[nv_hybrid_const]\n    pub const X: u32 = #[cfg(unix)] 1;\n}",
            3,
            "#[cfg]",
        ),
        (
            "namespace = \"demo\"",
            "pub mod ffi {\n    #[nv_hybrid_enum]\n    #[repr(i32)]\n    pub enum E {\n        A = -#[cfg(unix)] 1,\n    }\n}",
            5,
            "#[cfg]",
        ),
        (
            "namespace = \"demo\"",
            "pub mod ffi {\n    #[nv_hybrid_enum]\n    #[repr(i32)]\n    pub enum E {\n        A = #[cfg(unix)] -1,\n    }\n}",
            5,
            "#[cfg]",
        ),
        (
            "namespace = \"demo\"",
            "pub mod ffi {\n    #[nv_hybrid_struct]\n    pub struct S {\n        pub bytes: [u8; #[cfg(unix)] 4],\n    }\n}",
            4,
            "#[cfg]",
        ),
        (
            "namespace = \"demo\"",
            "pub mod ffi {\n    #[nv_hybrid_view]\n    pub trait V {\n        #[prop(default = #[cfg(unix)] 3)]\n        fn count(&self) -> u32;\n    }\n}",
            4,
            "#[cfg]",
        ),
        (
            "namespace = \"demo\"",
            "pub mod ffi {\n    #[nv_hybrid_view]\n    pub trait V {\n        #[prop(default = #[cfg_attr(unix, allow(unused))] None)]\n        fn label(&self) -> Option<String>;\n    }\n}",
            4,
            "#[cfg_attr]",
        ),
        (
            "namespace = \"demo\"",
            "pub mod ffi {\n    #[nv_hybrid_struct(default = #[cfg(unix)] false)]\n    pub struct S { pub x: u32 }\n}",
            2,
            "#[cfg]",
        ),
        (
            "namespace = \"demo\"",
            "pub mod ffi {\n    #[nv_hybrid_const]\n    pub const X: u32 = #[allow(unused)] 1;\n}",
            3,
            "attributes on expressions are not supported",
        ),
    ];

    for (attr, src, expected_line, expected_needle) in cases {
        let err = parse_mod_case(attr, src)
            .expect_err(&format!("must reject expr attr in attr=`{attr}` src=\n{src}"));
        assert!(
            err.message().contains(expected_needle),
            "expected `{expected_needle}`, got `{err}`"
        );
        let span = err.span().expect("must preserve span");
        assert_eq!(
            span.start().line,
            *expected_line,
            "wrong error line for attr=`{attr}` src=\n{src}\nerr={err}"
        );
    }
}

#[test]
fn rejects_unannotated_items_inside_spec_mod() {
    let cases: &[(&str, usize)] = &[
        ("pub mod ffi {\n    pub struct Stray { pub x: u8 }\n}", 2),
        ("pub mod ffi {\n    pub enum Stray { A = 0 }\n}", 2),
        ("pub mod ffi {\n    pub union Stray { pub x: u8 }\n}", 2),
        ("pub mod ffi {\n    pub const STRAY: u32 = 1;\n}", 2),
        ("pub mod ffi {\n    pub type Stray = u32;\n}", 2),
        ("pub mod ffi {\n    pub fn stray() {}\n}", 2),
    ];

    for (src, expected_line) in cases {
        let err = parse_mod_case("namespace = \"demo\"", src)
            .expect_err(&format!("must reject unannotated item in:\n{src}"));
        assert!(
            err.message()
                .contains("unannotated item inside `#[nativeview_hybrid_spec]` would be discarded"),
            "unexpected error for:\n{src}\nerr={err}"
        );
        let span = err.span().expect("must preserve span");
        assert_eq!(span.start().line, *expected_line, "wrong line: {err}");
    }
}

#[test]
fn anchors_non_namespace_validation_errors_to_mod_ident_not_namespace_attr() {
    // `namespace = "demo"` is valid on line 1 of `attr`; `pub mod ffi` is on line 3 of `mod_src`.
    let mod_with_semantic_err =
        "\n\npub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum Bad {\n        A = 1,\n        B = 1,\n    }\n}";
    let err = parse_mod_case("namespace = \"demo\"", mod_with_semantic_err)
        .expect_err("duplicate discriminant must fail validation");
    assert!(err.message().contains("duplicate discriminant"), "{err}");
    let span = err.span().expect("validation error must carry a span");
    assert_eq!(
        span.start().line,
        3,
        "non-namespace validation error should anchor to `mod ffi` (line 3), not `ns_span` (line 1)"
    );

    // Invalid namespace itself must still anchor to `ns_span` (line 1, col 13 of `attr`).
    let err = parse_mod_case("namespace = \"123bad\"", "\n\npub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum Ok { A = 0 }\n}")
        .expect_err("invalid namespace must fail");
    assert!(err.message().contains("invalid namespace"), "{err}");
    let ns_span = err.span().expect("namespace error must carry span");
    assert_eq!(ns_span.start().line, 1);
    assert_eq!(ns_span.start().column + 1, 13);
}

#[test]
fn handles_safe_and_unsupported_module_attrs_and_ergonomic_spec_errors() {
    // Safe standard module attributes are accepted by both `parse_hybrid_mod` and file parser.
    let decorated_mod = r#"
#[doc = "module doc"]
#[doc(hidden)]
#[allow(dead_code)]
#[warn(missing_docs)]
#[deny(unused)]
#[forbid(unsafe_code)]
#[expect(dead_code)]
#[deprecated(note = "use v2")]
pub mod ffi {
    //! inner doc
    #![allow(unused_imports)]
    #[nv_hybrid_enum]
    pub enum E { A = 0 }
}
"#;
    let spec = parse_mod_case("namespace = \"demo\"", decorated_mod)
        .expect("safe module attrs must be accepted");
    assert_eq!(spec.namespace.as_deref(), Some("demo"));

    let decorated_file = format!("#[nativeview_hybrid_spec(namespace = \"demo\")]\n{decorated_mod}");
    assert_eq!(
        parse_hybrid_rust_spec(&decorated_file).expect("file parser accepts safe module attrs"),
        spec
    );

    // Unknown / unsupported module attributes are rejected with exact spans.
    for (src, expected_line, needle) in [
        (
            "#[derive(Debug)]\npub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            1,
            "unsupported attribute `#[derive]`",
        ),
        (
            "#[custom_attr]\npub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            1,
            "unsupported attribute `#[custom_attr]`",
        ),
        (
            "#[doc = 42]\npub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}",
            1,
            "expected a string literal in `#[doc = ...]`",
        ),
    ] {
        let err = parse_mod_case("namespace = \"demo\"", src)
            .expect_err(&format!("must reject unsupported module attr in:\n{src}"));
        assert!(err.message().contains(needle), "got: {err}");
        assert_eq!(err.span().expect("span").start().line, expected_line);
    }

    // Bare string literal `#[nativeview_hybrid_spec("demo")]` hints `namespace = "demo"`.
    let valid_mod = "pub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}";
    let err = parse_mod_case("\"demo\"", valid_mod)
        .expect_err("bare string literal spec arg must fail");
    assert!(
        err.message().contains("expected `namespace = \"demo\"`"),
        "got: {err}"
    );
    assert!(err.span().is_some());

    let err_file = parse_hybrid_rust_spec(
        "#[nativeview_hybrid_spec(\"demo\")]\npub mod ffi { #[nv_hybrid_enum] pub enum E { A = 0 } }",
    )
    .expect_err("bare string literal in file must fail");
    assert!(
        err_file.message().contains("expected `namespace = \"demo\"`"),
        "got: {err_file}"
    );

    // Duplicate `#[nativeview_hybrid_spec]` on the same `mod` gives a clear duplicate message in both paths.
    let dup_mod = "#[nativeview_hybrid_spec(namespace = \"b\")]\npub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}";
    let err_dup_mod = parse_mod_case("namespace = \"a\"", dup_mod)
        .expect_err("duplicate #[nativeview_hybrid_spec] in proc-macro path must fail");
    assert!(
        err_dup_mod
            .message()
            .contains("duplicate `#[nativeview_hybrid_spec]`"),
        "got: {err_dup_mod}"
    );
    assert_eq!(err_dup_mod.span().expect("span").start().line, 1);

    let dup_file = "#[nativeview_hybrid_spec(namespace = \"a\")]\n#[nativeview_hybrid_spec(namespace = \"b\")]\npub mod ffi {\n    #[nv_hybrid_enum]\n    pub enum E { A = 0 }\n}";
    let err_dup_file = parse_hybrid_rust_spec(dup_file)
        .expect_err("duplicate #[nativeview_hybrid_spec] in file path must fail");
    assert!(
        err_dup_file
            .message()
            .contains("duplicate `#[nativeview_hybrid_spec]`"),
        "got: {err_dup_file}"
    );
}

#[test]
fn hybrid_spec_include_resolves_relative_parts_and_rejects_traversal() {
    let err_traversal = parse_hybrid_rust_spec(
        "#[nativeview_hybrid_spec(namespace = \"demo\")]\npub mod ffi {\n    include!(\"../escape.rs\");\n}",
    )
    .expect_err("parent traversal in include! must fail");
    assert!(
        err_traversal.message().contains("without `..`"),
        "got: {err_traversal}"
    );

    let err_no_base = parse_hybrid_rust_spec(
        "#[nativeview_hybrid_spec(namespace = \"demo\")]\npub mod ffi {\n    include!(\"schema/part.rs\");\n}",
    )
    .expect_err("include! without base_dir must fail");
    assert!(
        err_no_base.message().contains("file-backed"),
        "got: {err_no_base}"
    );

    let dir = std::env::temp_dir().join(format!("nv_hybrid_include_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("schema")).expect("mkdir");
    std::fs::write(
        dir.join("schema/enums.rs"),
        "#[repr(u8)]\n#[nv_hybrid_enum]\npub enum DemoMode { Auto = 0, Manual = 1 }\n",
    )
    .expect("write enums");
    let spec_path = dir.join("spec.rs");
    std::fs::write(
        &spec_path,
        "#[nativeview_hybrid_spec(namespace = \"demo\")]\npub mod ffi {\n    include!(\"schema/enums.rs\");\n}\n",
    )
    .expect("write spec");
    let parsed = nativeview_hybrid_spec::parse_hybrid_rust_spec_file(&spec_path)
        .expect("file-backed include! must parse");
    assert_eq!(parsed.enums.len(), 1);
    assert_eq!(parsed.enums[0].name, "DemoMode");
    let _ = std::fs::remove_dir_all(&dir);
}
