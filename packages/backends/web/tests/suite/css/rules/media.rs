//! CSS `@media` condition and De Morgan negation tests for `nativeview_backend_web::media_css`, and the
//! base reset's native overlay rules.

use nativeview_abi::ColorScheme;
use nativeview_backend_web::media_css::{
    color_scheme_as_css, color_scheme_negated_css, write_media_css_condition,
    write_negated_media_css_conditions,
};
use nativeview_backend_web::NV_BASE_RESET_CSS;
use nativeview_tables::media::{MediaEnv, MediaPointer, MediaQuery};

#[test]
fn base_reset_css_hides_closed_dialog_and_popover_without_hiding_open_states() {
    assert!(
        NV_BASE_RESET_CSS
            .contains(".nv:is(dialog:not([open]),[popover]:not(:popover-open)){display:none!important}"),
        "base reset must keep UA display:none on closed <dialog> and [popover]: {NV_BASE_RESET_CSS}"
    );
    assert!(NV_BASE_RESET_CSS.contains("dialog.nv::backdrop{"), "dialog::backdrop styled");
    // Open dialogs and open popovers must never be hidden unconditionally.
    for forbidden in ["dialog[open]{display:none", ":popover-open{display:none", "dialog{display:none"] {
        assert!(!NV_BASE_RESET_CSS.contains(forbidden), "{forbidden}");
    }
    // All inputs/textareas inherit font-family, while native non-text `<input>` controls (and
    // `NativeDatePicker` / `NativeTimePicker` marked with `data-nv-date-picker` /
    // `data-nv-time-picker`, without excluding generic `TextInput(InputKind::Date|Time)`) keep
    // their UA border/background/focus outline.
    assert!(
        NV_BASE_RESET_CSS.contains(":where(input.nv,textarea.nv){font-family:inherit}"),
        "all inputs/textareas must inherit font-family: {NV_BASE_RESET_CSS}"
    );
    assert!(
        NV_BASE_RESET_CSS.contains(
            ":where(input.nv:not([type=\"checkbox\"],[type=\"radio\"],[type=\"range\"],[type=\"color\"],[data-nv-date-picker],[data-nv-time-picker]),textarea.nv){margin:0;padding:0;color:inherit;background:transparent;border-color:transparent;border-style:solid;border-width:0;outline:none}"
        ),
        "base reset must exclude native non-text controls & [data-nv-date-picker]/[data-nv-time-picker] without breaking TextInput(Date|Time): {NV_BASE_RESET_CSS}"
    );
    assert!(
        !NV_BASE_RESET_CSS.contains("[type=\"date\"]")
            && !NV_BASE_RESET_CSS.contains("[type=\"time\"]"),
        "base reset must not exclude generic [type=date]/[type=time] TextInput controls: {NV_BASE_RESET_CSS}"
    );
}

#[test]
fn visual_color_scheme_emits_css_light_and_dark() {
    use nativeview_backend_web::css::write_store_node_css;
    use nativeview_backend_web::patch_css::write_row_patch_view_decls;
    use nativeview_store::{ChangeSet, FlatResource, NodeStore, RowPatch, RowPatchView};
    use nativeview_tables::tables::{register_core_tables, ColorSchemeHint, Visual};

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (auto_id, light_id, dark_id) = {
        let mut tx = store.tx();
        let a = tx.create();
        let l = tx.create();
        let d = tx.create();
        tx.edit::<Visual>(a).color_scheme(ColorSchemeHint::Auto);
        tx.edit::<Visual>(l).color_scheme(ColorSchemeHint::Light);
        tx.edit::<Visual>(d).color_scheme(ColorSchemeHint::Dark);
        tx.commit_into(&mut changes);
        (a, l, d)
    };
    let mut out = String::new();
    write_store_node_css(&store, auto_id, true, &mut out);
    assert!(!out.contains("color-scheme:"), "Auto omits color-scheme: {out}");
    out.clear();
    write_store_node_css(&store, light_id, true, &mut out);
    assert!(out.contains("color-scheme:light;"), "{out}");
    out.clear();
    write_store_node_css(&store, dark_id, true, &mut out);
    assert!(out.contains("color-scheme:dark;"), "{out}");

    // RowPatch overrides must emit `inherit` for Auto so parent color-scheme is preserved.
    for (hint, expected) in [
        (ColorSchemeHint::Auto, "color-scheme:inherit;"),
        (ColorSchemeHint::Light, "color-scheme:light;"),
        (ColorSchemeHint::Dark, "color-scheme:dark;"),
    ] {
        let patch = RowPatch::new().with(Visual::COLOR_SCHEME, hint);
        let mut words = Vec::new();
        assert!(patch.write_words(&mut words));
        let view = RowPatchView::from_words(&words).expect("valid RowPatchView");
        out.clear();
        write_row_patch_view_decls(view, None, &mut out);
        assert_eq!(out, expected, "RowPatch color_scheme({hint:?})");
    }
}

