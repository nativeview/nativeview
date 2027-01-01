//! Integration tests for H1 (`ThemeProvider` & `UiProvider` `SurroundingsWrapper` polarity &
//! high-contrast sync with zero remounts) and H2 (`VariantCases` on real `nativeview-ui`
//! components: `Button`, `Badge`, and `Card`).

use core::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, ColorScheme, ContrastLevel, EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::devtools::{ComponentPageRequest, ComponentPageSurroundings};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::{provide_context, try_use_context, Callback};
use nativeview_store::NodeId;
use nativeview_style::{tw, SemanticColor, ThemeOverride, ThemeValues};
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_ui::{
    use_theme, Accent, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
    RecipeTheme, Skin, Theme, ThemeMode, ThemeProvider, UiProvider,
};
use nativeview_view::{component, view, AnyView, ReactiveSurface, ScopedTheme, View};

fn find_by_test_id(surface: &ReactiveSurface, tid: &str) -> Option<NodeId> {
    surface.store().live_nodes().find(|&id| {
        surface
            .store()
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == tid)
    })
}

fn collect_descendants(surface: &ReactiveSurface, root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if !surface.store().is_live(id) {
            continue;
        }
        out.push(id);
        for &ch in surface.store().children(id) {
            stack.push(ch);
        }
    }
    out
}

fn subtree_has_text(surface: &ReactiveSurface, root: NodeId, needle: &str) -> bool {
    collect_descendants(surface, root).into_iter().any(|id| {
        surface
            .store()
            .try_row::<TextContent>(id)
            .is_some_and(|t| t.text().contains(needle))
    })
}

#[derive(Clone)]
struct MountCount(Rc<Cell<u32>>);

#[component]
fn ThemeProbeCard(#[prop(default = false)] compact: bool) -> impl View {
    let _ = compact;
    if let Some(m) = try_use_context::<MountCount>() {
        m.0.set(m.0.get() + 1);
    }
    view! {
        Node(test_id: "theme-probe-root", class: "bg-card text-foreground") {
            Text(move || {
                let t = use_theme();
                let mode = if t.is_dark() { "USE_THEME_DARK" } else { "USE_THEME_LIGHT" };
                let hc = if t.polarity.contrast() == ContrastLevel::High { "HC_ON" } else { "HC_OFF" };
                format!("{mode}:{hc}")
            })
        }
    }
}

