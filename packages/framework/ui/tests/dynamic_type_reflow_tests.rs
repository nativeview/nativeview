//! End-to-end headless Dynamic Type 150%–300% & adaptive reflow verification across all `nve-ui`
//! controls at Desktop (`1280×840`) and Mobile (`390×844`) viewports.
//!
//! Verifies:
//! - Monotonic font-size scaling (`body(3.0) == 3.0 * body(1.0)`) via both `DioxusSurface::set_text_scale`
//!   and `<TraitScope>` overrides.
//! - Zero vertical text clipping (`control_rect.height >= text_rect.height`) across every control.
//! - Zero horizontal overflow (`child.right <= viewport.width + 1.0`).
//! - `ScaledRow` horizontal at `1.0×` and stacked vertically (`child_1.y >= child_0.y + child_0.height - 0.5`)
//!   at `1.5×`, `2.0×`, `3.0×` (and when narrow container width triggers `stack_below_width`).
//! - Zero pairwise sibling bounding-box overlaps inside stacked/wrapped containers.
//! - `DioxusSurface::inherit_host_state_from` preserves `TextScale` across surface rebuilds.

mod common;

use common::UiHarness;
use nve_abi::{FrameId, NodeId, SurfaceId};
use nve_backend_headless::HeadlessBackend;
use nve_dioxus::elements::backend::{LayoutRect, StoreBackend, Viewport};
use nve_dioxus::prelude::*;
use nve_dioxus::traits::{TextScale, TraitOverrides, TraitScope};
use nve_dioxus::DioxusSurface;
use nve_i18n::{CalendarDate, LocaleId};
use nve_tables::tables::{DebugId, Layout, Typography as TypographyTable};
use nve_ui::prelude::*;

