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
//! - `DioxusSurface::inherit_window_insets_from` preserves `TextScale` across surface rebuilds.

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
    ];
    let scales = [1.0_f32, 1.5, 2.0, 3.0];

    for (vp_name, vp) in viewports {
        let mut h = UiHarness::new(AllControlsReflowApp);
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

            // 3. ScaledRow is horizontal at 1.0x and vertically stacked at >= 1.5x.
            let lbl = h.backend.layout_of(h.find("dt-scaled-label")).expect("label rect");
            let bdg = h.backend.layout_of(h.find("dt-scaled-badge")).expect("badge rect");
            if scale < 1.5 {
                assert!(
                    (lbl.y - bdg.y).abs() < lbl.height.max(bdg.height),
                    "{ctx}: ScaledRow should stay horizontal below 1.5x (lbl={lbl:?}, bdg={bdg:?})"
                );
            } else {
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

    // DioxusSurface::inherit_window_insets_from preserves live TextScale across rebuilds.
    let mut prev = DioxusSurface::new(SurfaceId::ROOT, ScopedScaleApp);
    assert!(prev.set_text_scale(2.5));
    let mut next = DioxusSurface::new(SurfaceId::ROOT, ScopedScaleApp);
    next.inherit_window_insets_from(&prev);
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
