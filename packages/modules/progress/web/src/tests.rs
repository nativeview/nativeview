use super::*;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::{StyleSheetCache, WebBackend};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length};
use nativeview_tables::tables::{Accessibility, Display, Layout, TextContent, Visual};

#[test]
fn progress_web_syncs_determinate_timer_indeterminate_and_visual_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let det = tx.create();
    let indet = tx.create();
    let timer = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();
    let with_visual = tx.create();
    let visual_child = tx.create();

    tx.edit::<Progress>(det).value(40.0).total(100.0);
    tx.edit::<Accessibility>(det).label("Upload progress");
    tx.edit::<Progress>(indet)
        .value(50.0)
        .total(100.0)
        .indeterminate(true);
    tx.edit::<Progress>(timer)
        .timer_start_s(1000)
        .timer_end_s(1200);
    tx.edit::<Progress>(with_hidden).value(0.5);
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);
    tx.edit::<Progress>(with_visual).value(0.5);
    tx.edit::<TextContent>(visual_child).text("50%");
    tx.set_children(with_visual, &[visual_child]);

    tx.set_children(
        NodeId::ROOT,
        &[det, indet, timer, with_hidden, with_visual],
    );
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(ProgressWebSystem::with_fixed_now(1050));
    let html = web.render_html(&store);
    assert_eq!(
        html.matches("<progress").count(),
        4,
        "standalone + hidden-child emit <progress>, visual-child defers to <div>: {html}"
    );
    assert!(html.contains("max=\"100\" value=\"40\""), "{html}");
    assert!(html.contains("aria-label=\"Upload progress\""), "{html}");
    assert!(html.contains("data-nv-progress-indeterminate=\"1\""), "{html}");
    assert!(html.contains("max=\"1\" value=\"0.25\""), "timer interval at 25%: {html}");
    assert!(html.contains(">50%<"), "visual child must be preserved: {html}");

    // Live commit: switching determinate -> indeterminate removes `value` attribute.
    web.commit(&store, &changes).expect("commit");
    assert!(web
        .renderer()
        .plugin_attrs(det)
        .iter()
        .any(|(k, v)| k == "value" && v == "40"));

    let mut tx2 = store.tx();
    tx2.edit::<Progress>(det).indeterminate(true);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("commit indeterminate");
    let attrs = web.renderer().plugin_attrs(det);
    assert!(!attrs.iter().any(|(k, _)| k == "value"), "indeterminate must remove value attr");
    assert!(attrs
        .iter()
        .any(|(k, v)| k == "data-nv-progress-indeterminate" && v == "1"));
}

#[test]
fn progress_web_guards_degenerate_totals_normalizes_neg_zero_and_handles_counts_down() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let zero_total = tx.create();
    let neg_total = tx.create();
    let nan_total = tx.create();
    let neg_zero = tx.create();
    let cd_det = tx.create();
    let cd_timer = tx.create();

    tx.edit::<Progress>(zero_total).value(50.0).total(0.0);
    tx.edit::<Progress>(neg_total).value(50.0).total(-10.0);
    tx.edit::<Progress>(nan_total).value(50.0).total(f32::NAN);
    tx.edit::<Progress>(neg_zero).value(-0.0).total(100.0);
    tx.edit::<Progress>(cd_det)
        .value(25.0)
        .total(100.0)
        .counts_down(true);
    tx.edit::<Progress>(cd_timer)
        .timer_start_s(1000)
        .timer_end_s(1200)
        .counts_down(true);
    tx.set_children(
        NodeId::ROOT,
        &[zero_total, neg_total, nan_total, neg_zero, cd_det, cd_timer],
    );
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(ProgressWebSystem::with_fixed_now(1050));
    let html = web.render_html(&store);
    assert!(!html.contains("value=\"-0\""), "must never emit -0: {html}");
    assert!(html.contains("max=\"100\" value=\"75\""), "counts_down determinate: {html}");
    assert!(html.contains("max=\"1\" value=\"0.75\""), "counts_down timer at 25% elapsed: {html}");

    web.commit(&store, &changes).expect("commit");
    for degenerate in [zero_total, neg_total, nan_total] {
        let attrs = web.renderer().plugin_attrs(degenerate);
        assert!(attrs.iter().any(|(k, v)| k == "max" && v == "1"), "{attrs:?}");
        assert!(attrs.iter().any(|(k, v)| k == "value" && v == "0"), "{attrs:?}");
    }
    let nz_attrs = web.renderer().plugin_attrs(neg_zero);
    assert!(nz_attrs.iter().any(|(k, v)| k == "value" && v == "0"), "{nz_attrs:?}");
}