#[test]
fn base_reset_css_two_tier_forced_colors_and_transparent_border_emission() {
    use nativeview_backend_web::css::write_store_node_css;
    use nativeview_store::{ChangeSet, NodeStore, Rgba};
    use nativeview_tables::tables::{register_core_tables, Visual};

    let base_layer_start = NV_BASE_RESET_CSS
        .find("@layer nv-base{")
        .expect("@layer nv-base start");
    let unlayered_dialog = NV_BASE_RESET_CSS
        .find(".nv:is(dialog:not([open])")
        .expect("unlayered section start");
    let base_layer = &NV_BASE_RESET_CSS[base_layer_start..unlayered_dialog];
    let unlayered = &NV_BASE_RESET_CSS[unlayered_dialog..];

    // Tier 1 inside `@layer nv-base`: system colors only (zero geometry change on toggle).
    let tier1_start = base_layer
        .find("@media (forced-colors:active){")
        .expect("tier-1 forced-colors block");
    let tier1 = &base_layer[tier1_start..];
    assert!(tier1.contains("{border-color:ButtonBorder}"));
    assert!(tier1.contains("{border-color:FieldText;background:Field;color:FieldText}"));
    assert!(tier1.contains("{border-color:CanvasText;background:Canvas;color:CanvasText}"));
    assert!(
        tier1.contains(".nv[data-slot=\"popover-arrow\"],.nv[data-slot=\"tooltip-arrow\"]"),
        "tier-1 forced-colors baseline must map popover-arrow and tooltip-arrow to Canvas/CanvasText"
    );
    // Geometry guard: a border shorthand/width here would add a border to border-less
    // `[role=button]` wrappers (e.g. the Tooltip trigger) and jump layout when forced colors toggles.
    for forbidden in ["border:", "border-width", "border-style", "outline:"] {
        assert!(
            !tier1.contains(forbidden),
            "tier-1 forced-colors baseline must not set `{forbidden}` (layout jump on toggle)"
        );
    }

    // Tier 2 unlayered: focus ring, checked/selected Highlight, dashed LinkText invalid, disabled GrayText, SVG/canvas.
    assert!(unlayered.contains("@media (forced-colors:active){"));
    assert!(unlayered.contains("outline:2px solid Highlight!important;outline-offset:2px!important"));
    let checked_rule = ":where(.nv[role=\"checkbox\"][aria-checked=\"true\"] > .nv:first-child,.nv[role=\"checkbox\"][aria-checked=\"mixed\"] > .nv:first-child,.nv[role=\"switch\"][aria-checked=\"true\"] > .nv:first-child){border-color:Highlight!important}";
    let selected_rule = ":where(.nv[aria-selected=\"true\"],.nv[aria-pressed=\"true\"]){border-color:Highlight!important}";
    let invalid_rule = ":where(input.nv[aria-invalid=\"true\"],textarea.nv[aria-invalid=\"true\"]){border-width:2px!important;border-style:dashed!important;border-color:LinkText!important}";
    let slider_rail_rule = ":where(.nv[data-slot=\"slider-rail\"],.nv[data-slot=\"range-slider-rail\"]){forced-color-adjust:none!important;background:Canvas!important;border-color:CanvasText!important}";
    let slider_fill_rule = ":where(.nv[data-slot=\"slider-fill\"],.nv[data-slot=\"range-slider-fill\"]){forced-color-adjust:none!important;background:Highlight!important;border-color:Highlight!important}";
    let slider_thumb_rule = ":where(.nv[data-slot=\"slider-thumb\"],.nv[data-slot=\"range-slider-thumb-low\"],.nv[data-slot=\"range-slider-thumb-high\"]){forced-color-adjust:none!important;background:Canvas!important;border-color:Highlight!important}";
    let spinner_ring_rule = ":where(.nv[data-slot=\"spinner-ring\"]){forced-color-adjust:none!important;border-color:CanvasText!important;border-top-color:Highlight!important}";
    let skeleton_line_rule = ":where(.nv[data-slot=\"skeleton-line\"]){border-color:GrayText!important}";
    let hold_fill_rule = ":where(.nv[data-slot=\"hold-to-confirm-fill\"]){forced-color-adjust:none!important;opacity:1!important;background:transparent!important;border-bottom:3px solid Highlight!important;border-inline-end-color:Highlight!important}";
    let slider_disabled_fill_rule = ":where(.nv[aria-disabled=\"true\"] .nv[data-slot=\"slider-fill\"],.nv[aria-disabled=\"true\"] .nv[data-slot=\"range-slider-fill\"]){background:GrayText!important;border-color:GrayText!important}";
    let hold_disabled_fill_rule = ":where(.nv[aria-disabled=\"true\"] .nv[data-slot=\"hold-to-confirm-fill\"]){background:transparent!important;border-color:GrayText!important}";
    let svg_rule = ":where(svg.nv){color:CanvasText!important}";
    let btn_svg_rule = ":where(button.nv svg.nv){color:ButtonText!important}";
    let link_svg_rule = ":where(a.nv svg.nv){color:LinkText!important}";
    let disabled_rule = ":where(button.nv:disabled,button.nv:disabled svg.nv,input.nv:disabled,textarea.nv:disabled,.nv[aria-disabled=\"true\"],.nv[aria-disabled=\"true\"] .nv,.nv:has(> input.nv:disabled,> textarea.nv:disabled) > .nv){opacity:1!important;color:GrayText!important;border-color:GrayText!important}";
    let checked_pos = unlayered
        .find(checked_rule)
        .expect("checked rule with uniform :where() 0,0,0 specificity");
    let selected_pos = unlayered
        .find(selected_rule)
        .expect("selected/pressed rule with uniform :where() 0,0,0 specificity");
    let invalid_pos = unlayered
        .find(invalid_rule)
        .expect("invalid rule with uniform :where() 0,0,0 specificity");
    let slider_rail_pos = unlayered
        .find(slider_rail_rule)
        .expect("slider rail forced-colors rule");
    let slider_fill_pos = unlayered
        .find(slider_fill_rule)
        .expect("slider fill forced-colors rule");
    let slider_thumb_pos = unlayered
        .find(slider_thumb_rule)
        .expect("slider thumb forced-colors rule");
    let spinner_ring_pos = unlayered
        .find(spinner_ring_rule)
        .expect("spinner ring forced-colors rule");
    let skeleton_line_pos = unlayered
        .find(skeleton_line_rule)
        .expect("skeleton line forced-colors rule");
    let hold_fill_pos = unlayered
        .find(hold_fill_rule)
        .expect("hold-to-confirm fill forced-colors rule");
    let slider_disabled_fill_pos = unlayered
        .find(slider_disabled_fill_rule)
        .expect("disabled slider fill GrayText rule");
    let hold_disabled_fill_pos = unlayered
        .find(hold_disabled_fill_rule)
        .expect("disabled hold-to-confirm fill GrayText rule");
    let svg_pos = unlayered
        .find(svg_rule)
        .expect("svg CanvasText rule with uniform :where() 0,0,0 specificity");
    let btn_svg_pos = unlayered
        .find(btn_svg_rule)
        .expect("button svg ButtonText rule with uniform :where() 0,0,0 specificity");
    let link_svg_pos = unlayered
        .find(link_svg_rule)
        .expect("link svg LinkText rule with uniform :where() 0,0,0 specificity");
    let disabled_pos = unlayered
        .find(disabled_rule)
        .expect("disabled GrayText rule with uniform :where() 0,0,0 specificity");
    assert!(
        svg_pos < btn_svg_pos && btn_svg_pos < link_svg_pos,
        "button/link SVG color rules must follow generic svg.nv rule at equal specificity"
    );
    assert!(
        disabled_pos > checked_pos
            && disabled_pos > selected_pos
            && disabled_pos > invalid_pos
            && disabled_pos > slider_rail_pos
            && disabled_pos > slider_fill_pos
            && disabled_pos > slider_thumb_pos
            && disabled_pos > spinner_ring_pos
            && disabled_pos > skeleton_line_pos
            && disabled_pos > hold_fill_pos
            && disabled_pos > link_svg_pos
            && slider_disabled_fill_pos > disabled_pos
            && hold_disabled_fill_pos > disabled_pos,
        "disabled GrayText rules MUST follow enabled slider/checked/selected/invalid/SVG rules at equal (0,0,0) specificity so disabled controls always render GrayText"
    );
    assert!(unlayered.contains("dialog.nv::backdrop,.nv[data-nv-plain-popover=\"modal\"]::backdrop,.nv[data-nv-plain-popover][aria-modal=\"true\"]::backdrop{background:Canvas;opacity:.75}"));
    assert!(unlayered.contains("svg.nv{forced-color-adjust:auto}"));
    assert!(unlayered.contains("canvas.nv,[data-nv-preserve-color]{forced-color-adjust:none}"));

    // Transparent border with `border_width > 0` emits `border:<w>px solid transparent;` for zero-jump layout parity.
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let id = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Visual>(n)
            .border_width(1.0)
            .border_color(Rgba::TRANSPARENT);
        tx.commit_into(&mut changes);
        n
    };
    let mut css = String::new();
    write_store_node_css(&store, id, true, &mut css);
    assert!(
        css.contains("border:1px solid transparent;"),
        "expected transparent border CSS declaration, got: {css}"
    );
}

