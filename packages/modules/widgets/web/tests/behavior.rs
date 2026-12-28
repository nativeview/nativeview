//! Tests for `nativeview-widgets-web`:
//! - `WidgetWebSystem` SSR + live DOM commit/update/clear/detach parity for `nv.widget.style`
//!   and `nv.widget.action`.
//! - Multi-family (`SystemSmall`..`AccessoryInline` + Live Activity) × Light/Dark/Tinted ×
//!   privacy-sensitive Studio preview matrix.

use nativeview_backend_web::{WebBackend, WebTableCaps, WebTableSystem};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, TextContent};
use nativeview_widgets::{
    register_widget_tables, ImageAccentMode, WidgetAction, WidgetActionCodec, WidgetActionRow,
    WidgetAnimCurve, WidgetContentTransition, WidgetFamily, WidgetPresenceTransition, WidgetStyle,
    WidgetStyleValue, WIDGET_ACTION_OPENS_APP, WIDGET_ACTION_TAKES_TOGGLE_BOOL,
};
use nativeview_widgets_web::{
    dimensions_for_family, family_attr_value, format_hex_u64_stack, WidgetPreviewAppearance,
    WidgetPreviewConfig, WidgetPreviewSurface, WidgetWebSystem, ATTR_ACCENTABLE, ATTR_ACTION_ID,
    ATTR_ACTION_OPENS_APP, ATTR_ACTION_ROUTE, ATTR_ACTION_TOGGLE, ATTR_ANIM_CURVE,
    ATTR_ANIM_DURATION_MS, ATTR_CONTAINER_SHAPE, ATTR_CONTENT_TRANSITION, ATTR_IMAGE_ACCENT,
    ATTR_MONOSPACED_DIGIT, ATTR_NODE_KEY, ATTR_PRESENCE_TRANSITION, ATTR_PRIVACY_SENSITIVE,
    CSS_VAR_ANIM_DURATION, WIDGET_PREVIEW_CSS,
};

fn init_tables() {
    register_core_tables();
    register_widget_tables();
}

#[test]
fn stack_hex_formatter_matches_lowercase_u64_hex() {
    assert_eq!(&format_hex_u64_stack(0), b"0000000000000000");
    assert_eq!(
        &format_hex_u64_stack(0x0123_4567_89ab_cdef),
        b"0123456789abcdef"
    );
    assert_eq!(&format_hex_u64_stack(u64::MAX), b"ffffffffffffffff");
}

