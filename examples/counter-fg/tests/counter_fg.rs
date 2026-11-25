//! The fine-grained counter against the headless mirror, the SSR web backend and the Dioxus
//! counter it replaces.

use nve_abi::{encode_events, Command, CommandDecoder, ComponentKind, EventPayload, NativeEvent, NativeEventKind};
use nve_backend_headless::HeadlessBackend;
use nve_backend_web::WebBackend;
use nve_engine::{NveApp, RenderBackend, Viewport};
use nve_example_counter_fg::{counter_app, CounterFgModule, SOURCE_FILE};
use nve_reactive::{patch_template, PatchError, Surface};

const VP: Viewport = Viewport { width: 393.0, height: 852.0, scale_factor: 3.0 };

fn decode(frame: &[u8]) -> Vec<Command> {
    CommandDecoder::new(frame).unwrap().decode_all().unwrap().1
}

fn headless() -> HeadlessBackend {
    let mut h = HeadlessBackend::new();
    h.set_viewport(1, VP);
    h
}

fn press(node: u32) -> Vec<u8> {
    encode_events(&[NativeEvent { surface_id: 1, node_id: node, timestamp_us: 1, kind: NativeEventKind::Press, payload: EventPayload::Point { x: 1.0, y: 1.0 } }])
}

fn pressable_of_width(h: &HeadlessBackend, w: f32) -> u32 {
    h.nodes().values().find(|n| n.kind == ComponentKind::Pressable && (n.computed_rect.width - w).abs() < 0.5).expect("pressable").id
}

fn text_node(h: &HeadlessBackend, text: &str) -> u32 {
    h.nodes().values().find(|n| n.text.as_deref() == Some(text)).unwrap_or_else(|| panic!("no node with text {text:?}")).id
}

#[test]
fn frame0_matches_the_dioxus_counter_layout() {
    let mut fg = Surface::new(1, counter_app);
    let mut h = headless();
    h.submit_frame(fg.render(1)).unwrap();

    let mut dx = nve_example_counter::create_surface(1);
    let mut hd = headless();
    hd.submit_frame(&dx.render_frame(1).2).unwrap();

    for text in ["NATIVE VIEW ENGINE", "Count: 0", "Increment +", "Reset"] {
        let a = h.layout_of(text_node(&h, text)).unwrap();
        let b = hd.layout_of(hd.nodes().values().find(|n| n.text.as_deref() == Some(text)).unwrap().parent.unwrap()).unwrap();
        assert_eq!((a.x, a.y, a.width, a.height), (b.x, b.y, b.width, b.height), "{text}");
    }
    for w in [160.0, 120.0] {
        let a = h.layout_of(pressable_of_width(&h, w)).unwrap();
        let b = hd.layout_of(pressable_of_width(&hd, w)).unwrap();
        assert_eq!((a.x, a.y, a.height), (b.x, b.y, b.height));
    }
    // One node per `text { "…" }` instead of two: 9 vs 13 nodes (+ root).
    assert_eq!(h.nodes().len(), 10);
    assert_eq!(hd.nodes().len(), 14);
}

#[test]
fn press_emits_exactly_one_set_text() {
    let mut fg = Surface::new(1, counter_app);
    let mut h = headless();
    h.submit_frame(fg.render(1)).unwrap();
    let inc = pressable_of_width(&h, 160.0);
    let reset = pressable_of_width(&h, 120.0);
    let count = text_node(&h, "Count: 0");

    for i in 1..=3 {
        assert!(fg.dispatch(&press(inc)));
        let f = fg.render(1 + i);
        assert_eq!(decode(f), vec![Command::SetText { node_id: count, text: format!("Count: {i}") }, Command::Commit { sync_mount: false }]);
        h.submit_frame(f).unwrap();
    }
    assert!(h.render_ascii_tree().contains("\"Count: 3\""));

    // Two presses before one frame: batched into one op.
    assert!(fg.dispatch(&press(inc)));
    assert!(fg.dispatch(&press(inc)));
    assert_eq!(decode(fg.render(10)).len(), 2);

    assert!(fg.dispatch(&press(reset)));
    h.submit_frame(fg.render(11)).unwrap();
    assert_eq!(h.node(count).unwrap().text.as_deref(), Some("Count: 0"));

    // Reset at 0 writes the same value: the slot sees no change and emits nothing.
    assert!(fg.dispatch(&press(reset)));
    assert_eq!(decode(fg.render(12)), vec![Command::Commit { sync_mount: false }]);
}

#[test]
fn events_for_unknown_nodes_and_corrupt_rings_are_ignored() {
    let mut fg = Surface::new(1, counter_app);
    let mut h = headless();
    h.submit_frame(fg.render(1)).unwrap();
    let inc = pressable_of_width(&h, 160.0);
    assert!(!fg.dispatch(&press(9_999)));
    let ring = press(inc);
    for cut in 0..ring.len() {
        assert!(!fg.dispatch(&ring[..cut]), "truncated at {cut}");
    }
    // A wrong kind for the node (text change on a pressable) runs nothing.
    let text = encode_events(&[NativeEvent { surface_id: 1, node_id: inc, timestamp_us: 0, kind: NativeEventKind::TextChange, payload: EventPayload::Text("x".into()) }]);
    assert!(!fg.dispatch(&text));
    assert_eq!(decode(fg.render(2)), vec![Command::Commit { sync_mount: false }]);
}