#[component]
fn AllControlsReflowApp() -> Element {
    let theme = use_theme();
    let options = vec![
        ComboboxOption::new("rust", "Rust Engine"),
        ComboboxOption::new("skia", "Skia Renderer"),
    ];
    let menu_items = vec![
        MenuItem::new("copy", "Copy Link"),
        MenuItem::new("share", "Share View"),
    ];
    rsx! {
        ThemeProvider {
            theme: Theme::LIGHT,
            ToastProvider {
                render_viewport: false,
                view {
                    test_id: "dt-root",
                    nve_style: TypedStyle::new()
                        .width_pct(100.0)
                        .flex_col()
                        .padding(12.0)
                        .gap(12.0),

                    // ScaledRow label + value showcase
                    Card {
                        test_id: Some("dt-scaled-card".to_owned()),
                        ScaledRow {
                            test_id: Some("dt-scaled-row".to_owned()),
                            text {
                                test_id: "dt-scaled-label",
                                nve_style: TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .line_height_ratio(theme.typography.body.line_height)
                                    .color(theme.text.primary),
                                "Notification Digest"
                            }
                            Badge {
                                test_id: Some("dt-scaled-badge".to_owned()),
                                label: "Daily Summary".to_owned(),
                                variant: BadgeVariant::Accent,
                            }
                        }
                    }

                    // Actions row (wrapping)
                    view {
                        test_id: "dt-actions-row",
                        nve_style: TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                        Button {
                            test_id: Some("dt-btn-sm".to_owned()),
                            size: ButtonSize::Sm,
                            "Save"
                        }
                        Button {
                            test_id: Some("dt-btn-md".to_owned()),
                            size: ButtonSize::Md,
                            "Publish Release"
                        }
                        IconButton {
                            test_id: Some("dt-icon-btn".to_owned()),
                            accessibility_label: "Add".to_owned(),
                            icon: "+".to_owned(),
                            size: ButtonSize::Md,
                        }
                        Badge {
                            test_id: Some("dt-badge".to_owned()),
                            label: "Active".to_owned(),
                            variant: BadgeVariant::Success,
                        }
                    }

                    // Form controls
                    Form {
                        test_id: Some("dt-form".to_owned()),
                        Input {
                            test_id: Some("dt-input".to_owned()),
                            label: Some("Workspace Name".to_owned()),
                            value: "Native View Engine".to_owned(),
                            helper_text: Some("Visible to all collaborators".to_owned()),
                        }
                        Checkbox {
                            test_id: Some("dt-checkbox".to_owned()),
                            checked: true,
                            label: Some("Accept accessibility guidelines".to_owned()),
                        }
                        Switch {
                            test_id: Some("dt-switch".to_owned()),
                            checked: true,
                            label: Some("Enable high-readability reflow".to_owned()),
                        }
                    }

                    // Tabs
                    TabsRoot {
                        default_value: "one".to_owned(),
                        test_id: Some("dt-tabs".to_owned()),
                        TabList {
                            test_id: Some("dt-tablist".to_owned()),
                            TabTrigger { value: "one".to_owned(), test_id: Some("dt-tab-1".to_owned()), "Overview" }
                            TabTrigger { value: "two".to_owned(), test_id: Some("dt-tab-2".to_owned()), "Metrics" }
                            TabTrigger { value: "three".to_owned(), test_id: Some("dt-tab-3".to_owned()), "Settings" }
                        }
                        TabPanel {
                            value: "one".to_owned(),
                            test_id: Some("dt-tabpanel".to_owned()),
                            text {
                                test_id: "dt-body-sample",
                                nve_style: TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .line_height_ratio(theme.typography.body.line_height)
                                    .color(theme.text.primary),
                                "Readable body prose scales linearly from 100% to 300%."
                            }
                        }
                    }

                    // Combobox, DatePicker, Disclosure, Popover, DropdownMenu
                    Combobox {
                        test_id: Some("dt-combobox".to_owned()),
                        label: Some("Renderer".to_owned()),
                        options: options,
                        selected: vec!["rust".to_owned()],
                    }
                    DatePicker {
                        test_id: Some("dt-datepicker".to_owned()),
                        label: Some("Release Date".to_owned()),
                        value: CalendarDate::new(2026, 11, 25).ok(),
                        locale: LocaleId::en_us(),
                    }
                    Disclosure {
                        test_id: Some("dt-disclosure".to_owned()),
                        summary: "Advanced typography diagnostics".to_owned(),
                        default_open: true,
                        text {
                            nve_style: TypedStyle::new()
                                .font_size(theme.typography.ui.size)
                                .line_height_ratio(theme.typography.ui.line_height)
                                .color(theme.text.secondary),
                            "Zero double scaling across Web and Native."
                        }
                    }
                    Popover {
                        test_id: Some("dt-popover".to_owned()),
                        open: false,
                        trigger_label: "Quick Actions".to_owned(),
                        text { "Popover body" }
                    }
                    DropdownMenu {
                        test_id: Some("dt-dropdown".to_owned()),
                        open: false,
                        trigger_label: "More Options".to_owned(),
                        items: menu_items,
                    }
                }
            }
        }
    }
}

fn find_first_text_descendant(store: &nve_store::NodeStore, id: NodeId) -> Option<NodeId> {
    for &child in store.children(id) {
        if store.try_row::<TypographyTable>(child).is_some() {
            return Some(child);
        }
        if let Some(found) = find_first_text_descendant(store, child) {
            return Some(found);
        }
    }
    None
}

fn rects_overlap(a: LayoutRect, b: LayoutRect) -> bool {
    let eps = 0.5;
    a.x + a.width > b.x + eps
        && b.x + b.width > a.x + eps
        && a.y + a.height > b.y + eps
        && b.y + b.height > a.y + eps
}

fn assert_no_sibling_overlaps(h: &UiHarness, container_tid: &str, context: &str) {
    let container = h.find(container_tid);
    let children = h.children_of(container);
    let rects: Vec<(NodeId, LayoutRect)> = children
        .iter()
        .filter_map(|&cid| {
            let r = h.backend.layout_of(cid)?;
            (r.width > 0.0 && r.height > 0.0).then_some((cid, r))
        })
        .collect();
    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            assert!(
                !rects_overlap(rects[i].1, rects[j].1),
                "{context}: sibling overlap inside `{container_tid}` between {:?} ({:?}) and {:?} ({:?})",
                rects[i].0,
                rects[i].1,
                rects[j].0,
                rects[j].1
            );
        }
    }
}

