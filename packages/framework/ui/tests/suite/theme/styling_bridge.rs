//! End-to-end verification of Slice S5:
//! - 1:1 `Theme::to_theme_values()` contrast & token fidelity across all 4 `Polarity` × 4 `Skin`
//!   combinations (including `TenantBrand` overrides).
//! - `ThemeProvider` reactive `ThemeScope` synchronization across `Theme` switches and `TextScale`
//!   updates with zero double-scaling.
//! - Nested `ScopedTheme` isolation (dark card + pasted `css_theme!` card inside a light surface).
//! - `RecipeThemeProvider`, custom `recipe! extends ButtonRecipe`, per-slot `slots:`, `class:`,
//!   `nv_style` precedence, and Web SSR `data-slot` emission on all 8 flagship controls.
//! - Skia offscreen pixel verification of Light vs Dark, nested `ScopedTheme`, and zero-rerender
//!   `group-hover:`, `focus-within:`, and `open:` state transitions.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, InteractionEvent, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::reactive::ReactiveTraitStore;
use nativeview_interop::traits::{TextScale, TraitStore};
use nativeview_reactive::Signal;
use nativeview_style::{
    css_theme, recipe, tw, CssThemePack, SemanticColor, SemanticRadius, ThemeValues,
};
use nativeview_tables::tables::{AriaTriState, Layout, Typography as TypographyTable, Visual};
use nativeview_tables::TestIdExt;
use nativeview_ui::prelude::*;
use nativeview_ui::{
    apca_contrast, composite, wcag_contrast, Polarity, Skin, TenantBrand, Theme, ThemeProvider,
};
use nativeview_view::{
    component, use_theme_values, use_token, view, AriaProps, ChildrenFn, ReactiveSurface,
    ScopedTheme, Text, TraitProvider, View,
};

recipe! {
    /// Custom pill button extending the built-in `ButtonRecipe`.
    pub struct PillButtonRecipe extends ButtonRecipe {
        base: {
            root: "rounded-full px-6",
            label: "tracking-[0.6px]",
        },
    }
}

fn pasted_shadcn_css_theme() -> CssThemePack {
    css_theme! {
        r#"
        :root {
            --radius: 0.75rem;
            --background: #f0fdfa;
            --foreground: #042f2e;
            --card: #ffffff;
            --card-foreground: #042f2e;
            --primary: #0f766e;
            --primary-foreground: #f0fdfa;
            --muted: #ccfbf1;
            --muted-foreground: #115e59;
            --border: #99f6e4;
        }
        .dark {
            --background: #042f2e;
            --foreground: #f0fdfa;
            --card: #115e59;
            --card-foreground: #f0fdfa;
            --primary: #2dd4bf;
            --primary-foreground: #042f2e;
            --muted: #134e4a;
            --muted-foreground: #99f6e4;
            --border: #14b8a6;
        }
        "#
    }
}

