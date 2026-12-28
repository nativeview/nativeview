use nativeview_abi::ColorRgba;
use nativeview_backend_web::WebBackend;
use nativeview_shader::{ShaderPreset, ShaderSource, ShaderView};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

use super::*;

#[test]
fn ssr_emits_canvas_attributes_and_css_fallback_for_every_preset_and_custom() {
    let mut web = WebBackend::new();
    web.register_table_system(ShaderWebSystem::new());

    for preset in ShaderPreset::BUILTINS {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = ShaderView::preset(preset)
            .uniform_color("uColorA", ColorRgba::rgb(12, 34, 56))
            .uniform_float("uSpeed", 1.5)
            .animate(true)
            .clip_to_bounds(true)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());

        let ssr = web.render_ssr(&store);
        assert!(ssr.html.contains("<canvas"), "{}", ssr.html);
        assert!(ssr.html.contains("data-nv-shader=\"preset\""), "{}", ssr.html);
        assert!(
            ssr.html
                .contains(&format!("data-nv-shader-preset=\"{}\"", preset.as_str())),
            "{}",
            ssr.html
        );
        assert!(
            ssr.html.contains("data-nv-shader-animate=\"true\""),
            "{}",
            ssr.html
        );
        assert!(
            ssr.html.contains("data-nv-shader-uniforms=\"2\""),
            "{}",
            ssr.html
        );
        assert!(
            ssr.style_css.contains("background:") && ssr.style_css.contains("gradient("),
            "SSR CSS fallback missing gradient for {preset:?}: {}",
            ssr.style_css
        );
        assert!(
            ssr.style_css.contains("overflow:hidden;"),
            "clip_to_bounds CSS missing: {}",
            ssr.style_css
        );
    }

    // Custom shader paused state.
    let mut custom_store = NodeStore::new();
    {
        let mut tx = custom_store.tx();
        let n = ShaderView::custom(ShaderSource::glsl_es300(
            "#version 300 es\nvoid main() {}",
        ))
        .animate(true)
        .paused(true)
        .clip_to_bounds(false)
        .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut ChangeSet::default());
    }
    let custom_ssr = web.render_ssr(&custom_store);
    assert!(custom_ssr.html.contains("data-nv-shader=\"custom\""), "{}", custom_ssr.html);
    assert!(
        custom_ssr.html.contains("data-nv-shader-preset=\"custom\""),
        "{}",
        custom_ssr.html
    );
    assert!(
        custom_ssr.html.contains("data-nv-shader-paused=\"true\""),
        "{}",
        custom_ssr.html
    );
    assert!(
        !custom_ssr.html.contains("data-nv-shader-animate=\"true\""),
        "paused shader must not advertise active animation: {}",
        custom_ssr.html
    );
    assert!(
        !custom_ssr.style_css.contains("background:")
            && !custom_ssr.style_css.contains("linear-gradient(")
            && !custom_ssr.style_css.contains("#0f172a"),
        "custom shader must not emit an opaque CSS background behind transparent canvases: {}",
        custom_ssr.style_css
    );
}

