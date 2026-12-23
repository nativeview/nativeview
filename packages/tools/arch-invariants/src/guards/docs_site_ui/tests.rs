use super::scan_file;

fn scan(rel: &str, src: &str) -> Vec<String> {
    let mut out = Vec::new();
    scan_file(rel, src, &mut out);
    out.into_iter().map(|v| v.reason).collect()
}

#[test]
fn clean_landing_site_and_playgrounds_produce_zero_violations() {
    let landing = r#"
        /// Comments mentioning PillBadge, NvCrdtDelta, or seamless are ignored.
        fn hero() {
            let s = style.font_weight(600).radius(8.0);
            let c = style.font_weight(500).radius(6.0);
            let cond = style.font_weight(if sel { 600 } else { 500 }).radius(if a { 8.0 } else { 6.0 });
            let puck = style.width_px(24.0).height_px(24.0).radius(12.0).bg(accent);
            let dot = tw!("w-2 h-2 rounded-full font-medium");
            let route = "/docs/guides/canvas-draw1";
            let concat_route = concat!("/", "docs/guides/ffi");
            let label = "Run standalone example applications or try components inline.";
        }

        #[cfg(test)]
        mod tests {
            fn allowed_in_tests() {
                let _ = PillBadge::new("flagship NvCrdtDelta");
                let _ = style.font_weight(800).radius(14.0);
            }
        }
    "#;
    let v = scan("examples/nativeview-docs-site/src/landing/examples.rs", landing);
    assert!(v.is_empty(), "{v:?}");

    let site = r#"
        const TITLE: &str = "Examples — Native View Engine";
        const DESC: &str = "Run standalone example applications or try components inline.";
    "#;
    assert!(scan("examples/nativeview-docs-site/src/site.rs", site).is_empty());

    let pg = r#"
        const META: (&str, &str) = ("Offline sync", "Edit two peers while offline and merge concurrent changes.");
    "#;
    assert!(scan("examples/nativeview-docs-site/src/playgrounds/mod.rs", pg).is_empty());
    assert!(
        scan("examples/nativeview-docs-site/src/playgrounds/modules/mod.rs", pg).is_empty()
    );
}

#[test]
fn catches_pill_badge_anywhere_in_docs_site_src() {
    let src = r#"
        fn bar() {
            let _ = PillBadge::new("WASM");
        }
    "#;
    let v = scan("examples/nativeview-docs-site/src/other.rs", src);
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(v[0].contains("PillBadge"), "{v:?}");
}

#[test]
fn catches_heavy_font_weights_and_oversized_radii_via_ast_including_loopholes() {
    let src = r#"
        fn card() {
            let a = style.font_weight (650).radius(10.);
            let b = style.font_weight(700u16).radius(
                14.0_f32
            );
            let c = style.font_weight(800).width_px(32.0).height_px(18.0).radius(999.0); // circular primitive
            let d = style.at(mq, RowPatch::new().radius(12.0));
        }
    "#;
    let v = scan("examples/nativeview-docs-site/src/landing/strip.rs", src);
    assert_eq!(v.len(), 7, "{v:?}");
    assert!(v.iter().any(|r| r.contains("font_weight(650)")), "{v:?}");
    assert!(v.iter().any(|r| r.contains("font_weight(700)")), "{v:?}");
    assert!(v.iter().any(|r| r.contains("font_weight(800)")), "{v:?}");
    assert!(v.iter().any(|r| r.contains("radius(10)")), "{v:?}");
    assert!(v.iter().any(|r| r.contains("radius(14)")), "{v:?}");
    assert!(v.iter().any(|r| r.contains("radius(999)")), "{v:?}");
    assert!(v.iter().any(|r| r.contains("radius(12)")), "{v:?}");

    let explorer = r#"
        fn bench() {
            let _ = style.font_weight(700).radius(14.0);
        }
    "#;
    let ve = scan(
        "examples/nativeview-docs-site/src/benchmarks/explorer.rs",
        explorer,
    );
    assert_eq!(ve.len(), 2, "{ve:?}");
}

