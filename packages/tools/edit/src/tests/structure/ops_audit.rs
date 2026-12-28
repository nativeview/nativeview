//! Adversarial regression tests for structural edit operations (`Insert`, `Move`, `Unwrap`,
//! `ExtractComponent`, `free_vars`, `imports`, `format`): C5, C6, C7, H1, H4, H5, H6, M1, M3, M5, L2.

use std::path::Path;

use crate::{
    Document, EditError, Placement, Project, plan_extract_component, plan_insert, plan_move,
    plan_unwrap,
};

#[test]
fn c5_overlapping_moves_in_unbraced_match_arm_and_enclosing_inline_container() {
    // Trigger A: unbraced `match` arm (`true => Node { Child() }`), moving `Child()` `Before` `Node`.
    let src_a = "fn p(x: bool) {\n    view! {\n        match x {\n            true => Node { Child() },\n            false => (),\n        }\n    }\n}\n";
    let mut doc_a = Document::new(src_a);
    let child_off = src_a.find("Child()").unwrap();
    let node_off = src_a.find("Node {").unwrap();
    let orig_child_id = doc_a.element_at(child_off).unwrap();
    let orig_node_id = doc_a.element_at(node_off).unwrap();

    let ed_a = doc_a
        .move_node(child_off, node_off, Placement::Before)
        .unwrap();
    let after_a = doc_a.text();
    assert!(after_a.contains("true => {"), "{after_a}");
    assert!(after_a.contains("Child()"), "{after_a}");
    assert!(
        after_a.find("Child()").unwrap() < after_a.find("Node {").unwrap(),
        "{after_a}"
    );
    assert_eq!(
        doc_a.element_at(ed_a.new_focus_offset.unwrap()),
        Some(orig_child_id)
    );
    assert_eq!(
        doc_a.element_at(after_a.find("Node {").unwrap()),
        Some(orig_node_id)
    );

    // Trigger B: descendant into enclosing inline container (`Node { Node { Grandchild() } Sibling() }`).
    let src_b =
        "fn p() {\n    view! {\n        Node { Node { Grandchild() } Sibling() }\n    }\n}\n";
    let mut doc_b = Document::new(src_b);
    let outer_off = src_b.find("Node {").unwrap();
    let gc_off = src_b.find("Grandchild()").unwrap();
    let orig_gc_id = doc_b.element_at(gc_off).unwrap();

    let ed_b = doc_b
        .move_node(gc_off, outer_off, Placement::InsideLast)
        .unwrap();
    let after_b = doc_b.text();
    assert!(
        after_b.find("Sibling()").unwrap() < after_b.find("Grandchild()").unwrap(),
        "{after_b}"
    );
    assert_eq!(
        doc_b.element_at(ed_b.new_focus_offset.unwrap()),
        Some(orig_gc_id)
    );
}

#[test]
fn c6_extract_rejects_nested_lifetimes_impl_trait_generics_and_impl_or_trait_blocks() {
    // 1. Nested non-'static lifetimes, `&mut`, `impl Trait`, and enclosing generics.
    let bad_sigs = [
        "fn Page<'a>(x: Option<&'a str>) -> impl View",
        "fn Page(x: Option<&str>) -> impl View",
        "fn Page<'a>(x: Vec<&'a str>) -> impl View",
        "fn Page<'a>(x: Cow<'a, str>) -> impl View",
        "fn Page(x: (&str, i32)) -> impl View",
        "fn Page(x: &mut i32) -> impl View",
        "fn Page(x: impl Into<String>) -> impl View",
        "fn Page<T: Clone>(x: T) -> impl View",
        "fn Page<const N: usize>(x: [u8; N]) -> impl View",
    ];
    for sig in bad_sigs {
        let src = format!(
            "#[component]\n{sig} {{\n    view! {{\n        Node {{\n            Text(\"{{x:?}}\")\n        }}\n    }}\n}}\n"
        );
        let err = plan_extract_component(&src, src.find("Text(").unwrap(), "Part").unwrap_err();
        assert!(
            matches!(err, EditError::Structure(_)),
            "expected refusal for `{sig}`, got {err:?}"
        );
    }

    // 2. Method inside `impl` or `trait` block (even without `self`!) must be refused.
    let impl_src = "struct W;\nimpl W {\n    fn render() -> impl View {\n        view! { Node { Text(\"Hi\") } }\n    }\n}\n";
    assert!(
        plan_extract_component(impl_src, impl_src.find("Text(").unwrap(), "Part")
            .unwrap_err()
            .to_string()
            .contains("`impl` or `trait`")
    );

    let trait_src = "trait T {\n    fn render() -> impl View {\n        view! { Node { Text(\"Hi\") } }\n    }\n}\n";
    assert!(
        plan_extract_component(trait_src, trait_src.find("Text(").unwrap(), "Part")
            .unwrap_err()
            .to_string()
            .contains("`impl` or `trait`")
    );
}

