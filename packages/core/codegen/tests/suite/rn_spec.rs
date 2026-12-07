use crate::common::specs::{assert_balanced_delimiters, counter_card_hybrid_spec, EMBEDDED_SWITCH_SPEC};
use nativeview_codegen::{
    export_rn, import_rn_file, import_rn_source, parse_rn_spec, parse_rn_spec_file, DefaultValue,
    EventBubbling, ParsedRnSpec, PropType,
};

/// `rel` inside an optional checkout of React Native's `packages/react-native/Libraries`, named by
/// `NV_RN_LIBRARIES_DIR`. Unset (or empty) returns `None`, and the real-spec checks are skipped
/// or use the embedded Switch spec. A set variable must name a real checkout: a typo fails loudly
/// instead of silently skipping every real-spec check.
fn rn_spec(rel: &str) -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("NV_RN_LIBRARIES_DIR").filter(|v| !v.is_empty())?);
    assert!(dir.is_dir(), "NV_RN_LIBRARIES_DIR={} is not a directory", dir.display());
    let path = dir.join(rel);
    assert!(path.is_file(), "NV_RN_LIBRARIES_DIR has no {rel}");
    Some(path)
}

#[test]
fn parses_real_rn_component_specs_and_follows_reexports() {
    let switch_spec = match rn_spec("Components/Switch/SwitchNativeComponent.js") {
        Some(path) => parse_rn_spec_file(&path).expect("parse real SwitchNativeComponent.js"),
        None => parse_rn_spec(EMBEDDED_SWITCH_SPEC).expect("parse embedded Switch spec"),
    };

    let ParsedRnSpec::Component(sw) = switch_spec else {
        panic!("expected Component spec for Switch");
    };
    assert_eq!(sw.component_name, "Switch");
    assert!(sw.extends_view_props);
    assert_eq!(
        sw.options.paper_component_name.as_deref(),
        Some("RCTSwitch")
    );
    assert_eq!(sw.options.excluded_platforms, vec!["android"]);
    assert!(sw.options.interface_only);

    let disabled = sw.props.iter().find(|p| p.name == "disabled").unwrap();
    assert_eq!(disabled.prop_type, PropType::Bool);
    assert_eq!(disabled.default_value, Some(DefaultValue::Bool(false)));

    let tint = sw.props.iter().find(|p| p.name == "tintColor").unwrap();
    assert_eq!(tint.prop_type, PropType::Color);
    assert!(tint.nullable);

    assert_eq!(sw.events.len(), 1);
    assert_eq!(sw.events[0].name, "onChange");
    assert_eq!(sw.events[0].bubbling, EventBubbling::Bubbling);
    assert_eq!(sw.events[0].payload.len(), 2);
    assert_eq!(sw.events[0].payload[0].name, "value");
    assert_eq!(sw.events[0].payload[0].field_type, PropType::Bool);
    assert_eq!(sw.events[0].payload[1].name, "target");
    assert_eq!(sw.events[0].payload[1].field_type, PropType::Int32);

    assert_eq!(sw.commands.len(), 1);
    assert_eq!(sw.commands[0].name, "setValue");
    assert_eq!(sw.commands[0].params.len(), 1);
    assert_eq!(sw.commands[0].params[0].name, "value");
    assert_eq!(sw.commands[0].params[0].param_type, PropType::Bool);

    // Additional real RN specs if the local RN checkout is present
    if let Some(activity_path) = rn_spec("Components/ActivityIndicator/ActivityIndicatorViewNativeComponent.js") {
        let out = import_rn_file(&activity_path).expect("import ActivityIndicatorView");
        let ParsedRnSpec::Component(act) = &out.spec else {
            panic!("expected component");
        };
        assert_eq!(act.component_name, "ActivityIndicatorView");
        let size = act.props.iter().find(|p| p.name == "size").unwrap();
        assert_eq!(
            size.prop_type,
            PropType::StringEnum {
                variants: vec!["small".into(), "large".into()]
            }
        );
        assert_eq!(
            size.default_value,
            Some(DefaultValue::String("small".into()))
        );
        assert_balanced_delimiters(&out.rust_module.relative_path, &out.rust_module.content);
        assert!(out.cpp_turbomodule_host.is_none(), "components are Rust-only");
    }

    if let Some(modal_path) = rn_spec("Modal/RCTModalHostViewNativeComponent.js") {
        let out = import_rn_file(&modal_path).expect("import ModalHostView");
        let ParsedRnSpec::Component(modal) = &out.spec else {
            panic!("expected component");
        };
        assert_eq!(modal.component_name, "ModalHostView");
        assert!(modal.events.iter().any(|e| e.name == "onRequestClose" && e.payload.is_empty()));
        let orient_ev = modal
            .events
            .iter()
            .find(|e| e.name == "onOrientationChange")
            .expect("onOrientationChange");
        assert_eq!(orient_ev.bubbling, EventBubbling::Direct);
        assert_eq!(orient_ev.payload.len(), 1);
        assert_eq!(orient_ev.payload[0].name, "orientation");
        assert_balanced_delimiters(&out.rust_module.relative_path, &out.rust_module.content);
        assert!(out.cpp_turbomodule_host.is_none(), "components are Rust-only");
    }

    if let Some(refresh_path) = rn_spec("Components/RefreshControl/PullToRefreshViewNativeComponent.js") {
        let out = import_rn_file(&refresh_path).expect("import PullToRefreshView");
        let ParsedRnSpec::Component(ptr) = &out.spec else {
            panic!("expected component");
        };
        assert_eq!(ptr.component_name, "PullToRefreshView");
        let refreshing = ptr.props.iter().find(|p| p.name == "refreshing").unwrap();
        assert!(!refreshing.optional);
        let offset = ptr
            .props
            .iter()
            .find(|p| p.name == "progressViewOffset")
            .unwrap();
        assert_eq!(offset.prop_type, PropType::Float);
        assert_eq!(offset.default_value, Some(DefaultValue::Int(0)));
        assert_eq!(ptr.commands.len(), 1);
        assert_eq!(ptr.commands[0].name, "setNativeRefreshing");
    }
}