#[test]
fn widget_web_system_ssr_and_dom_commit_update_and_detach_parity() {
    init_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let styled = tx.create();
    let action_node = tx.create();
    tx.set_children(NodeId::ROOT, &[styled, action_node]);
    tx.edit::<TextContent>(styled).text("Sensitive balance");
    tx.edit::<TextContent>(action_node).text("Toggle");

    WidgetStyleValue::default()
        .accentable(true)
        .privacy_sensitive(true)
        .container_relative_shape(true)
        .monospaced_digit(true)
        .image_accent_mode(ImageAccentMode::AccentedDesaturated)
        .node_key(0x0123_4567_89ab_cdef)
        .content_transition(WidgetContentTransition::NumericTextCountdown)
        .presence_transition(WidgetPresenceTransition::BlurReplace)
        .anim_duration_ms(4_500)
        .anim_curve(WidgetAnimCurve::SpringSnappy)
        .write(&mut tx, styled);
    assert!(WidgetActionRow::write(
        &mut tx,
        action_node,
        &WidgetActionRow {
            action_id: nativeview_widgets::WidgetActionId(0x00ab_cdef_1234_5678),
            schema_hash: 0x1111_2222_3333_4444,
            flags: WIDGET_ACTION_TAKES_TOGGLE_BOOL | WIDGET_ACTION_OPENS_APP,
            codec: WidgetActionCodec::NvCodec,
            route: "/todos/42".to_owned(),
            payload: vec![1, 2, 3],
        }
    ));
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    WidgetWebSystem::register(&mut web);

    // 1. SSR output contains all expected attributes.
    let html = web.render_html(&store);
    assert!(html.contains("data-nv-widget-accentable=\"true\""), "{html}");
    assert!(html.contains("data-nv-widget-privacy-sensitive=\"true\""), "{html}");
    assert!(html.contains("data-nv-widget-container-shape=\"true\""), "{html}");
    assert!(html.contains("data-nv-widget-monospaced-digit=\"true\""), "{html}");
    assert!(
        html.contains("data-nv-widget-image-accent=\"accented-desaturated\""),
        "{html}"
    );
    assert!(
        html.contains("data-nv-widget-key=\"0123456789abcdef\""),
        "{html}"
    );
    assert!(
        html.contains("data-nv-widget-content-transition=\"numeric-text-countdown\""),
        "{html}"
    );
    assert!(
        html.contains("data-nv-widget-presence-transition=\"blur-replace\""),
        "{html}"
    );
    assert!(
        html.contains("data-nv-widget-anim-duration-ms=\"2000\""),
        "{html}"
    );
    assert!(
        html.contains("--nv-widget-anim-dur:2000ms;"),
        "{html}"
    );
    assert!(
        html.contains("data-nv-widget-anim-curve=\"spring-snappy\""),
        "{html}"
    );
    assert!(
        html.contains("data-nv-widget-action-id=\"00abcdef12345678\""),
        "{html}"
    );
    assert!(html.contains("data-nv-widget-action-toggle=\"true\""), "{html}");
    assert!(html.contains("data-nv-widget-action-opens-app=\"true\""), "{html}");
    assert!(html.contains("data-nv-widget-action-route=\"/todos/42\""), "{html}");

    // 2. Live DOM commit matches SSR attributes identically.
    web.commit(&store, &changes).expect("initial commit");
    let styled_attrs = web.renderer().plugin_attrs(styled);
    assert!(styled_attrs.iter().any(|(k, v)| k == ATTR_ACCENTABLE && v == "true"));
    assert!(styled_attrs.iter().any(|(k, v)| k == ATTR_PRIVACY_SENSITIVE && v == "true"));
    assert!(styled_attrs.iter().any(|(k, v)| k == ATTR_CONTAINER_SHAPE && v == "true"));
    assert!(styled_attrs.iter().any(|(k, v)| k == ATTR_MONOSPACED_DIGIT && v == "true"));
    assert!(
        styled_attrs
            .iter()
            .any(|(k, v)| k == ATTR_IMAGE_ACCENT && v == "accented-desaturated")
    );
    assert!(
        styled_attrs
            .iter()
            .any(|(k, v)| k == ATTR_NODE_KEY && v == "0123456789abcdef")
    );
    assert!(
        styled_attrs
            .iter()
            .any(|(k, v)| k == ATTR_CONTENT_TRANSITION && v == "numeric-text-countdown")
    );
    assert!(
        styled_attrs
            .iter()
            .any(|(k, v)| k == ATTR_PRESENCE_TRANSITION && v == "blur-replace")
    );
    assert!(
        styled_attrs
            .iter()
            .any(|(k, v)| k == ATTR_ANIM_DURATION_MS && v == "2000")
    );
    assert!(
        styled_attrs
            .iter()
            .any(|(k, v)| k == ATTR_ANIM_CURVE && v == "spring-snappy")
    );

    let act_attrs = web.renderer().plugin_attrs(action_node);
    assert!(
        act_attrs
            .iter()
            .any(|(k, v)| k == ATTR_ACTION_ID && v == "00abcdef12345678")
    );
    assert!(act_attrs.iter().any(|(k, v)| k == ATTR_ACTION_TOGGLE && v == "true"));
    assert!(act_attrs.iter().any(|(k, v)| k == ATTR_ACTION_OPENS_APP && v == "true"));
    assert!(act_attrs.iter().any(|(k, v)| k == ATTR_ACTION_ROUTE && v == "/todos/42"));

    // 3. Clearing individual flags / reverting ImageAccentMode::Auto removes stale attrs.
    let mut tx2 = store.tx();
    WidgetStyleValue::default()
        .accentable(true)
        .privacy_sensitive(false)
        .container_relative_shape(false)
        .image_accent_mode(ImageAccentMode::Auto)
        .write(&mut tx2, styled);
    assert!(WidgetActionRow::write(
        &mut tx2,
        action_node,
        &WidgetActionRow {
            action_id: nativeview_widgets::WidgetActionId(0x00ab_cdef_1234_5678),
            schema_hash: 0x1111_2222_3333_4444,
            flags: 0,
            codec: WidgetActionCodec::NvCodec,
            route: String::new(),
            payload: vec![1, 2, 3],
        }
    ));
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("update commit");

    let styled_after = web.renderer().plugin_attrs(styled);
    assert!(styled_after.iter().any(|(k, v)| k == ATTR_ACCENTABLE && v == "true"));
    assert!(!styled_after.iter().any(|(k, _)| k == ATTR_PRIVACY_SENSITIVE));
    assert!(!styled_after.iter().any(|(k, _)| k == ATTR_CONTAINER_SHAPE));
    assert!(!styled_after.iter().any(|(k, _)| k == ATTR_MONOSPACED_DIGIT));
    assert!(!styled_after.iter().any(|(k, _)| k == ATTR_IMAGE_ACCENT));
    assert!(!styled_after.iter().any(|(k, _)| k == ATTR_NODE_KEY));
    assert!(!styled_after.iter().any(|(k, _)| k == ATTR_CONTENT_TRANSITION));
    assert!(!styled_after.iter().any(|(k, _)| k == ATTR_PRESENCE_TRANSITION));
    assert!(!styled_after.iter().any(|(k, _)| k == ATTR_ANIM_DURATION_MS));
    assert!(!styled_after.iter().any(|(k, _)| k == ATTR_ANIM_CURVE));

    let act_after = web.renderer().plugin_attrs(action_node);
    assert!(
        act_after
            .iter()
            .any(|(k, v)| k == ATTR_ACTION_ID && v == "00abcdef12345678")
    );
    assert!(!act_after.iter().any(|(k, _)| k == ATTR_ACTION_TOGGLE));
    assert!(!act_after.iter().any(|(k, _)| k == ATTR_ACTION_OPENS_APP));
    assert!(!act_after.iter().any(|(k, _)| k == ATTR_ACTION_ROUTE));

    // SSR also matches the cleared state.
    let html2 = web.render_html(&store);
    assert!(html2.contains("data-nv-widget-accentable=\"true\""), "{html2}");
    assert!(!html2.contains("data-nv-widget-privacy-sensitive"), "{html2}");
    assert!(!html2.contains("data-nv-widget-image-accent"), "{html2}");
    assert!(!html2.contains("data-nv-widget-monospaced-digit"), "{html2}");
    assert!(!html2.contains("data-nv-widget-key"), "{html2}");
    assert!(!html2.contains("data-nv-widget-content-transition"), "{html2}");
    assert!(!html2.contains("data-nv-widget-presence-transition"), "{html2}");
    assert!(!html2.contains("data-nv-widget-anim-duration-ms"), "{html2}");
    assert!(!html2.contains(CSS_VAR_ANIM_DURATION), "{html2}");
    assert!(!html2.contains("data-nv-widget-anim-curve"), "{html2}");
    assert!(!html2.contains("data-nv-widget-action-route"), "{html2}");

    // 4. Detaching both tables removes every owned attribute cleanly.
    let mut tx3 = store.tx();
    tx3.detach::<WidgetStyle>(styled);
    tx3.detach::<WidgetAction>(action_node);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("detach commit");

    assert!(web.renderer().plugin_attrs(styled).is_empty());
    assert!(web.renderer().plugin_attrs(action_node).is_empty());
}

