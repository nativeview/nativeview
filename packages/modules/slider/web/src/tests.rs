use super::*;
use nativeview_backend_web::css::CssClassNaming;
use nativeview_backend_web::{StyleSheetCache, WebBackend};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, Rgba};
use nativeview_tables::tables::{AriaOrientation, AriaRole, Display, Layout, TextContent, Visual};

#[test]
fn slider_web_renders_native_range_standalone_and_preserves_composite_children() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let horiz = tx.create();
    let vert = tx.create();
    let with_hidden = tx.create();
    let hidden_child = tx.create();
    let composite = tx.create();
    let thumb_child = tx.create();

    tx.edit::<Slider>(horiz)
        .value(45.0)
        .min(0.0)
        .max(100.0)
        .step(5.0)
        .disabled(true)
        .label("Volume")
        .tint(Some(Rgba::rgb(37, 99, 235)));

    tx.edit::<Slider>(vert)
        .value(0.5)
        .min(0.0)
        .max(1.0)
        .step(0.0)
        .vertical(true)
        .label("Gain");

    tx.edit::<Slider>(with_hidden).value(20.0).label("Hidden");
    tx.edit::<Layout>(hidden_child).display(Display::None);
    tx.set_children(with_hidden, &[hidden_child]);

    tx.edit::<Accessibility>(composite)
        .role(Some(AriaRole::Slider))
        .orientation(Some(AriaOrientation::Horizontal))
        .label("Custom slider");
    tx.edit::<Slider>(composite).value(60.0).label("Custom slider");
    tx.edit::<TextContent>(thumb_child).text("thumb");
    tx.set_children(composite, &[thumb_child]);
    tx.set_children(NodeId::ROOT, &[horiz, vert, with_hidden, composite]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    assert_eq!(
        ssr.html.matches("<input").count(),
        3,
        "standalone + vertical + hidden-child sliders emit <input>, composite stays <div>: {}",
        ssr.html
    );
    assert!(ssr.html.contains("type=\"range\""), "{}", ssr.html);
    assert!(ssr.html.contains("min=\"0\" max=\"100\" step=\"5\" value=\"45\""), "{}", ssr.html);
    assert!(ssr.html.contains("min=\"0\" max=\"1\" step=\"any\" value=\"0.5\""), "{}", ssr.html);
    assert!(ssr.html.contains(" disabled"), "{}", ssr.html);
    assert!(ssr.html.contains("aria-orientation=\"vertical\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-label=\"Volume\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider=\"\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider-vertical=\"true\""), "{}", ssr.html);
    assert!(ssr.html.contains(">thumb<"), "composite slider children preserved: {}", ssr.html);
    assert!(!ssr.html.contains("style=\""), "tint must live in @layer nv-base: {}", ssr.html);
    assert!(ssr.style_css.contains("--nv-slider-tint:#2563eb;"), "{}", ssr.style_css);
    assert!(ssr.style_css.contains("accent-color:var(--nv-slider-tint);"), "{}", ssr.style_css);
    assert_eq!(ssr.html.matches("aria-label=\"Custom slider\"").count(), 1, "{}", ssr.html);

    // Live commit updates value, step, orientation, and clears disabled cleanly.
    web.commit(&store, &changes).expect("initial commit");
    let mut tx2 = store.tx();
    tx2.edit::<Slider>(horiz)
        .value(75.0)
        .step(0.0)
        .disabled(false)
        .vertical(true);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("update commit");
    let attrs = web.renderer().plugin_attrs(horiz);
    assert!(attrs.iter().any(|(k, v)| k == "value" && v == "75"), "{attrs:?}");
    assert!(attrs.iter().any(|(k, v)| k == "step" && v == "any"), "{attrs:?}");
    assert!(attrs.iter().any(|(k, v)| k == "aria-orientation" && v == "vertical"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "disabled"), "{attrs:?}");
    assert!(!attrs.iter().any(|(k, _)| k == "aria-disabled"), "{attrs:?}");
}