#[test]
fn catches_conditional_branches_macros_tw_classes_and_chain_order_precedence() {
    let src = r#"
        fn card(sel: bool, active: bool, tier: u8) {
            let a = style.font_weight(if sel { 700 } else { 500 });
            let b = style.radius(if active { 14.0 } else { 6.0 });
            let c = style.font_weight(match tier { 0 => 500, _ => 800 });
            let d = tw!("rounded-xl font-bold");
            let e = tw!("w-8 h-4 rounded-full hover:font-extrabold");
            let f = vec![style.font_weight(700).radius(12.0)];
            // Later width_px(40.0) breaks the 24x24 square, so radius(12.0) is no longer a circle.
            let g = style.width_px(24.0).height_px(24.0).width_px(40.0).radius(12.0);
            // Later width_px(24.0) restores the 24x24 square, so radius(12.0) IS a circle.
            let ok = style.width_px(40.0).width_px(24.0).height_px(24.0).radius(12.0);
        }
    "#;
    let v = scan("examples/nativeview-docs-site/src/landing/hero_card.rs", src);
    assert_eq!(v.len(), 10, "{v:#?}");
    assert!(v.iter().any(|r| r.contains("font_weight(700)")), "{v:#?}");
    assert!(v.iter().any(|r| r.contains("radius(14)")), "{v:#?}");
    assert!(v.iter().any(|r| r.contains("font_weight(800)")), "{v:#?}");
    assert!(v.iter().any(|r| r.contains("rounded-xl")), "{v:#?}");
    assert!(v.iter().any(|r| r.contains("font-bold")), "{v:#?}");
    assert!(v.iter().any(|r| r.contains("rounded-full")), "{v:#?}");
    assert!(v.iter().any(|r| r.contains("hover:font-extrabold")), "{v:#?}");
    assert!(v.iter().filter(|r| r.contains("radius(12)")).count() == 2, "{v:#?}");
}

#[test]
fn catches_hype_adjectives_internal_terms_concat_and_multiple_violations_per_literal() {
    let src = r#"
        fn copy() {
            let _ = "Flagship engine with seamless, ultra-fast, blazingly robust rendering";
            let _ = "Aether Workspace with NV_DRAW1 and NvCrdtDelta";
            let _ = "100k Fenwick VirtualList and Portal Bar";
            let _ = "Zero-copy binary FFI and ABI over NvSceneView NodeStore layer 2";
            let _ = concat!("Seamlessly ", "built");
            let _ = concat!("Command", "Buffer");
            let _ = concat!("flagship ", "Command", "Buffer");
            let _ = concat!("/", "docs/guides/ffi");
            let _ = format!("{} Tracked Packages · L0–L4 · Live Embedded Playgrounds", 10);
        }
    "#;
    let v = scan("examples/nativeview-docs-site/src/landing/examples.rs", src);
    for needle in [
        "flagship",
        "seamless",
        "ultra-fast",
        "blazingly",
        "robust",
        "Aether Workspace",
        "NV_DRAW1",
        "NvCrdtDelta",
        "Fenwick",
        "Portal Bar",
        "zero-copy",
        "ffi",
        "abi",
        "sceneview",
        "nodestore",
        "layer N",
        "seamlessly",
        "commandbuffer",
        "Tracked Packages",
        "L0–L4",
        "Live Embedded Playgrounds",
    ] {
        assert!(
            v.iter().any(|r| r.contains(needle)),
            "expected violation mentioning `{needle}`, got:\n{v:#?}"
        );
    }

    // Verify concat!("flagship ", "Command", "Buffer") reports BOTH violations, while
    // concat!("/", "docs/guides/ffi") produces zero violations.
    let concat_both = scan(
        "examples/nativeview-docs-site/src/landing/examples.rs",
        r#"fn f() { let _ = concat!("flagship ", "Command", "Buffer"); }"#,
    );
    assert_eq!(concat_both.len(), 2, "{concat_both:#?}");
    assert!(concat_both.iter().any(|r| r.contains("flagship")), "{concat_both:#?}");
    assert!(concat_both.iter().any(|r| r.contains("commandbuffer")), "{concat_both:#?}");

    let concat_route = scan(
        "examples/nativeview-docs-site/src/landing/examples.rs",
        r#"fn f() { let _ = concat!("/", "docs/guides/ffi"); }"#,
    );
    assert!(concat_route.is_empty(), "{concat_route:#?}");
}

#[test]
fn reports_parse_error_instead_of_silently_passing_invalid_rust() {
    let broken = "fn nope( { let _ = \"flagship\";";
    let v = scan("examples/nativeview-docs-site/src/landing/hero.rs", broken);
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(v[0].contains("failed to parse Rust file"), "{v:?}");
}