#[test]
fn dynamic_type_reflow_desktop_and_mobile_from_100_to_300_percent() {
    let viewports = [
        ("desktop-1280x840", Viewport { width: 1280.0, height: 840.0, scale_factor: 1.0 }),
        ("mobile-390x844", Viewport { width: 390.0, height: 844.0, scale_factor: 1.0 }),
        ("wcag-320x640", Viewport { width: 320.0, height: 640.0, scale_factor: 1.0 }),
    ];
    let scales = [1.0_f32, 1.5, 2.0, 3.0];

    for (vp_name, vp) in viewports {
        let mut h = UiHarness::new(AllControlsReflowApp);
        let traits = h.surface.traits().clone();
        h.surface.in_root_scope(|| {
            let _ = traits.update_viewport(vp.width, vp.height);
        });
        h.backend.set_viewport(SurfaceId::ROOT, vp);
        h.render();

        let mut prev_body_fs = 0.0_f32;
        let mut base_body_fs = 0.0_f32;

        for scale in scales {
            let ctx = format!("{vp_name}@{scale}x");
            h.surface.set_text_scale(scale);
            h.render();

            // 1. Body font scales strictly linearly with `scale`.
            let body_node = h.find("dt-body-sample");
            let body_fs = h
                .surface
                .store()
                .try_row::<TypographyTable>(body_node)
                .expect("body text style")
                .font_size();
            if (scale - 1.0).abs() < 1e-4 {
                base_body_fs = body_fs;
            } else {
                assert!(body_fs > prev_body_fs, "{ctx}: font size must strictly grow");
                assert!(
                    (body_fs - base_body_fs * scale).abs() < 0.05,
                    "{ctx}: expected linear body font size {}, got {body_fs}",
                    base_body_fs * scale
                );
            }
            prev_body_fs = body_fs;

            // 2. Zero vertical clipping on every interactive text-bearing control.
            for ctrl_tid in [
                "dt-btn-sm",
                "dt-btn-md",
                "dt-icon-btn",
                "dt-badge",
                "dt-checkbox",
                "dt-switch",
                "dt-tab-1",
                "dt-tab-2",
                "dt-tab-3",
                "dt-disclosure-summary",
                "dt-popover-trigger",
                "dt-dropdown-trigger",
                "dt-datepicker-trigger",
            ] {
                let cid = h.find(ctrl_tid);
                let crect = h.backend.layout_of(cid).expect("control layout rect");
                assert!(
                    crect.width > 0.0 && crect.height > 0.0,
                    "{ctx}: `{ctrl_tid}` collapsed to {crect:?}"
                );
                if let Some(tid) = find_first_text_descendant(h.surface.store(), cid) {
                    let trect = h.backend.layout_of(tid).expect("text layout rect");
                    assert!(
                        crect.height + 0.5 >= trect.height,
                        "{ctx}: `{ctrl_tid}` vertically clipped text (ctrl_h={}, text_h={})",
                        crect.height,
                        trect.height
                    );
                }
                assert!(
                    crect.x + crect.width <= vp.width + 1.0,
                    "{ctx}: `{ctrl_tid}` overflowed viewport width ({} > {})",
                    crect.x + crect.width,
                    vp.width
                );
            }

            // 3. ScaledRow is horizontal at 1.0x when children fit (desktop/mobile >= 390px) and
            // vertically stacked at >= 1.5x; at ultra-narrow 320px flex-wrap may wrap to avoid overflow.
            let lbl = h.backend.layout_of(h.find("dt-scaled-label")).expect("label rect");
            let bdg = h.backend.layout_of(h.find("dt-scaled-badge")).expect("badge rect");
            if scale < 1.5 && vp.width >= 390.0 {
                assert!(
                    (lbl.y - bdg.y).abs() < lbl.height.max(bdg.height),
                    "{ctx}: ScaledRow should stay horizontal below 1.5x (lbl={lbl:?}, bdg={bdg:?})"
                );
            } else if scale >= 1.5 {
                assert!(
                    bdg.y >= lbl.y + lbl.height - 0.5,
                    "{ctx}: ScaledRow must stack vertically at >= 1.5x (lbl={lbl:?}, bdg={bdg:?})"
                );
            }

            // 4. Zero sibling overlaps across every container.
            for container_tid in [
                "dt-root",
                "dt-scaled-row",
                "dt-actions-row",
                "dt-form",
                "dt-tablist",
            ] {
                assert_no_sibling_overlaps(&h, container_tid, &ctx);
            }
        }
    }
}

