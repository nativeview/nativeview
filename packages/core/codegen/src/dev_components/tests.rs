use super::*;

#[test]
fn walks_crate_module_graph_propagates_cfgs_and_skips_private_where_test_and_bins() {
    let tmp = std::env::temp_dir().join(format!("nv_codegen_h8_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let src = tmp.join("src");
    let out = tmp.join("out");
    fs::create_dir_all(src.join("cards")).unwrap();
    fs::create_dir_all(src.join("bin")).unwrap();
    fs::create_dir_all(src.join("internal_root")).unwrap();

    fs::write(
        src.join("lib.rs"),
        r##"
        // #[component] pub fn CommentedOut() -> impl View {}
        const DOC: &str = "#[component] pub fn InString() {}";
        pub mod cards;
        mod internal_root;
        #[cfg(test)]
        mod external_tests;

        #[component]
        pub fn AppRoot() -> impl View {}

        #[cfg(not(test))]
        #[component]
        pub fn ProdOnlyCard() -> impl View {}

        #[component]
        pub fn GenericBox<T>(val: T) -> impl View {}

        #[component]
        pub fn WhereBox(val: impl Clone) -> impl View where String: Clone {}

        #[component]
        fn PrivateHelper() -> impl View {}
        "##,
    )
    .unwrap();
    fs::write(
        src.join("main.rs"),
        "#[component]\npub fn MainBinComp() -> impl View {}\n",
    )
    .unwrap();
    fs::write(
        src.join("bin/tool.rs"),
        "#[component]\npub fn ExtraBinComp() -> impl View {}\n",
    )
    .unwrap();
    fs::write(
        src.join("external_tests.rs"),
        "#[component]\npub fn ExternalTestComp() -> impl View {}\n",
    )
    .unwrap();
    fs::write(
        src.join("internal_root.rs"),
        "mod deep_private;\n#[component]\npub fn RootModPublicComp() -> impl View {}\n",
    )
    .unwrap();
    fs::write(
        src.join("internal_root/deep_private.rs"),
        "#[component]\npub fn UnreachablePrivateSub() -> impl View {}\n",
    )
    .unwrap();
    fs::write(
        src.join("cards/mod.rs"),
        r#"
        #[cfg(feature = "billing")]
        pub mod badge;
        #[component]
        pub fn PricingCard() -> impl View {}
        "#,
    )
    .unwrap();
    fs::write(
        src.join("cards/badge.rs"),
        "#[nativeview_view::component]\npub fn StatusBadge() -> impl View {}\n",
    )
    .unwrap();
    fs::write(
        src.join("cards/orphan.rs"),
        "#[component]\npub fn OrphanComp() -> impl View {}\n",
    )
    .unwrap();

    let manifest = emit_dev_components_manifest(&src, &out).unwrap();
    let text = fs::read_to_string(&manifest).unwrap();

    assert!(text.contains("crate::AppRoot::__nv_register_dev_component();"));
    assert!(text.contains(
        "#[cfg(not(test))]\n    crate::ProdOnlyCard::__nv_register_dev_component();"
    ));
    assert!(
        text.contains(
            "crate::internal_root::RootModPublicComp::__nv_register_dev_component();"
        )
    );
    assert!(text.contains("crate::cards::PricingCard::__nv_register_dev_component();"));
    assert!(text.contains(
        "#[cfg(feature = \"billing\")]\n    crate::cards::badge::StatusBadge::__nv_register_dev_component();"
    ));

    for forbidden in [
        "CommentedOut",
        "InString",
        "GenericBox",
        "WhereBox",
        "PrivateHelper",
        "MainBinComp",
        "ExtraBinComp",
        "ExternalTestComp",
        "UnreachablePrivateSub",
        "OrphanComp",
    ] {
        assert!(
            !text.contains(forbidden),
            "unexpected `{forbidden}` in:\n{text}"
        );
    }

    let manifest2 = emit_dev_components_manifest(&src, &out).unwrap();
    assert_eq!(fs::read_to_string(&manifest2).unwrap(), text);
    let _ = fs::remove_dir_all(&tmp);
}