/// H1 + C2: Under a real `ThemeProvider` / `UiProvider`, opening the Component Page inherits the
/// app's active dark + brand theme, and switching Light/Dark + High Contrast updates BOTH
/// `ScopedTheme` class tokens AND `use_theme()` together with zero cell remounts.
#[test]
fn theme_provider_and_ui_provider_sync_use_theme_and_scoped_tokens_without_remounts() {
    let mounts = Rc::new(Cell::new(0u32));
    let m_init = Rc::clone(&mounts);

    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 },
    );
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_context(MountCount(m_init));
        view! {
            UiProvider(
                skin: Skin::Precision,
                mode: ThemeMode::Dark,
                accent: Accent::from_srgb(ColorRgba::rgb(0xE1, 0x1D, 0x48)),
            ) {
                ThemeProbeCard()
            }
        }
    });
    let c1 = surface.reconcile(FrameId(1)).clone();
    headless.commit(surface.store(), &c1).unwrap();

    let app_probe = find_by_test_id(&surface, "theme-probe-root").expect("app probe");
    let app_dark_card_bg = headless.effective_visual(surface.store(), app_probe).background;
    assert!(subtree_has_text(&surface, app_probe, "USE_THEME_DARK:HC_OFF"));

    let st = surface
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(app_probe.raw()),
            defined: None,
            stack_index: None,
            surroundings: ComponentPageSurroundings::default(),
            meta: None,
        })
        .expect("open Component Page");
    assert!(st.open);
    let c2 = surface.reconcile(FrameId(2)).clone();
    headless.commit(surface.store(), &c2).unwrap();

    let overlay = find_by_test_id(&surface, "nv-comp-page-overlay").expect("overlay");
    let preview_probe = collect_descendants(&surface, overlay)
        .into_iter()
        .find(|&id| {
            surface
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-comp-page-preview::theme-probe-root")
        })
        .expect("preview probe node");

    // 1. Inherited dark theme preserved verbatim before any override is clicked!
    assert_eq!(
        headless.effective_visual(surface.store(), preview_probe).background,
        app_dark_card_bg,
        "Component Page must inherit dark UiProvider bg-card token"
    );
    assert!(subtree_has_text(&surface, preview_probe, "USE_THEME_DARK:HC_OFF"));

    // 2. Toggle to Light + High Contrast -> BOTH `ScopedTheme` bg-card AND `use_theme()` update
    //    together with ZERO remounts!
    let mounts_before = mounts.get();
    surface
        .component_page(&ComponentPageRequest::UpdateSurroundings(
            ComponentPageSurroundings {
                dark: Some(false),
                high_contrast: Some(true),
                text_scale: None,
                preview_width: None,
                interactive: false,
            },
        ))
        .expect("switch to light high-contrast");
    let c3 = surface.reconcile(FrameId(3)).clone();
    headless.commit(surface.store(), &c3).unwrap();

    assert_eq!(
        mounts.get(),
        mounts_before,
        "SurroundingsWrapper polarity/contrast toggle must never remount cells"
    );
    let light_card_bg = headless.effective_visual(surface.store(), preview_probe).background;
    assert_ne!(
        light_card_bg, app_dark_card_bg,
        "ScopedTheme bg-card must update when switching dark -> light"
    );
    assert!(
        subtree_has_text(&surface, preview_probe, "USE_THEME_LIGHT:HC_ON"),
        "use_theme() must switch to Light + HighContrast in lockstep with ScopedTheme"
    );

    // Also verify standalone `ThemeProvider` syncs `use_theme()` identically.
    let mut surface2 = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            ThemeProvider(theme: Theme::DARK) {
                ThemeProbeCard()
            }
        }
    });
    surface2.reconcile(FrameId(1));
    let app_probe2 = find_by_test_id(&surface2, "theme-probe-root").unwrap();
    surface2
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(app_probe2.raw()),
            defined: None,
            stack_index: None,
            surroundings: ComponentPageSurroundings {
                dark: Some(false),
                ..ComponentPageSurroundings::default()
            },
            meta: None,
        })
        .unwrap();
    surface2.reconcile(FrameId(2));
    let ov2 = find_by_test_id(&surface2, "nv-comp-page-overlay").unwrap();
    assert!(subtree_has_text(&surface2, ov2, "USE_THEME_LIGHT:HC_OFF"));
}