#[test]
fn slider_web_dynamic_visual_child_retag_strips_and_restores_range_attrs() {
    let sys = SliderWebSystem::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let sl = tx.create();
    tx.edit::<Slider>(sl)
        .value(30.0)
        .min(0.0)
        .max(100.0)
        .step(10.0)
        .disabled(true)
        .label("Brightness");
    tx.set_children(NodeId::ROOT, &[sl]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(sys.clone());
    web.commit(&store, &changes).expect("initial commit");

    assert_eq!(web.renderer().realized(sl).unwrap().tag, "input");
    assert_eq!(sys.active_input_count(), 1);
    let initial = web.renderer().plugin_attrs(sl);
    assert!(initial.iter().any(|(k, v)| k == "type" && v == "range"), "{initial:?}");
    assert!(initial.iter().any(|(k, v)| k == "value" && v == "30"), "{initial:?}");
    assert!(initial.iter().any(|(k, _)| k == "disabled"), "{initial:?}");

    // Adding a visual child retags `<input>` -> `<div>` and strips input-only attrs.
    let mut tx2 = store.tx();
    let child = tx2.create();
    tx2.edit::<TextContent>(child).text("track");
    tx2.set_children(sl, &[child]);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("add visual child");

    assert_eq!(web.renderer().realized(sl).unwrap().tag, "div");
    assert_eq!(sys.active_input_count(), 0);
    let as_div = web.renderer().plugin_attrs(sl);
    assert!(!as_div.iter().any(|(k, _)| k == "type"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "min"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "max"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "step"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "value"), "{as_div:?}");
    assert!(!as_div.iter().any(|(k, _)| k == "disabled"), "{as_div:?}");
    assert!(as_div.iter().any(|(k, v)| k == "role" && v == "slider"), "{as_div:?}");
    assert!(as_div.iter().any(|(k, v)| k == "aria-valuenow" && v == "30"), "{as_div:?}");

    // Removing the visual child retags `<div>` -> `<input>` and restores range attrs.
    let mut tx3 = store.tx();
    tx3.set_children(sl, &[]);
    let mut changes3 = ChangeSet::default();
    tx3.commit_into(&mut changes3);
    web.commit(&store, &changes3).expect("remove visual child");

    assert_eq!(web.renderer().realized(sl).unwrap().tag, "input");
    assert_eq!(sys.active_input_count(), 1);
    let back = web.renderer().plugin_attrs(sl);
    assert!(back.iter().any(|(k, v)| k == "type" && v == "range"), "{back:?}");
    assert!(back.iter().any(|(k, v)| k == "value" && v == "30"), "{back:?}");
    assert!(back.iter().any(|(k, _)| k == "disabled"), "{back:?}");

    // Detaching `Slider` removes node from `active_inputs`.
    let mut tx4 = store.tx();
    tx4.detach::<Slider>(sl);
    let mut changes4 = ChangeSet::default();
    tx4.commit_into(&mut changes4);
    web.commit(&store, &changes4).expect("detach slider");
    assert_eq!(sys.active_input_count(), 0);
}

#[test]
fn slider_base_layer_diffs_polarities_and_preserves_compact_hydration() {
    use nativeview_backend_web::ssr_variants::ssr_style_overrides;

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let styled = tx.create();
    tx.edit::<Slider>(styled)
        .value(50.0)
        .vertical(true)
        .disabled(true);
    tx.edit::<Layout>(styled)
        .width(Length::points(36.0))
        .height(Length::points(220.0));
    tx.edit::<Visual>(styled).opacity(0.8);
    tx.set_children(NodeId::ROOT, &[styled]);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);

    let base_pos = ssr
        .style_css
        .find("@layer nv-base{.nv-slider{")
        .unwrap_or_else(|| panic!("expected @layer nv-base slider rule in: {}", ssr.style_css));
    let struct_pos = ssr
        .style_css
        .find("@layer nv-s{")
        .unwrap_or_else(|| panic!("expected @layer nv-s user rules in: {}", ssr.style_css));
    assert!(base_pos < struct_pos, "nv-base must precede nv-s: {}", ssr.style_css);
    let base_slice = &ssr.style_css[base_pos..struct_pos];
    assert!(base_slice.contains(".nv-slider-v{"), "{base_slice}");
    assert!(base_slice.contains(".nv-slider-dis{cursor:not-allowed;opacity:0.5;}"), "{base_slice}");
    assert!(ssr.style_css[struct_pos..].contains("width:36px;height:220px;"));

    // Polarity diffing: hashed `@layer nv-base` tint rules diff cleanly across dark/light themes.
    let make = |tint: Option<Rgba>| {
        let mut s = NodeStore::new();
        let mut t = s.tx();
        let n = t.create();
        t.set_children(NodeId::ROOT, &[n]);
        t.edit::<Slider>(n).value(50.0).tint(tint);
        t.commit_into(&mut ChangeSet::default());
        s
    };
    let dark = make(Some(Rgba::rgb(96, 165, 250)));
    let light = make(Some(Rgba::rgb(37, 99, 235)));
    let mut reg = WebTableRegistry::new();
    register(&mut reg);
    let overrides = ssr_style_overrides(&dark, &light, &reg).expect("same tree");
    assert_eq!(overrides.len(), 1, "{overrides:?}");
    let expected_prefix = match CssClassNaming::default() {
        CssClassNaming::Readable => ".nv-sl-",
        CssClassNaming::Compact => "._p",
    };
    assert!(overrides[0].selector.starts_with(expected_prefix), "{overrides:?}");
    assert_eq!(overrides[0].declarations, "--nv-slider-tint:#2563eb;");

    // Compact SSR + hydration seed must NOT flip Compact naming to Readable.
    let mut compact_web = WebBackend::new();
    compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(compact_web.table_registry_mut());
    let tinted_compact = compact_web.render_ssr(&dark);
    let mut cache = StyleSheetCache::new();
    cache.seed_ssr_hashes(tinted_compact.rule_hashes.iter().map(String::as_str));
    assert_eq!(cache.class_naming(), CssClassNaming::Compact, "{:?}", tinted_compact.rule_hashes);

    let mut bare_store = NodeStore::new();
    let mut btx = bare_store.tx();
    let bare = btx.create();
    btx.edit::<Slider>(bare)
        .value(50.0)
        .vertical(true)
        .disabled(true);
    btx.set_children(NodeId::ROOT, &[bare]);
    btx.commit_into(&mut ChangeSet::default());

    let mut bare_compact_web = WebBackend::new();
    bare_compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(bare_compact_web.table_registry_mut());
    let bare_compact = bare_compact_web.render_ssr(&bare_store);
    assert_eq!(
        bare_compact.rule_hashes,
        vec![
            SLIDER_BASE_CLASS.to_owned(),
            SLIDER_VERTICAL_CLASS.to_owned(),
            SLIDER_DISABLED_CLASS.to_owned(),
        ]
    );
    let mut cache2 = StyleSheetCache::new();
    cache2.seed_ssr_hashes(
        bare_compact
            .rule_hashes
            .iter()
            .map(String::as_str)
            .chain(core::iter::once("_n123456")),
    );
    assert_eq!(
        cache2.class_naming(),
        CssClassNaming::Compact,
        "static nv-slider / nv-slider-h / nv-slider-v / nv-slider-dis classes must never flip Compact hydration"
    );

    // Horizontal standalone slider uses mutually exclusive `.nv-slider-h` (not `.nv-slider-v`)
    // and preserves Compact hydration inference.
    let mut horiz_store = NodeStore::new();
    let mut htx = horiz_store.tx();
    let h_node = htx.create();
    htx.edit::<Slider>(h_node).value(40.0).vertical(false);
    htx.set_children(NodeId::ROOT, &[h_node]);
    htx.commit_into(&mut ChangeSet::default());

    let mut h_compact_web = WebBackend::new();
    h_compact_web.set_css_class_naming(CssClassNaming::Compact);
    register(h_compact_web.table_registry_mut());
    let h_compact = h_compact_web.render_ssr(&horiz_store);
    assert_eq!(
        h_compact.rule_hashes,
        vec![SLIDER_BASE_CLASS.to_owned(), SLIDER_HORIZONTAL_CLASS.to_owned()]
    );
    let mut cache3 = StyleSheetCache::new();
    cache3.seed_ssr_hashes(
        h_compact
            .rule_hashes
            .iter()
            .map(String::as_str)
            .chain(core::iter::once("_n123456")),
    );
    assert_eq!(cache3.class_naming(), CssClassNaming::Compact);
}