#[test]
fn parses_real_rn_turbomodule_specs_and_ts_turbomodules() {
    if let Some(appearance_path) = rn_spec("Utilities/NativeAppearance.js") {
        let out = import_rn_file(&appearance_path).expect("import NativeAppearance");
        let ParsedRnSpec::TurboModule(tm) = &out.spec else {
            panic!("expected TurboModule");
        };
        assert_eq!(tm.module_name, "Appearance");
        assert!(!tm.enforcing);
        assert!(tm.methods.iter().any(|m| m.name == "getColorScheme"));
        assert!(tm.methods.iter().any(|m| m.name == "setColorScheme"));
        assert!(out.rust_module.content.contains("pub trait AppearanceModule"));
        let host = out.cpp_turbomodule_host.as_ref().expect("TurboModule C++ host interface");
        assert!(host.content.contains("class AppearanceTurboModuleHost"));
        assert!(!host.content.contains("#include \"nv"), "std headers only");
    }

    let ts_tm = r#"
    import type { TurboModule } from 'react-native';
    import { TurboModuleRegistry } from 'react-native';

    export interface Spec extends TurboModule {
      /** Fetch user score asynchronously. */
      fetchScore(userId: string, force?: boolean): Promise<Double>;
      ping(count: Int32): boolean;
      subscribe(callback: (code: Int32, message: string) => void): void;
    }

    export default TurboModuleRegistry.getEnforcing<Spec>('NvAnalytics');
    "#;

    let out = import_rn_source(ts_tm).expect("import TS TurboModule");
    let ParsedRnSpec::TurboModule(tm) = &out.spec else {
        panic!("expected TurboModule");
    };
    assert_eq!(tm.module_name, "NvAnalytics");
    assert!(tm.enforcing);
    assert_eq!(tm.methods.len(), 3);
    assert_eq!(
        tm.methods[0].return_type,
        PropType::Promise {
            inner: Box::new(PropType::Double)
        }
    );
    assert!(tm.methods[0].params[1].optional);
    assert_balanced_delimiters(&out.rust_module.relative_path, &out.rust_module.content);
    let host = out.cpp_turbomodule_host.as_ref().expect("TurboModule C++ host interface");
    assert_balanced_delimiters(&host.relative_path, &host.content);
}