/// H2: Opening the Component Page on real `nativeview-ui` `Button`, `Badge`, and `Card` discovers
/// their real enum axes (`ButtonVariant`/`ButtonSize`, `BadgeVariant`, `CardVariant`) as the
/// primary Variants row instead of falling back to boolean flags.
#[test]
fn real_ui_button_badge_and_card_expose_their_variant_axes_on_component_page() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            UiProvider(skin: Skin::Precision, mode: ThemeMode::Light) {
                Node {
                    Button(
                        label: "Save",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Lg,
                        test_id: "real-btn",
                    )
                    Badge(
                        label: "Beta",
                        variant: BadgeVariant::Success,
                        test_id: "real-badge",
                    )
                    Card(
                        variant: CardVariant::Outlined,
                        test_id: "real-card",
                    ) {
                        Text("Card body")
                    }
                }
            }
        }
    });
    surface.reconcile(FrameId(1));

    // 1. Button -> primary axis `variant` (6 cases), secondary axis `size` (3 cases), active Secondary/Lg.
    let btn_node = find_by_test_id(&surface, "real-btn").expect("real-btn");
    let btn_stack = surface.origin_of(btn_node, false).components;
    let btn_def = btn_stack
        .iter()
        .find(|c| c.name == "Button")
        .and_then(|c| c.defined.clone())
        .expect("Button frame on real-btn stack");
    let btn_st = surface
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(btn_node.raw()),
            defined: Some(btn_def),
            stack_index: None,
            surroundings: ComponentPageSurroundings::default(),
            meta: None,
        })
        .expect("open Button Component Page");
    assert_eq!(btn_st.component.as_deref(), Some("Button"));
    assert!(btn_st.repeatable, "Button must be repeatable: {:?}", btn_st.missing_inputs);
    let btn_var = btn_st.axes.iter().find(|a| a.name == "variant").expect("Button variant axis");
    assert_eq!(
        btn_var.cases,
        vec!["Primary", "Secondary", "Ghost", "Destructive", "Outline", "Glass"]
    );
    assert_eq!(btn_var.active_case, Some(1)); // Secondary
    let btn_size = btn_st.axes.iter().find(|a| a.name == "size").expect("Button size axis");
    assert_eq!(btn_size.cases, vec!["Sm", "Md", "Lg"]);
    assert_eq!(btn_size.active_case, Some(2)); // Lg

    surface.reconcile(FrameId(2));
    let overlay = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
    assert!(subtree_has_text(&surface, overlay, "Variants (variant)"));
    assert!(find_by_test_id(&surface, "nv-comp-page-variant-Destructive").is_some());
    assert!(find_by_test_id(&surface, "nv-comp-page-axis-size-Lg").is_some());

    // 2. Badge -> primary axis `variant` (7 cases: Neutral..Glass), active Success.
    let badge_node = find_by_test_id(&surface, "real-badge").expect("real-badge");
    let badge_st = surface
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(badge_node.raw()),
            defined: None,
            stack_index: None,
            surroundings: ComponentPageSurroundings::default(),
            meta: None,
        })
        .expect("open Badge Component Page");
    assert_eq!(badge_st.component.as_deref(), Some("Badge"));
    assert!(badge_st.repeatable);
    let badge_var = badge_st.axes.iter().find(|a| a.name == "variant").expect("Badge variant axis");
    assert_eq!(
        badge_var.cases,
        vec!["Neutral", "Accent", "Success", "Warning", "Danger", "Hairline", "Glass"]
    );
    assert_eq!(badge_var.active_case, Some(2)); // Success

    // 3. Card -> primary axis `variant` (3 cases: Elevated, Outlined, Subtle), active Outlined.
    let card_node = find_by_test_id(&surface, "real-card").expect("real-card");
    let card_st = surface
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(card_node.raw()),
            defined: None,
            stack_index: None,
            surroundings: ComponentPageSurroundings::default(),
            meta: None,
        })
        .expect("open Card Component Page");
    assert_eq!(card_st.component.as_deref(), Some("Card"));
    assert!(card_st.repeatable);
    let card_var = card_st.axes.iter().find(|a| a.name == "variant").expect("Card variant axis");
    assert_eq!(card_var.cases, vec!["Elevated", "Outlined", "Subtle"]);
    assert_eq!(card_var.active_case, Some(1)); // Outlined
    let _ = ColorScheme::Dark;
}