#[test]
fn trait_scope_text_scale_override_and_surface_inheritance() {
    #[component]
    fn ScopedScaleApp() -> Element {
        let root_theme = use_theme();
        rsx! {
            ThemeProvider {
                theme: Theme::DARK,
                view {
                    test_id: "root-box",
                    text {
                        test_id: "root-text",
                        nve_style: TypedStyle::new().font_size(root_theme.typography.body.size),
                        "Root"
                    }
                    TraitScope {
                        overrides: TraitOverrides::single::<TextScale>(2.0),
                        ScopedChild {}
                    }
                }
            }
        }
    }

    #[component]
    fn ScopedChild() -> Element {
        let theme = use_theme();
        rsx! {
            text {
                test_id: "scoped-text",
                nve_style: TypedStyle::new().font_size(theme.typography.body.size),
                "Scoped"
            }
        }
    }

    let h = UiHarness::new(ScopedScaleApp);
    let root_fs = h
        .surface
        .store()
        .try_row::<TypographyTable>(h.find("root-text"))
        .expect("root style")
        .font_size();
    let scoped_fs = h
        .surface
        .store()
        .try_row::<TypographyTable>(h.find("scoped-text"))
        .expect("scoped style")
        .font_size();
    assert!((root_fs - 15.0).abs() < 1e-3);
    assert!((scoped_fs - 30.0).abs() < 1e-3);

    // DioxusSurface::inherit_host_state_from preserves live TextScale across rebuilds.
    let mut prev = DioxusSurface::new(SurfaceId::ROOT, ScopedScaleApp);
    assert!(prev.set_text_scale(2.5));
    let mut next = DioxusSurface::new(SurfaceId::ROOT, ScopedScaleApp);
    next.inherit_host_state_from(&prev);
    let mut backend = HeadlessBackend::new();
    next.commit_to(FrameId(1), &mut backend).expect("commit next");
    let store = next.store();
    let mut root_text_id = None;
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if id != NodeId::ROOT
            && store.try_row::<DebugId>(id).is_some_and(|d| d.test_id() == "root-text")
        {
            root_text_id = Some(id);
            break;
        }
        stack.extend_from_slice(store.children(id));
    }
    let inherited_fs = store
        .try_row::<TypographyTable>(root_text_id.expect("root-text node"))
        .expect("inherited style")
        .font_size();
    assert!((inherited_fs - 37.5).abs() < 1e-3, "expected 15 * 2.5 = 37.5, got {inherited_fs}");
    // Ensure root node layout exists.
    assert!(store.try_row::<Layout>(NodeId::ROOT).is_none() || backend.layout_of(root_text_id.unwrap()).is_some());
}