#[test]
fn import_rn_handles_ts_edge_cases_comments_keywords_unions_and_negative_defaults() {
    let ts_spec = r#"
    import type { ViewProps, ColorValue } from 'react-native';
    import type {
      BubblingEventHandler,
      DirectEventHandler,
      Double,
      Float,
      Int32,
      WithDefault,
    } from 'react-native/Libraries/Types/CodegenTypes';
    import codegenNativeComponent from 'react-native/Libraries/Utilities/codegenNativeComponent';

    type MetricPayload = Readonly<{
      /* inline block comment */
      latencyMs: Double;
      droppedFrames: Int32;
    }>;

    export interface NativeProps extends ViewProps {
      // Negative integer & float defaults
      offset?: WithDefault<Int32, -1>;
      bias?: WithDefault<Float, -0.5>;
      // Reserved keyword prop names across Rust / C++ / Kotlin / Dart / Swift
      type?: WithDefault<'bar' | 'line' | 'area', 'line'>;
      default?: WithDefault<0 | 1 | 2, 1>;
      tint?: ColorValue | null;
      tags?: ReadonlyArray<string>;
      onMetrics?: DirectEventHandler<MetricPayload, 'topMetrics'>;
      onBubbleTap?: BubblingEventHandler<{ x: Float; y: Float }>;
    }

    export default codegenNativeComponent<NativeProps>('NvSparkline');
    "#;

    let out = import_rn_source(ts_spec).expect("import NvSparkline");
    let ParsedRnSpec::Component(comp) = &out.spec else {
        panic!("expected component");
    };
    assert_eq!(comp.component_name, "NvSparkline");
    assert_eq!(comp.props.len(), 6);
    assert_eq!(comp.events.len(), 2);

    let offset = comp.props.iter().find(|p| p.name == "offset").unwrap();
    assert_eq!(offset.default_value, Some(DefaultValue::Int(-1)));
    let bias = comp.props.iter().find(|p| p.name == "bias").unwrap();
    assert_eq!(bias.default_value, Some(DefaultValue::Float(-0.5)));

    let metrics_ev = comp.events.iter().find(|e| e.name == "onMetrics").unwrap();
    assert_eq!(metrics_ev.bubbling, EventBubbling::Direct);
    assert_eq!(
        metrics_ev.paper_top_level_name.as_deref(),
        Some("topMetrics")
    );
    assert_eq!(metrics_ev.payload.len(), 2);

    // Rust keywords escaped properly (`r#type`) & NvValue binary encoding present
    assert!(out.rust_module.content.contains("pub r#type:"));
    assert!(out.rust_module.content.contains("NvValue::i64"));
    assert!(out.rust_module.content.contains("NvValue::f64"));
    assert!(out.rust_module.content.contains("pub fn decode_event"));
    assert_balanced_delimiters(&out.rust_module.relative_path, &out.rust_module.content);

    assert!(out.cpp_turbomodule_host.is_none(), "components are Rust-only");
}