/// #2 (C2/H1): Under `UiProvider` / `ThemeProvider`:
/// (a) `UiProvider(recipes: custom)` with no override keeps custom recipe border width `4`;
/// (b) nested custom-brand `ScopedTheme` inside `ThemeProvider` with no override keeps custom `card`;
/// (c) custom dark `Theme` + clicking `"Dark"` keeps custom `card` color verbatim.
#[test]
fn ui_surroundings_preserves_custom_recipes_nested_scoped_theme_and_already_dark_theme() {
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 },
    );

    // (a) UiProvider(recipes: custom) with border width 4 on Card root.
    let custom_recipes = RecipeTheme::default().extend_card(|_props, slots| {
        slots.root = slots.root.clone().merge(tw!("border-4"));
    });
    let mut s_rec = ReactiveSurface::new(SurfaceId::ROOT, move || {
        view! {
            UiProvider(skin: Skin::Precision, mode: ThemeMode::Light, recipes: custom_recipes.clone()) {
                Card(variant: CardVariant::Outlined, test_id: "custom-rec-card") { Text("C") }
            }
        }
    });
    let c1 = s_rec.reconcile(FrameId(1)).clone();
    headless.commit(s_rec.store(), &c1).unwrap();
    let app_card = find_by_test_id(&s_rec, "custom-rec-card").unwrap();
    let app_bw = headless.effective_visual(s_rec.store(), app_card).border_width;
    assert_eq!(app_bw, 4.0);
    s_rec
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(app_card.raw()),
            defined: None,
            stack_index: None,
            surroundings: ComponentPageSurroundings::default(),
            meta: None,
        })
        .unwrap();
    let c2 = s_rec.reconcile(FrameId(2)).clone();
    headless.commit(s_rec.store(), &c2).unwrap();
    let ov_rec = find_by_test_id(&s_rec, "nv-comp-page-overlay").unwrap();
    let prev_card = collect_descendants(&s_rec, ov_rec)
        .into_iter()
        .find(|&id| {
            s_rec
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-comp-page-preview::custom-rec-card")
        })
        .expect("preview custom-rec-card");
    assert_eq!(
        headless.effective_visual(s_rec.store(), prev_card).border_width,
        4.0,
        "UiProvider(recipes: custom) with no override must keep custom recipe border width 4"
    );

    // (b) Nested custom-brand ScopedTheme inside ThemeProvider with no override keeps custom card.
    let nested_card_color = ColorRgba::rgb(21, 59, 92);
    let mut ov = ThemeOverride::new();
    ov.colors[SemanticColor::Card.index()] = Some(nested_card_color);
    let nested_tv = ThemeValues::light().with_override(&ov);
    let mut s_nested = ReactiveSurface::new(SurfaceId::ROOT, move || {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ScopedTheme::new(nested_tv.clone()).children(view! { ThemeProbeCard() }),
            ))
            .build()
    });
    let c3 = s_nested.reconcile(FrameId(1)).clone();
    headless.commit(s_nested.store(), &c3).unwrap();
    let app_probe = find_by_test_id(&s_nested, "theme-probe-root").unwrap();
    let expected_nested_bg = headless.effective_visual(s_nested.store(), app_probe).background;
    s_nested
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(app_probe.raw()),
            defined: None,
            stack_index: None,
            surroundings: ComponentPageSurroundings::default(),
            meta: None,
        })
        .unwrap();
    let c4 = s_nested.reconcile(FrameId(2)).clone();
    headless.commit(s_nested.store(), &c4).unwrap();
    let ov_n = find_by_test_id(&s_nested, "nv-comp-page-overlay").unwrap();
    let prev_n = collect_descendants(&s_nested, ov_n)
        .into_iter()
        .find(|&id| {
            s_nested
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-comp-page-preview::theme-probe-root")
        })
        .unwrap();
    assert_eq!(
        headless.effective_visual(s_nested.store(), prev_n).background,
        expected_nested_bg,
        "nested brand ScopedTheme inside ThemeProvider with no override must keep custom card color"
    );

    // (c) Custom dark Theme + clicking "Dark" (`dark: Some(true)`) keeps custom card color!
    let mut custom_dark = Theme::DARK;
    custom_dark.surface.raised = ColorRgba::rgb(17, 29, 44);
    let mut s_dark = ReactiveSurface::new(SurfaceId::ROOT, move || {
        view! {
            ThemeProvider(theme: custom_dark) {
                ThemeProbeCard()
            }
        }
    });
    let c5 = s_dark.reconcile(FrameId(1)).clone();
    headless.commit(s_dark.store(), &c5).unwrap();
    let app_d = find_by_test_id(&s_dark, "theme-probe-root").unwrap();
    let expected_dark_bg = headless.effective_visual(s_dark.store(), app_d).background;
    s_dark
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(app_d.raw()),
            defined: None,
            stack_index: None,
            surroundings: ComponentPageSurroundings {
                dark: Some(true),
                ..ComponentPageSurroundings::default()
            },
            meta: None,
        })
        .unwrap();
    let c6 = s_dark.reconcile(FrameId(2)).clone();
    headless.commit(s_dark.store(), &c6).unwrap();
    let ov_d = find_by_test_id(&s_dark, "nv-comp-page-overlay").unwrap();
    let prev_d = collect_descendants(&s_dark, ov_d)
        .into_iter()
        .find(|&id| {
            s_dark
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-comp-page-preview::theme-probe-root")
        })
        .unwrap();
    assert_eq!(
        headless.effective_visual(s_dark.store(), prev_d).background,
        expected_dark_bg,
        "clicking Dark on a custom dark ThemeProvider must keep its custom card color verbatim"
    );
}