#[test]
fn transparent_custom_shader_emits_no_opaque_background() {
    let mut web = WebBackend::new();
    web.register_table_system(ShaderWebSystem::new());

    // 1. Unclipped custom shader emits no `nv-shader-*` background rule at all.
    let mut unclipped = NodeStore::new();
    {
        let mut tx = unclipped.tx();
        let n = ShaderView::custom(ShaderSource::glsl_es300(
            "#version 300 es\nprecision highp float;\nout vec4 fragColor;\nvoid main() { fragColor = vec4(0.0); }",
        ))
        .clip_to_bounds(false)
        .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut ChangeSet::default());
    }
    let unclipped_ssr = web.render_ssr(&unclipped);
    assert!(!unclipped_ssr.style_css.contains("background:"), "{}", unclipped_ssr.style_css);
    assert!(!unclipped_ssr.style_css.contains("nv-shader-"), "{}", unclipped_ssr.style_css);

    // 2. Clipped custom shader still emits `overflow:hidden;` without any opaque CSS background.
    let mut clipped = NodeStore::new();
    {
        let mut tx = clipped.tx();
        let n = ShaderView::custom(ShaderSource::glsl_es300(
            "#version 300 es\nprecision highp float;\nout vec4 fragColor;\nvoid main() { fragColor = vec4(0.5, 0.25, 0.125, 0.5); }",
        ))
        .clip_to_bounds(true)
        .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut ChangeSet::default());
    }
    let clipped_ssr = web.render_ssr(&clipped);
    assert!(clipped_ssr.style_css.contains("overflow:hidden;"), "{}", clipped_ssr.style_css);
    assert!(!clipped_ssr.style_css.contains("background:"), "{}", clipped_ssr.style_css);
    assert!(!clipped_ssr.style_css.contains("#0f172a"), "{}", clipped_ssr.style_css);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn live_commit_syncs_attrs_watches_layout_and_cleans_up() {
    use nativeview_backend_web::table_system::WebStoreRenderer;
    use nativeview_engine::StoreBackend;
    use nativeview_shader::Shader;
    use nativeview_store::Length;
    use nativeview_tables::tables::Layout;

    let sys = ShaderWebSystem::new();
    assert!(sys.watched_slots().contains(Layout::slot()));

    let mut renderer = WebStoreRenderer::new().with_table_system(sys);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = ShaderView::preset(ShaderPreset::ChromaticGlass)
            .uniform_float("uDispersion", 0.35)
            .animate(true)
            .create(&mut tx);
        tx.edit::<Layout>(n)
            .width(Length::points(160.0))
            .height(Length::points(90.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    // Unmounted/SSR default (`track_connected_sync == false`) never leaks sync requests.
    renderer.commit(&store, &changes).expect("initial commit");
    assert!(renderer.drain_connected_sync_requests().is_empty());

    let attrs = renderer.plugin_attrs(node);
    assert!(attrs.iter().any(|(k, v)| k == "data-nv-shader" && v == "preset"));
    assert!(attrs
        .iter()
        .any(|(k, v)| k == "data-nv-shader-preset" && v == "chromatic-glass"));
    assert!(attrs
        .iter()
        .any(|(k, v)| k == "data-nv-shader-animate" && v == "true"));
    assert!(attrs
        .iter()
        .any(|(k, v)| k == "data-nv-shader-uniforms" && v == "1"));

    // Mounted mode: shader time update queues exactly one connected sync.
    renderer.set_track_connected_sync(true);
    {
        let mut tx = store.tx();
        tx.edit::<Shader>(node).time_s(1.25);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).expect("shader update commit");
    assert_eq!(
        renderer.drain_connected_sync_requests(),
        vec![(Shader::slot(), node)]
    );

    // Layout-only resize still schedules connected sync for canvas backing resize.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(node).width(Length::points(320.0));
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).expect("layout resize commit");
    assert_eq!(
        renderer.drain_connected_sync_requests(),
        vec![(Shader::slot(), node)]
    );

    // Detach Shader cleans attributes cleanly.
    {
        let mut tx = store.tx();
        tx.detach::<Shader>(node);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).expect("detach commit");
    assert!(renderer.plugin_attrs(node).is_empty());

    // Full WebBackend registration + commit + trim_memory + reset path.
    let mut backend = WebBackend::new();
    backend.register_table_system(ShaderWebSystem::new());
    backend.commit(&store, &changes).expect("backend commit");
    backend.trim_memory(MemoryPressureLevel::Moderate);
    backend.trim_memory(MemoryPressureLevel::Critical);
    backend.reset();
}

#[test]
fn hidpi_css_lock_prevents_auto_axis_growth_loop_and_declares_inline_css_cap() {
    use nativeview_backend_web::table_system::css_lock;

    let sys = ShaderWebSystem::new();
    assert!(sys.capabilities().contains(WebTableCaps::INLINE_CSS));

    let sid = 999u64;
    let node = NodeId::new(42, 0);
    // Raising backing store at 2x DPR on an auto-sized 300x150 canvas expands CSS box to 600x300
    // -> auto_axis_needs_css_lock triggers and locks CSS to 300x150px.
    let (bw, bh) = css_lock::compute_backing_size(300.0, 150.0, 2.0, MAX_BACKING_DIM);
    assert_eq!((bw, bh), (600, 300));
    assert!(css_lock::auto_axis_needs_css_lock(300.0, 600.0, bw));
    assert!(!css_lock::auto_axis_needs_css_lock(300.0, 300.0, bw));

    SHADER_LOCKS.with(|locks| {
        assert!(locks.record(sid, node, "width", Some("300px")));
        assert!(locks.record(sid, node, "height", Some("150px")));
        assert!(!locks.record(sid, node, "width", Some("300px")), "an unchanged value is no change");
        assert!(locks.has(sid, node, "height"));
        let mut css = String::new();
        locks.write_css(sid, node, &mut css);
        assert_eq!(css, "width:300px;height:150px;");

        // Releasing both axes or forgetting the entire system clears lock entries cleanly.
        locks.forget(sid, node);
        css.clear();
        locks.write_css(sid, node, &mut css);
        assert!(css.is_empty());

        locks.record(sid, node, "width", Some("128px"));
        assert!(locks.record(sid, node, "width", None));
        assert!(!locks.has(sid, node, "width"));
        locks.record(sid, node, "width", Some("128px"));
        locks.forget_system(sid);
        css.clear();
        locks.write_css(sid, node, &mut css);
        assert!(css.is_empty());
    });

    // Hidden 0x0 resize-observer callback skips spurious 300x150 reallocation.
    assert!(css_lock::should_skip_hidden_resize(false, 0.0, 0.0));
    assert!(!css_lock::should_skip_hidden_resize(true, 0.0, 0.0));
    assert_eq!(css_lock::resolve_logical_size(0.0, 0.0, Some(120.0), None), (120.0, 150.0));
}

#[test]
fn absolute_inset_shader_canvas_emits_base_layer_stretch_size() {
    use nativeview_store::Length;
    use nativeview_tables::tables::{Layout, Position};

    let mut web = WebBackend::new();
    web.register_table_system(ShaderWebSystem::new());

    let mut store = NodeStore::new();
    let (canvas_node, div_node) = {
        let mut tx = store.tx();
        let n = ShaderView::custom(ShaderSource::glsl_es300(
            "#version 300 es\nprecision highp float;\nout vec4 fragColor;\nvoid main() { fragColor = vec4(0.0); }",
        ))
        .clip_to_bounds(false)
        .create(&mut tx);
        tx.edit::<Layout>(n)
            .position(Position::Absolute)
            .inset_top(Length::points(0.0))
            .inset_right(Length::points(0.0))
            .inset_bottom(Length::points(0.0))
            .inset_left(Length::points(0.0));
        let d = tx.create();
        tx.edit::<Layout>(d)
            .position(Position::Absolute)
            .inset_top(Length::points(0.0))
            .inset_right(Length::points(0.0))
            .inset_bottom(Length::points(0.0))
            .inset_left(Length::points(0.0));
        tx.set_children(NodeId::ROOT, &[n, d]);
        tx.commit_into(&mut ChangeSet::default());
        (n, d)
    };
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains("@layer nv-base{") && ssr.style_css.contains("width:100%;height:100%;"),
        "absolute inset:0 shader <canvas> must stretch via @layer nv-base: {}",
        ssr.style_css
    );
    assert!(!ssr.style_css.contains("background:"), "custom shader must stay transparent: {}", ssr.style_css);

    // Live & SSR stylesheet resolution: `<canvas>` must NOT emit `width:auto`/`height:auto` in
    // `@layer nv-s` or inline fallback (which would override `@layer nv-base`'s `100%`), while
    // non-replaced `<div>` keeps `width:auto;height:auto;`.
    let mut systems = nativeview_backend_web::table_system::WebTableRegistry::default();
    systems.register(ShaderWebSystem::new());
    let mut ssr_sheet = nativeview_backend_web::stylesheet::StyleSheetCache::new();
    let canvas_ssr = ssr_sheet.resolve_node(&store, canvas_node, &systems);
    let (ssr_canvas_css, _) = ssr_sheet.serialize_css();
    assert!(
        !ssr_canvas_css.contains("width:auto") && !ssr_canvas_css.contains("height:auto"),
        "SSR <canvas> @layer nv-s must not emit width/height:auto ({}): {ssr_canvas_css}",
        canvas_ssr.classes
    );
    let mut live_sheet = nativeview_backend_web::stylesheet::StyleSheetCache::live();
    let canvas_live = live_sheet.resolve_node(&store, canvas_node, &systems);
    let div_live = live_sheet.resolve_node(&store, div_node, &systems);
    assert!(
        !canvas_live.inline_fallback.contains("width:auto")
            && !canvas_live.inline_fallback.contains("height:auto"),
        "live <canvas> inline fallback must not override @layer nv-base: {}",
        canvas_live.inline_fallback
    );
    assert!(
        div_live.inline_fallback.contains("width:auto;height:auto;"),
        "non-replaced <div> must keep auto sizing under opposing insets: {}",
        div_live.inline_fallback
    );
}