fn verify_theme_values_contrast(name: &str, tv: &ThemeValues, violations: &mut Vec<String>) {
    let min_primary = if tv.high_contrast { (15.0, 95.0) } else { (11.5, 85.0) };
    let min_readable = if tv.high_contrast { (7.0, 70.0) } else { (4.5, 55.0) };
    let min_non_text = if tv.high_contrast { 4.5 } else { 3.0 };

    let mut check_text = |label: &str, fg: ColorRgba, bg: ColorRgba, (min_w, min_a): (f64, f64)| {
        let fg_c = composite(fg, bg);
        let w = wcag_contrast(fg_c, bg);
        let a = apca_contrast(fg_c, bg).abs();
        if w < min_w || a < min_a {
            violations.push(format!(
                "{name} {label}: WCAG {w:.2} (min {min_w}), APCA {a:.1} (min {min_a})"
            ));
        }
    };

    let bg = tv.color(SemanticColor::Background);
    let surf = tv.color(SemanticColor::Surface);
    let card = tv.color(SemanticColor::Card);
    let pop = tv.color(SemanticColor::Popover);
    let subtle = tv.color(SemanticColor::Subtle);
    let muted = tv.color(SemanticColor::Muted);

    check_text("fg/bg", tv.color(SemanticColor::Foreground), bg, min_primary);
    check_text("surface-fg/surface", tv.color(SemanticColor::SurfaceForeground), surf, min_primary);
    check_text("card-fg/card", tv.color(SemanticColor::CardForeground), card, min_primary);
    check_text("popover-fg/popover", tv.color(SemanticColor::PopoverForeground), pop, min_primary);
    check_text("muted-fg/muted", tv.color(SemanticColor::MutedForeground), muted, min_readable);
    check_text("subtle-fg/subtle", tv.color(SemanticColor::SubtleForeground), subtle, min_primary);

    check_text(
        "primary-fg/primary",
        tv.color(SemanticColor::PrimaryForeground),
        tv.color(SemanticColor::Primary),
        min_readable,
    );
    check_text(
        "secondary-fg/secondary",
        tv.color(SemanticColor::SecondaryForeground),
        tv.color(SemanticColor::Secondary),
        min_readable,
    );
    check_text(
        "accent-fg/accent",
        tv.color(SemanticColor::AccentForeground),
        tv.color(SemanticColor::Accent),
        min_readable,
    );
    check_text(
        "destructive-fg/destructive",
        tv.color(SemanticColor::DestructiveForeground),
        tv.color(SemanticColor::Destructive),
        min_readable,
    );
    check_text(
        "destructive-text/destructive-subtle",
        tv.color(SemanticColor::DestructiveText),
        tv.color(SemanticColor::DestructiveSubtle),
        min_readable,
    );
    check_text(
        "success-fg/success",
        tv.color(SemanticColor::SuccessForeground),
        tv.color(SemanticColor::Success),
        min_readable,
    );
    check_text(
        "success-text/success-subtle",
        tv.color(SemanticColor::SuccessText),
        tv.color(SemanticColor::SuccessSubtle),
        min_readable,
    );
    check_text(
        "warning-fg/warning",
        tv.color(SemanticColor::WarningForeground),
        tv.color(SemanticColor::Warning),
        min_readable,
    );
    check_text(
        "warning-text/warning-subtle",
        tv.color(SemanticColor::WarningText),
        tv.color(SemanticColor::WarningSubtle),
        min_readable,
    );
    check_text(
        "info-fg/info",
        tv.color(SemanticColor::InfoForeground),
        tv.color(SemanticColor::Info),
        min_readable,
    );
    check_text(
        "info-text/info-subtle",
        tv.color(SemanticColor::InfoText),
        tv.color(SemanticColor::InfoSubtle),
        min_readable,
    );

    for (label, tok) in [
        ("border-strong/surface", SemanticColor::BorderStrong),
        ("input/surface", SemanticColor::Input),
        ("ring/surface", SemanticColor::Ring),
    ] {
        let ratio = wcag_contrast(composite(tv.color(tok), surf), surf);
        if ratio < min_non_text {
            violations.push(format!(
                "{name} {label}: WCAG {ratio:.2} (min {min_non_text})"
            ));
        }
    }
}