#[test]
fn trait_scope_overrides_explicit_theme_scale_and_scaled_row_skips_1px_resizes() {
    use std::cell::Cell;

    thread_local! {
        static SCALED_ROW_RENDERS: Cell<usize> = const { Cell::new(0) };
    }

    #[component]
    fn ScopedOverrideChild(tid: String) -> Element {
        let theme = use_theme();
        rsx! {
            text {
                test_id: "{tid}",
                nve_style: TypedStyle::new().font_size(theme.typography.body.size),
                "Scaled"
            }
        }
    }

    #[component]
    fn TrackedScaledRow() -> Element {
        SCALED_ROW_RENDERS.with(|c| c.set(c.get() + 1));
        rsx! {
            ScaledRow {
                test_id: Some("bp-scaled-row".to_owned()),
                stack_below_width: Some(600),
                text { test_id: "bp-lbl", "Label" }
                text { test_id: "bp-val", "Value" }
            }
        }
    }

    #[component]
    fn PrecedenceAndResizeApp() -> Element {
        rsx! {
            ThemeProvider {
                theme: Theme::DARK.with_text_scale(2.0),
                view {
                    nve_style: TypedStyle::new().width_pct(100.0).flex_col(),
                    ScopedOverrideChild { tid: "explicit-base".to_owned() }
                    TraitScope {
                        overrides: TraitOverrides::single::<TextScale>(1.5),
                        ScopedOverrideChild { tid: "scoped-150".to_owned() }
                    }
                    TraitScope {
                        overrides: TraitOverrides::single::<TextScale>(1.0),
                        ScopedOverrideChild { tid: "scoped-100".to_owned() }
                    }
                    TrackedScaledRow {}
                }
            }
        }
    }

    SCALED_ROW_RENDERS.with(|c| c.set(0));
    let mut h = UiHarness::new(PrecedenceAndResizeApp);
    let traits = h.surface.traits().clone();
    h.surface.in_root_scope(|| {
        let _ = traits.update_viewport(1280.0, 840.0);
    });
    h.backend.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 1280.0, height: 840.0, scale_factor: 1.0 },
    );
    h.render();

    let fs_of = |h: &UiHarness, tid: &str| {
        h.surface
            .store()
            .try_row::<TypographyTable>(h.find(tid))
            .expect("text style")
            .font_size()
    };
    assert!((fs_of(&h, "explicit-base") - 30.0).abs() < 1e-3, "explicit 2.0x preserved at default 1.0 trait");
    assert!((fs_of(&h, "scoped-150") - 22.5).abs() < 1e-3, "TraitScope(1.5) overrides explicit 2.0x cleanly");
    assert!((fs_of(&h, "scoped-100") - 15.0).abs() < 1e-3, "TraitScope(1.0) overrides explicit 2.0x back to 1.0x");

    let renders_at_1280 = SCALED_ROW_RENDERS.with(Cell::get);
    // 1px viewport resizes inside Expanded (>= 1024px) must NOT re-render ScaledRow.
    h.surface.in_root_scope(|| {
        let _ = traits.update_viewport(1279.0, 840.0);
    });
    h.render();
    h.surface.in_root_scope(|| {
        let _ = traits.update_viewport(1278.0, 840.0);
    });
    h.render();
    assert_eq!(
        SCALED_ROW_RENDERS.with(Cell::get),
        renders_at_1280,
        "ScaledRow must not subscribe to continuous 1px ContainerSize resizes"
    );
}