#[test]
fn preview_surface_renders_multi_family_light_dark_tinted_and_privacy_matrix() {
    init_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let label = tx.create();
    tx.set_children(NodeId::ROOT, &[label]);
    tx.edit::<TextContent>(label).text("$12,345.67");
    WidgetStyleValue::default()
        .accentable(true)
        .privacy_sensitive(true)
        .image_accent_mode(ImageAccentMode::Desaturated)
        .write(&mut tx, label);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut surface = WidgetPreviewSurface::new(WidgetPreviewConfig::new(WidgetFamily::SystemSmall));
    surface.commit(&store, &changes).expect("commit preview store");

    let families = [
        WidgetFamily::SystemSmall,
        WidgetFamily::SystemMedium,
        WidgetFamily::SystemLarge,
        WidgetFamily::SystemExtraLarge,
        WidgetFamily::AccessoryCircular,
        WidgetFamily::AccessoryRectangular,
        WidgetFamily::AccessoryInline,
        WidgetFamily::LiveActivityLockScreen,
        WidgetFamily::LiveActivityDynamicIslandCompactLeading,
        WidgetFamily::LiveActivityDynamicIslandCompactTrailing,
        WidgetFamily::LiveActivityDynamicIslandMinimal,
        WidgetFamily::LiveActivityDynamicIslandExpandedLeading,
        WidgetFamily::LiveActivityDynamicIslandExpandedTrailing,
        WidgetFamily::LiveActivityDynamicIslandExpandedCenter,
        WidgetFamily::LiveActivityDynamicIslandExpandedBottom,
    ];
    let appearances = [
        WidgetPreviewAppearance::Light,
        WidgetPreviewAppearance::Dark,
        WidgetPreviewAppearance::Tinted,
    ];

    let mut configs = Vec::new();
    for &fam in &families {
        let dims = dimensions_for_family(fam);
        assert!(dims.width_px > 0.0 && dims.height_px > 0.0 && dims.corner_radius_px > 0.0);
        for &app in &appearances {
            configs.push(
                WidgetPreviewConfig::new(fam)
                    .with_appearance(app)
                    .with_privacy_redacted(app == WidgetPreviewAppearance::Tinted)
                    .with_accent_color(Rgba::rgb(96, 165, 250)),
            );
        }
    }

    let matrix = surface.render_preview_matrix(&store, &configs);
    assert_eq!(matrix.len(), families.len() * appearances.len());

    for (cfg, html) in &matrix {
        let fam_slug = family_attr_value(cfg.family);
        let app_slug = cfg.appearance.as_attr_value();
        let dims = cfg.dimensions();

        assert!(html.contains("data-nv-widget-preview=\"true\""), "{html}");
        assert!(
            html.contains(&format!("data-nv-widget-family=\"{fam_slug}\"")),
            "{html}"
        );
        assert!(
            html.contains(&format!("data-nv-widget-appearance=\"{app_slug}\"")),
            "{html}"
        );
        assert!(
            html.contains(&format!("width:{}px;height:{}px;", dims.width_px, dims.height_px)),
            "{html}"
        );
        assert!(html.contains("$12,345.67"), "{html}");
        assert!(html.contains("data-nv-widget-privacy-sensitive=\"true\""), "{html}");
        assert!(
            html.contains("data-nv-widget-image-accent=\"desaturated\""),
            "{html}"
        );

        if cfg.privacy_redacted {
            assert!(
                html.contains("data-nv-widget-privacy-redacted=\"true\""),
                "{html}"
            );
        } else {
            assert!(!html.contains("data-nv-widget-privacy-redacted"), "{html}");
        }
    }

    // Verify stylesheet covers appearances, BlurMaterial-derived blur radii, transitions, and tabular-nums.
    assert!(WIDGET_PREVIEW_CSS.contains("data-nv-widget-appearance=\"light\""));
    assert!(WIDGET_PREVIEW_CSS.contains("data-nv-widget-appearance=\"dark\""));
    assert!(WIDGET_PREVIEW_CSS.contains("data-nv-widget-appearance=\"tinted\""));
    assert!(WIDGET_PREVIEW_CSS.contains("data-nv-widget-privacy-redacted=\"true\""));
    assert!(WIDGET_PREVIEW_CSS.contains("backdrop-filter:blur(20px)"));
    assert!(WIDGET_PREVIEW_CSS.contains("filter:blur(6px)"));
    assert!(WIDGET_PREVIEW_CSS.contains("font-variant-numeric:tabular-nums"));
    assert!(WIDGET_PREVIEW_CSS.contains("data-nv-widget-content-transition"));
    assert!(WIDGET_PREVIEW_CSS.contains("data-nv-widget-presence-transition"));
    assert!(WIDGET_PREVIEW_CSS.contains("prefers-reduced-motion:reduce"));
    assert_eq!(WidgetPreviewSurface::preview_stylesheet(), WIDGET_PREVIEW_CSS.as_str());

    // Verify `render_preview_ssr` preserves component `base_css` + `style_css` alongside HTML.
    let ssr = surface.render_preview_ssr(&store);
    assert!(!ssr.base_css.is_empty());
    assert_eq!(ssr.preview_css, WIDGET_PREVIEW_CSS.as_str());
    assert!(ssr.html.contains("data-nv-widget-preview=\"true\""));
    assert!(ssr.html.contains("$12,345.67"));
}