#[test]
fn slider_web_handles_non_dividing_step_effective_disabled_committed_value_and_keydown_guard() {
    for k in ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"] {
        assert!(should_prevent_slider_key(k, false, false, false, false), "{k}");
        assert!(!should_prevent_slider_key(k, true, false, false, false), "meta+{k}");
        assert!(!should_prevent_slider_key(k, false, false, false, true), "composing+{k}");
    }
    assert!(!should_prevent_slider_key("Enter", false, false, false, false));
    assert!(!should_prevent_slider_key("Tab", false, false, false, false));

    let sys = SliderWebSystem::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let non_div = tx.create();
    let div_ok = tx.create();
    tx.edit::<Slider>(non_div)
        .value(9.0)
        .min(0.0)
        .max(10.0)
        .step(3.0);
    tx.edit::<Interaction>(non_div).disabled(true);

    tx.edit::<Slider>(div_ok)
        .value(5.0)
        .min(0.0)
        .max(10.0)
        .step(2.5);
    tx.set_children(NodeId::ROOT, &[non_div, div_ok]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(sys.clone());
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("min=\"0\" max=\"10\" step=\"any\" value=\"9\""), "{}", ssr.html);
    assert!(ssr.html.contains("min=\"0\" max=\"10\" step=\"2.5\" value=\"5\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider-disabled=\"true\""), "{}", ssr.html);

    web.commit(&store, &changes).expect("commit");
    assert_eq!(sys.committed_value(non_div).as_deref(), Some("9"));
    assert_eq!(sys.committed_value(div_ok).as_deref(), Some("5"));
    assert!(web
        .renderer()
        .plugin_attrs(non_div)
        .iter()
        .any(|(k, v)| k == "data-nv-slider-disabled" && v == "true"));

    // Updating value updates committed tracking and clearing Interaction::disabled clears data attr.
    let mut tx2 = store.tx();
    tx2.edit::<Slider>(non_div).value(10.0);
    tx2.edit::<Interaction>(non_div).disabled(false);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("update");
    assert_eq!(sys.committed_value(non_div).as_deref(), Some("10"));
    assert!(!web
        .renderer()
        .plugin_attrs(non_div)
        .iter()
        .any(|(k, _)| k == "data-nv-slider-disabled"));
}

