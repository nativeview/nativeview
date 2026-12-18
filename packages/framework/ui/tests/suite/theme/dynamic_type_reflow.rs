//! End-to-end headless Dynamic Type 150%–300% & adaptive reflow verification across all `nativeview-ui`
//! controls at Desktop (`1280×840`) and Mobile (`390×844`) viewports.

use crate::common;

use common::UiHarness;
use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_i18n::{CalendarDate, LocaleId};
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{TextScale, TraitOverrides, TraitStore};
use nativeview_tables::tables::{FlexWrap, Layout, Typography as TypographyTable};
use nativeview_tables::TestIdExt;
use nativeview_ui::prelude::*;
use nativeview_view::{
    component, view, AnyView, ChildrenFn, Node, ReactiveSurface, Text, TraitProvider, TraitScope,
    View,
};

#[component]
fn AllControlsReflowApp() -> impl View {
    let options = vec![
        ComboboxOption::new("rust", "Rust Engine"),
        ComboboxOption::new("skia", "Skia Renderer"),
    ];
    let menu_items = vec![
        MenuItem::new("copy", "Copy Link"),
        MenuItem::new("share", "Share View"),
    ];
    let scaled_label = Text("Notification Digest")
        .test_id("dt-scaled-label")
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.body.size)
                .line_height_ratio(theme.typography.body.line_height)
                .color(theme.text.primary)
        });
    let actions_row = Node::new()
        .test_id("dt-actions-row")
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .gap(8.0),
        )
        .child((
            Button::builder()
                .test_id("dt-btn-sm")
                .size(ButtonSize::Sm)
                .children(Text("Save"))
                .build(),
            Button::builder()
                .test_id("dt-btn-md")
                .size(ButtonSize::Md)
                .children(Text("Publish Release"))
                .build(),
            IconButton::builder()
                .test_id("dt-icon-btn")
                .accessibility_label("Add")
                .icon("+")
                .size(ButtonSize::Md)
                .build(),
            Badge::builder()
                .test_id("dt-badge")
                .label("Active")
                .variant(BadgeVariant::Success)
                .build(),
        ));
    let disclosure_body = Text("Zero double scaling across Web and Native.").style(move || {
        let theme = use_theme();
        TypedStyle::new()
            .font_size(theme.typography.ui.size)
            .line_height_ratio(theme.typography.ui.line_height)
            .color(theme.text.secondary)
    });

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            ToastProvider(render_viewport: false) {
                Col(
                    test_id: "dt-root",
                    padding: 12.0,
                    gap: 12.0,
                    nv_style: TypedStyle::new().width_pct(100.0),
                ) {
                    Card(test_id: "dt-scaled-card") {
                        ScaledRow(test_id: "dt-scaled-row") {
                            {scaled_label}
                            Badge(
                                test_id: "dt-scaled-badge",
                                label: "Daily Summary",
                                variant: BadgeVariant::Accent,
                            )
                        }
                    }
                    {actions_row}
                    Form(test_id: "dt-form") {
                        Input(
                            test_id: "dt-input",
                            label: "Workspace Name",
                            value: "Native View Engine",
                            helper_text: "Visible to all collaborators",
                        )
                        Checkbox(
                            test_id: "dt-checkbox",
                            checked: CheckboxState::Checked,
                            label: "Accept accessibility guidelines",
                        )
                        Switch(
                            test_id: "dt-switch",
                            checked: true,
                            label: "Enable high-readability reflow",
                        )
                    }
                    TabsRoot(default_value: "one", test_id: "dt-tabs") {
                        TabList(test_id: "dt-tablist") {
                            TabTrigger(value: "one", test_id: "dt-tab-1") { "Overview" }
                            TabTrigger(value: "two", test_id: "dt-tab-2") { "Metrics" }
                            TabTrigger(value: "three", test_id: "dt-tab-3") { "Settings" }
                        }
                        TabPanel(
                            value: "one",
                            test_id: "dt-tabpanel",
                            children: ChildrenFn::new(move || {
                                Text("Readable body prose scales linearly from 100% to 300%.")
                                    .test_id("dt-body-sample")
                                    .style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .font_size(theme.typography.body.size)
                                            .line_height_ratio(theme.typography.body.line_height)
                                            .color(theme.text.primary)
                                    })
                            }),
                        )
                    }
                    Combobox(
                        test_id: "dt-combobox",
                        label: "Renderer",
                        options: options,
                        selected: vec!["rust".to_owned()],
                    )
                    DatePicker(
                        test_id: "dt-datepicker",
                        label: "Release Date",
                        value: CalendarDate::new(2026, 11, 25).ok(),
                        locale: LocaleId::en_us(),
                    )
                    Disclosure(
                        test_id: "dt-disclosure",
                        summary: "Advanced typography diagnostics",
                        default_open: true,
                    ) {
                        {disclosure_body}
                    }
                    Popover(
                        test_id: "dt-popover",
                        open: false,
                        trigger_label: "Quick Actions",
                    ) {
                        "Popover body"
                    }
                    DropdownMenu(
                        test_id: "dt-dropdown",
                        open: false,
                        trigger_label: "More Options",
                        items: menu_items,
                    )
                }
            }
        }
    }
}

