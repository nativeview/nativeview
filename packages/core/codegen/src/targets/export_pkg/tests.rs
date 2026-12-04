//! Dedicated unit tests for `export_pkg` helpers, manifest sanitization, multi-view TypeScript
//! `TS2308` deduplication, and multi-component iOS `<Mod>Core.framework` `dlopen` isolation.

use super::{
    IosFrameworkPlistMeta, emit_apple_export_anchor_m, emit_ios_framework_info_plist,
    emit_nitro_package_swift, emit_nitro_pkg_index_ts, emit_rn_pkg_index_ts, emit_rn_podspec,
    emit_web_pkg_index_ts, json_str, sanitize_ios_bundle_id, sanitize_ios_short_version,
    swift_ios_platform_spec, xml_escape,
};
use crate::{
    emit_nitro_json_with_module_name, generate_export_rn_with_ios_module, parse_hybrid_rust_spec,
};

#[test]
fn json_str_escapes_rfc8259_control_and_quote_chars() {
    assert_eq!(json_str("plain"), "\"plain\"");
    assert_eq!(
        json_str("a\"b\\c\nd\re\tf\u{08}g\u{0C}h\u{00}\u{1F}"),
        "\"a\\\"b\\\\c\\nd\\re\\tf\\bg\\fh\\u0000\\u001f\""
    );
    assert_eq!(json_str("héllo 🌍"), "\"héllo 🌍\"");
}

#[test]
fn xml_escape_escapes_all_five_xml_entities() {
    assert_eq!(
        xml_escape("a & b <c> \"d\" 'e'"),
        "a &amp; b &lt;c&gt; &quot;d&quot; &apos;e&apos;"
    );
    assert_eq!(xml_escape("NvEmbedCardCore"), "NvEmbedCardCore");
}

#[test]
fn swift_ios_platform_spec_clamps_bounds_12_to_16() {
    assert_eq!(swift_ios_platform_spec("9.0"), ".iOS(.v12)");
    assert_eq!(swift_ios_platform_spec("11.4"), ".iOS(.v12)");
    assert_eq!(swift_ios_platform_spec("12.0"), ".iOS(.v12)");
    assert_eq!(swift_ios_platform_spec("15.1"), ".iOS(.v15)");
    assert_eq!(swift_ios_platform_spec("16.0"), ".iOS(.v16)");
    assert_eq!(swift_ios_platform_spec("17.5"), ".iOS(.v16)");
    assert_eq!(swift_ios_platform_spec("26.0"), ".iOS(.v16)");
    assert_eq!(swift_ios_platform_spec("invalid"), ".iOS(.v16)");
}

#[test]
fn ios_framework_plist_sanitizes_bundle_id_and_short_version() {
    assert_eq!(sanitize_ios_bundle_id("io.github.nativeview.export.my_card_1"), "io.github.nativeview.export.my-card-1");
    assert_eq!(sanitize_ios_short_version("0.1.0-alpha.1+build.42"), "0.1.0");
    assert_eq!(sanitize_ios_short_version("2.3.4+99"), "2.3.4");
    assert_eq!(sanitize_ios_short_version("-beta.1"), "0.1.0");
    assert_eq!(sanitize_ios_short_version("not-a-version"), "0.1.0");

    let plist = emit_ios_framework_info_plist(&IosFrameworkPlistMeta {
        framework_name: "NvMyCardCore",
        bundle_id: "io.github.nativeview.export.Nv_My_Card",
        version: "1.4.2-rc.1+sha123",
        min_ios: "15.1",
        platform_name: "iPhoneSimulator",
    })
    .expect("emit Info.plist");
    assert!(plist.contains("<string>NvMyCardCore</string>"));
    assert!(plist.contains("<string>io.github.nativeview.export.Nv-My-Card</string>"));
    assert!(plist.contains("<string>1.4.2</string>"));
    assert!(!plist.contains("-rc.1"));
}