#[test]
fn c7_free_vars_handles_nested_view_vec_matches_and_named_format_args() {
    // 1. Nested `view!` macro inside a prop catches `item` from outer `for` loop on `Move`.
    let nested_view = "fn p(items: Vec<String>) {\n    view! {\n        Node {\n            Text(\"Top\")\n            for item in items {\n                SlotBox(header: view! { Text(\"{item}\") })\n            }\n        }\n    }\n}\n";
    let err_nv = plan_move(
        nested_view,
        nested_view.find("SlotBox(").unwrap(),
        nested_view.find("Text(\"Top\")").unwrap(),
        Placement::Before,
    )
    .unwrap_err();
    assert!(err_nv.to_string().contains("`item`"), "{err_nv}");

    // 2. `vec![item; count]` and `matches!(item, Some(v) if v > limit)` catch captures.
    let vec_src = "fn p(items: Vec<i32>, n: usize) {\n    view! {\n        Node {\n            Text(\"Top\")\n            for item in items {\n                Chart(data: vec![item; n])\n            }\n        }\n    }\n}\n";
    let err_vec = plan_move(
        vec_src,
        vec_src.find("Chart(").unwrap(),
        vec_src.find("Text(\"Top\")").unwrap(),
        Placement::Before,
    )
    .unwrap_err();
    assert!(err_vec.to_string().contains("`item`"), "{err_vec}");

    let matches_src = "fn p(items: Vec<Option<i32>>, limit: i32) {\n    view! {\n        Node {\n            Text(\"Top\")\n            for item in items {\n                Badge(ok: matches!(item, Some(v) if v > limit))\n            }\n        }\n    }\n}\n";
    let err_m = plan_move(
        matches_src,
        matches_src.find("Badge(").unwrap(),
        matches_src.find("Text(\"Top\")").unwrap(),
        Placement::Before,
    )
    .unwrap_err();
    assert!(err_m.to_string().contains("`item`"), "{err_m}");

    // 3. `format!("{label}", label = title)` extracts `title` cleanly (NOT `label` as free/mut!).
    let fmt_src = "#[component]\nfn Page(title: String) -> impl View {\n    view! {\n        Node {\n            Text(format!(\"{label}\", label = title))\n        }\n    }\n}\n";
    let ed = plan_extract_component(fmt_src, fmt_src.find("Text(").unwrap(), "TitleView").unwrap();
    let after = ed.patch.apply(fmt_src);
    assert!(
        after.contains("fn TitleView(title: String) -> impl View {"),
        "{after}"
    );
    assert!(after.contains("TitleView(title: title)"), "{after}");
}

#[test]
fn h1_cross_site_move_checks_intervening_rust_scopes_closures_and_let_order() {
    // 1. Moving from second `view!` (using `let local`) to first `view!` (before `local`) refused.
    let src_let = "fn p(shared: String) {\n    let a = view! { Node { Text(\"{shared}\") } };\n    let local = String::from(\"hi\");\n    let b = view! { Node { Text(\"{local}\") } };\n}\n";
    let err_let = plan_move(
        src_let,
        src_let.find("Text(\"{local}\")").unwrap(),
        src_let.find("Text(\"{shared}\")").unwrap(),
        Placement::After,
    )
    .unwrap_err();
    assert!(err_let.to_string().contains("`local`"), "{err_let}");

    // 2. Moving out of closure `|x| view! { Text("{x}") }` to outer `view!` refused.
    let src_cl = "fn p() {\n    let a = view! { Node { Text(\"A\") } };\n    let f = |x: i32| view! { Node { Text(\"{x}\") } };\n}\n";
    let err_cl = plan_move(
        src_cl,
        src_cl.find("Text(\"{x}\")").unwrap(),
        src_cl.find("Text(\"A\")").unwrap(),
        Placement::After,
    )
    .unwrap_err();
    assert!(err_cl.to_string().contains("`x`"), "{err_cl}");

    // 3. Moving node that only uses function param `shared` across `view!` sites succeeds!
    let ok = plan_move(
        src_let,
        src_let.find("Text(\"{shared}\")").unwrap(),
        src_let.find("Text(\"{local}\")").unwrap(),
        Placement::Before,
    );
    assert!(ok.is_ok(), "{ok:?}");
}