fn find_first_text_descendant(store: &nativeview_store::NodeStore, id: NodeId) -> Option<NodeId> {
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
        (
            "desktop-1280x840",
            Viewport {
                width: 1280.0,
                height: 840.0,
                scale_factor: 1.0,
            },
        ),
        (
            "mobile-390x844",
            Viewport {
                width: 390.0,
                height: 844.0,
                scale_factor: 1.0,
            },
        ),
        (
            "wcag-320x640",
            Viewport {
                width: 320.0,
                height: 640.0,
                scale_factor: 1.0,
            },
        ),
    ];
    let scales = [1.0_f32, 1.5, 2.0, 3.0];

    for (vp_name, vp) in viewports {
        let mut h = UiHarness::new(|| AllControlsReflowApp::builder().build());
        let traits = h.traits.clone();
        h.surface.in_root_scope(|| {
            let _ = traits.update_viewport(vp.width, vp.height);
        });
        h.backend.set_viewport(SurfaceId::ROOT, vp);
        h.render();

        let mut prev_body_fs = 0.0_f32;
        let mut base_body_fs = 0.0_f32;

        for scale in scales {
            let ctx = format!("{vp_name}@{scale}x");
            h.set_text_scale(scale);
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
            let lbl = h
                .backend
                .layout_of(h.find("dt-scaled-label"))
                .expect("label rect");
            let bdg = h
                .backend
                .layout_of(h.find("dt-scaled-badge"))
                .expect("badge rect");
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
    fn ScopedChild() -> impl View {
        Text("Scoped").test_id("scoped-text").style(move || {
            let theme = use_theme();
            TypedStyle::new().font_size(theme.typography.body.size)
        })
    }

    #[component]
    fn ScopedScaleApp() -> impl View {
        let root_text = Text("Root").test_id("root-text").style(move || {
            let theme = use_theme();
            TypedStyle::new().font_size(theme.typography.body.size)
        });
        let scoped = TraitScope::new(
            TraitOverrides::single::<TextScale>(2.0),
            ScopedChild::builder().build(),
        );
        view! {
            ThemeProvider(theme: Theme::DARK) {
                Col(test_id: "root-box") {
                    {root_text}
                    {scoped}
                }
            }
        }
    }

    let h = UiHarness::new(|| ScopedScaleApp::builder().build());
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

    // Preserving `TraitStore` across surface rebuilds inherits live `TextScale`.
    let mut prev_store = TraitStore::new();
    prev_store.set::<TextScale>(2.5);
    let next_traits = ReactiveTraitStore::new_root(prev_store);
    let mut next = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(next_traits, ScopedScaleApp::builder().build())
    });
    let mut backend = HeadlessBackend::new();
    next.commit_to(FrameId(1), &mut backend).expect("commit next");
    let store = next.store();
    let root_text_id = store.find_by_test_id("root-text");
    let inherited_fs = store
        .try_row::<TypographyTable>(root_text_id.expect("root-text node"))
        .expect("inherited style")
        .font_size();
    assert!(
        (inherited_fs - 37.5).abs() < 1e-3,
        "expected 15 * 2.5 = 37.5, got {inherited_fs}"
    );
    assert!(
        store.try_row::<Layout>(NodeId::ROOT).is_none()
            || backend.layout_of(root_text_id.unwrap()).is_some()
    );
}