#[test]
fn progress_web_tint_and_base_styles_live_in_nv_base_override_cleanly_and_diff_polarities() {
    use nativeview_backend_web::ssr_variants::ssr_style_overrides;

    let make = |tint: Option<Rgba>| {
        let mut s = NodeStore::new();
        let mut tx = s.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Progress>(n).value(50.0).total(100.0).tint(tint);
        tx.commit_into(&mut ChangeSet::default());
        s
    };
    let dark = make(Some(Rgba::rgb(56, 189, 248)));
    let light = make(Some(Rgba::rgb(2, 132, 199)));

    let mut web = WebBackend::new();
    web.register_table_system(ProgressWebSystem::with_fixed_now(1050));
    let ssr = web.render_ssr(&dark);
    assert!(
        !ssr.html.contains("style=\""),
        "tint must live in CSS class, not inline style: {}",
        ssr.html
    );
    assert!(
        ssr.style_css.contains("@layer nv-base{"),
        "base styles must live in @layer nv-base: {}",
        ssr.style_css
    );
    assert!(ssr.style_css.contains("--nv-progress-tint:#38bdf8;"), "{}", ssr.style_css);
    assert!(
        ssr.style_css.contains("accent-color:var(--nv-progress-tint);"),
        "{}",
        ssr.style_css
    );
    assert!(ssr.style_css.contains(".nv-progress{"), "{}", ssr.style_css);

    let mut reg = WebTableRegistry::new();
    reg.register(ProgressWebSystem::with_fixed_now(1050));
    let overrides = ssr_style_overrides(&dark, &light, &reg).expect("same tree");
    assert_eq!(overrides.len(), 1, "{overrides:?}");
    let expected_prefix = match CssClassNaming::default() {
        CssClassNaming::Readable => ".nv-p-",
        CssClassNaming::Compact => "._p",
    };
    assert!(overrides[0].selector.starts_with(expected_prefix), "{overrides:?}");
    assert_eq!(overrides[0].declarations, "--nv-progress-tint:#0284c7;");

    // User TypedStyle in @layer nv-s overrides @layer nv-base defaults cleanly.
    let mut styled_store = NodeStore::new();
    let mut stx = styled_store.tx();
    let bar = stx.create();
    stx.edit::<Progress>(bar).value(0.6);
    stx.edit::<Layout>(bar)
        .width(Length::points(280.0))
        .height(Length::points(16.0));
    stx.edit::<Visual>(bar).border_radius(10.0);
    stx.set_children(NodeId::ROOT, &[bar]);
    stx.commit_into(&mut ChangeSet::default());

    let styled_ssr = web.render_ssr(&styled_store);
    let base_pos = styled_ssr.style_css.find("@layer nv-base{").expect("nv-base");
    let struct_pos = styled_ssr.style_css.find("@layer nv-s{").expect("nv-s");
    assert!(base_pos < struct_pos, "{}", styled_ssr.style_css);
    let user_slice = &styled_ssr.style_css[struct_pos..];
    assert!(user_slice.contains("width:280px;height:16px;"), "{user_slice}");
    assert!(user_slice.contains("border-radius:10px;"), "{user_slice}");

    // Compact SSR + hydration seed must NOT flip Compact naming to Readable via `nv-progress`.
    let mut bare_store = NodeStore::new();
    let mut btx = bare_store.tx();
    let bare = btx.create();
    btx.edit::<Progress>(bare).value(0.3);
    btx.set_children(NodeId::ROOT, &[bare]);
    btx.commit_into(&mut ChangeSet::default());

    let mut compact_web = WebBackend::new();
    compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(compact_web.table_registry_mut());
    let compact_ssr = compact_web.render_ssr(&bare_store);
    assert_eq!(compact_ssr.rule_hashes, vec![PROGRESS_BASE_CLASS.to_owned()]);

    let mut cache = StyleSheetCache::new();
    cache.seed_ssr_hashes(
        compact_ssr
            .rule_hashes
            .iter()
            .map(String::as_str)
            .chain(core::iter::once("_n123456")),
    );
    assert_eq!(
        cache.class_naming(),
        CssClassNaming::Compact,
        "static nv-progress class must never flip Compact hydration to Readable"
    );
}

#[test]
fn progress_web_dynamic_visual_child_retag_strips_and_restores_progress_attrs() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let bar = tx.create();
    tx.edit::<Progress>(bar).value(60.0).total(100.0);
    tx.set_children(NodeId::ROOT, &[bar]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(ProgressWebSystem::with_fixed_now(1050));
    web.commit(&store, &changes).expect("initial commit");

    assert_eq!(web.renderer().realized(bar).unwrap().tag, "progress");
    let initial = web.renderer().plugin_attrs(bar);
    assert!(initial.iter().any(|(k, v)| k == "max" && v == "100"), "{initial:?}");
    assert!(initial.iter().any(|(k, v)| k == "value" && v == "60"), "{initial:?}");

    // Adding a visual child dynamically retags `<progress>` -> `<div>` and MUST strip max/value.
    let mut tx2 = store.tx();
    let child = tx2.create();
    tx2.edit::<TextContent>(child).text("60%");
    tx2.set_children(bar, &[child]);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("add visual child");

    assert_eq!(web.renderer().realized(bar).unwrap().tag, "div");
    let as_div = web.renderer().plugin_attrs(bar);
    assert!(!as_div.iter().any(|(k, _)| k == "max"), "div must not keep max: {as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "value"), "div must not keep value: {as_div:?}");

    // Removing the visual child retags `<div>` -> `<progress>` and restores max/value cleanly.
    let mut tx3 = store.tx();
    tx3.set_children(bar, &[]);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("remove visual child");

    assert_eq!(web.renderer().realized(bar).unwrap().tag, "progress");
    let restored = web.renderer().plugin_attrs(bar);
    assert!(restored.iter().any(|(k, v)| k == "max" && v == "100"), "{restored:?}");
    assert!(restored.iter().any(|(k, v)| k == "value" && v == "60"), "{restored:?}");
}