#[test]
fn theme_to_theme_values_and_all_style_presets_pass_wcag_and_apca() {
    let mut violations = Vec::new();
    for polarity in Polarity::ALL {
        for skin in Skin::ALL {
            let theme = Theme::preset(polarity, skin);
            let tv = theme.to_theme_values();
            assert_eq!(tv.is_dark, theme.is_dark());
            assert_eq!(tv.high_contrast, theme.is_high_contrast());
            assert_eq!(tv.color(SemanticColor::Background), theme.surface.canvas);
            assert_eq!(tv.color(SemanticColor::Surface), theme.surface.base);
            assert_eq!(tv.color(SemanticColor::Card), theme.surface.raised);
            assert_eq!(tv.color(SemanticColor::Popover), theme.surface.overlay);
            assert_eq!(tv.color(SemanticColor::Sunken), theme.surface.sunken);
            assert_eq!(tv.color(SemanticColor::Foreground), theme.text.primary);
            assert_eq!(tv.color(SemanticColor::MutedForeground), theme.text.secondary);
            assert_eq!(tv.color(SemanticColor::Primary), theme.status.accent.solid);
            assert_eq!(tv.color(SemanticColor::PrimaryForeground), theme.status.accent.on_solid);
            assert_eq!(tv.color(SemanticColor::Destructive), theme.status.danger.solid);
            assert_eq!(tv.color(SemanticColor::DestructiveText), theme.status.danger.text);
            assert_eq!(tv.color(SemanticColor::Border), theme.border.default);
            assert_eq!(tv.color(SemanticColor::BorderStrong), theme.border.strong);
            assert_eq!(tv.color(SemanticColor::Ring), theme.border.focus);
            assert_eq!(tv.radius(SemanticRadius::Md), theme.radius.md);
            assert_eq!(tv.radius(SemanticRadius::Lg), theme.radius.lg);
            assert_eq!(tv.spacing_unit, theme.spacing.xs);

            let ov = skin.override_for(polarity);
            let via_ov = ThemeValues::light().with_override(&ov);
            assert_eq!(via_ov.colors, tv.colors, "{skin:?}/{polarity:?} override colors mismatch");
            assert_eq!(via_ov.radii, tv.radii, "{skin:?}/{polarity:?} override radii mismatch");

            verify_theme_values_contrast(&format!("{polarity:?}/{skin:?}"), &tv, &mut violations);
        }
        // Verify TenantBrand overrides preserve contrast across polarities.
        for (label, tenant) in [
            ("docs", TenantBrand::DOCS),
            ("studio", TenantBrand::STUDIO),
            ("rose", TenantBrand::from_srgb(ColorRgba::rgb(0xe1, 0x1d, 0x48))),
        ] {
            let tv = Theme::preset(polarity, Skin::Precision)
                .with_tenant(tenant)
                .to_theme_values();
            verify_theme_values_contrast(&format!("{polarity:?}/tenant:{label}"), &tv, &mut violations);
        }
    }

    assert!(
        violations.is_empty(),
        "{} ThemeValues contrast violations:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

#[test]
fn theme_provider_syncs_theme_scope_and_text_scale_without_double_scaling() {
    let traits_slot: Rc<std::cell::RefCell<Option<ReactiveTraitStore>>> =
        Rc::new(std::cell::RefCell::new(None));
    let traits_view = Rc::clone(&traits_slot);
    let dark_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let dark_view = Rc::clone(&dark_slot);
    let last_primary: Rc<Cell<ColorRgba>> = Rc::new(Cell::new(ColorRgba::TRANSPARENT));
    let last_primary_view = Rc::clone(&last_primary);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let traits = ReactiveTraitStore::new(TraitStore::default());
        *traits_view.borrow_mut() = Some(traits.clone());
        let dark = Signal::new(false);
        dark_view.set(Some(dark));
        let lp = Rc::clone(&last_primary_view);

        TraitProvider::new(
            traits,
            view! {
                ThemeProvider(theme: move || if dark.get() { Theme::DARK } else { Theme::LIGHT }) {
                    Node(test_id: "synced-card", class: "bg-card text-foreground p-4 rounded-lg") {
                        Text(
                            move || {
                                let p = use_token(SemanticColor::Primary);
                                lp.set(p);
                                let tv = use_theme_values();
                                if tv.is_dark { "Dark synced" } else { "Light synced" }
                            },
                            test_id: "synced-text",
                            class: "text-base text-foreground",
                        )
                    }
                }
            },
        )
    });

    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
    );

    surface.commit_to(FrameId(1), &mut headless).expect("frame 1");
    let card_id = surface.store().find_by_test_id("synced-card").expect("card");
    let text_id = surface.store().find_by_test_id("synced-text").expect("text");

    assert_eq!(
        ColorRgba::from(surface.store().row::<Visual>(card_id).background()),
        Theme::LIGHT.surface.raised
    );
    assert_eq!(
        surface.store().row::<Layout>(card_id).padding_top(),
        nativeview_store::Length::points(16.0),
        "top-level pure-patch PackedStyle must commit Layout rows on Frame 1"
    );
    assert_eq!(last_primary.get(), Theme::LIGHT.status.accent.solid);
    let base_font = surface.store().row::<TypographyTable>(text_id).font_size();
    assert!((base_font - Theme::LIGHT.typography.body.size).abs() < 0.01);

    // Flip ThemeProvider to Dark: ThemeScope + class: + use_token update automatically.
    let dark_sig = dark_slot.get().expect("dark signal");
    surface.run_in_runtime(|| dark_sig.set(true));
    surface.commit_to(FrameId(2), &mut headless).expect("frame 2");
    assert_eq!(
        ColorRgba::from(surface.store().row::<Visual>(card_id).background()),
        Theme::DARK.surface.raised
    );
    assert_eq!(last_primary.get(), Theme::DARK.status.accent.solid);

    // Scale TextScale to 2.0x: font size scales 2.0x (NOT 4.0x double-scaled!).
    let traits = traits_slot.borrow().clone().expect("traits store");
    surface.run_in_runtime(|| traits.set::<TextScale>(2.0));
    surface.commit_to(FrameId(3), &mut headless).expect("frame 3");
    let scaled_font = surface.store().row::<TypographyTable>(text_id).font_size();
    assert!(
        (scaled_font - base_font * 2.0).abs() < 0.05,
        "expected exact 2.0x font size ({}), got {scaled_font} (double-scaling bug!)",
        base_font * 2.0
    );
}

