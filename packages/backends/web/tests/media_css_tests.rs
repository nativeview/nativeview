//! CSS `@media` condition and De Morgan negation tests for `nve_backend_web::media_css`, and the
//! base reset's native overlay rules.

use nve_abi::ColorScheme;
use nve_backend_web::media_css::{
    color_scheme_as_css, color_scheme_negated_css, write_media_css_condition,
    write_negated_media_css_conditions,
};
use nve_backend_web::NVE_BASE_RESET_CSS;
use nve_tables::media::{MediaEnv, MediaPointer, MediaQuery};

#[test]
fn base_reset_css_hides_closed_dialog_and_popover_without_hiding_open_states() {
    assert!(
        NVE_BASE_RESET_CSS
            .contains(".nve:is(dialog:not([open]),[popover]:not(:popover-open)){display:none}"),
        "base reset must keep UA display:none on closed <dialog> and [popover]: {NVE_BASE_RESET_CSS}"
    );
    assert!(NVE_BASE_RESET_CSS.contains("dialog.nve::backdrop{"), "dialog::backdrop styled");
    // Open dialogs and open popovers must never be hidden unconditionally.
    for forbidden in ["dialog[open]{display:none", ":popover-open{display:none", "dialog{display:none"] {
        assert!(!NVE_BASE_RESET_CSS.contains(forbidden), "{forbidden}");
    }
}

#[test]
fn base_reset_css_two_tier_forced_colors_and_transparent_border_emission() {
    use nve_backend_web::css::write_store_node_css;
    use nve_store::{ChangeSet, NodeStore, Rgba};
    use nve_tables::tables::{register_core_tables, Visual};

    let base_layer_start = NVE_BASE_RESET_CSS
        .find("@layer nve-base{")
        .expect("@layer nve-base start");
    let unlayered_dialog = NVE_BASE_RESET_CSS
        .find(".nve:is(dialog:not([open])")
        .expect("unlayered section start");
    let base_layer = &NVE_BASE_RESET_CSS[base_layer_start..unlayered_dialog];
    let unlayered = &NVE_BASE_RESET_CSS[unlayered_dialog..];

    // Tier 1 inside `@layer nve-base`: system colors only (zero geometry change on toggle).
    let tier1_start = base_layer
        .find("@media (forced-colors:active){")
        .expect("tier-1 forced-colors block");
    let tier1 = &base_layer[tier1_start..];
    assert!(tier1.contains("{border-color:ButtonBorder}"));
    assert!(tier1.contains("{border-color:FieldText;background:Field;color:FieldText}"));
    assert!(tier1.contains("{border-color:CanvasText;background:Canvas;color:CanvasText}"));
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
    assert!(unlayered.contains("outline:2px solid Highlight;outline-offset:2px"));
    let checked_rule = ":where(.nve[role=\"checkbox\"][aria-checked=\"true\"] > .nve:first-child,.nve[role=\"checkbox\"][aria-checked=\"mixed\"] > .nve:first-child,.nve[role=\"switch\"][aria-checked=\"true\"] > .nve:first-child){border-color:Highlight}";
    let selected_rule = ":where(.nve[aria-selected=\"true\"],.nve[aria-pressed=\"true\"]){border-color:Highlight}";
    let invalid_rule = ":where(input.nve[aria-invalid=\"true\"],textarea.nve[aria-invalid=\"true\"]){border-width:2px;border-style:dashed;border-color:LinkText}";
    let disabled_rule = ":where(button.nve:disabled,input.nve:disabled,textarea.nve:disabled,.nve[aria-disabled=\"true\"],.nve[aria-disabled=\"true\"] .nve,.nve:has(> input.nve:disabled,> textarea.nve:disabled) > .nve){opacity:1!important;color:GrayText;border-color:GrayText}";
    let checked_pos = unlayered
        .find(checked_rule)
        .expect("checked rule with uniform :where() 0,0,0 specificity");
    let selected_pos = unlayered
        .find(selected_rule)
        .expect("selected/pressed rule with uniform :where() 0,0,0 specificity");
    let invalid_pos = unlayered
        .find(invalid_rule)
        .expect("invalid rule with uniform :where() 0,0,0 specificity");
    let disabled_pos = unlayered
        .find(disabled_rule)
        .expect("disabled GrayText rule with uniform :where() 0,0,0 specificity");
    assert!(
        disabled_pos > checked_pos && disabled_pos > selected_pos && disabled_pos > invalid_pos,
        "disabled GrayText rule MUST follow checked/selected/invalid at equal (0,0,0) specificity so disabled controls always render GrayText"
    );
    assert!(unlayered.contains("dialog.nve::backdrop{background:Canvas;opacity:.75}"));
    assert!(unlayered.contains("svg.nve{forced-color-adjust:auto}"));
    assert!(unlayered.contains("canvas.nve,[data-nve-preserve-color]{forced-color-adjust:none}"));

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