#[test]
fn trait_scope_overrides_explicit_theme_scale_and_scaled_row_skips_1px_resizes() {
    use std::cell::Cell;

    thread_local! {
        static SCALED_ROW_STYLE_EVALS: Cell<usize> = const { Cell::new(0) };
    }

    #[component]
    fn ScopedOverrideChild(tid: String) -> impl View {
        Text("Scaled").test_id(tid).style(move || {
            let theme = use_theme();
            TypedStyle::new().font_size(theme.typography.body.size)
        })
    }

    #[component]
    fn PrecedenceAndResizeApp() -> impl View {
        let s150 = TraitScope::new(
            TraitOverrides::single::<TextScale>(1.5),
            ScopedOverrideChild::builder()
                .tid("scoped-150".to_owned())
                .build(),
        );
        let s100 = TraitScope::new(
            TraitOverrides::single::<TextScale>(1.0),
            ScopedOverrideChild::builder()
                .tid("scoped-100".to_owned())
                .build(),
        );
        view! {
            ThemeProvider(theme: Theme::DARK.with_text_scale(2.0)) {
                Col(nv_style: TypedStyle::new().width_pct(100.0)) {
                    {s150}
                    {s100}
                    ScopedOverrideChild(tid: "explicit-base".to_owned())
                    ScaledRow(
                        test_id: "bp-scaled-row",
                        stack_below_width: 600u16,
                        nv_style: move || {
                            SCALED_ROW_STYLE_EVALS.with(|c| c.set(c.get() + 1));
                            TypedStyle::new()
                        },
                    ) {
                        {Text("Label").test_id("bp-lbl")}
                        {Text("Value").test_id("bp-val")}
                    }
                }
            }
        }
    }

    SCALED_ROW_STYLE_EVALS.with(|c| c.set(0));
    let mut h = UiHarness::new(|| PrecedenceAndResizeApp::builder().build());
    let traits = h.traits.clone();
    h.surface.in_root_scope(|| {
        let _ = traits.update_viewport(1280.0, 840.0);
    });
    h.backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 840.0,
            scale_factor: 1.0,
        },
    );
    h.render();

    let fs_of = |h: &UiHarness, tid: &str| {
        h.surface
            .store()
            .try_row::<TypographyTable>(h.find(tid))
            .expect("text style")
            .font_size()
    };
    assert!(
        (fs_of(&h, "explicit-base") - 30.0).abs() < 1e-3,
        "explicit 2.0x preserved at default 1.0 trait"
    );
    assert!(
        (fs_of(&h, "scoped-150") - 22.5).abs() < 1e-3,
        "TraitScope(1.5) overrides explicit 2.0x cleanly"
    );
    assert!(
        (fs_of(&h, "scoped-100") - 15.0).abs() < 1e-3,
        "TraitScope(1.0) overrides explicit 2.0x back to 1.0x"
    );

    let evals_at_1280 = SCALED_ROW_STYLE_EVALS.with(Cell::get);
    // 1px viewport resizes inside Expanded (>= 1024px) must NOT re-evaluate ScaledRow.
    h.surface.in_root_scope(|| {
        let _ = traits.update_viewport(1279.0, 840.0);
    });
    h.render();
    h.surface.in_root_scope(|| {
        let _ = traits.update_viewport(1278.0, 840.0);
    });
    h.render();
    assert_eq!(
        SCALED_ROW_STYLE_EVALS.with(Cell::get),
        evals_at_1280,
        "ScaledRow must not subscribe to continuous 1px ContainerSize resizes"
    );
}