#[test]
fn slider_web_fluid_ssr_bidirectional_ticks_layer_ordering_and_style_switch() {
    let sys = SliderWebSystem::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let fluid = tx.create();
    let fluid_vert = tx.create();
    let default_snapped = tx.create();

    tx.edit::<Slider>(fluid)
        .value(-50.0)
        .min(-100.0)
        .max(100.0)
        .style(SliderStyle::Fluid)
        .neutral_value(Some(0.0))
        .tick_count(5)
        .snap_to_ticks(true)
        .label("Balance")
        .tint(Some(Rgba::rgb(16, 185, 129)));

    tx.edit::<Slider>(fluid_vert)
        .value(75.0)
        .min(0.0)
        .max(100.0)
        .vertical(true)
        .style(SliderStyle::Fluid)
        .disabled(true)
        .label("Volume");

    tx.edit::<Slider>(default_snapped)
        .value(25.0)
        .min(0.0)
        .max(100.0)
        .tick_count(5)
        .snap_to_ticks(true);

    tx.set_children(NodeId::ROOT, &[fluid, fluid_vert, default_snapped]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.register_table_system(sys.clone());
    let ssr = web.render_ssr(&store);

    // Fluid sliders emit `<div role="slider">`, default emits `<input type="range" step="25">`.
    assert_eq!(ssr.html.matches("<input").count(), 1, "{}", ssr.html);
    assert!(ssr.html.contains("step=\"25\""), "default snap_to_ticks step: {}", ssr.html);
    assert!(ssr.html.contains("role=\"slider\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-valuemin=\"-100\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-valuemax=\"100\""), "{}", ssr.html);
    assert!(ssr.html.contains("aria-valuenow=\"-50\""), "{}", ssr.html);
    assert!(ssr.html.contains("tabindex=\"0\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider-style=\"fluid\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider-neutral=\"0\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider-ticks=\"5\""), "{}", ssr.html);
    assert!(ssr.html.contains("data-nv-slider-snap-ticks=\"true\""), "{}", ssr.html);
    // Bidirectional fill span [-50..0] in [-100..100] -> inset-inline-start:25%;width:25%;
    assert!(
        ssr.html.contains("inset-inline-start:25%;width:25%;"),
        "fluid bidirectional fill span: {}",
        ssr.html
    );
    assert_eq!(ssr.html.matches("class=\"nv-slf-tick\"").count(), 5, "{}", ssr.html);
    assert_eq!(ssr.html.matches("class=\"nv-slf-neutral\"").count(), 1, "{}", ssr.html);
    // Vertical fluid fill [0..75%] -> bottom:0%;height:75%;
    assert!(ssr.html.contains("bottom:0%;height:75%;"), "{}", ssr.html);

    // Fluid CSS lives inside `@layer nv-base` with spring transition.
    assert!(
        ssr.style_css.contains("@layer nv-base{.nv-slider-fluid>.nv-slf-track{"),
        "{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains("cubic-bezier(0.22,1.2,0.36,1)"),
        "{}",
        ssr.style_css
    );

    // Live commit tracks fluid nodes separately from default inputs, and updates cleanly.
    web.commit(&store, &changes).expect("initial commit");
    assert_eq!(sys.active_fluid_count(), 2);
    assert_eq!(sys.active_input_count(), 1);
    assert_eq!(web.renderer().realized(fluid).unwrap().tag, "div");
    assert_eq!(web.renderer().realized(default_snapped).unwrap().tag, "input");

    // Switching fluid -> default retags `<div>` -> `<input>` and transfers tracking cleanly.
    let mut tx2 = store.tx();
    tx2.edit::<Slider>(fluid).style(SliderStyle::Default);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    web.commit(&store, &changes2).expect("switch to default");
    assert_eq!(web.renderer().realized(fluid).unwrap().tag, "input");
    assert_eq!(sys.active_fluid_count(), 1);
    assert_eq!(sys.active_input_count(), 2);
}

#[test]
fn slider_web_fluid_pointer_rubber_band_rtl_vertical_and_apg_keyboard() {
    let base = FluidSliderState {
        value: 50.0,
        min: 0.0,
        max: 100.0,
        step: 5.0,
        neutral_value: None,
        tick_count: 5,
        snap_to_ticks: true,
        vertical: false,
        is_rtl: false,
        disabled: false,
    };

    // Inside track: snaps to nearest tick (38% -> 50.0), zero stretch, expanded 14px thickness.
    let (v_in, s_in, t_in) = fluid_pointer_sample(base, 60.8, 14.0, 0.0, 0.0, 160.0, 28.0);
    assert_eq!(v_in, 50.0);
    assert_eq!(s_in, 0.0);
    assert!((t_in - 14.0).abs() < 1e-4);

    // Overscroll past max (+30px): clamps to 100.0, positive rubber-band stretch < 17px, thinned track < 14px.
    let (v_hi, s_hi, t_hi) = fluid_pointer_sample(base, 190.0, 14.0, 0.0, 0.0, 160.0, 28.0);
    assert_eq!(v_hi, 100.0);
    assert!(s_hi > 0.0 && s_hi < 17.0);
    assert!(t_hi < 14.0 && t_hi > 10.0);
    let tf_hi = fluid_track_transform_css(base, s_hi, 160.0);
    assert!(tf_hi.starts_with("translateX(") && tf_hi.contains("scaleX("), "{tf_hi}");

    // Overscroll past min (-30px): clamps to 0.0, symmetric negative stretch.
    let (v_lo, s_lo, _) = fluid_pointer_sample(base, -30.0, 14.0, 0.0, 0.0, 160.0, 28.0);
    assert_eq!(v_lo, 0.0);
    assert!((s_lo + s_hi).abs() < 1e-4);

    // RTL horizontal: dragging left of 0px overscrolls past max (+stretch).
    let rtl = FluidSliderState { is_rtl: true, ..base };
    let (v_rtl, s_rtl, _) = fluid_pointer_sample(rtl, -30.0, 14.0, 0.0, 0.0, 160.0, 28.0);
    assert_eq!(v_rtl, 100.0);
    assert!(s_rtl > 0.0);

    // Vertical: bottom=0%, top=100%; dragging above top overscrolls past max (+stretch).
    let vert = FluidSliderState { vertical: true, ..base };
    let (v_v, s_v, _) = fluid_pointer_sample(vert, 14.0, -25.0, 0.0, 0.0, 28.0, 160.0);
    assert_eq!(v_v, 100.0);
    assert!(s_v > 0.0);
    let tf_v = fluid_track_transform_css(vert, s_v, 160.0);
    assert!(tf_v.starts_with("translateY(") && tf_v.contains("scaleY("), "{tf_v}");

    // APG keyboard stepping respects ticks, RTL, Home/End, and disabled.
    assert_eq!(fluid_step_for_key(base, "ArrowRight"), Some(75.0));
    assert_eq!(fluid_step_for_key(base, "ArrowLeft"), Some(25.0));
    assert_eq!(fluid_step_for_key(rtl, "ArrowRight"), Some(25.0));
    assert_eq!(fluid_step_for_key(rtl, "ArrowLeft"), Some(75.0));
    assert_eq!(fluid_step_for_key(base, "Home"), Some(0.0));
    assert_eq!(fluid_step_for_key(base, "End"), Some(100.0));
    let dis = FluidSliderState { disabled: true, ..base };
    assert_eq!(fluid_step_for_key(dis, "ArrowRight"), None);

    // Fluid CSS drives track transform via `--nv-sf-transform` and centers RTL ticks/neutral marker.
    assert!(
        SLIDER_FLUID_PARTS_CSS.contains("transform:var(--nv-sf-transform,none)"),
        "{SLIDER_FLUID_PARTS_CSS}"
    );
    assert!(
        SLIDER_FLUID_PARTS_CSS.contains(".nv-slider-fluid:dir(rtl) .nv-slf-tick{transform:translate(50%,-50%);}"),
        "{SLIDER_FLUID_PARTS_CSS}"
    );
    assert!(
        SLIDER_FLUID_PARTS_CSS.contains(".nv-slider-fluid:dir(rtl) .nv-slf-neutral{transform:translateX(50%);}"),
        "{SLIDER_FLUID_PARTS_CSS}"
    );

    // Tick rendering is capped to `slider_max_rendered_ticks()` (128).
    let mut many_html = String::new();
    write_fluid_inner_html(FluidSliderState { tick_count: 500, ..base }, &mut many_html);
    assert_eq!(
        many_html.matches("class=\"nv-slf-tick\"").count(),
        usize::from(nativeview_slider::policy::slider_max_rendered_ticks())
    );

    // Non-dividing `snap_to_ticks` step (0..100 with 4 ticks -> 33.3333…) falls back to `step="any"`.
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let non_div_ticks = tx.create();
    tx.edit::<Slider>(non_div_ticks)
        .value(0.0)
        .min(0.0)
        .max(100.0)
        .tick_count(4)
        .snap_to_ticks(true);
    tx.set_children(NodeId::ROOT, &[non_div_ticks]);
    tx.commit_into(&mut ChangeSet::default());
    let mut web = WebBackend::new();
    register(web.table_registry_mut());
    let ssr = web.render_ssr(&store);
    assert!(ssr.html.contains("step=\"any\""), "non-dividing tick step must emit step=any: {}", ssr.html);
}