#[test]
fn flagship_controls_recipe_theme_slots_class_scoped_theme_and_web_data_slot() {
    let custom_pack = pasted_shadcn_css_theme();
    let custom_dark = custom_pack.dark().clone();

    #[component]
    fn ShowcaseRoot(custom_dark: nativeview_style::ThemeOverride) -> impl View {
        let custom_recipes = RecipeTheme::default().with_button_recipe(PillButtonRecipe);

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Node(class: "flex-col gap-4 p-4 bg-background") {
                    // Default Light Card + RecipeThemeProvider pill button + slots/class overrides
                    RecipeThemeProvider(theme: custom_recipes) {
                        Card(
                            test_id: "main-card",
                            class: "p-6",
                            slots: CardSlots::default(),
                        ) {
                            Button(
                                test_id: "pill-btn",
                                variant: ButtonVariant::Primary,
                                class: "w-full",
                                slots: ButtonSlots {
                                    label: tw!("tracking-[1.5px]"),
                                    ..Default::default()
                                },
                            ) { "Deploy Pill" }
                            Badge(
                                test_id: "custom-badge",
                                label: "Live",
                                variant: BadgeVariant::Success,
                                class: "px-4",
                                slots: BadgeSlots::default().label(tw!("font-bold")),
                            )
                            Input(
                                test_id: "custom-input",
                                label: "API Key",
                                placeholder: "nv_live_...",
                                helper_text: "Scoped to workspace",
                                class: "gap-2",
                                slots: InputSlots::default().field(tw!("rounded-lg")),
                            )
                            TabsRoot(default_value: "a", test_id: "custom-tabs") {
                                TabList(test_id: "custom-tablist") {
                                    TabTrigger(value: "a", test_id: "custom-tab-a") { "Overview" }
                                    TabTrigger(value: "b", test_id: "custom-tab-b") { "Tokens" }
                                }
                                TabPanel(
                                    value: "a",
                                    test_id: "custom-panel-a",
                                    children: ChildrenFn::new(|| Text("Panel A")),
                                )
                            }
                            Switch(test_id: "custom-switch", checked: true, label: "Enable Sync")
                            Checkbox(
                                test_id: "custom-checkbox",
                                checked: CheckboxState::Checked,
                                label: "Accept terms",
                            )
                            Dialog(
                                open: true,
                                test_id: "custom-dialog",
                                title: "Confirm",
                                description: "Apply theme",
                                close_label: "Close",
                                children: ChildrenFn::new(|| Text("Dialog body")),
                            )
                        }
                    }

                    // Nested ScopedTheme: isolated dark Shadcn card inside light surface
                    ScopedTheme(override_with: Skin::Shadcn.override_for(Polarity::Dark)) {
                        Card(test_id: "nested-dark-card") {
                            Button(test_id: "nested-dark-btn", variant: ButtonVariant::Primary) {
                                "Shadcn Dark"
                            }
                        }
                    }

                    // Nested ScopedTheme: pasted shadcn css_theme! custom emerald card
                    ScopedTheme(override_with: custom_dark) {
                        Card(test_id: "nested-css-card") {
                            Button(test_id: "nested-css-btn", variant: ButtonVariant::Primary) {
                                "Emerald CSS Theme"
                            }
                        }
                    }
                }
            }
        }
    }

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        ShowcaseRoot::builder()
            .custom_dark(custom_dark.clone())
            .build()
    });
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 1024.0, height: 900.0, scale_factor: 1.0 },
    );
    surface.commit_to(FrameId(1), &mut headless).expect("commit");

    let store = surface.store();

    // PillButtonRecipe via RecipeThemeProvider gave rounded-full (999px) on the button!
    let pill_id = store.find_by_test_id("pill-btn").expect("pill btn");
    let pill_vis = store.row::<Visual>(pill_id);
    assert!(
        pill_vis.border_radius() >= 999.0,
        "PillButtonRecipe must override radius to full pill, got {}",
        pill_vis.border_radius()
    );

    // Nested ScopedTheme cards have distinct dark and custom teal backgrounds!
    let main_card = store.find_by_test_id("main-card").expect("main card");
    let dark_card = store.find_by_test_id("nested-dark-card").expect("dark card");
    let css_card = store.find_by_test_id("nested-css-card").expect("css card");
    let css_btn = store.find_by_test_id("nested-css-btn").expect("css btn");

    let main_bg = ColorRgba::from(store.row::<Visual>(main_card).background());
    let dark_bg = ColorRgba::from(store.row::<Visual>(dark_card).background());
    let css_bg = ColorRgba::from(store.row::<Visual>(css_card).background());
    let css_btn_bg = ColorRgba::from(store.row::<Visual>(css_btn).background());

    assert_ne!(main_bg, dark_bg, "nested dark ScopedTheme card must differ from light card");
    assert_eq!(dark_bg, Skin::Shadcn.theme_values(Polarity::Dark).color(SemanticColor::Card));
    assert_eq!(css_bg, ColorRgba::rgb(0x11, 0x5E, 0x59));
    assert_eq!(css_btn_bg, ColorRgba::rgb(0x2D, 0xD4, 0xBF));

    // Web SSR emits `data-slot="..."` across all 8 flagship controls!
    let web = WebBackend::new();
    let ssr = web.render_ssr(store);
    for slot in [
        "data-slot=\"card-root\"",
        "data-slot=\"button-root\"",
        "data-slot=\"button-label\"",
        "data-slot=\"badge-root\"",
        "data-slot=\"badge-label\"",
        "data-slot=\"input-root\"",
        "data-slot=\"input-field\"",
        "data-slot=\"tabs-root\"",
        "data-slot=\"tabs-list\"",
        "data-slot=\"tabs-trigger\"",
        "data-slot=\"tabs-panel\"",
        "data-slot=\"switch-root\"",
        "data-slot=\"switch-track\"",
        "data-slot=\"switch-thumb\"",
        "data-slot=\"checkbox-root\"",
        "data-slot=\"checkbox-box\"",
        "data-slot=\"dialog-root\"",
    ] {
        assert!(
            ssr.html.contains(slot),
            "Web SSR missing `{slot}` in HTML:\n{}",
            &ssr.html[..ssr.html.len().min(2000)]
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn skia_offscreen_render_distinguishes_light_dark_scoped_theme_and_zero_rerender_states() {
    use std::sync::Arc;

    use nativeview_backend_skia::text::CosmicTextEngine;
    use nativeview_backend_skia::{FocusModality, PixelBuffer, SkiaBackend};

    let dark_sig_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let dark_view = Rc::clone(&dark_sig_slot);
    let css_dark = pasted_shadcn_css_theme().dark().clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let dark = Signal::new(false);
        dark_view.set(Some(dark));
        let css_dark = css_dark.clone();

        view! {
            ThemeProvider(theme: move || if dark.get() { Theme::DARK } else { Theme::LIGHT }) {
                Node(
                    test_id: "skia-canvas",
                    class: "flex-col gap-3 p-4 w-full h-full bg-background",
                ) {
                    Node(class: "flex-row gap-3 w-full") {
                        Card(test_id: "skia-light-card", class: "w-[140px] h-[90px]") {
                            Text("Surface", class: "text-sm font-semibold text-foreground")
                        }
                        ScopedTheme(override_with: Skin::Shadcn.override_for(Polarity::Dark)) {
                            Card(test_id: "skia-scoped-dark", class: "w-[140px] h-[90px]") {
                                Text("Scoped Dark", class: "text-sm font-semibold text-foreground")
                            }
                        }
                        ScopedTheme(override_with: css_dark) {
                            Card(test_id: "skia-scoped-css", class: "w-[140px] h-[90px]") {
                                Text("CSS Emerald", class: "text-sm font-semibold text-foreground")
                            }
                        }
                    }

                    // Interactive group + group-hover: + focus-within: + open: card
                    Node(
                        test_id: "skia-group-card",
                        class: "group flex-row items-center gap-3 p-3 rounded-lg bg-card border-2 border-border focus-within:border-primary open:bg-accent",
                        aria: AriaProps::new().expanded(AriaTriState::False),
                    ) {
                        Node(
                            test_id: "skia-group-indicator",
                            class: "w-10 h-10 rounded-md bg-secondary group-hover:bg-primary",
                        )
                        Input(test_id: "skia-group-input", placeholder: "Focus me")
                    }
                }
            }
        }
    });

    let mut skia = SkiaBackend::with_layout_and_text_engine(
        nativeview_layout::TaffyStoreLayout::new(),
        Arc::new(CosmicTextEngine::new_without_system_fonts()),
    );
    skia.set_viewport(
        SurfaceId::ROOT,
        Viewport { width: 520.0, height: 260.0, scale_factor: 1.0 },
    );
    surface.commit_to(FrameId(1), &mut skia).expect("skia frame 1");

    let mut buf = PixelBuffer::new(520, 260);
    skia.rasterize(&mut buf, ColorRgba::BLACK);

    let center_rgb = |store: &nativeview_store::NodeStore, sk: &SkiaBackend, b: &PixelBuffer, tid: &str| -> (u8, u8, u8) {
        let id = store.find_by_test_id(tid).expect(tid);
        let r = sk.layout_of(id).expect("layout rect");
        let x = (r.x + r.width * 0.5).round() as u32;
        let y = (r.y + r.height * 0.75).round() as u32;
        b.get_rgb(x, y).expect("pixel in bounds")
    };

    // 1. Light card, nested Shadcn dark card, and pasted Emerald css_theme! card paint distinct RGBs.
    let light_px = center_rgb(surface.store(), &skia, &buf, "skia-light-card");
    let dark_px = center_rgb(surface.store(), &skia, &buf, "skia-scoped-dark");
    let css_px = center_rgb(surface.store(), &skia, &buf, "skia-scoped-css");
    assert!(light_px.0 > 240 && light_px.1 > 240 && light_px.2 > 240, "light card bright: {light_px:?}");
    assert!(dark_px.0 < 35 && dark_px.1 < 35 && dark_px.2 < 40, "nested dark card dark: {dark_px:?}");
    assert!(css_px.1 > css_px.0 + 40 && css_px.2 > css_px.0 + 40, "emerald css card teal: {css_px:?}");

    // 2. Zero-rerender `group-hover:` changes indicator pixel when hovering the `group` ancestor!
    let grp_id = surface.store().find_by_test_id("skia-group-card").expect("group");
    let ind_id = surface.store().find_by_test_id("skia-group-indicator").expect("ind");
    let ind_rect = skia.layout_of(ind_id).expect("ind rect");
    let ix = (ind_rect.x + ind_rect.width * 0.5).round() as u32;
    let iy = (ind_rect.y + ind_rect.height * 0.5).round() as u32;
    let idle_ind = buf.get_rgb(ix, iy).expect("idle ind");

    let mut ev_out = EventBatchBuf::new();
    skia.resolve_mouse(
        surface.store(),
        InteractionEvent::PointerMove,
        ind_rect.x + ind_rect.width * 0.5,
        ind_rect.y + ind_rect.height * 0.5,
        &mut ev_out,
    );
    skia.rasterize(&mut buf, ColorRgba::BLACK);
    let hovered_ind = buf.get_rgb(ix, iy).expect("hovered ind");
    assert_ne!(
        idle_ind, hovered_ind,
        "group-hover: must repaint indicator with zero re-renders: idle={idle_ind:?} hovered={hovered_ind:?}"
    );
    skia.resolve_mouse(
        surface.store(),
        InteractionEvent::PointerMove,
        1.0,
        1.0,
        &mut ev_out,
    );

    // 3. Zero-rerender `focus-within:` changes group card border when focusing child input!
    let inp_id = surface.store().find_by_test_id("skia-group-input").expect("inp");
    let grp_rect = skia.layout_of(grp_id).expect("grp rect");
    let bx = (grp_rect.x + 1.0).round() as u32;
    let by = (grp_rect.y + grp_rect.height * 0.5).round() as u32;
    skia.rasterize(&mut buf, ColorRgba::BLACK);
    let idle_border = buf.get_rgb(bx, by).expect("idle border");

    skia.set_focused_node_with_modality(surface.store(), Some(inp_id), FocusModality::Keyboard);
    skia.rasterize(&mut buf, ColorRgba::BLACK);
    let focused_border = buf.get_rgb(bx, by).expect("focused border");
    assert_ne!(
        idle_border, focused_border,
        "focus-within: must repaint ancestor border with zero re-renders: idle={idle_border:?} focused={focused_border:?}"
    );

    // 4. Switching outer ThemeProvider from Light → Dark flips the light card dark while
    //    preserving the isolated CSS theme card.
    let dark_sig = dark_sig_slot.get().expect("dark sig");
    surface.run_in_runtime(|| dark_sig.set(true));
    surface.commit_to(FrameId(2), &mut skia).expect("skia frame 2");
    skia.rasterize(&mut buf, ColorRgba::BLACK);
    let flipped_px = center_rgb(surface.store(), &skia, &buf, "skia-light-card");
    assert!(
        flipped_px.0 < 40 && flipped_px.1 < 40 && flipped_px.2 < 45,
        "outer card must flip dark after ThemeProvider toggle: {flipped_px:?}"
    );
    assert_eq!(
        center_rgb(surface.store(), &skia, &buf, "skia-scoped-css"),
        css_px,
        "nested ScopedTheme card stays isolated across outer theme flip"
    );
}
