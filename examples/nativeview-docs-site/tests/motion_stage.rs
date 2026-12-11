//! Headless behavioral tests for the Motion interactive stage (`module-motion`) on
//! `/docs/modules/motion`: preset switching, `LayoutProjection` spring updates, FLIP chip
//! reordering and expansion, shared-element `layout_id` handoffs, and reduced-motion parity.

mod support;

use nativeview_abi::Key64;
use nativeview_docs::ZOOM_LAYOUT_GROUP;
use nativeview_motion::projection::read_layout_projection;
use nativeview_motion::{LayoutAnimMode, SpringSpec};
use nativeview_tables::tables::DebugId;
use support::InteractiveHarness;

fn chip_order(h: &InteractiveHarness) -> Vec<String> {
    let grid = h.find("pg-mod-motion-grid");
    let store = h.surface.store();
    store
        .children(grid)
        .iter()
        .filter_map(|&id| store.try_row::<DebugId>(id).map(|d| d.test_id().to_owned()))
        .collect()
}

fn motion_scoped(local: &str) -> Key64 {
    Key64::of(ZOOM_LAYOUT_GROUP)
        .combine(Key64::of("motion-stage"))
        .combine(Key64::of(local))
}

#[test]
fn presets_update_readout_parameters_and_flip_spring() {
    let mut h = InteractiveHarness::mount("/docs/modules/motion");

    assert!(h.maybe_find("docs-stage-module-motion").is_some());
    assert!(h.maybe_find("pg-mod-motion-root").is_some());
    assert!(h.text_of("pg-mod-motion-readout").contains("Snappy"));
    assert_eq!(h.text_of("pg-mod-motion-stiffness-val"), "400");
    assert_eq!(h.text_of("pg-mod-motion-damping-val"), "30");
    assert_eq!(h.text_of("pg-mod-motion-mass-val"), "1.0");

    // Active preset pill uses a scoped shared-element layout_id.
    let pill = h.find("pg-mod-motion-preset-pill");
    let pill_proj = read_layout_projection(h.surface.store(), pill).expect("preset pill projection");
    assert_eq!(pill_proj.layout_id, motion_scoped("motion-preset-pill"));

    // Switch through Gentle, Bouncy, Stiff and verify sliders + FLIP chip spring track it.
    for (id, name, spec) in [
        ("pg-mod-motion-preset-gentle", "Gentle", SpringSpec::gentle()),
        ("pg-mod-motion-preset-bouncy", "Bouncy", SpringSpec::bouncy()),
        ("pg-mod-motion-preset-stiff", "Stiff", SpringSpec::stiff()),
    ] {
        h.press(id);
        let readout = h.text_of("pg-mod-motion-readout");
        assert!(readout.contains(name), "expected {name} in {readout}");
        assert_eq!(
            h.text_of("pg-mod-motion-stiffness-val"),
            format!("{:.0}", spec.stiffness)
        );
        assert_eq!(
            h.text_of("pg-mod-motion-damping-val"),
            format!("{:.0}", spec.damping)
        );

        let chip = h.find("pg-mod-motion-chip-0");
        let chip_proj = read_layout_projection(h.surface.store(), chip).expect("chip FLIP projection");
        assert_eq!(chip_proj.mode, LayoutAnimMode::Bounds);
        let chip_spring = chip_proj.spring.expect("chip spring spec");
        assert!((chip_spring.stiffness - spec.stiffness).abs() < 0.1);
        assert!((chip_spring.damping - spec.damping).abs() < 0.1);
    }
}