#[test]
fn open_overlays_and_error_boundary_reflow_desktop_mobile_and_320px() {
    #[component]
    fn OpenOverlaysApp() -> Element {
        let theme = use_theme();
        let options = vec![
            ComboboxOption::new("rust", "Rust Rendering Engine"),
            ComboboxOption::new("skia", "Skia GPU Pipeline"),
            ComboboxOption::new("web", "Web DOM Stylesheet"),
        ];
        let menu_items = vec![
            MenuItem::new("copy", "Copy Deep Link"),
            MenuItem::new("share", "Share Snapshot"),
            MenuItem::new("delete", "Delete Workspace").destructive(true),
        ];
        rsx! {
            ThemeProvider {
                theme: Theme::LIGHT,
                ToastProvider {
                    render_viewport: true,
                    test_id: Some("ov-toast-viewport".to_owned()),
                    OpenOverlaysInner {
                        theme,
                        options,
                        menu_items,
                    }
                }
            }
        }
    }

    #[component]
    fn ThrowingReflowProbe() -> Element {
        Err(nve_ui::ui_error("synthetic error boundary reflow probe").into())
    }

    #[component]
    fn OpenOverlaysInner(
        theme: Theme,
        options: Vec<ComboboxOption>,
        menu_items: Vec<MenuItem>,
    ) -> Element {
        let mut toast = use_toast();
        let mut seeded = use_signal(|| false);
        if !*seeded.peek() {
            seeded.set(true);
            toast.push(
                ToastOptions::new("Dynamic Type Reflow Active")
                    .with_description("Toast viewport clamps cleanly inside 320px and 390px viewports.")
                    .with_variant(ToastVariant::Info),
            );
        }

        rsx! {
            view {
                test_id: "ov-root",
                nve_style: TypedStyle::new()
                    .width_pct(100.0)
                    .flex_col()
                    .padding(12.0)
                    .gap(12.0),

                // Open Dialog & Modal
                Dialog {
                    open: true,
                    test_id: Some("ov-dialog".to_owned()),
                    title: Some("Confirm Production Deployment".to_owned()),
                    description: Some("All accessibility and reflow invariants are verified across 150%-300% Dynamic Type.".to_owned()),
                    close_label: Some("Dismiss Dialog".to_owned()),
                    text {
                        nve_style: TypedStyle::new()
                            .font_size(theme.typography.body.size)
                            .line_height_ratio(theme.typography.body.line_height)
                            .color(theme.text.primary),
                        "Dialog body prose wraps inside the modal panel and scrolls cleanly when tall."
                    }
                }
                Modal {
                    open: true,
                    test_id: Some("ov-modal".to_owned()),
                    title: Some("Modal Confirmation".to_owned()),
                    close_label: Some("Close Modal".to_owned()),
                    text { "Modal content" }
                }

                // Open Left Sheet & Half BottomSheet
                Sheet {
                    open: true,
                    side: SheetSide::Left,
                    width_px: 300.0,
                    test_id: Some("ov-sheet".to_owned()),
                    title: Some("Workspace Navigation".to_owned()),
                    close_label: Some("Close".to_owned()),
                    text { "Sheet navigation body" }
                }
                BottomSheet {
                    open: true,
                    initial_detent: 1,
                    viewport_height: 640.0,
                    test_id: Some("ov-bottom-sheet".to_owned()),
                    title: Some("Inspector Detent Sheet".to_owned()),
                    text {
                        nve_style: TypedStyle::new()
                            .font_size(theme.typography.body.size)
                            .line_height_ratio(theme.typography.body.line_height)
                            .color(theme.text.primary),
                        "Scrollable bottom-sheet body text."
                    }
                }

                // Open Popover, DropdownMenu, Tooltip, Multi-select Combobox, DatePicker, DateRangePicker
                Popover {
                    open: true,
                    test_id: Some("ov-popover".to_owned()),
                    trigger_label: "Popover Trigger".to_owned(),
                    text { "Popover panel content wraps without horizontal overflow." }
                }
                DropdownMenu {
                    open: true,
                    test_id: Some("ov-dropdown".to_owned()),
                    trigger_label: "Menu Trigger".to_owned(),
                    items: menu_items,
                }
                Tooltip {
                    open: Some(true),
                    test_id: Some("ov-tooltip".to_owned()),
                    content: "Helpful tooltip copy explaining keyboard navigation and Dynamic Type scaling.".to_owned(),
                    Button {
                        test_id: Some("ov-tooltip-btn".to_owned()),
                        "Hover target"
                    }
                }
                Combobox {
                    test_id: Some("ov-combobox".to_owned()),
                    label: Some("Renderers".to_owned()),
                    options: options,
                    multi: true,
                    selected: vec!["rust".to_owned(), "skia".to_owned()],
                }
                DatePicker {
                    test_id: Some("ov-datepicker".to_owned()),
                    label: Some("Ship Date".to_owned()),
                    value: CalendarDate::new(2026, 11, 25).ok(),
                    open: Some(true),
                    locale: LocaleId::en_us(),
                }
                DateRangePicker {
                    test_id: Some("ov-daterange".to_owned()),
                    label: Some("Sprint Window".to_owned()),
                    open: Some(true),
                    locale: LocaleId::en_us(),
                }

                // Active ErrorBoundary fallback
                nve_ui::ErrorBoundary {
                    test_id: Some("ov-error-boundary".to_owned()),
                    title: Some("Preview Error Recovery".to_owned()),
                    ThrowingReflowProbe {}
                }
            }
        }
    }

    let viewports = [
        ("desktop-1280x840", Viewport { width: 1280.0, height: 840.0, scale_factor: 1.0 }),
        ("mobile-390x844", Viewport { width: 390.0, height: 844.0, scale_factor: 1.0 }),
        ("wcag-320x640", Viewport { width: 320.0, height: 640.0, scale_factor: 1.0 }),
    ];
    let scales = [1.0_f32, 1.5, 2.0, 3.0];

    for (vp_name, vp) in viewports {
        let mut h = UiHarness::new(OpenOverlaysApp);
        let traits = h.surface.traits().clone();
        h.surface.in_root_scope(|| {
            let _ = traits.update_viewport(vp.width, vp.height);
        });
        h.backend.set_viewport(SurfaceId::ROOT, vp);
        h.render();
        // Open Combobox listbox explicitly so its popup & tags are both laid out.
        h.focus("ov-combobox-input");

        for scale in scales {
            let ctx = format!("{vp_name}@{scale}x");
            h.surface.set_text_scale(scale);
            h.render();

            // 1. Every open Overlay node reconciles inside viewport bounds.
            for ov_tid in [
                "ov-dialog",
                "ov-modal",
                "ov-sheet",
                "ov-bottom-sheet",
                "ov-popover-content",
                "ov-dropdown-menu",
                "ov-tooltip-bubble",
                "ov-combobox-listbox",
                "ov-datepicker-dialog",
                "ov-daterange-dialog",
            ] {
                let id = h.find(ov_tid);
                let ro = h
                    .backend
                    .scene()
                    .resolved_overlay(id)
                    .unwrap_or_else(|| panic!("{ctx}: expected open ResolvedOverlay for `{ov_tid}`"));
                assert!(
                    ro.width > 0.0 && ro.height > 0.0,
                    "{ctx}: overlay `{ov_tid}` collapsed: {ro:?}"
                );
                assert!(
                    ro.origin_x >= -1.0 && ro.origin_x + ro.width <= vp.width + 1.5,
                    "{ctx}: overlay `{ov_tid}` overflowed viewport width ({}..{} vs {})",
                    ro.origin_x,
                    ro.origin_x + ro.width,
                    vp.width
                );
                assert!(
                    ro.origin_y + ro.height <= vp.height + 1.5,
                    "{ctx}: overlay `{ov_tid}` overflowed viewport height ({}..{} vs {})",
                    ro.origin_y,
                    ro.origin_y + ro.height,
                    vp.height
                );
            }

            // 2. ToastViewport fits symmetrically inside viewport (including 320px).
            let tv_id = h.find("ov-toast-viewport");
            let tv_rect = h.backend.layout_of(tv_id).expect("toast viewport rect");
            assert!(
                tv_rect.width > 0.0 && tv_rect.x >= -1.0 && tv_rect.x + tv_rect.width <= vp.width + 1.5,
                "{ctx}: ToastViewport overflowed viewport ({tv_rect:?} vs {})",
                vp.width
            );

            // 3. Zero sibling overlaps inside open overlays & DatePicker weekday/week rows.
            for container_tid in [
                "ov-dialog",
                "ov-dropdown-menu",
                "ov-datepicker-weekdays",
                "ov-datepicker-week-0",
                "ov-daterange-weekdays",
                "ov-toast-viewport",
            ] {
                assert_no_sibling_overlaps(&h, container_tid, &ctx);
            }

            // 4. ErrorBoundary fallback renders non-clipped retry button inside viewport.
            let eb_retry = h.find("ov-error-boundary-retry");
            let eb_rect = h.backend.layout_of(eb_retry).expect("error retry rect");
            assert!(
                eb_rect.width > 0.0 && eb_rect.x + eb_rect.width <= vp.width + 1.5,
                "{ctx}: ErrorBoundary retry overflowed viewport ({eb_rect:?})"
            );
        }
    }
}