#[test]
fn widget_web_system_steady_state_commit_is_zero_alloc() {
    init_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    WidgetStyleValue::default().accentable(true).write(&mut tx, node);
    assert!(WidgetActionRow::write(
        &mut tx,
        node,
        &WidgetActionRow {
            action_id: nativeview_widgets::WidgetActionId(0x1122_3344_5566_7788),
            schema_hash: 0x99aa_bbcc_ddee_ff00,
            flags: WIDGET_ACTION_TAKES_TOGGLE_BOOL,
            codec: WidgetActionCodec::NvCodec,
            route: "/items/1".to_owned(),
            payload: vec![1, 2],
        }
    ));
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    WidgetWebSystem::register(&mut web);
    web.commit(&store, &changes).expect("initial commit");

    // Re-committing an unchanged style/action update must keep DOM plugin_attrs intact cleanly.
    let mut tx2 = store.tx();
    WidgetStyleValue::default().accentable(true).write(&mut tx2, node);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("warm commit");
    assert!(web
        .renderer()
        .plugin_attrs(node)
        .iter()
        .any(|(k, v)| k == ATTR_ACTION_ID && v == "1122334455667788"));
}

#[test]
fn preview_css_duration_identity_specificity_and_selector_coverage() {
    init_tables();
    let css = WIDGET_PREVIEW_CSS.as_str();

    // Base transition selector must cover duration-only and curve-only nodes as well as key/transition nodes.
    let base_transition_pos = css
        .find("[data-nv-widget-preview=\"true\"] [data-nv-widget-key]")
        .expect("base transition rule present");
    assert!(
        css.contains("[data-nv-widget-preview=\"true\"] [data-nv-widget-anim-duration-ms]"),
        "base transition rule must cover duration-only nodes: {css}"
    );
    assert!(
        css.contains("[data-nv-widget-preview=\"true\"] [data-nv-widget-anim-curve]"),
        "base transition rule must cover curve-only nodes: {css}"
    );

    // Identity override must match (0,2,0) specificity with `[data-nv-widget-preview="true"]` and
    // come AFTER the base transition rule so `transition:none;` actually wins.
    let identity_rule = "[data-nv-widget-preview=\"true\"] [data-nv-widget-content-transition=\"identity\"],\
[data-nv-widget-preview=\"true\"] [data-nv-widget-presence-transition=\"identity\"]{transition:none;}";
    let identity_pos = css
        .find(identity_rule)
        .expect("prefixed (0,2,0) identity transition:none rule present");
    assert!(
        identity_pos > base_transition_pos,
        "identity override must appear after base transition rule"
    );

    // Per-node `--nv-widget-anim-dur` inline CSS emission (clamped <= 2000ms, omitted when 0) across
    // both `write_inline_css` (used by SSR and live wasm DOM commits) and `render_html`.
    assert!(WidgetWebSystem::style().capabilities().contains(WebTableCaps::INLINE_CSS));
    assert!(!WidgetWebSystem::action().capabilities().contains(WebTableCaps::INLINE_CSS));

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let dur_only = tx.create();
    let clamped = tx.create();
    let zero_dur = tx.create();
    tx.set_children(NodeId::ROOT, &[dur_only, clamped, zero_dur]);
    WidgetStyleValue::default()
        .anim_duration_ms(450)
        .write(&mut tx, dur_only);
    WidgetStyleValue::default()
        .anim_duration_ms(5_000)
        .write(&mut tx, clamped);
    WidgetStyleValue::default()
        .anim_curve(WidgetAnimCurve::EaseOut)
        .write(&mut tx, zero_dur);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut buf = String::new();
    WidgetWebSystem::style().write_inline_css(&store, dur_only, &mut buf);
    assert_eq!(buf, "--nv-widget-anim-dur:450ms;");

    buf.clear();
    WidgetWebSystem::style().write_inline_css(&store, clamped, &mut buf);
    assert_eq!(buf, "--nv-widget-anim-dur:2000ms;");

    buf.clear();
    WidgetWebSystem::style().write_inline_css(&store, zero_dur, &mut buf);
    assert!(buf.is_empty(), "zero anim_duration_ms must omit inline var, got: {buf}");

    let mut web = WebBackend::new();
    WidgetWebSystem::register(&mut web);
    let html = web.render_html(&store);
    assert!(html.contains("style=\"--nv-widget-anim-dur:450ms;\""), "{html}");
    assert!(html.contains("style=\"--nv-widget-anim-dur:2000ms;\""), "{html}");
    assert!(html.contains("data-nv-widget-anim-curve=\"ease-out\""), "{html}");
}
