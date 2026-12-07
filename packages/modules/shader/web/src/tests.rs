use nativeview_abi::ColorRgba;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_shader::{Shader, ShaderPreset, ShaderSource, ShaderView};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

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
        custom_ssr.style_css.contains("linear-gradient("),
        "custom shader SSR fallback gradient missing: {}",
        custom_ssr.style_css
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn live_commit_syncs_attrs_watches_layout_and_cleans_up() {
    use nativeview_backend_web::table_system::WebStoreRenderer;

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

    // Full WebBackend registration + commit + reset smoke path.
    let mut backend = WebBackend::new();
    backend.register_table_system(ShaderWebSystem::new());
    backend.commit(&store, &changes).expect("backend commit");
    backend.reset();
}