#[test]
fn import_rn_array_of_objects_preencodes_buffers_and_propagates_decode_error() {
    let ts_spec = r#"
    import type { ViewProps } from 'react-native';
    import type { Float } from 'react-native/Libraries/Types/CodegenTypes';
    import codegenNativeComponent from 'react-native/Libraries/Utilities/codegenNativeComponent';

    export interface NativeProps extends ViewProps {
      points: ReadonlyArray<{ label: string; score: Float }>;
      optPoints?: ReadonlyArray<{ label: string; score: Float }>;
    }

    export default codegenNativeComponent<NativeProps>('NvSeries');
    "#;

    let out = import_rn_source(ts_spec).expect("import NvSeries");
    let rs = &out.rust_module.content;
    assert!(rs.contains("pub fn encode_props(&self) -> Result<Vec<u8>, DecodeError>"));
    assert!(rs.contains("pub fn to_bin_bytes(&self) -> Result<Vec<u8>, DecodeError>"));
    assert!(
        rs.contains("let encoded_items: Vec<Vec<u8>> ="),
        "Array<Object> must pre-encode element buffers before building Vec<NvValue>: {rs}"
    );
    assert!(
        !rs.contains("encode_bin_value_to_vec(unsafe { NvValueRef::from_raw(&map_val) }).unwrap_or_default()"),
        "import_rn must propagate DecodeError instead of swallowing via unwrap_or_default"
    );
    assert_balanced_delimiters(&out.rust_module.relative_path, rs);
}