#[test]
fn multi_view_web_nitro_and_rn_index_ts_deduplicate_shared_enums_and_structs() {
    let spec = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec(namespace = "com.acme.widgets")]
pub mod widgets {
    #[nv_hybrid_enum]
    #[repr(u32)]
    pub enum SharedTone { Cool = 0, Warm = 1 }

    #[nv_hybrid_struct]
    pub struct SharedMetric {
        pub label: String,
        pub value: f64,
    }

    #[nv_hybrid_view(name = "SparkChart")]
    pub trait SparkChartSpec {
        #[prop(default = SharedTone::Cool)]
        fn tone(&self) -> SharedTone;
        #[prop]
        fn metric(&self) -> Option<SharedMetric>;
        #[event]
        fn on_tap(&self, idx: i32);
        fn clear(&self);
    }

    #[nv_hybrid_view(name = "MetricTile")]
    pub trait MetricTileSpec {
        #[prop(default = SharedTone::Warm)]
        fn tone(&self) -> SharedTone;
        #[prop]
        fn metric(&self) -> Option<SharedMetric>;
        #[event]
        fn on_tap(&self, idx: i32);
        fn clear(&self);
    }
}
"#,
    )
    .expect("parse multi-view spec");

    // 1. web-pkg: zero `export *`, shared enum (value+type) and shared struct (type) emitted once
    let web_idx = emit_web_pkg_index_ts(&spec).expect("web index.ts");
    assert!(!web_idx.contains("export *"), "multi-view web index must avoid export *:\n{web_idx}");
    assert_eq!(web_idx.matches("SharedTone").count(), 1, "SharedTone exported once:\n{web_idx}");
    assert_eq!(web_idx.matches("SharedMetric").count(), 1, "SharedMetric exported once:\n{web_idx}");
    assert!(web_idx.contains("SparkChartElement, defineSparkChart, SharedTone"));
    assert!(web_idx.contains("SparkChartProps, SparkChartEventMap, SparkChartTapDetail, SharedMetric"));
    assert!(web_idx.contains("MetricTileElement, defineMetricTile"));
    assert!(web_idx.contains("MetricTileProps, MetricTileEventMap, MetricTileTapDetail"));

    // 2. nitro-ui-pkg: zero `export *`, shared enum and shared struct emitted once
    let nitro_idx = emit_nitro_pkg_index_ts(&spec).expect("nitro index.ts");
    assert!(!nitro_idx.contains("export *"), "multi-view nitro index must avoid export *:\n{nitro_idx}");
    assert_eq!(nitro_idx.matches("SharedTone").count(), 1, "SharedTone exported once:\n{nitro_idx}");
    assert_eq!(nitro_idx.matches("SharedMetric").count(), 1, "SharedMetric exported once:\n{nitro_idx}");
    assert!(nitro_idx.contains("export { SparkChart, type SparkChartProps } from './SparkChart';"));
    assert!(nitro_idx.contains("export { NativeSparkChart, SharedTone } from './specs/NativeSparkChart.nitro';"));
    assert!(nitro_idx.contains("export type { SparkChartTapEvent, SharedMetric } from './specs/NativeSparkChart.nitro';"));
    assert!(nitro_idx.contains("export { NativeMetricTile } from './specs/NativeMetricTile.nitro';"));
    assert!(nitro_idx.contains("export type { MetricTileTapEvent } from './specs/NativeMetricTile.nitro';"));

    // 3. rn-pkg: zero `export *`, aliased NativeProps/Commands/Events, shared enum & struct once
    let rn_idx = emit_rn_pkg_index_ts(&spec).expect("rn index.ts");
    assert!(!rn_idx.contains("export *"), "multi-view rn index must avoid export *:\n{rn_idx}");
    assert_eq!(rn_idx.matches("SharedTone").count(), 1, "SharedTone exported once:\n{rn_idx}");
    assert_eq!(rn_idx.matches("SharedMetric").count(), 1, "SharedMetric exported once:\n{rn_idx}");
}

