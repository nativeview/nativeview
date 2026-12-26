//! `nv.native_component` on Skia: registered painters receive the props bytes, unregistered names
//! paint the policy-colored placeholder.

use std::sync::{Arc, Mutex};

use nativeview_abi::BinValueView;
use nativeview_backend_skia::{
    CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas, SkiaTableRegistry, SkiaTableSystem,
};
use nativeview_native_component::{NativeComponent, NativeComponentProps, NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA};
use nativeview_native_component_skia::NativeComponentSkiaSystem;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba};
use skia_safe::Color;

fn store_with(names: &[&str]) -> (NodeStore, Vec<NodeId>) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let nodes: Vec<NodeId> = names
        .iter()
        .map(|name| {
            let node = tx.create();
            tx.edit::<NativeComponent>(node).component(name).props(Some(&NativeComponentProps(vec![7, 8].into())));
            node
        })
        .collect();
    tx.set_children(NodeId::ROOT, &nodes);
    tx.commit_into(&mut ChangeSet::default());
    (store, nodes)
}

#[test]
fn registered_painter_gets_props_and_unregistered_paints_placeholder() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let system = NativeComponentSkiaSystem::new().with_painter("Dial", move |props, target| {
        sink.lock().unwrap().push((props.to_vec(), target.width()));
        true
    });
    let mut registry = SkiaTableRegistry::new();
    nativeview_native_component_skia::register(&mut registry, system);
    let system = registry.retained().get(NativeComponent::slot()).expect("registered");

    let (store, nodes) = store_with(&["Dial", "Missing"]);
    let mut surf = CpuSkiaSurface::new_with_scale(120, 40, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::WHITE);
    let target = PluginCanvas::new(surf.canvas(), 120.0, 40.0, Rgba::BLACK);
    assert!(system.paint(&store, nodes[0], &target));
    assert_eq!(*seen.lock().unwrap(), [(vec![7, 8], 120.0)]);

    assert!(system.paint(&store, nodes[1], &target));
    let mut buf = PixelBuffer::new(120, 40);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    // Interior pixel away from border and label: white blended with the translucent fill.
    let (r, g, b) = buf.get_rgb(110, 34).expect("pixel");
    let fill = Rgba(NATIVE_COMPONENT_PLACEHOLDER_FILL_RGBA as u32);
    let blend = |c: u8| 255 - ((255 - u32::from(c)) * u32::from(fill.a()) / 255) as u8;
    for (got, want) in [(r, blend(fill.r())), (g, blend(fill.g())), (b, blend(fill.b()))] {
        assert!(got.abs_diff(want) <= 3, "placeholder fill {r},{g},{b} vs {want}");
    }
    assert!(!system.paint(&store, nodes[1], &PluginCanvas::new(surf.canvas(), 0.0, 40.0, Rgba::BLACK)), "empty boxes skip");
}

#[test]
fn painter_decodes_nv_bin_value_props_and_tracks_updates() {
    let decoded = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&decoded);
    let system = NativeComponentSkiaSystem::new().with_painter("Dial", move |props, _target| {
        let view = BinValueView::parse(props).expect("valid NvBinValue map");
        let value = view.map_get("value").and_then(|v| v.as_i64()).expect("i64 value");
        let label = view.map_get("label").and_then(|v| v.as_str()).expect("str label").to_owned();
        let enabled = view.map_get("enabled").and_then(|v| v.as_bool()).expect("bool enabled");
        sink.lock().unwrap().push((value, label, enabled));
        true
    });

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let dial = {
        let mut tx = store.tx();
        let node = tx.create();
        let props = NativeComponentProps::from_map(|m| {
            m.key("value").i64(42);
            m.key("label").str("Volume");
            m.key("enabled").bool(true);
        })
        .expect("valid NvBinValue map");
        tx.edit::<NativeComponent>(node).component("Dial").props(Some(&props));
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut changes);
        node
    };

    let mut surf = CpuSkiaSurface::new_with_scale(80, 40, 1.0).expect("cpu surface");
    let target = PluginCanvas::new(surf.canvas(), 80.0, 40.0, Rgba::BLACK);
    assert!(system.paint(&store, dial, &target));

    {
        let mut tx = store.tx();
        let props = NativeComponentProps::from_map(|m| {
            m.key("value").i64(99);
            m.key("label").str("Gain");
            m.key("enabled").bool(false);
        })
        .expect("valid NvBinValue map");
        tx.edit::<NativeComponent>(dial).props(Some(&props));
        tx.commit_into(&mut changes);
    }
    assert!(system.paint(&store, dial, &target));

    assert_eq!(
        *decoded.lock().unwrap(),
        vec![(42, "Volume".to_owned(), true), (99, "Gain".to_owned(), false)]
    );
}