#[test]
fn h4_and_l2_auto_imports_preamble_pub_cfg_use_aliases_and_ambiguity() {
    // 1. BOM + multiline `#![...]` + `//!` + `/*! ... */` at root -> import lands AFTER preamble!
    let bom_src = "\u{FEFF}//! Module doc\n/*! Block\n    inner doc */\n#![allow(\n    unused\n)]\n\nfn p() {\n    view! {\n        Node {\n            Text(\"Hi\")\n        }\n    }\n}\n";
    let ed_bom = plan_insert(
        bom_src,
        bom_src.find("Text(").unwrap(),
        Placement::After,
        "Card",
        &[],
        None,
    )
    .unwrap();
    let after_bom = ed_bom.patch.apply(bom_src);
    let attr_end = after_bom.find(")]").unwrap();
    let use_pos = after_bom.find("use nativeview_ui::Card;").unwrap();
    assert!(
        use_pos > attr_end,
        "use must land after multiline #![..]:\n{after_bom}"
    );

    // 2. Never mutate `pub use`, `pub(crate) use`, or `#[cfg(...)] use`!
    let pub_src = "pub use nativeview_ui::Button;\n#[cfg(feature = \"x\")]\nuse nativeview_ui::Badge;\n\nfn p() {\n    view! { Node { Text(\"A\") } }\n}\n";
    let ed_pub = plan_insert(
        pub_src,
        pub_src.find("Text(").unwrap(),
        Placement::After,
        "Card",
        &[],
        None,
    )
    .unwrap();
    let after_pub = ed_pub.patch.apply(pub_src);
    assert!(
        after_pub.contains("pub use nativeview_ui::Button;"),
        "{after_pub}"
    );
    assert!(
        after_pub.contains("#[cfg(feature = \"x\")]\nuse nativeview_ui::Badge;"),
        "{after_pub}"
    );
    assert!(
        after_pub.contains("use nativeview_ui::Card;"),
        "{after_pub}"
    );

    // 3. `use foo::Card as MyCard;`, `use foo::Card::Sub;`, and `mod other { struct Card; }`
    //    do NOT suppress auto-importing `Card`!
    let alias_src = "use foo::Card as MyCard;\nuse bar::Card::Sub;\nmod other { struct Card; }\n\nfn p() {\n    view! { Node { Text(\"A\") } }\n}\n";
    let after_alias = plan_insert(
        alias_src,
        alias_src.find("Text(").unwrap(),
        Placement::After,
        "Card",
        &[],
        None,
    )
    .unwrap()
    .patch
    .apply(alias_src);
    assert!(
        after_alias.contains("use nativeview_ui::Card;"),
        "{after_alias}"
    );

    // 4. L2: Ambiguous project component in 2 files refused unless qualified or imported!
    let mut proj = Project::new();
    proj.insert(
        Path::new("src/alpha.rs"),
        "#[component]\nfn Pill(label: String) -> impl View { view! { Text(label) } }\n",
    );
    proj.insert(
        Path::new("src/beta.rs"),
        "#[component]\nfn Pill(count: i32) -> impl View { view! { Text(\"{count}\") } }\n",
    );
    let page_path = Path::new("src/page.rs");
    let page = "fn p() {\n    view! { Node { Text(\"A\") } }\n}\n";
    proj.insert(page_path, page);
    let ambig = proj.insert_node(
        page_path,
        page.find("Text(").unwrap(),
        Placement::After,
        "Pill",
        &[("label".into(), "\"x\"".into())],
        None,
    );
    assert!(
        ambig
            .unwrap_err()
            .to_string()
            .contains("ambiguous component `Pill`")
    );
    // Qualified `alpha::Pill` resolves directly to `src/alpha.rs` and validates props!
    proj.insert_node(
        page_path,
        page.find("Text(").unwrap(),
        Placement::After,
        "alpha::Pill",
        &[("label".into(), "\"x\"".into())],
        None,
    )
    .unwrap();
}

