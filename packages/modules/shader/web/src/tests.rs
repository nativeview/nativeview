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
    {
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
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut ChangeSet::default());
    }
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains("@layer nv-base{") && ssr.style_css.contains("width:100%;height:100%;"),
        "absolute inset:0 shader <canvas> must stretch via @layer nv-base instead of HTML 300x150 default: {}",
        ssr.style_css
    );
    assert!(
        !ssr.style_css.contains("background:"),
        "custom shader must remain transparent: {}",
        ssr.style_css
    );
}