#[test]
fn two_components_resolve_distinct_core_frameworks_via_dlopen_without_symbol_collision() {
    let spec_a = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec(namespace = "com.acme.comp_a")]
pub mod comp_a {
    #[nv_hybrid_view(name = "CompA")]
    pub trait CompASpec {
        #[prop(default = 0)]
        fn count(&self) -> i32;
    }
}
"#,
    )
    .expect("parse comp_a");
    let spec_b = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec(namespace = "com.acme.comp_b")]
pub mod comp_b {
    #[nv_hybrid_view(name = "CompB")]
    pub trait CompBSpec {
        #[prop(default = 0)]
        fn count(&self) -> i32;
    }
}
"#,
    )
    .expect("parse comp_b");

    // NitroUI anchors load distinct `<Mod>Core.framework` binaries via RTLD_LOCAL dlopen + dlsym.
    let anchor_a = emit_apple_export_anchor_m(&spec_a, "NvA").expect("anchor A");
    let anchor_b = emit_apple_export_anchor_m(&spec_b, "NvB").expect("anchor B");
    assert!(anchor_a.contains("dlopen(\"@rpath/NvACore.framework/NvACore\", RTLD_NOW | RTLD_LOCAL)"));
    assert!(anchor_a.contains("dlsym(handle, \"nv_get_interface\")"));
    assert!(!anchor_a.contains("extern const void"));
    assert!(anchor_b.contains("dlopen(\"@rpath/NvBCore.framework/NvBCore\", RTLD_NOW | RTLD_LOCAL)"));
    assert!(anchor_b.contains("dlsym(handle, \"nv_get_interface\")"));
    assert!(!anchor_b.contains("extern const void"));

    // RN ComponentView `.mm` files load distinct `<Mod>Core.framework` binaries via RTLD_LOCAL dlopen + dlsym.
    let rn_a = generate_export_rn_with_ios_module(&spec_a, &spec_a.views[0], Some("NvA")).expect("rn A");
    let rn_b = generate_export_rn_with_ios_module(&spec_b, &spec_b.views[0], Some("NvB")).expect("rn B");
    assert!(rn_a.ios_component_view_mm.content.contains("dlopen(\"@rpath/NvACore.framework/NvACore\", RTLD_NOW | RTLD_LOCAL)"));
    assert!(rn_a.ios_component_view_mm.content.contains("dlsym(handle, \"nv_get_interface\")"));
    assert!(!rn_a.ios_component_view_mm.content.contains("extern \"C\" const void* nv_get_interface"));
    assert!(rn_b.ios_component_view_mm.content.contains("dlopen(\"@rpath/NvBCore.framework/NvBCore\", RTLD_NOW | RTLD_LOCAL)"));
    assert!(rn_b.ios_component_view_mm.content.contains("dlsym(handle, \"nv_get_interface\")"));
    assert!(!rn_b.ios_component_view_mm.content.contains("extern \"C\" const void* nv_get_interface"));

    // Podspec & Package.swift both point at `<Mod>Core.xcframework` (preventing CocoaPods `use_frameworks!` clash).
    let pod_a = emit_rn_podspec("NvA", "15.1").expect("podspec A");
    assert!(pod_a.contains("s.vendored_frameworks = \"ios/NvACore.xcframework\""));
    let pkg_swift_a = emit_nitro_package_swift(&spec_a, "NvA", "16.0").expect("Package.swift A");
    assert!(pkg_swift_a.contains("path: \"ios/\\(name)Core.xcframework\""));

    // Direct `ios_module_name` override on `emit_nitro_json_with_module_name` (no post-hoc serde_json patch).
    let nitro_json = emit_nitro_json_with_module_name(&spec_a, Some("CustomBrandA"));
    assert!(nitro_json.content.contains("\"moduleName\": \"CustomBrandA\""));
    assert!(nitro_json.content.contains("\"cxxLibName\": \"CustomBrandA\""));
}