#[test]
fn param_microtask_wake_coalescing_raf_zero_hz_idle_and_canvas2d_fallback() {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use nativeview_abi::NvParamOverride;
    use nativeview_engine::ParamOverrideStore;
    use nativeview_shader::{ShaderFlags, U_COLOR_A, U_SPEED, UniformNameHash};
    use nativeview_store::{FlatResource, ValidatedWords};

    use crate::params::{
        NodeParamState, ParamWakeGate, commit_sampled_params, render_canvas2d_pixels,
        return_param_scratch, sample_node_params, should_keep_raf_armed, should_repaint_on_raf,
        should_skip_param_pass, take_param_scratch,
    };

    struct MockMountedNode {
        flags: ShaderFlags,
        connected: bool,
        param_state: NodeParamState,
        paint_count: usize,
        last_overrides: Vec<NvParamOverride>,
    }

    struct MockParamDriver {
        store: Arc<ParamOverrideStore>,
        wake: ParamWakeGate,
        microtask_schedules: Arc<AtomicUsize>,
        nodes: HashMap<NodeId, MockMountedNode>,
        param_scratch: Vec<NvParamOverride>,
        raf_armed: bool,
    }

    impl MockParamDriver {
        fn new(store: Arc<ParamOverrideStore>) -> Self {
            Self {
                store,
                wake: ParamWakeGate::default(),
                microtask_schedules: Arc::new(AtomicUsize::new(0)),
                nodes: HashMap::new(),
                param_scratch: Vec::new(),
                raf_armed: false,
            }
        }

        fn ensure_subscription(&mut self) {
            let schedules = Arc::clone(&self.microtask_schedules);
            self.wake.ensure_subscribed(&self.store, move || {
                schedules.fetch_add(1, Ordering::AcqRel);
            });
        }

        fn sync_raf(&mut self) {
            self.raf_armed = should_keep_raf_armed(
                self.nodes.values().any(|n| n.flags.is_running()),
                self.nodes.values().any(|n| n.param_state.param_animating),
            );
        }

        fn mount(&mut self, node: NodeId, flags: ShaderFlags) {
            self.ensure_subscription();
            let mut param_state = NodeParamState::default();
            let _ = sample_node_params(&self.store, node, &mut param_state, &mut self.param_scratch);
            self.nodes.insert(node, MockMountedNode {
                flags, connected: true, param_state, paint_count: 1,
                last_overrides: self.param_scratch.clone(),
            });
            self.sync_raf();
        }

        fn run_param_microtask(&mut self) {
            self.wake.clear_scheduled();
            let any_tracked = self.nodes.values()
                .any(|n| n.param_state.last_param_hash != 0 || n.param_state.param_animating);
            if should_skip_param_pass(&self.store, any_tracked) {
                return;
            }
            for (&nid, entry) in &mut self.nodes {
                if !entry.connected {
                    continue;
                }
                let outcome = sample_node_params(&self.store, nid, &mut entry.param_state, &mut self.param_scratch);
                if outcome.changed {
                    entry.paint_count += 1;
                    entry.last_overrides.clear();
                    entry.last_overrides.extend_from_slice(&self.param_scratch);
                }
            }
            self.sync_raf();
        }

        fn run_raf_tick(&mut self) -> bool {
            let keys: Vec<NodeId> = self
                .nodes
                .iter()
                .filter(|(_, e)| e.connected && (e.flags.is_running() || e.param_state.param_animating))
                .map(|(&k, _)| k)
                .collect();
            let mut scratch = take_param_scratch();
            for nid in keys {
                let animating = self.store.sample_into(nid, &mut scratch);
                if let Some(entry) = self.nodes.get_mut(&nid) {
                    let outcome = commit_sampled_params(&scratch, animating, &mut entry.param_state);
                    if should_repaint_on_raf(entry.flags.is_running(), outcome.changed) {
                        entry.paint_count += 1;
                        entry.last_overrides.clear();
                        entry.last_overrides.extend_from_slice(&scratch);
                    }
                }
            }
            return_param_scratch(scratch);
            self.sync_raf();
            self.raf_armed
        }
    }

    impl Drop for MockParamDriver {
        fn drop(&mut self) {
            self.wake.unsubscribe(&self.store);
        }
    }

    // 1. Deadlock-free microtask wake coalescing (no synchronous sample_into during notify_changed).
    let store = Arc::new(ParamOverrideStore::new());
    let sample_calls = Arc::new(AtomicUsize::new(0));
    let in_notify = Arc::new(AtomicBool::new(false));
    let shared = Arc::new(Mutex::new((Some(1.5f32), false)));
    let n = NodeId::new(10, 1);

    let sample_calls_cb = Arc::clone(&sample_calls);
    let in_notify_cb = Arc::clone(&in_notify);
    let shared_cb = Arc::clone(&shared);
    store.register_sampler(
        1,
        Arc::new(move |node, out| {
            assert!(
                !in_notify_cb.load(Ordering::Acquire),
                "wake callback must never call sample_into synchronously"
            );
            sample_calls_cb.fetch_add(1, Ordering::AcqRel);
            let (val, anim) = *shared_cb.lock().unwrap();
            if node == n
                && let Some(v) = val
            {
                out.push(NvParamOverride::f32(n, U_SPEED.0, v));
            }
            anim
        }),
    );

    let mut driver = MockParamDriver::new(Arc::clone(&store));
    driver.ensure_subscription();
    driver.ensure_subscription(); // idempotent
    driver.mount(n, ShaderFlags::default());
    assert_eq!(driver.nodes[&n].last_overrides.len(), 1, "Frame 0 must reflect initial override");
    assert!(!driver.raf_armed, "non-animating override must stay 0 Hz idle");

    in_notify.store(true, Ordering::Release);
    for _ in 0..10 {
        store.notify_changed();
    }
    in_notify.store(false, Ordering::Release);
    assert!(driver.wake.is_scheduled());
    assert_eq!(driver.microtask_schedules.load(Ordering::Acquire), 1);
    assert_eq!(sample_calls.load(Ordering::Acquire), 1);

    // Unchanged value on microtask -> clears flag without redundant paint.
    driver.run_param_microtask();
    assert!(!driver.wake.is_scheduled());
    assert_eq!(driver.nodes[&n].paint_count, 1);

    // 2. Start animating -> microtask repaints + arms rAF; unchanged rAF tick skips repaint (P0 #2);
    //    stepped change repaints once; final resting frame paints once and disarms rAF to 0 Hz idle!
    *shared.lock().unwrap() = (Some(2.25), true);
    store.notify_changed();
    assert_eq!(driver.microtask_schedules.load(Ordering::Acquire), 2);
    driver.run_param_microtask();
    assert!(driver.raf_armed);
    assert_eq!(driver.nodes[&n].paint_count, 2);

    // Reduced-motion 1 Hz stepped clock / clamped plateau: animating=true, identical value -> 0 repaints!
    assert!(driver.run_raf_tick(), "rAF stays armed while param_animating is true");
    assert_eq!(driver.nodes[&n].paint_count, 2, "unchanged animating param must record 0 repaints");

    // Stepped value advances -> exactly 1 repaint!
    *shared.lock().unwrap() = (Some(2.75), true);
    assert!(driver.run_raf_tick());
    assert_eq!(driver.nodes[&n].paint_count, 3, "changed animating param must record 1 repaint");

    // iTime-animated node STILL repaints every rAF tick even when param overrides are unchanged.
    let n_time = NodeId::new(11, 1);
    driver.mount(n_time, ShaderFlags::default().with_animate(true));
    assert_eq!(driver.nodes[&n_time].paint_count, 1);
    assert!(driver.run_raf_tick());
    assert_eq!(driver.nodes[&n].paint_count, 3, "static node with unchanged param still skips");
    assert_eq!(driver.nodes[&n_time].paint_count, 2, "iTime-running shader always repaints");
    driver.nodes.remove(&n_time);

    // Final resting frame changes value + transitions param_animating=false -> paints once & disarms!
    *shared.lock().unwrap() = (Some(3.0), false);
    assert!(!driver.run_raf_tick(), "settled param must disarm rAF back to 0 Hz idle");
    assert!(!driver.raf_armed);
    assert_eq!(driver.nodes[&n].paint_count, 4);

    // Unregistering last sampler restores authored state (`last_param_hash == 0`), then fast-paths.
    store.unregister_sampler(1);
    store.notify_changed();
    driver.run_param_microtask();
    assert_eq!(driver.nodes[&n].param_state.last_param_hash, 0);
    assert!(driver.nodes[&n].last_overrides.is_empty());
    assert_eq!(driver.nodes[&n].paint_count, 5);
    assert!(!driver.raf_armed);
    driver.run_param_microtask();
    assert_eq!(driver.nodes[&n].paint_count, 5);

    // 3. Canvas2D CPU fallback honors live overrides, falls back on kind mismatch, and clears cleanly.
    let uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(0, 0, 255))
        .with_float("uSpeed", 1.0);
    let mut words = Vec::new();
    assert!(uniforms.write_words(&mut words));
    let uview = ShaderUniforms::view(ValidatedWords::<ShaderUniforms>::try_new(&words).unwrap());

    let mut scratch = Vec::new();
    let base = render_canvas2d_pixels(ShaderPreset::MeshGradient, 8, 8, 0.0, Some(uview), &[], &mut scratch)
        .expect("base pixels")
        .to_vec();

    let mut ovs = [
        NvParamOverride::color_rgba(n, U_COLOR_A.0, [1.0, 0.0, 0.0, 1.0]),
        NvParamOverride::f32(n, UniformNameHash::of("uSpeed").0, 3.0),
    ];
    ovs.sort_by_key(|o| o.key);
    let overridden = render_canvas2d_pixels(ShaderPreset::MeshGradient, 8, 8, 0.0, Some(uview), &ovs, &mut scratch)
        .expect("override pixels")
        .to_vec();
    assert_ne!(overridden, base);
    assert!(overridden[0] > 180 && overridden[2] < 80);

    let mismatch = [NvParamOverride::i32(n, U_COLOR_A.0, -5)];
    let fallback = render_canvas2d_pixels(ShaderPreset::MeshGradient, 8, 8, 0.0, Some(uview), &mismatch, &mut scratch)
        .expect("fallback pixels");
    assert_eq!(fallback, base.as_slice());

    let restored = render_canvas2d_pixels(ShaderPreset::MeshGradient, 8, 8, 0.0, Some(uview), &[], &mut scratch)
        .expect("restored pixels");
    assert_eq!(restored, base.as_slice());
}

