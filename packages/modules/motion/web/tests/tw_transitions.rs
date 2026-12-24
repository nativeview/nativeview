//! End-to-end Web SSR integration tests for `tw!` transitions and `starting:*` entry poses.

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_motion_web::MotionWebSystem;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::{cn, tw, StyleEnv, ThemeValues};

#[test]
fn tw_transition_and_starting_emits_web_ssr_css() {
    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        let style = cn((
            tw!("transition-colors duration-200 delay-50 ease-out"),
            tw!("starting:opacity-0 starting:scale-95 starting:translate-y-4"),
        ))
        .resolve(&theme, &env);
        style.apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }

    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css.contains("background-color 200ms ease-out 50ms")
            && ssr.style_css.contains("opacity 200ms ease-out 50ms")
            && ssr.style_css.contains("transform 200ms ease-out 50ms"),
        "tw! transition + starting:* must emit Web CSS transitions: {}",
        ssr.style_css
    );
}

#[test]
fn conditional_motion_style_rules_emit_web_patch_css_and_keyframes() {
    let mut web = WebBackend::new();
    web.register_table_system(MotionWebSystem::new());
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let hover_tr = tx.create();
        let md_dur = tx.create();
        let rm_anim = tx.create();
        let hover_anim = tx.create();
        tx.set_children(NodeId::ROOT, &[hover_tr, md_dur, rm_anim, hover_anim]);

        // No base `Motion` row: conditional hover transition only.
        tw!("bg-[#0f172a] hover:bg-[#3b82f6] hover:transition-colors hover:duration-200")
            .resolve(&theme, &env)
            .apply_to_tx(&mut tx, hover_tr);
        // Base transition + responsive duration override.
        tw!("transition-colors duration-150 md:duration-300")
            .resolve(&theme, &env)
            .apply_to_tx(&mut tx, md_dur);
        // Base animation + reduced-motion cancel via `StyleRules`.
        tw!("animate-pulse motion-reduce:animate-none")
            .resolve(&theme, &env)
            .apply_to_tx(&mut tx, rm_anim);
        // No base `Motion` row: conditional `hover:animate-pulse` must emit `@keyframes` too.
        tw!("hover:animate-pulse")
            .resolve(&theme, &env)
            .apply_to_tx(&mut tx, hover_anim);

        tx.commit_into(&mut changes);
    }

    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;

    assert!(
        css.contains(":where(:hover){") && css.contains("transition:background-color 200ms ease-out"),
        "hover:transition-colors hover:duration-200 must emit transition decl in :hover rule: {css}"
    );
    assert!(
        css.contains("@media (768px <= width)")
            && css.contains("transition:background-color 300ms ease-out"),
        "md:duration-300 must inherit base transition-colors and emit 300ms in @media: {css}"
    );
    assert!(
        css.contains("@media (prefers-reduced-motion:reduce)") && css.contains("animation:none;"),
        "motion-reduce:animate-none must emit animation:none; in reduced-motion media rule: {css}"
    );
    assert!(
        css.contains("@keyframes nv-kf-") && css.contains(":where(:hover){animation:nv-kf-"),
        "hover:animate-pulse must emit both @keyframes and :hover animation decl: {css}"
    );
}

#[test]
fn css_theme_pack_at_property_registers_into_store_and_emits_in_web_ssr() {
    use nativeview_style::css_theme;

    let pack = css_theme! {
        r#"
        @property --brand-glow {
            syntax: "<color>";
            inherits: true;
            initial-value: #3b82f6;
        }
        :root { --primary: #2563eb; }
        "#
    };

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.set_root_token_palette(pack.light_theme().colors);
        assert!(pack.register_properties(&mut tx));
        tx.commit_into(&mut changes);
    }
    assert!(changes.tokens_changed);

    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    assert!(
        ssr.style_css
            .contains("@property --brand-glow{syntax:\"<color>\";inherits:true;initial-value:#3b82f6}"),
        "CssThemePack @property must emit into SSR stylesheet: {}",
        ssr.style_css
    );
}

#[test]
fn conditional_motion_honors_compact_naming_authored_transform_and_reduced_motion() {
    use nativeview_backend_web::css::CssClassNaming;

    let mut web = WebBackend::new();
    web.set_css_class_naming(CssClassNaming::Compact);
    web.register_table_system(MotionWebSystem::new());
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let spinner = tx.create();
        let hover_tr = tx.create();
        tx.set_children(NodeId::ROOT, &[spinner, hover_tr]);

        // Authored scale(1.5) + conditional hover:animate-spin under Compact naming.
        tw!("scale-150 hover:animate-spin")
            .resolve(&theme, &env)
            .apply_to_tx(&mut tx, spinner);
        // Conditional hover transition must also emit automatic reduced-motion override.
        tw!("hover:transition-colors hover:duration-200")
            .resolve(&theme, &env)
            .apply_to_tx(&mut tx, hover_tr);
        tx.commit_into(&mut changes);
    }

    web.commit(&store, &changes).expect("commit");
    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;

    // 1. Compact naming must emit compact keyframes (no `nv-kf-` prefix) and match animation decl.
    assert!(
        !css.contains("@keyframes nv-kf-"),
        "Compact naming must not hardcode Readable nv-kf- prefix: {css}"
    );
    let kf_start = css.find("@keyframes ").expect("compact @keyframes rule") + "@keyframes ".len();
    let kf_name = &css[kf_start..kf_start + css[kf_start..].find('{').unwrap()];
    assert!(
        css.contains(&format!("animation:{kf_name} ")),
        "animation decl must reference compact keyframe name {kf_name}: {css}"
    );

    // 2. Authored `scale(1.5,1.5)` must be preserved inside conditional `hover:animate-spin` keyframes.
    assert!(
        css.contains("scale(1.5,1.5)"),
        "conditional hover:animate-spin must preserve authored Transform scale(1.5,1.5): {css}"
    );

    // 3. Automatic `prefers-reduced-motion:reduce` parity for conditional hover transition & animation.
    assert!(
        css.contains("(prefers-reduced-motion:reduce)")
            && css.contains("transition-duration:0ms!important;transition-delay:0ms!important;"),
        "conditional hover:transition-colors must emit reduced-motion instant override: {css}"
    );
    assert!(
        css.contains("animation:none!important;"),
        "conditional hover:animate-spin must emit reduced-motion animation:none!important override: {css}"
    );
}