#[test]
fn open_overlays_and_error_boundary_reflow_desktop_mobile_and_320px() {
    #[component]
    fn ThrowingReflowProbe() -> impl View {
        throw_ui_error("synthetic error boundary reflow probe");
        AnyView::empty()
    }

    #[component]
    fn OpenOverlaysInner(options: Vec<ComboboxOption>, menu_items: Vec<MenuItem>) -> impl View {
        let toast = use_toast();
        toast.push(
            ToastOptions::new("Dynamic Type Reflow Active")
                .with_description(
                    "Toast viewport clamps cleanly inside 320px and 390px viewports.",
                )
                .with_variant(ToastVariant::Info),
        );

        view! {
            Col(
                test_id: "ov-root",
                padding: 12.0,
                gap: 12.0,
                nv_style: TypedStyle::new().width_pct(100.0),
            ) {
                Dialog(
                    open: true,
                    test_id: "ov-dialog",
                    title: "Confirm Production Deployment",
                    description: "All accessibility and reflow invariants are verified across 150%-300% Dynamic Type.",
                    close_label: "Dismiss Dialog",
                    children: ChildrenFn::new(|| {
                        Text("Dialog body prose wraps inside the modal panel and scrolls cleanly when tall.")
                            .style(move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.body.size)
                                    .line_height_ratio(theme.typography.body.line_height)
                                    .color(theme.text.primary)
                            })
                    }),
                )
                Modal(
                    open: true,
                    test_id: "ov-modal",
                    title: "Modal Confirmation",
                    close_label: "Close Modal",
                ) {
                    "Modal content"
                }
                Sheet(
                    open: true,
                    edge: SheetEdge::Leading,
                    width_px: 300.0,
                    test_id: "ov-sheet",
                    title: "Workspace Navigation",
                    close_label: "Close",
                ) {
                    "Sheet navigation body"
                }
                BottomSheet(
                    open: true,
                    initial_detent: 1usize,
                    viewport_height: 640.0,
                    test_id: "ov-bottom-sheet",
                    title: "Inspector Detent Sheet",
                    children: ChildrenFn::new(|| {
                        Text("Scrollable bottom-sheet body text.").style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.body.size)
                                .line_height_ratio(theme.typography.body.line_height)
                                .color(theme.text.primary)
                        })
                    }),
                )
                Popover(
                    open: true,
                    test_id: "ov-popover",
                    trigger_label: "Popover Trigger",
                ) {
                    "Popover panel content wraps without horizontal overflow."
                }
                DropdownMenu(
                    open: true,
                    test_id: "ov-dropdown",
                    trigger_label: "Menu Trigger",
                    items: menu_items,
                )
                Tooltip(
                    open: true,
                    test_id: "ov-tooltip",
                    content: "Helpful tooltip copy explaining keyboard navigation and Dynamic Type scaling.",
                ) {
                    Button(test_id: "ov-tooltip-btn") { "Hover target" }
                }
                Combobox(
                    test_id: "ov-combobox",
                    label: "Renderers",
                    options: options,
                    multi: true,
                    selected: vec!["rust".to_owned(), "skia".to_owned()],
                )
                DatePicker(
                    test_id: "ov-datepicker",
                    label: "Ship Date",
                    value: CalendarDate::new(2026, 11, 25).ok(),
                    open: true,
                    locale: LocaleId::en_us(),
                )
                DateRangePicker(
                    test_id: "ov-daterange",
                    label: "Sprint Window",
                    open: true,
                    locale: LocaleId::en_us(),
                )
                UiErrorBoundary(
                    test_id: "ov-error-boundary",
                    title: "Preview Error Recovery",
                    children: ChildrenFn::new(|| ThrowingReflowProbe::builder().build()),
                )
            }
        }
    }

    #[component]
    fn OpenOverlaysApp() -> impl View {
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
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                ToastProvider(render_viewport: true, test_id: "ov-toast-viewport") {
                    OpenOverlaysInner(options: options, menu_items: menu_items)
                }
            }
        }
    }

    let viewports = [
        (
            "desktop-1280x840",
            Viewport {
                width: 1280.0,
                height: 840.0,
                scale_factor: 1.0,
            },
        ),
        (
            "mobile-390x844",
            Viewport {
                width: 390.0,
                height: 844.0,
                scale_factor: 1.0,
            },
        ),
        (
            "wcag-320x640",
            Viewport {
                width: 320.0,
                height: 640.0,
                scale_factor: 1.0,
            },
        ),
    ];
    let scales = [1.0_f32, 1.5, 2.0, 3.0];

    for (vp_name, vp) in viewports {
        let mut h = UiHarness::new(|| OpenOverlaysApp::builder().build());
        let traits = h.traits.clone();
        h.surface.in_root_scope(|| {
            let _ = traits.update_viewport(vp.width, vp.height);
        });
        h.backend.set_viewport(SurfaceId::ROOT, vp);
        h.render();
        // Open Combobox listbox explicitly so its popup & tags are both laid out.
        h.focus("ov-combobox-input");

        for scale in scales {
            let ctx = format!("{vp_name}@{scale}x");
            h.set_text_scale(scale);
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
                    .unwrap_or_else(|| {
                        panic!("{ctx}: expected open ResolvedOverlay for `{ov_tid}`")
                    });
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
                tv_rect.width > 0.0
                    && tv_rect.x >= -1.0
                    && tv_rect.x + tv_rect.width <= vp.width + 1.5,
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