#[test]
fn export_rn_generates_valid_five_file_package_and_roundtrips_through_import_rn() {
    let file = counter_card_hybrid_spec();
    let view = &file.views[0];
    let out = export_rn(&file, view).expect("export_rn");

    assert_eq!(
        out.native_component_ts.relative_path,
        "NvCounterCardNativeComponent.generated.ts"
    );
    assert_eq!(
        out.ios_component_view_mm.relative_path,
        "NvCounterCardComponentView.generated.mm"
    );
    assert_eq!(
        out.android_view_manager_kt.relative_path,
        "NvCounterCardViewManager.generated.kt"
    );
    assert_eq!(
        out.android_react_package_kt.relative_path,
        "NvCounterCardReactPackage.generated.kt"
    );
    assert_eq!(
        out.windows_component_view_hpp.relative_path,
        "NvCounterCardRnwComponentView.generated.hpp"
    );
    assert_eq!(out.files().len(), 5);

    // 1. TypeScript spec assertions
    let ts = &out.native_component_ts.content;
    assert!(ts.contains("export type CounterVariant = 0 | 1 | 2;"));
    assert!(ts.contains("export type CounterBadge = Readonly<{"));
    assert!(ts.contains("export interface NativeProps extends ViewProps"));
    // RN 0.87+ strict TS API: top-level `react-native` imports, codegen types via `CodegenTypes.*`
    // (deep `react-native/Libraries/*` imports have `"types": null`).
    assert!(ts.contains(
        "import { codegenNativeCommands, codegenNativeComponent, type CodegenTypes, type HostComponent, type ViewProps } from 'react-native';"
    ));
    assert!(!ts.contains("react-native/Libraries"));
    assert!(ts.contains("initialCount?: CodegenTypes.WithDefault<CodegenTypes.Int32, 0>;"));
    assert!(ts.contains("accentColor?: string | null;"));
    assert!(ts.contains("variant?: CodegenTypes.WithDefault<CounterVariant, 0>;"));
    assert!(ts.contains("pairUrl?: string;"));
    assert!(ts.contains("pairToken?: string;"));
    assert!(ts.contains("onCountChange?: CodegenTypes.DirectEventHandler<CountChangeEvent>;"));
    assert!(ts.contains("onReset?: CodegenTypes.DirectEventHandler<null>;"));
    assert!(ts.contains("export default codegenNativeComponent<NativeProps>('NvCounterCard');"));
    assert_balanced_delimiters("NvCounterCardNativeComponent.generated.ts", ts);

    // 2. iOS ObjC++ assertions: binary BinWriter/BinReader (zero NSDictionary boxing!) + measureContent
    let mm = &out.ios_component_view_mm.content;
    assert!(mm.contains("#import \"RCTNvComponentView.h\""));
    assert!(mm.contains("#include <nv/host/bin_codec.hpp>"));
    assert!(!mm.contains("applyPropsDictionary"));
    assert!(!mm.contains("NSMutableDictionary"));
    assert!(!mm.contains("Prop forwarded via binary bridge"));
    assert!(mm.contains("nv::host::BinWriter _propsWriter;"));
    assert!(mm.contains("[NSData dataWithBytesNoCopy:(void *)_propsWriter.bytes().data() length:_propsWriter.bytes().size() freeWhenDone:NO]"));
    assert!(mm.contains("[self applyNvPropsBytes:propsData];"));
    assert!(mm.contains("ShadowNodeTraits::Trait::LeafYogaNode"));
    assert!(mm.contains("ShadowNodeTraits::Trait::MeasurableYogaNode"));
    assert!(mm.contains("self.onNvEventBytes = ^(NSString *eventName, NSData *payloadBytes)"));
    assert!(mm.contains("[self dispatchNvCustomEvent:@\"set_count\" payloadBytes:cmdData];"));
    assert!(!mm.contains("[RCTNvComponentView measureNvSurfaceWithMaxWidth:"));
    assert!(mm.contains("nv::host::BinReader reader("));
    assert!(mm.contains("measureContent("));
    assert!(mm.contains("measureNvSurfaceWithMaxWidth:"));
    assert!(mm.contains("nvWriteStructCounterBadge"));
    // The vtable resolves lazily from the component's own `<Mod>Core.framework` (RTLD_LOCAL), never
    // through a link-time `extern` symbol that would collide across exported components.
    assert!(mm.contains("RTLD_NOW | RTLD_LOCAL)"));
    assert!(mm.contains("dlsym(handle, \"nv_get_interface"));
    assert!(!mm.contains("return &nv_get_interface") && !mm.contains("extern \"C\" const void* nv_get_interface"));
    assert_balanced_delimiters("NvCounterCardComponentView.generated.mm", mm);

    // 3. Android Kotlin assertions: pure FrameLayout NvAndroidViewSurface (ZERO Jetpack Compose!) + Fabric Event + ReactPackage
    let kt = &out.android_view_manager_kt.content;
    assert!(kt.contains("package io.github.nativeview.components"));
    assert!(kt.contains("import io.github.nativeview.android.NvAndroidViewSurface"));
    assert!(kt.contains("import io.github.nativeview.host.BinWriter"));
    assert!(kt.contains("import io.github.nativeview.host.BinReader"));
    assert!(kt.contains("import com.facebook.react.uimanager.UIManagerHelper"));
    assert!(kt.contains("import com.facebook.react.uimanager.events.Event"));
    assert!(!kt.contains("ComposeView"), "RN Android ViewManager must not depend on Jetpack Compose");
    assert!(!kt.contains("io.github.nativeview.compose"), "RN Android ViewManager must not import io.github.nativeview.compose");
    assert!(!kt.contains("RCTEventEmitter"), "RN Android ViewManager must use modern Fabric EventDispatcher, not deprecated RCTEventEmitter");
    assert!(kt.contains("surface.attachAppSymbol(_libPath, VTABLE_SYMBOL, false)"));
    assert!(kt.contains("surface.dispatchCustomEvent(\"set_count\""));
    assert!(kt.contains("surface.setPropsBytes("));
    assert!(kt.contains("surface.setOnEmittedEvent"));
    assert!(kt.contains("surface.pair("));
    assert!(kt.contains("_surface?.destroy()"));
    assert!(kt.contains("@ReactProp(name = \"initialCount\", defaultInt = 0)"));
    assert!(kt.contains("@ReactProp(name = \"pairUrl\")"));
    assert!(kt.contains("@ReactProp(name = \"pairToken\")"));
    assert_balanced_delimiters("NvCounterCardViewManager.generated.kt", kt);

    let pkg_kt = &out.android_react_package_kt.content;
    // RN 0.87+: `BaseReactPackage` (the legacy `ReactPackage` interface is no longer emitted).
    assert!(pkg_kt.contains("class NvCounterCardReactPackage : BaseReactPackage() {"));
    assert!(pkg_kt.contains("listOf(NvCounterCardViewManager())"));
    assert_balanced_delimiters("NvCounterCardReactPackage.generated.kt", pkg_kt);

    // 4. Windows RNW Fabric C++20 header assertions
    let rnw = &out.windows_component_view_hpp.content;
    assert!(rnw.contains("#include \"RnwComponentView.hpp\""));
    assert!(rnw.contains("class NvCounterCardRnwComponentView"));
    assert!(rnw.contains("std::shared_ptr<nv::win::NvWinHost> host_;"));
    assert!(rnw.contains("register_nv_counter_card_rnw_component"));
    assert!(rnw.contains("nv::win::register_nv_rnw_component"));
    assert!(rnw.contains("L\"NvCounterCard\""));
    assert_balanced_delimiters("NvCounterCardRnwComponentView.generated.hpp", rnw);

    // 5. Full bi-directional round-trip: parse our own generated TS right back via `import_rn`!
    // The generated spec uses RN 0.87+ `CodegenTypes.*` names, which the importer must resolve.
    let roundtrip = import_rn_source(ts).expect("round-trip parse generated NativeComponent.ts");
    let ParsedRnSpec::Component(rt) = &roundtrip.spec else {
        panic!("expected component on round-trip");
    };
    assert_eq!(rt.component_name, "NvCounterCard");
    // 6 view props + 2 dev pairing props (pairUrl, pairToken)
    assert_eq!(rt.props.len(), view.props.len() + 2);
    assert_eq!(rt.events.len(), view.events.len());
    assert_eq!(rt.commands.len(), view.methods.len());
    assert_eq!(rt.events[0].name, "onCountChange");
    assert_eq!(rt.events[0].payload.len(), 2);
}