struct XorShift64(u64);
impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

#[test]
fn css_conditions_and_complementary_negations() {
    assert_eq!(color_scheme_as_css(ColorScheme::Light), "light");
    assert_eq!(color_scheme_as_css(ColorScheme::Dark), "dark");
    assert_eq!(color_scheme_negated_css(ColorScheme::Light), "dark");
    assert_eq!(color_scheme_negated_css(ColorScheme::Dark), "light");

    let bad_scheme = MediaQuery {
        color_scheme: 9,
        ..MediaQuery::EMPTY
    };
    let mut s = String::new();
    assert!(!write_media_css_condition(&bad_scheme, &mut s));

    let cases: &[(MediaQuery, &str, &[&str])] = &[
        (
            MediaQuery::min_width(960),
            "(960px <= width)",
            &["(width < 960px)"],
        ),
        (
            MediaQuery::max_width(959),
            "(width < 960px)",
            &["(960px <= width)"],
        ),
        (
            MediaQuery::width_range(600, 1023),
            "(600px <= width < 1024px)",
            &["(width < 600px)", "(1024px <= width)"],
        ),
        (
            MediaQuery::compact(),
            "(width < 600px)",
            &["(600px <= width)"],
        ),
        (
            MediaQuery::medium(),
            "(600px <= width < 1024px)",
            &["(width < 600px)", "(1024px <= width)"],
        ),
        (
            MediaQuery::expanded(),
            "(1024px <= width)",
            &["(width < 1024px)"],
        ),
        (
            MediaQuery::not_compact(),
            "(600px <= width)",
            &["(width < 600px)"],
        ),
        (
            MediaQuery::dark(),
            "(prefers-color-scheme:dark)",
            &["(prefers-color-scheme:light)"],
        ),
        (
            MediaQuery::light(),
            "(prefers-color-scheme:light)",
            &["(prefers-color-scheme:dark)"],
        ),
        (
            MediaQuery::reduced_motion(),
            "(prefers-reduced-motion:reduce)",
            &["(prefers-reduced-motion:no-preference)"],
        ),
        (
            MediaQuery::coarse_pointer(),
            "(pointer:coarse)",
            &["(pointer:fine)"],
        ),
        (
            MediaQuery::min_width(1200)
                .and_color_scheme(ColorScheme::Dark)
                .and_reduced_motion(false)
                .and_pointer(MediaPointer::Fine),
            "(1200px <= width) and (prefers-color-scheme:dark) and (prefers-reduced-motion:no-preference) and (pointer:fine)",
            &[
                "(width < 1200px)",
                "(prefers-color-scheme:light)",
                "(prefers-reduced-motion:reduce)",
                "(pointer:coarse)",
            ],
        ),
    ];

    for (q, expected_css, expected_neg) in cases {
        let mut css = String::new();
        assert!(write_media_css_condition(q, &mut css), "expected css for {q:?}");
        assert_eq!(css, *expected_css);

        let mut neg = Vec::new();
        write_negated_media_css_conditions(q, &mut neg);
        let neg_refs: Vec<&str> = neg.iter().map(String::as_str).collect();
        assert_eq!(neg_refs, *expected_neg);
    }

    let mut neg_zero = Vec::new();
    write_negated_media_css_conditions(&MediaQuery::min_width(0), &mut neg_zero);
    assert!(neg_zero.is_empty());

    let mut neg_max = Vec::new();
    write_negated_media_css_conditions(&MediaQuery::max_width(u16::MAX), &mut neg_max);
    assert_eq!(neg_max, vec!["(65536px <= width)"]);

    let mut empty_css = String::new();
    assert!(!write_media_css_condition(&MediaQuery::EMPTY, &mut empty_css));
    assert!(empty_css.is_empty());
    let mut empty_neg = Vec::new();
    write_negated_media_css_conditions(&MediaQuery::EMPTY, &mut empty_neg);
    assert!(empty_neg.is_empty());

    let impossible = MediaQuery::width_range(1000, 500);
    assert!(!impossible.is_valid());
    let mut imp_css = String::new();
    assert!(!write_media_css_condition(&impossible, &mut imp_css));
    assert!(imp_css.is_empty());
    let mut imp_neg = Vec::new();
    write_negated_media_css_conditions(&impossible, &mut imp_neg);
    assert_eq!(imp_neg, vec!["all"]);
}