/// #1 (M3): Enter on an inert real `nativeview_ui::Button` preview MUST NOT fire `on_press`, and
/// the inert Button preview node MUST NOT be focusable or tabbable until Interactive is enabled.
#[test]
fn real_ui_button_inert_preview_blocks_enter_and_tab_focus() {
    let presses = Rc::new(Cell::new(0u32));
    let p_c = Rc::clone(&presses);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let on_press = Callback::new(move |()| p_c.set(p_c.get() + 1));
        view! {
            UiProvider(skin: Skin::Precision, mode: ThemeMode::Light) {
                Button(
                    label: "Delete",
                    variant: ButtonVariant::Destructive,
                    on_press: on_press,
                    test_id: "del-btn",
                )
            }
        }
    });
    surface.reconcile(FrameId(1));
    let btn_node = find_by_test_id(&surface, "del-btn").unwrap();
    let btn_stack = surface.origin_of(btn_node, false).components;
    let btn_def = btn_stack
        .iter()
        .find(|c| c.name == "Button")
        .and_then(|c| c.defined.clone())
        .unwrap();

    surface
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(btn_node.raw()),
            defined: Some(btn_def),
            stack_index: None,
            surroundings: ComponentPageSurroundings::default(),
            meta: None,
        })
        .unwrap();
    surface.reconcile(FrameId(2));

    let cell = find_by_test_id(&surface, "nv-comp-page-variant-Destructive").unwrap();
    let prev_btn = collect_descendants(&surface, cell)
        .into_iter()
        .find(|&id| {
            surface
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-comp-page-preview::del-btn")
        })
        .expect("preview del-btn");

    assert!(!nativeview_engine::is_focusable_self(surface.store(), prev_btn));
    assert!(!nativeview_engine::is_tabbable_self(surface.store(), prev_btn));

    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, prev_btn, TimestampUs(1), "Enter"));
    surface.dispatch_events(batch.as_validated());
    assert_eq!(presses.get(), 0, "Enter on inert real Button preview must not fire on_press");
}

/// M1: A dark `ScopedTheme` nested inside a light `ThemeProvider` preserves its custom dark card
/// color when clicking "Dark" (`dark: Some(true)`) and switches cleanly to light when clicking
/// "Light" (`dark: Some(false)`).
#[test]
fn dark_scoped_theme_inside_light_theme_provider_switches_on_light_and_preserves_on_dark() {
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 1280.0, height: 800.0, scale_factor: 1.0 },
    );

    let custom_dark_card = ColorRgba::rgb(19, 31, 49);
    let mut ov = ThemeOverride::new();
    ov.colors[SemanticColor::Card.index()] = Some(custom_dark_card);
    let dark_scoped = ThemeValues::dark().with_override(&ov);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new(
                ScopedTheme::new(dark_scoped.clone()).children(view! { ThemeProbeCard() }),
            ))
            .build()
    });
    let c1 = surface.reconcile(FrameId(1)).clone();
    headless.commit(surface.store(), &c1).unwrap();
    let app_probe = find_by_test_id(&surface, "theme-probe-root").unwrap();
    let expected_dark_bg = headless.effective_visual(surface.store(), app_probe).background;

    // 1. Clicking "Dark" preserves the nested dark ScopedTheme's custom dark card color verbatim!
    surface
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(app_probe.raw()),
            defined: None,
            stack_index: None,
            surroundings: ComponentPageSurroundings {
                dark: Some(true),
                ..ComponentPageSurroundings::default()
            },
            meta: None,
        })
        .unwrap();
    let c2 = surface.reconcile(FrameId(2)).clone();
    headless.commit(surface.store(), &c2).unwrap();
    let ov_dark = find_by_test_id(&surface, "nv-comp-page-overlay").unwrap();
    let prev_probe = collect_descendants(&surface, ov_dark)
        .into_iter()
        .find(|&id| {
            surface
                .store()
                .try_row::<DebugId>(id)
                .is_some_and(|d| d.test_id() == "nv-comp-page-preview::theme-probe-root")
        })
        .unwrap();
    assert_eq!(
        headless.effective_visual(surface.store(), prev_probe).background,
        expected_dark_bg,
        "clicking Dark on a dark ScopedTheme inside a light ThemeProvider must preserve its custom dark card"
    );

    // 2. Clicking "Light" switches the nested dark ScopedTheme cleanly to light!
    surface
        .component_page(&ComponentPageRequest::UpdateSurroundings(
            ComponentPageSurroundings {
                dark: Some(false),
                ..ComponentPageSurroundings::default()
            },
        ))
        .unwrap();
    let c3 = surface.reconcile(FrameId(3)).clone();
    headless.commit(surface.store(), &c3).unwrap();
    let light_bg = headless.effective_visual(surface.store(), prev_probe).background;
    assert_ne!(
        light_bg, expected_dark_bg,
        "clicking Light on a dark ScopedTheme inside a light ThemeProvider must switch to light"
    );
    assert!(
        light_bg.r > 200 && light_bg.g > 200 && light_bg.b > 200,
        "expected light card background after switching to Light, got {light_bg:?}"
    );
}