#[test]
fn sampling_outside_refcell_runtime_survives_reentrant_sampler_without_borrow_panic() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use nativeview_abi::NvParamOverride;
    use nativeview_engine::ParamOverrideStore;
    use nativeview_shader::U_SPEED;

    use crate::params::{
        NodeParamState, commit_sampled_params, return_param_scratch, take_param_scratch,
    };

    // Mirrors `RUNTIME` + `PARAM_SCRATCH`: sampling strictly outside `RefCell::borrow_mut()`
    // guarantees a sampler that re-entrantly touches runtime + scratch cannot panic or corrupt.
    let store = Arc::new(ParamOverrideStore::new());
    let n_outer = NodeId::new(20, 1);
    let n_inner = NodeId::new(21, 1);
    let rt = Rc::new(RefCell::new((NodeParamState::default(), NodeParamState::default(), 0usize)));
    let rt_cb = Rc::clone(&rt);

    // SAFETY-free single-threaded host test: wrap re-entrant probe via thread-local cell.
    thread_local! {
        static REENTRANT_HOOK: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }
    REENTRANT_HOOK.with(|h| {
        *h.borrow_mut() = Some(Box::new(move || {
            let mut inner_scratch = take_param_scratch();
            inner_scratch.push(NvParamOverride::f32(n_inner, U_SPEED.0, 9.0));
            let mut guard = rt_cb.borrow_mut();
            let outcome = commit_sampled_params(&inner_scratch, false, &mut guard.1);
            assert!(outcome.changed);
            guard.2 += 1;
            return_param_scratch(inner_scratch);
        }));
    });
    store.register_sampler(
        1,
        Arc::new(move |node, out| {
            if node == n_outer {
                REENTRANT_HOOK.with(|h| {
                    if let Some(f) = h.borrow().as_ref() {
                        f();
                    }
                });
                out.push(NvParamOverride::f32(n_outer, U_SPEED.0, 4.25));
            }
            false
        }),
    );

    let mut scratch = take_param_scratch();
    let animating = store.sample_into(n_outer, &mut scratch);
    let outcome = commit_sampled_params(&scratch, animating, &mut rt.borrow_mut().0);
    assert!(outcome.changed);
    assert_eq!(scratch, vec![NvParamOverride::f32(n_outer, U_SPEED.0, 4.25)]);
    assert_eq!(rt.borrow().2, 1, "re-entrant consumer must run cleanly during sample_into");
    return_param_scratch(scratch);
    REENTRANT_HOOK.with(|h| *h.borrow_mut() = None);
}