#[test]
fn randomized_negated_css_conditions_match_exact_de_morgan_complement() {
    let mut rng = XorShift64(0x517C_C1B7_2722_0A95);

    fn eval_single_css_clause(clause: &str, env: &MediaEnv) -> bool {
        if clause == "all" {
            return true;
        }
        if clause.contains("width") {
            let inner = clause.trim_start_matches('(').trim_end_matches(')');
            let px = |t: &str| t.trim().trim_end_matches("px").parse::<f32>().unwrap();
            let (lower, rest) = match inner.split_once(" <= ") {
                Some((l, r)) => (Some(px(l)), r),
                None => (None, inner),
            };
            let upper = rest.split_once(" < ").map(|(_, u)| px(u));
            return lower.is_none_or(|l| env.width_pt >= l)
                && upper.is_none_or(|u| env.width_pt < u);
        }
        match clause {
            "(prefers-color-scheme:dark)" => env.dark_mode,
            "(prefers-color-scheme:light)" => !env.dark_mode,
            "(prefers-reduced-motion:reduce)" => env.reduced_motion,
            "(prefers-reduced-motion:no-preference)" => !env.reduced_motion,
            "(pointer:coarse)" => env.coarse_pointer,
            "(pointer:fine)" => !env.coarse_pointer,
            other => panic!("unexpected clause: {other}"),
        }
    }

    for _ in 0..1_000 {
        let mut q = MediaQuery::EMPTY;
        if rng.next().is_multiple_of(2) {
            q = q.and_min_width((rng.next() % 1800) as u16);
        }
        if rng.next().is_multiple_of(2) {
            q = q.and_max_width((rng.next() % 1800) as u16);
        }
        match rng.next() % 3 {
            1 => q = q.and_color_scheme(ColorScheme::Light),
            2 => q = q.and_color_scheme(ColorScheme::Dark),
            _ => {}
        }
        match rng.next() % 3 {
            1 => q = q.and_reduced_motion(true),
            2 => q = q.and_reduced_motion(false),
            _ => {}
        }
        match rng.next() % 3 {
            1 => q = q.and_pointer(MediaPointer::Fine),
            2 => q = q.and_pointer(MediaPointer::Coarse),
            _ => {}
        }

        let env = MediaEnv {
            // Continuous widths: range syntax has no fractional dead zone to dodge.
            width_pt: (rng.next() % 2_000_000) as f32 / 1000.0,
            height_pt: 900.0,
            dark_mode: rng.next().is_multiple_of(2),
            reduced_motion: rng.next().is_multiple_of(2),
            coarse_pointer: rng.next().is_multiple_of(2),
            ..MediaEnv::default()
        };

        let mut neg = Vec::new();
        write_negated_media_css_conditions(&q, &mut neg);
        let hidden_by_css = neg.iter().any(|c| eval_single_css_clause(c, &env));
        assert_eq!(
            !hidden_by_css,
            q.matches(&env),
            "De Morgan mismatch for q={q:?}, env={env:?}, neg={neg:?}"
        );
    }
}