#[test]
fn h5_insert_never_splits_multiline_block_comments() {
    // 1. `After` with multiline `/* ... */` comment trailing on target's line.
    let src1 = "fn p() {\n    view! {\n        Node {\n            Text(\"A\") /* multi\n                line comment */\n            Text(\"B\")\n        }\n    }\n}\n";
    let after1 = plan_insert(
        src1,
        src1.find("Text(\"A\")").unwrap(),
        Placement::After,
        "Text",
        &[],
        Some("Mid"),
    )
    .unwrap()
    .patch
    .apply(src1);
    assert!(
        after1.contains("/* multi\n                line comment */\n            Text(\"Mid\")"),
        "multiline block comment must remain intact:\n{after1}"
    );

    // 2. `InsideLast` on empty multiline container ending with `/* multi\n   line */ }`.
    let src2 = "fn p() {\n    view! {\n        Node {\n            /* multi\n               line */ }\n    }\n}\n";
    let after2 = plan_insert(
        src2,
        src2.find("Node {").unwrap(),
        Placement::InsideLast,
        "Text",
        &[],
        Some("Child"),
    )
    .unwrap()
    .patch
    .apply(src2);
    assert!(
        after2.contains("/* multi\n               line */\n            Text(\"Child\")\n        }"),
        "empty container block comment must remain intact:\n{after2}"
    );
}

#[test]
fn h6_m1_m3_m5_extract_reuse_if_let_cfg_prelude_unwrap_comma_and_byte_string() {
    // H6: `{title.len()}` triggers `.clone()`, and `let after` following `if let` is still found!
    let h6_src = "#[component]\nfn Page(title: String, opt: Option<i32>) -> impl View {\n    if let Some(v) = opt { let _ = v; }\n    let count: u32 = 5u32;\n    view! {\n        Node {\n            Node(class: \"a\") { Text(\"{title} {count}\") }\n            Text(\"{title.len()}\")\n        }\n    }\n}\n";
    let after_h6 = plan_extract_component(
        h6_src,
        h6_src.find("Node(class: \"a\")").unwrap(),
        "BoxView",
    )
    .unwrap()
    .patch
    .apply(h6_src);
    assert!(
        after_h6.contains("BoxView(title: title.clone(), count: count)"),
        "expected title.clone() and count resolved after `if let`:\n{after_h6}"
    );

    // M1: Unwrap single child in unbraced `match` arm strips inner trailing `,`.
    let m1_src = "fn p(b: bool) {\n    view! {\n        match b {\n            true => Node {\n                Text(\"Ok\"),\n            },\n            false => (),\n        }\n    }\n}\n";
    let after_m1 = plan_unwrap(m1_src, m1_src.find("Node {").unwrap(), false)
        .unwrap()
        .patch
        .apply(m1_src);
    assert!(after_m1.contains("true => Text(\"Ok\"),"), "{after_m1}");
    assert!(!after_m1.contains(",,"), "{after_m1}");

    // M3: `#[cfg(...)]` stays on extracted call site AND bare `fn` auto-imports `View`/`component`.
    let m3_src = "fn bare() {\n    view! {\n        Node {\n            #[cfg(feature = \"beta\")]\n            Text(\"Beta\")\n        }\n    }\n}\n";
    let after_m3 = plan_extract_component(m3_src, m3_src.find("#[cfg").unwrap(), "BetaTag")
        .unwrap()
        .patch
        .apply(m3_src);
    assert!(
        after_m3.contains("use nativeview::prelude::{View, component};"),
        "{after_m3}"
    );
    assert!(
        after_m3.contains("#[cfg(feature = \"beta\")]\n            BetaTag()"),
        "cfg attr must remain on call site:\n{after_m3}"
    );
    assert!(
        !after_m3[after_m3.find("fn BetaTag").unwrap()..].contains("#[cfg"),
        "cfg attr must not be moved inside BetaTag:\n{after_m3}"
    );

    // M5: Multiline byte-string `b"...\n..."` protected from re-indentation!
    let m5_src = "#[component]\nfn Page() -> impl View {\n    view! {\n        Node {\n            Node(class: \"a\") {\n                Text(core::str::from_utf8(b\"line1\nraw byte line\").unwrap())\n            }\n        }\n    }\n}\n";
    let after_m5 = plan_extract_component(
        m5_src,
        m5_src.find("Node(class: \"a\")").unwrap(),
        "ByteBox",
    )
    .unwrap()
    .patch
    .apply(m5_src);
    assert!(
        after_m5.contains("b\"line1\nraw byte line\""),
        "multiline byte string must stay unindented:\n{after_m5}"
    );
}

