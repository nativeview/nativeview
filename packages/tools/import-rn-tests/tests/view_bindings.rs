//! The `import-rn` components generated from `fixtures/` compile inside `view!`, mount
//! `nv.native_component` nodes with encoded props, re-encode on signal changes, decode host
//! events into typed callbacks, and accept children only where the RN spec spreads `ViewProps`.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    BinValueView, ColorRgba, EventBatchBuf, EventFlags, FrameId, NvMapEntry, NvValue, NvValueRef,
    SurfaceId, TimestampUs, encode_bin_value_to_vec,
};
use nativeview_native_component::{NativeComponent, NativeComponentProps};
use nativeview_import_rn_tests::{nv_gauge, r#type, switch};
use nativeview_reactive::Signal;
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{DebugId, Layout};
use nativeview_tables::TestIdExt;
use nativeview_view::prelude::*;

fn component_row(store: &NodeStore, node: NodeId) -> (String, Vec<u8>) {
    let row = store.try_row::<NativeComponent>(node).expect("nv.native_component row");
    let props = store.resource::<NativeComponentProps>(row.props()).unwrap_or_default();
    (row.component().to_owned(), props.to_vec())
}

fn custom(node: NodeId, name: &str, data: &[u8]) -> EventBatchBuf {
    let mut batch = EventBatchBuf::new();
    batch.push_custom_with_flags(SurfaceId::ROOT, node, TimestampUs(1), name, data, EventFlags::EMPTY);
    batch
}

fn map(entries: &[NvMapEntry]) -> Vec<u8> {
    let value = NvValue::map(entries);
    // SAFETY: `value` borrows `entries`, which outlive the call.
    encode_bin_value_to_vec(unsafe { NvValueRef::from_raw(&value) }).expect("encode")
}

#[test]
fn switch_mounts_props_children_and_typed_change_events() {
    let changes: Rc<RefCell<Vec<switch::SwitchChangeEvent>>> = Rc::default();
    let on = Rc::new(RefCell::new(None::<Signal<bool>>));
    let (sink, on_slot) = (Rc::clone(&changes), Rc::clone(&on));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let value = Signal::new(false);
        *on_slot.borrow_mut() = Some(value);
        let tint = ColorRgba::rgb(1, 2, 3);
        view! {
            switch::Switch(
                value: value,
                tint_color: tint,
                on_change: move |e: switch::SwitchChangeEvent| sink.borrow_mut().push(e),
            ) {
                Text("inside")
            }
        }
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    let (name, props) = component_row(surface.store(), node);
    assert_eq!(name, switch::COMPONENT_NAME);
    let view = BinValueView::parse(&props).expect("props map");
    assert_eq!(view.map_get("value").and_then(|v| v.as_bool()), Some(false));
    assert_eq!(view.map_get("tintColor").and_then(|v| v.as_i64()), Some(i64::from(ColorRgba::rgb(1, 2, 3).to_u32())));
    assert_eq!(view.map_get("disabled").and_then(|v| v.as_bool()), Some(false), "WithDefault props send their default");
    assert!(view.map_get("thumbTintColor").is_none(), "unset default-less optional props stay absent");
    assert_eq!(surface.store().children(node).len(), 1, "ViewProps components mount children");

    // Reactive prop: the row re-encodes when the signal changes.
    let value = on.borrow().expect("signal");
    surface.run_in_runtime(|| value.set(true));
    let _ = surface.reconcile(FrameId(2));
    let (_, props) = component_row(surface.store(), node);
    assert_eq!(BinValueView::parse(&props).unwrap().map_get("value").and_then(|v| v.as_bool()), Some(true));

    // Host events: the RN event prop name routes to the typed callback; bad payloads are dropped.
    let payload = map(&[NvMapEntry::new("value", NvValue::bool(true)), NvMapEntry::new("target", NvValue::i64(7))]);
    assert!(surface.dispatch_events(custom(node, "onChange", &payload).as_validated()));
    let _ = surface.dispatch_events(custom(node, "onChange", &[0xFF, 0x00]).as_validated());
    let _ = surface.dispatch_events(custom(node, "change", &payload).as_validated());
    assert_eq!(*changes.borrow(), [switch::SwitchChangeEvent { value: true, target: 7 }]);
}

#[test]
fn leaf_component_with_required_enum_keyword_and_reserved_props() {
    let loads = Rc::new(RefCell::new(0u32));
    let progress: Rc<RefCell<Vec<nv_gauge::NvGaugeProgressEvent>>> = Rc::default();
    let (load_sink, progress_sink) = (Rc::clone(&loads), Rc::clone(&progress));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        view! {
            nv_gauge::NvGauge(
                value: 0.25f32,
                label: "cpu",
                r#type: nv_gauge::NvGaugeType::Self_,
                with_prop: 3,
                children_prop: "not a slot",
                mode: nv_gauge::NvGaugeMode::V1,
                tags: vec!["a".to_owned(), "b".to_owned()],
                insets: nv_gauge::NvGaugeInsets { top: 1.0, left: None },
                on_load: move |()| *load_sink.borrow_mut() += 1,
                on_progress: move |e: nv_gauge::NvGaugeProgressEvent| progress_sink.borrow_mut().push(e),
            )
        }
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    assert!(surface.store().children(node).is_empty());
    let (name, props) = component_row(surface.store(), node);
    assert_eq!(name, "NvGauge");
    let view = BinValueView::parse(&props).expect("props map");
    assert_eq!(view.map_get("value").and_then(|v| v.as_f64()), Some(0.25));
    assert_eq!(view.map_get("label").and_then(|v| v.as_str()), Some("cpu"));
    assert_eq!(view.map_get("type").and_then(|v| v.as_str()), Some("self"));
    assert_eq!(view.map_get("with").and_then(|v| v.as_i64()), Some(3));
    assert_eq!(view.map_get("children").and_then(|v| v.as_str()), Some("not a slot"));
    assert_eq!(view.map_get("mode").and_then(|v| v.as_i64()), Some(1));
    assert!(view.map_get("tags").is_some() && view.map_get("insets").is_some());
    assert_eq!(view.map_get("bias").and_then(|v| v.as_f64()), Some(-0.5));
    assert!(view.map_get("tint").is_none() && view.map_get("points").is_none());

    assert!(surface.dispatch_events(custom(node, "onLoad", &[]).as_validated()));
    let payload = map(&[NvMapEntry::new("loaded", NvValue::f64(0.5)), NvMapEntry::new("phase", NvValue::from_str("io"))]);
    assert!(surface.dispatch_events(custom(node, "onProgress", &payload).as_validated()));
    assert_eq!(*loads.borrow(), 1);
    assert_eq!(
        *progress.borrow(),
        [nv_gauge::NvGaugeProgressEvent { loaded: 0.5, total: None, phase: "io".to_owned() }]
    );
}

#[test]
fn keyword_named_component_uses_defaults_and_escaped_payload_fields() {
    let matched: Rc<RefCell<Vec<String>>> = Rc::default();
    let sink = Rc::clone(&matched);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        view! { r#type::Type(crate_: "x", on_match: move |e: r#type::TypeMatchEvent| sink.borrow_mut().push(e.self_)) }
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    let (name, props) = component_row(surface.store(), node);
    assert_eq!(name, "type");
    let view = BinValueView::parse(&props).expect("props map");
    assert_eq!(view.map_get("crate").and_then(|v| v.as_str()), Some("x"));
    assert_eq!(view.map_get("loop").and_then(|v| v.as_bool()), Some(true));
    let payload = map(&[NvMapEntry::new("self", NvValue::from_str("me"))]);
    assert!(surface.dispatch_events(custom(node, "onMatch", &payload).as_validated()));
    assert_eq!(*matched.borrow(), ["me"]);
}

#[test]
fn builder_api_without_view_macro() {
    let width_slot = Rc::new(RefCell::new(None::<Signal<f32>>));
    let width_capture = Rc::clone(&width_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let width = Signal::new(180.0f32);
        *width_capture.borrow_mut() = Some(width);
        nv_gauge::NvGauge::builder()
            .value(1.0f32)
            .label("direct")
            .test_id("gauge-direct")
            .style(move || {
                nativeview_native_component::TypedStyle::col()
                    .width_px(width.get())
                    .height_px(48.0)
            })
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    let (_, props) = component_row(surface.store(), node);
    let view = BinValueView::parse(&props).unwrap();
    assert_eq!(view.map_get("label").and_then(|v| v.as_str()), Some("direct"));
    assert_eq!(surface.store().find_by_test_id("gauge-direct"), Some(node));
    assert_eq!(
        surface.store().try_row::<DebugId>(node).map(|d| d.test_id()),
        Some("gauge-direct")
    );
    let layout = surface.store().try_row::<Layout>(node).expect("Layout row");
    assert_eq!(layout.width(), Length::points(180.0));
    assert_eq!(layout.height(), Length::points(48.0));

    // Mutate reactive style signal and verify Layout updates in place.
    let width = width_slot.borrow().expect("width signal");
    surface.run_in_runtime(|| width.set(240.0));
    let _ = surface.reconcile(FrameId(2));
    let updated_layout = surface.store().try_row::<Layout>(node).expect("Layout row");
    assert_eq!(updated_layout.width(), Length::points(240.0));
    assert_eq!(updated_layout.height(), Length::points(48.0));
}

#[test]
fn native_component_optional_style_none_preserves_with_modifiers() {
    let enabled_slot = Rc::new(RefCell::new(None::<Signal<bool>>));
    let enabled_capture = Rc::clone(&enabled_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let enabled = Signal::new(false);
        *enabled_capture.borrow_mut() = Some(enabled);
        nv_gauge::NvGauge::builder()
            .value(0.5f32)
            .label("opt-style")
            .style(move || {
                enabled.get().then(|| {
                    nativeview_native_component::TypedStyle::col()
                        .width_px(200.0)
                        .height_px(64.0)
                })
            })
            .with(ModifierList::new().with(table_fn(|tx, node| {
                tx.edit::<Layout>(node)
                    .width(Length::points(120.0))
                    .height(Length::points(32.0));
            })))
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let node = surface.store().children(NodeId::ROOT)[0];
    let layout = surface.store().try_row::<Layout>(node).expect("Layout row from .with");
    assert_eq!(layout.width(), Length::points(120.0));
    assert_eq!(layout.height(), Length::points(32.0));

    let enabled = enabled_slot.borrow().expect("enabled signal");
    surface.run_in_runtime(|| enabled.set(true));
    let _ = surface.reconcile(FrameId(2));
    let layout = surface.store().try_row::<Layout>(node).expect("Layout row from reactive style");
    assert_eq!(layout.width(), Length::points(200.0));
    assert_eq!(layout.height(), Length::points(64.0));
}