#[test]
fn flip_grid_reorders_expands_and_honors_reduced_motion() {
    let mut h = InteractiveHarness::mount("/docs/modules/motion");

    // 4-step clockwise FLIP rotation cycles chip order cleanly back to start with no redundant subtitle.
    assert!(h.maybe_find("pg-mod-motion-flip-status").is_none());
    assert_eq!(
        chip_order(&h),
        [
            "pg-mod-motion-chip-0",
            "pg-mod-motion-chip-1",
            "pg-mod-motion-chip-2",
            "pg-mod-motion-chip-3",
        ]
    );
    h.press("pg-mod-motion-reorder");
    assert_eq!(
        chip_order(&h),
        [
            "pg-mod-motion-chip-3",
            "pg-mod-motion-chip-0",
            "pg-mod-motion-chip-1",
            "pg-mod-motion-chip-2",
        ]
    );
    h.press("pg-mod-motion-reorder");
    assert_eq!(
        chip_order(&h),
        [
            "pg-mod-motion-chip-2",
            "pg-mod-motion-chip-3",
            "pg-mod-motion-chip-0",
            "pg-mod-motion-chip-1",
        ]
    );
    h.press("pg-mod-motion-reorder");
    h.press("pg-mod-motion-reorder");
    assert_eq!(
        chip_order(&h),
        [
            "pg-mod-motion-chip-0",
            "pg-mod-motion-chip-1",
            "pg-mod-motion-chip-2",
            "pg-mod-motion-chip-3",
        ]
    );

    // Clicking a chip expands it and mounts the shared focus pill; switching chips moves it.
    assert!(h.maybe_find("pg-mod-motion-chip-focus").is_none());
    h.press("pg-mod-motion-chip-1");
    assert_eq!(h.text_of("pg-mod-motion-flip-status"), "Expanded: Decay");
    let focus = h.find("pg-mod-motion-chip-focus");
    let focus_proj = read_layout_projection(h.surface.store(), focus).expect("chip focus layout_id");
    assert_eq!(focus_proj.layout_id, motion_scoped("motion-chip-focus"));

    h.press("pg-mod-motion-chip-3");
    assert_eq!(h.text_of("pg-mod-motion-flip-status"), "Expanded: Group");
    h.press("pg-mod-motion-chip-3");
    assert!(h.maybe_find("pg-mod-motion-flip-status").is_none());

    // Detents & impulse buttons remain interactive without panics.
    h.press("pg-mod-motion-detent-0");
    h.press("pg-mod-motion-trigger");
    h.press("pg-mod-motion-puck");

    // Reduced-motion toggle switches readout, disables FLIP bounds projection, and restores cleanly.
    assert_eq!(h.text_of("pg-mod-motion-reduced"), "Motion");
    h.press("pg-mod-motion-reduced");
    assert_eq!(h.text_of("pg-mod-motion-reduced"), "Reduced");
    assert!(h.text_of("pg-mod-motion-readout").contains("Reduced motion"));
    let chip_reduced_mode = read_layout_projection(h.surface.store(), h.find("pg-mod-motion-chip-0"))
        .map_or(LayoutAnimMode::None, |p| p.mode);
    assert_eq!(chip_reduced_mode, LayoutAnimMode::None);

    h.press("pg-mod-motion-reduced");
    assert_eq!(h.text_of("pg-mod-motion-reduced"), "Motion");
    let chip_restored = read_layout_projection(h.surface.store(), h.find("pg-mod-motion-chip-0"))
        .expect("chip projection restored");
    assert_eq!(chip_restored.mode, LayoutAnimMode::Bounds);
}

#[test]
fn persistent_motion_stage_preserves_state_and_adapts_focus_across_sibling_routes() {
    let mut h = InteractiveHarness::mount("/docs/modules/motion");

    // Mutate live state on Overview: pick Bouncy and rotate FLIP chips once.
    h.press("pg-mod-motion-preset-bouncy");
    assert!(h.text_of("pg-mod-motion-readout").contains("Bouncy"));
    h.press("pg-mod-motion-reorder");
    let rotated = [
        "pg-mod-motion-chip-3",
        "pg-mod-motion-chip-0",
        "pg-mod-motion-chip-1",
        "pg-mod-motion-chip-2",
    ];
    assert_eq!(chip_order(&h), rotated);

    // Navigate via sidebar to Getting Started (Springs, Transitions & Keyframes):
    // Bouncy spring & rotated FLIP order survive, focus adapts to Spring, and no duplicate
    // StageActionStrip is rendered inside the motion stage.
    h.press("docs-nav-modules-motion-getting-started");
    assert!(
        h.text_of("pg-mod-motion-readout").contains("Bouncy"),
        "spring preset must persist across sibling motion routes"
    );
    assert_eq!(chip_order(&h), rotated, "FLIP chip order must persist across sibling routes");
    assert_eq!(h.text_of("pg-mod-motion-chapter-badge"), "Focus · Spring");
    assert_eq!(h.text_of("pg-mod-motion-flip-status"), "Expanded: Spring");
    assert!(
        h.maybe_find("docs-stage-actions").is_none(),
        "motion stage must not duplicate StageActionStrip pills above its own controls"
    );

    h.press("pg-mod-motion-preset-gentle");
    assert!(h.text_of("pg-mod-motion-readout").contains("Gentle"));

    // Navigate to Presence, Layout & Shared Elements: Gentle survives, focus adapts to FLIP.
    h.press("docs-nav-modules-motion-layout-and-presence");
    assert!(h.text_of("pg-mod-motion-readout").contains("Gentle"));
    assert_eq!(h.text_of("pg-mod-motion-chapter-badge"), "Focus · FLIP");
    assert_eq!(h.text_of("pg-mod-motion-flip-status"), "Expanded: FLIP");

    // Navigate to Reduced Motion, Platforms & Headless Testing: focus adapts to Group.
    h.press("docs-nav-modules-motion-testing-and-platforms");
    assert_eq!(h.text_of("pg-mod-motion-chapter-badge"), "Focus · Group");
    assert_eq!(h.text_of("pg-mod-motion-flip-status"), "Expanded: Group");
    h.press("pg-mod-motion-reduced");
    assert_eq!(h.text_of("pg-mod-motion-reduced"), "Reduced");
}