/// The full generated module (codecs + typed `view!` component) of the embedded Switch spec,
/// pinned. Bless with `NV_UPDATE_GOLDENS=1` after a deliberate emitter change.
#[test]
fn import_rn_switch_module_matches_its_golden() {
    let out = import_rn_source(EMBEDDED_SWITCH_SPEC).expect("import Switch");
    assert_eq!(out.rust_module.relative_path, "switch.generated.rs");
    nativeview_test_support::golden::assert_text_golden(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/import_rn_switch.rs.txt"),
        &out.rust_module.content,
    );
}

#[test]
fn import_rn_view_component_maps_props_events_children_and_names() {
    let leaf = r#"
    import type { DirectEventHandler, Float, Int32, WithDefault } from 'react-native/Libraries/Types/CodegenTypes';
    import codegenNativeComponent from 'react-native/Libraries/Utilities/codegenNativeComponent';
    export interface NativeProps {
      value: Float;
      label: string;
      ratio?: WithDefault<Float, 1.5>;
      type?: WithDefault<'a' | 'self', 'self'>;
      with?: Int32;
      children?: string;
      onDone?: DirectEventHandler<null>;
      onTick?: DirectEventHandler<Readonly<{ self: string }>>;
    }
    export default codegenNativeComponent<NativeProps>('match');
    "#;
    let out = import_rn_source(leaf).expect("import match");
    let rs = &out.rust_module.content;
    assert_eq!(out.rust_module.relative_path, "match.generated.rs");
    for needle in [
        "pub mod r#match {",
        "#[::nativeview_view::component]",
        "pub fn Match(",
        // Required props have no `#[prop]` (typestate builder); strings are `TextProp`s.
        "        value: ::nativeview_view::Prop<f32>,",
        "        label: ::nativeview_view::TextProp,",
        "#[prop(default = 1.5_f32)] ratio: ::nativeview_view::Prop<f32>,",
        "#[prop(default)] r#type: ::nativeview_view::Prop<MatchType>,",
        "ratio: Some(ratio.get()),",
        "Self_,",
        "#[prop(default)] with_prop: ::nativeview_view::OptProp<i32>,",
        "#[prop(default)] children_prop: ::nativeview_view::OptTextProp,",
        "on_done: Option<::nativeview_native_component::Callback<()>>",
        "on_tick: Option<::nativeview_native_component::Callback<MatchTickEvent>>",
        "pub self_: String,",
        ".on_unit(\"onDone\", on_done)",
        ".on_payload(\"onTick\", on_tick, MatchTickEvent::decode_bin)",
        "with: with_prop.get(),",
        "children: children_prop.get().map(::std::borrow::Cow::into_owned),",
    ] {
        assert!(rs.contains(needle), "missing `{needle}` in:\n{rs}");
    }
    assert!(!rs.contains("children: ::nativeview_view::ChildrenFn"), "no ViewProps: leaf component");
    assert!(!rs.contains("#!["), "generated modules must be `include!`-able (no inner attributes)");

    let container = import_rn_source(EMBEDDED_SWITCH_SPEC).expect("import Switch");
    let rs = &container.rust_module.content;
    assert!(rs.contains("        children: ::nativeview_view::ChildrenFn,"), "ViewProps components take children");
    assert!(rs.contains(".children(children)"));
    assert!(rs.contains("#[prop(default = false)] value: ::nativeview_view::Prop<bool>,"));
    assert!(rs.contains("#[prop(default)] tint_color: ::nativeview_view::OptProp<ColorRgba>,"));
}

