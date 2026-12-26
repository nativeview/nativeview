//! Integration tests for H1 (`ThemeProvider` & `UiProvider` `SurroundingsWrapper` polarity &
//! high-contrast sync with zero remounts) and H2 (`VariantCases` on real `nativeview-ui`
//! components: `Button`, `Badge`, and `Card`).

use core::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, ColorScheme, ContrastLevel, FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::devtools::{ComponentPageRequest, ComponentPageSurroundings};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::{provide_context, try_use_context};
use nativeview_store::NodeId;
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_ui::{
    use_theme, Accent, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardVariant,
    Skin, Theme, ThemeMode, ThemeProvider, UiProvider,
};
use nativeview_view::{component, view, ReactiveSurface, View};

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

    // 2. Badge -> primary axis `variant` (6 cases: Neutral..Hairline), active Success.
    let badge_node = find_by_test_id(&surface, "real-badge").expect("real-badge");
    let badge_st = surface
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(badge_node.raw()),
            defined: None,
            surroundings: ComponentPageSurroundings::default(),
            meta: None,
        })
        .expect("open Badge Component Page");
    assert_eq!(badge_st.component.as_deref(), Some("Badge"));
    assert!(badge_st.repeatable);
    let badge_var = badge_st.axes.iter().find(|a| a.name == "variant").expect("Badge variant axis");
    assert_eq!(
        badge_var.cases,
        vec!["Neutral", "Accent", "Success", "Warning", "Danger", "Hairline"]
    );
    assert_eq!(badge_var.active_case, Some(2)); // Success

    // 3. Card -> primary axis `variant` (3 cases: Elevated, Outlined, Subtle), active Outlined.
    let card_node = find_by_test_id(&surface, "real-card").expect("real-card");
    let card_st = surface
        .component_page(&ComponentPageRequest::Open {
            node_id: Some(card_node.raw()),
            defined: None,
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