#[test]
fn c6_h4_h5_m3_associated_types_dyn_traits_license_preamble_chained_comments_and_inline_mod_prelude()
 {
    // C6: `T::Item`, `Self::Item`, `Box<dyn Fn(&'a str)>`, and `Box<dyn Iterator<Item = T>>`
    // must all be rejected!
    for sig in [
        "fn Page<T: Iterator>(x: T::Item) -> impl View",
        "fn Page(x: Self::Item) -> impl View",
        "fn Page<'a>(x: Box<dyn Fn(&'a str)>) -> impl View",
        "fn Page<T>(x: Box<dyn Iterator<Item = T>>) -> impl View",
    ] {
        let src = format!(
            "#[component]\n{sig} {{\n    view! {{\n        Node {{\n            Text(\"{{x:?}}\")\n        }}\n    }}\n}}\n"
        );
        let err = plan_extract_component(&src, src.find("Text(").unwrap(), "Part").unwrap_err();
        assert!(
            matches!(err, EditError::Structure(_)),
            "expected C6 refusal for `{sig}`, got {err:?}"
        );
    }

    // H4 polish: `// License\n#![allow(unused)]` places auto-import AFTER `#![allow(unused)]`!
    let lic_src =
        "// License header\n#![allow(unused)]\n\nfn p() {\n    view! { Node { Text(\"A\") } }\n}\n";
    let after_lic = plan_insert(
        lic_src,
        lic_src.find("Text(").unwrap(),
        Placement::After,
        "Card",
        &[],
        None,
    )
    .unwrap()
    .patch
    .apply(lic_src);
    assert!(
        after_lic.find("use nativeview_ui::Card;").unwrap()
            > after_lic.find("#![allow(unused)]").unwrap(),
        "use must land after #![allow(unused)] even when preceded by // License:\n{after_lic}"
    );

    // H5 polish: chained multiline comments `/* m1\n */ /* m2\n */` AND trailing second comment in
    // empty container `/* m1\n */ /* c2 */ }` are both preserved intact!
    let chained_src = "fn p() {\n    view! {\n        Node {\n            Text(\"A\") /* m1\n             */ /* m2\n             */\n            Text(\"B\")\n        }\n    }\n}\n";
    let after_chained = plan_insert(
        chained_src,
        chained_src.find("Text(\"A\")").unwrap(),
        Placement::After,
        "Text",
        &[],
        Some("Mid"),
    )
    .unwrap()
    .patch
    .apply(chained_src);
    assert!(
        after_chained
            .contains("/* m1\n             */ /* m2\n             */\n            Text(\"Mid\")"),
        "chained multiline comments must stay intact:\n{after_chained}"
    );

    let two_comments = "fn p() {\n    view! {\n        Node {\n            /* m1\n             */ /* keep me */ }\n    }\n}\n";
    let after_two = plan_insert(
        two_comments,
        two_comments.find("Node {").unwrap(),
        Placement::InsideLast,
        "Text",
        &[],
        Some("Child"),
    )
    .unwrap()
    .patch
    .apply(two_comments);
    assert!(
        after_two.contains("/* keep me */") && after_two.contains("Text(\"Child\")"),
        "second trailing comment must not be deleted:\n{after_two}"
    );

    // M3 polish: outer `#[component]` does NOT suppress importing `component` inside `mod inner`!
    let mod_src = "#[component]\nfn Outer() -> impl View { view! { Text(\"O\") } }\n\nmod inner {\n    fn bare() {\n        view! {\n            Node {\n                Text(\"I\")\n            }\n        }\n    }\n}\n";
    let after_mod =
        plan_extract_component(mod_src, mod_src.find("Text(\"I\")").unwrap(), "InnerTag")
            .unwrap()
            .patch
            .apply(mod_src);
    let inner_body = &after_mod[after_mod.find("mod inner").unwrap()..];
    assert!(
        inner_body.contains("use nativeview::prelude::{View, component};"),
        "mod inner must receive its own prelude import:\n{after_mod}"
    );
}