#[test]
fn tier2_state_survives_snapshot_and_restore() {
    let mut a = CounterFgModule::create(1);
    let mut h = headless();
    h.submit_frame(a.render(1)).unwrap();
    let inc = pressable_of_width(&h, 160.0);
    for _ in 0..5 {
        a.dispatch_events(&press(inc));
    }
    h.submit_frame(a.render(2)).unwrap();
    let state = a.snapshot_state().to_vec();
    assert!(!nve_reactive::restore(b"garbage"));

    // Hot swap: the same module type rebuilds from the snapshot into the same host tree.
    a.restore_state(&state);
    h.submit_frame(a.render(3)).unwrap();
    assert!(h.render_ascii_tree().contains("\"Count: 5\""));
    assert_eq!(h.nodes().len(), 10, "old tree removed, no orphans");
    let inc = pressable_of_width(&h, 160.0);
    a.dispatch_events(&press(inc));
    h.submit_frame(a.render(4)).unwrap();
    assert!(h.render_ascii_tree().contains("\"Count: 6\""));
}

#[test]
fn ssr_html_from_the_same_command_buffer() {
    let mut fg = Surface::new(1, counter_app);
    let mut web = WebBackend::new();
    web.set_viewport(1, VP);
    web.submit_frame(fg.render(1)).unwrap();
    let html = web.render_html();
    assert!(html.contains("Count: 0") && html.contains("Increment +"), "{html}");
}

fn swatch(w: nve_reactive::Signal<u32>) -> nve_reactive::View {
    nve_reactive::view! { view { test_id: "swatch", style: "height: 7px; width: {w}px; border-radius: 3px; background-color: #010203;" } }
}

#[test]
fn tier1_patch_of_a_dynamic_style_node_keeps_the_dynamic_fields() {
    let w = nve_reactive::signal(10u32);
    let mut s = Surface::new(1, move || swatch(w));
    let mut h = headless();
    h.submit_frame(s.render(1)).unwrap();
    w.set(20);
    h.submit_frame(s.render(2)).unwrap();

    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/counter_fg.rs")).unwrap();
    let edited = src.replace("height: 7px; width: {w}px; border-radius: 3px; background-color: #010203;", "height: 9px; width: {w}px; border-radius: 6px; background-color: #010203;");
    let t = nve_view_compiler::compile_source(file!(), &edited).unwrap().into_iter().find(|t| t.nodes == 1).unwrap();
    assert_eq!(patch_template(t.id, t.nodes, t.emit, t.bytes), Ok(1));
    h.submit_frame(s.render(3)).unwrap();
    let n = h.nodes().values().find(|n| n.raw_props.contains_key("test_id")).unwrap();
    assert_eq!(n.layout.height, nve_abi::Dimension::Points(9.0), "patched static base");
    assert_eq!(n.layout.width, nve_abi::Dimension::Points(20.0), "dynamic field survives");
    assert_eq!(n.style.border_radius, 6.0);
    // New instances use the patched bytes too.
    let mut s2 = Surface::new(1, move || swatch(w));
    let mut h2 = headless();
    h2.submit_frame(s2.render(1)).unwrap();
    let n2 = h2.nodes().values().find(|n| n.raw_props.contains_key("test_id")).unwrap();
    assert_eq!((n2.layout.height, n2.style.border_radius), (nve_abi::Dimension::Points(9.0), 6.0));
}

#[test]
fn tier1_hot_patch_updates_static_text_and_style_of_live_instances() {
    let mut fg = Surface::new(1, counter_app);
    let mut h = headless();
    h.submit_frame(fg.render(1)).unwrap();
    let inc = pressable_of_width(&h, 160.0);
    fg.dispatch(&press(inc));
    h.submit_frame(fg.render(2)).unwrap();

    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs")).unwrap();
    let edited = src.replace("\"NATIVE VIEW ENGINE\"", "\"NVE FINE-GRAINED\"").replace("background-color: #2563eb", "background-color: #ff0000");
    let original = nve_view_compiler::compile_source(SOURCE_FILE, &src).unwrap();
    let patched = nve_view_compiler::compile_source(SOURCE_FILE, &edited).unwrap();
    assert_eq!(original.len(), 1);
    let t = &patched[0];
    assert_eq!(t.id, original[0].id);
    assert_ne!(t.bytes, original[0].bytes);

    assert_eq!(patch_template(t.id, t.nodes, t.emit, t.bytes.clone()), Ok(1));
    let f = fg.render(3);
    let ops = decode(f);
    assert!(ops.iter().all(|c| !matches!(c, Command::CreateNode { .. } | Command::SetChildren { .. } | Command::RemoveNode { .. })));
    h.submit_frame(f).unwrap();
    let tree = h.render_ascii_tree();
    assert!(tree.contains("\"NVE FINE-GRAINED\"") && tree.contains("\"Count: 1\""), "{tree}");
    let bg = h.node(pressable_of_width(&h, 160.0)).unwrap().style.background;
    assert_eq!((bg.r, bg.g, bg.b), (255, 0, 0));

    // State and handlers still live after the patch.
    fg.dispatch(&press(inc));
    h.submit_frame(fg.render(4)).unwrap();
    assert!(h.render_ascii_tree().contains("\"Count: 2\""));

    // Structural edits are refused (Tier-2), unknown ids too.
    let structural = src.replace("text { style: \"color: #e2e8f0; font-size: 16px;\", \"Reset\" }", "text { \"Reset\" } text { \"!\" }");
    let s = &nve_view_compiler::compile_source(SOURCE_FILE, &structural).unwrap()[0];
    assert_eq!(patch_template(s.id, s.nodes, s.emit, s.bytes.clone()), Err(PatchError::Structural));
    assert_eq!(patch_template(42, 1, 0, Vec::new()), Err(PatchError::UnknownTemplate));
}