#[test]
fn import_rn_non_optional_with_default_props_become_typed_default_literals() {
    let spec = r#"
    import type { Double, Float, Int32, WithDefault } from 'react-native/Libraries/Types/CodegenTypes';
    import codegenNativeComponent from 'react-native/Libraries/Utilities/codegenNativeComponent';
    type NativeProps = Readonly<{
      count: WithDefault<Int32, -2>,
      scale: WithDefault<Float, 2>,
      ratio: WithDefault<Double, 0.5>,
      on: WithDefault<boolean, true>,
      title: WithDefault<string, 'a "quoted" title'>,
      kind: WithDefault<'x' | 'y', 'y'>,
    }>;
    export default codegenNativeComponent<NativeProps>('Defaults');
    "#;
    let out = import_rn_source(spec).expect("import Defaults");
    let rs = &out.rust_module.content;
    for needle in [
            "#[prop(default = -2_i32)] count:",
            "#[prop(default = 2.0_f32)] scale:",
            "#[prop(default = 0.5_f64)] ratio:",
            "#[prop(default = true)] on:",
            "#[prop(default = \"a \\\"quoted\\\" title\")] title:",
            "#[prop(default)] kind:",
    ] {
        assert!(rs.contains(needle), "missing `{needle}` in:\n{rs}");
    }
}

#[test]
fn import_rn_view_params_disambiguate_reserved_and_suffixed_collisions() {
    let spec = r#"
    import type { DirectEventHandler } from 'react-native/Libraries/Types/CodegenTypes';
    import codegenNativeComponent from 'react-native/Libraries/Utilities/codegenNativeComponent';
    export interface NativeProps {
      style?: string;
      styleProp?: string;
      testIdProp?: string;
      testID?: string;
      onEvent?: DirectEventHandler<null>;
      onEventProp?: string;
    }
    export default codegenNativeComponent<NativeProps>('Collisions');
    "#;
    let out = import_rn_source(spec).expect("import Collisions");
    let rs = &out.rust_module.content;
    for needle in [
        "#[prop(default)] style_prop: ::nativeview_view::OptTextProp,",
        "#[prop(default)] style_prop_2: ::nativeview_view::OptTextProp,",
        "#[prop(default)] test_id_prop: ::nativeview_view::OptTextProp,",
        "#[prop(default)] test_id_prop_2: ::nativeview_view::OptTextProp,",
        "#[prop(default)] style: ::nativeview_view::OptProp<::nativeview_native_component::TypedStyle>,",
        "#[prop(default)] test_id: ::nativeview_view::OptTextProp,",
        "style: style_prop.get().map(::std::borrow::Cow::into_owned),",
        "style_prop: style_prop_2.get().map(::std::borrow::Cow::into_owned),",
        "test_id_prop: test_id_prop.get().map(::std::borrow::Cow::into_owned),",
        "test_id: test_id_prop_2.get().map(::std::borrow::Cow::into_owned),",
    ] {
        assert!(rs.contains(needle), "missing `{needle}` in:\n{rs}");
    }
    assert_balanced_delimiters(&out.rust_module.relative_path, rs);
}
