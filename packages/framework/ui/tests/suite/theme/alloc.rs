//! Zero-allocation guard for steady-state theme resolution and lookup ([INV:bench-and-alloc-guards]):
//! preset lookup, OS-following resolution, runtime accent re-derivation, `use_theme()` context
//! reads during reactive updates, and the `Hex` `style:` bridge writing into a reused buffer.

use std::cell::Cell;
use std::fmt::Write as _;
use std::hint::black_box;

use nativeview_abi::{ColorScheme, ContrastLevel, FrameId, SurfaceId};
use nativeview_interop::traits::{TextScale, TraitOverrides};
use nativeview_reactive::{create_effect, Signal};
use nativeview_ui::{
    use_theme, Accent, Appearance, ColorHex, Polarity, Skin, Theme, ThemeConfig, ThemeProvider,
    Typography,
};
use nativeview_view::{component, AnyView, ReactiveSurface, TraitScope, View};

use nativeview_test_support::count_allocs;

#[test]
fn counting_allocator_detects_allocations() {
    let (b, allocs) = count_allocs(|| black_box(Box::new(1u8)));
    drop(b);
    assert!(allocs > 0, "CountingAlloc self-check: a Box must be counted");
}

#[test]
fn theme_resolution_accent_override_and_hex_bridge_allocate_nothing() {
    let appearances = [
        Appearance::LIGHT,
        Appearance::DARK,
        Appearance {
            scheme: ColorScheme::Light,
            contrast: ContrastLevel::High,
        },
        Appearance {
            scheme: ColorScheme::Dark,
            contrast: ContrastLevel::High,
        },
    ];
    let mut buf = String::with_capacity(64);
    let (checksum, allocs) = count_allocs(|| {
        let mut sum = 0u32;
        for _ in 0..200 {
            for skin in Skin::ALL {
                for os in appearances {
                    let theme = black_box(ThemeConfig::new(skin)).resolve(black_box(os));
                    let custom = theme.with_accent(black_box(Accent::VIOLET));
                    sum = sum.wrapping_add(custom.status.accent.solid.to_u32());
                    buf.clear();
                    let _ = write!(buf, "color: {};", theme.text.primary.hex());
                    sum = sum.wrapping_add(buf.len() as u32);
                }
            }
            for p in Polarity::ALL {
                sum = sum.wrapping_add(Theme::preset(p, Skin::Precision).surface.canvas.to_u32());
            }
            for scale in [0.85_f32, 1.0, 1.5, 2.0, 3.0] {
                let scaled = Theme::DARK.with_text_scale(black_box(scale));
                let ambient = Theme::LIGHT.apply_trait_text_scale(black_box(scale));
                let scoped = scaled.apply_scoped_text_scale(black_box(1.0));
                let ctrl_h = scaled.scaled_control_px(black_box(38.0));
                let typo = Typography::scaled(black_box(scale));
                sum = sum.wrapping_add(
                    ctrl_h.to_bits()
                        ^ ambient.typography.body.size.to_bits()
                        ^ scoped.typography.body.size.to_bits()
                        ^ typo.display_lg.size.to_bits(),
                );
            }
        }
        sum
    });
    assert!(checksum > 0);
    assert_eq!(
        allocs, 0,
        "steady-state theme resolution and Dynamic Type scaling must not allocate"
    );
}

thread_local! {
    static READ_ALLOCS: Cell<usize> = const { Cell::new(usize::MAX) };
    static FIRST_READ_ALLOCS: Cell<usize> = const { Cell::new(usize::MAX) };
    static RENDERS: Cell<usize> = const { Cell::new(0) };
}

#[component]
fn Reader() -> impl View {
    create_effect(|| {
        // The first read registers this effect as a subscriber; measured separately so the initial
        // subscription cost is visible and subsequent reads are proven allocation-free.
        let (first, first_allocs) = count_allocs(use_theme);
        FIRST_READ_ALLOCS.with(|c| c.set(first_allocs));
        let (theme, allocs) = count_allocs(|| {
            let mut last = first;
            for _ in 0..1_000 {
                last = black_box(use_theme());
            }
            last
        });
        READ_ALLOCS.with(|c| c.set(allocs));
        RENDERS.with(|c| c.set(c.get() + 1));
        let _ = black_box(theme.surface.canvas);
    });
}

thread_local! {
    static DARK: Cell<Option<Signal<bool>>> = const { Cell::new(None) };
}

#[component]
fn ThemedApp() -> impl View {
    let dark = Signal::new(false);
    DARK.with(|d| d.set(Some(dark)));
    ThemeProvider::builder()
        .theme(move || if dark.get() { Theme::DARK } else { Theme::LIGHT })
        .children(AnyView::new(TraitScope::new(
            TraitOverrides::single::<TextScale>(1.5),
            Reader::builder().build(),
        )))
        .build()
}

#[test]
fn use_theme_context_reads_allocate_nothing_across_rerenders() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || ThemedApp::builder().build());
    let _ = surface.reconcile(FrameId(1));
    assert_eq!(RENDERS.with(Cell::get), 1);
    assert_eq!(
        READ_ALLOCS.with(Cell::get),
        0,
        "1,000 use_theme() reads must not allocate"
    );

    // A theme switch re-runs the subscribed effect; its reads stay allocation-free.
    let dark = DARK.with(Cell::get).expect("signal registered");
    surface.run_in_runtime(|| {
        dark.set(true);
    });
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(
        RENDERS.with(Cell::get),
        2,
        "theme switch re-runs the reader effect once"
    );
    assert_eq!(READ_ALLOCS.with(Cell::get), 0);
    let first = FIRST_READ_ALLOCS.with(Cell::get);
    assert!(
        first <= 1,
        "per-update use_theme() subscription allocated {first} times (max 1)"
    );
}

#[test]
fn recipe_theme_default_look_and_skin_construction_allocate_nothing() {
    use nativeview_ui::{PlatformLook, RecipeTheme, Skin};

    let (themes, allocs) = count_allocs(|| {
        black_box((
            RecipeTheme::default(),
            RecipeTheme::new(),
            RecipeTheme::for_platform_look(PlatformLook::Terminal),
            RecipeTheme::for_skin(Skin::Soft),
            RecipeTheme::for_skin(Skin::Shadcn),
            RecipeTheme::for_skin(Skin::Editorial),
        ))
    });
    drop(themes);
    assert_eq!(
        allocs, 0,
        "lazy RecipeTheme constructors must perform 0 heap allocations"
    );
}

#[test]
fn cached_theme_presets_and_skin_recipes_allocate_zero_in_steady_state() {
    use std::sync::Arc;

    use nativeview_abi::ColorRgba;
    use nativeview_style::{StyleEnv, StyleSpec, ThemeStyleCache, TypedStyle};
    use nativeview_ui::{
        cached_theme_style, ui_preset_key, BadgeRecipeProps, BadgeVariant, CardRecipeProps,
        CardVariant, InputRecipeProps, RecipeTheme, TenantBrand,
    };

    let preset_id = ui_preset_key("test.alloc.preset", 1);
    let themes = [
        Theme::preset(Polarity::Light, Skin::Precision),
        Theme::preset(Polarity::Dark, Skin::Precision),
        Theme::preset(Polarity::Light, Skin::Shadcn),
        Theme::preset(Polarity::Dark, Skin::Editorial),
        Theme::preset(Polarity::HighContrastDark, Skin::Soft),
        Theme::preset(Polarity::Light, Skin::Shadcn)
            .with_tenant(TenantBrand::from_srgb(ColorRgba::rgb(0xE1, 0x1D, 0x48))),
    ];

    // Every distinct (Skin, Polarity, TenantBrand) must yield a distinct cache key and distinct Arc.
    let mut keys = Vec::new();
    let mut warmed = Vec::new();
    for theme in &themes {
        keys.push(theme.style_cache_key());
        let spec = cached_theme_style(theme, preset_id, |t| {
            TypedStyle::new()
                .bg(t.surface.raised)
                .border(1.0, t.border.default)
                .radius(t.radius.md)
        });
        let StyleSpec::Packed(arc) = spec else {
            panic!("cached_theme_style must return StyleSpec::Packed");
        };
        warmed.push(arc);
    }
    for i in 0..keys.len() {
        for j in (i + 1)..keys.len() {
            assert_ne!(keys[i], keys[j], "themes {i} and {j} collided on style_cache_key");
            assert!(
                !Arc::ptr_eq(&warmed[i], &warmed[j]),
                "distinct themes {i} and {j} must not share a PackedStyle"
            );
        }
    }

    // 500 steady-state lookups across all 6 themes must allocate 0 bytes and hit identical Arcs.
    let ((), preset_allocs) = count_allocs(|| {
        for _ in 0..500 {
            for (theme, expected) in themes.iter().zip(warmed.iter()) {
                let spec = black_box(cached_theme_style(theme, preset_id, |_| {
                    unreachable!("cache hit must not invoke builder")
                }));
                let StyleSpec::Packed(arc) = spec else {
                    panic!("expected StyleSpec::Packed");
                };
                assert!(Arc::ptr_eq(&arc, expected));
            }
        }
    });
    assert_eq!(
        preset_allocs, 0,
        "steady-state cached_theme_style hits allocated {preset_allocs} times"
    );

    // Non-default skins (Shadcn, Editorial, Soft) in RecipeTheme must resolve slots AND hit
    // ThemeStyleCache with 0 heap allocations in steady state.
    let cache = ThemeStyleCache::new();
    let env = StyleEnv::default();
    let badge_props = BadgeRecipeProps {
        variant: BadgeVariant::Accent,
        subtle: false,
        ..BadgeRecipeProps::default()
    };
    let card_props = CardRecipeProps {
        variant: CardVariant::Outlined,
        ..CardRecipeProps::default()
    };
    let input_props = InputRecipeProps::default();

    for skin in [Skin::Shadcn, Skin::Editorial, Skin::Soft] {
        let rt = RecipeTheme::for_skin(skin);
        let tv = Theme::preset(Polarity::Light, skin).to_theme_values();

        // Warm up once.
        let b_warm = rt.resolve_badge(&badge_props).root.resolve_cached(&cache, &tv, &env);
        let c_warm = rt.resolve_card(&card_props).root.resolve_cached(&cache, &tv, &env);
        let i_warm = rt.resolve_input(&input_props).field.resolve_cached(&cache, &tv, &env);

        let ((), skin_allocs) = count_allocs(|| {
            for _ in 0..200 {
                let b = rt.resolve_badge(&badge_props).root.resolve_cached(&cache, &tv, &env);
                let c = rt.resolve_card(&card_props).root.resolve_cached(&cache, &tv, &env);
                let i = rt.resolve_input(&input_props).field.resolve_cached(&cache, &tv, &env);
                assert!(Arc::ptr_eq(&b, &b_warm));
                assert!(Arc::ptr_eq(&c, &c_warm));
                assert!(Arc::ptr_eq(&i, &i_warm));
            }
        });
        assert_eq!(
            skin_allocs, 0,
            "steady-state RecipeTheme({skin:?}) resolve + ThemeStyleCache hit allocated {skin_allocs} times"
        );
    }
}

#[test]
fn cached_ui_controls_update_immediately_on_skin_polarity_and_tenant_brand_switches() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_abi::ColorRgba;
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_reactive::LocalSignal;
    use nativeview_store::Rgba;
    use nativeview_tables::tables::Visual;
    use nativeview_tables::TestIdExt;
    use nativeview_ui::{
        Button, ButtonVariant, Card, CardVariant, IconButton, PresentationPolicy, Stepper,
        TenantBrand, ThemeMode, UiProvider,
    };
    use nativeview_view::{Node, Text};

    let skin_h: Rc<RefCell<Option<LocalSignal<Skin>>>> = Rc::new(RefCell::new(None));
    let mode_h: Rc<RefCell<Option<LocalSignal<ThemeMode>>>> = Rc::new(RefCell::new(None));
    let tenant_h: Rc<RefCell<Option<LocalSignal<Option<TenantBrand>>>>> =
        Rc::new(RefCell::new(None));
    let (sh, mh, th) = (Rc::clone(&skin_h), Rc::clone(&mode_h), Rc::clone(&tenant_h));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let skin = LocalSignal::new(Skin::Precision);
        let mode = LocalSignal::new(ThemeMode::Light);
        let tenant = LocalSignal::new(None::<TenantBrand>);
        *sh.borrow_mut() = Some(skin);
        *mh.borrow_mut() = Some(mode);
        *th.borrow_mut() = Some(tenant);

        UiProvider::builder()
            .skin(skin)
            .mode(mode)
            .tenant(tenant)
            .presentation(PresentationPolicy::CUSTOM)
            .children(AnyView::new(
                Node::new()
                    .child(
                        Card::builder()
                            .test_id("card")
                            .variant(CardVariant::Outlined)
                            .children(AnyView::new(Text("Card")))
                            .build(),
                    )
                    .child(
                        Button::builder()
                            .test_id("btn")
                            .variant(ButtonVariant::Primary)
                            .children(AnyView::new(Text("Action")))
                            .build(),
                    )
                    .child(
                        IconButton::builder()
                            .test_id("icon-btn")
                            .accessibility_label("Star")
                            .icon("*")
                            .variant(ButtonVariant::Primary)
                            .build(),
                    )
                    .child(Stepper::builder().test_id("stepper").value(1.0).build()),
            ))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let card_id = surface.store().find_by_test_id("card").expect("card");
    let btn_id = surface.store().find_by_test_id("btn").expect("btn");
    let icon_id = surface.store().find_by_test_id("icon-btn").expect("icon-btn");
    let dec_id = surface
        .store()
        .find_by_test_id("stepper-decrement")
        .expect("stepper-decrement");

    let precision_light = Theme::preset(Polarity::Light, Skin::Precision);
    assert_eq!(
        surface.store().try_row::<Visual>(icon_id).unwrap().background(),
        Rgba::from(precision_light.status.accent.solid)
    );
    assert_eq!(
        surface.store().try_row::<Visual>(dec_id).unwrap().border_radius(),
        precision_light.radius.sm
    );

    // 1. Switch Skin -> Soft (pill button radius + soft 8px stepper sm radius).
    let skin_sig = skin_h.borrow().expect("skin");
    surface.run_in_runtime(|| skin_sig.set(Skin::Soft));
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    let soft_light = Theme::preset(Polarity::Light, Skin::Soft);
    assert_eq!(
        surface.store().try_row::<Visual>(btn_id).unwrap().border_radius(),
        9999.0,
        "Soft skin Button must immediately switch to rounded-full"
    );
    assert_eq!(
        surface.store().try_row::<Visual>(dec_id).unwrap().border_radius(),
        soft_light.radius.sm,
        "Soft skin Stepper must immediately update radius from cached Theme preset"
    );
    assert_eq!(
        surface.store().try_row::<Visual>(card_id).unwrap().border_radius(),
        soft_light
            .to_theme_values()
            .radius(nativeview_style::SemanticRadius::Xl2),
        "Soft skin Card must immediately update radius"
    );

    // 2. Switch Polarity -> Dark.
    let mode_sig = mode_h.borrow().expect("mode");
    surface.run_in_runtime(|| mode_sig.set(ThemeMode::Dark));
    surface.commit_to(FrameId(3), &mut headless).unwrap();

    let soft_dark = Theme::preset(Polarity::Dark, Skin::Soft);
    assert_eq!(
        surface.store().try_row::<Visual>(dec_id).unwrap().background(),
        Rgba::from(soft_dark.surface.raised),
        "Dark polarity must immediately update cached Stepper surface color"
    );

    // 3. Apply TenantBrand override -> IconButton & Button primary accent must switch immediately.
    let brand = TenantBrand::from_srgb(ColorRgba::rgb(0xE1, 0x1D, 0x48));
    let tenant_sig = tenant_h.borrow().expect("tenant");
    surface.run_in_runtime(|| tenant_sig.set(Some(brand)));
    surface.commit_to(FrameId(4), &mut headless).unwrap();

    let branded_dark = soft_dark.with_tenant(brand);
    assert_eq!(
        surface.store().try_row::<Visual>(icon_id).unwrap().background(),
        Rgba::from(branded_dark.status.accent.solid),
        "TenantBrand must immediately invalidate cached IconButton preset"
    );
    assert_eq!(
        surface.store().try_row::<Visual>(btn_id).unwrap().background(),
        Rgba::from(branded_dark.status.accent.solid),
        "TenantBrand must immediately update Button primary background"
    );
}

#[test]
fn ui_style_cache_is_reentrant_clock_evicted_and_hashes_all_theme_fields() {
    use std::sync::Arc;

    use nativeview_abi::ColorRgba;
    use nativeview_style::TypedStyle;
    use nativeview_ui::{cached_theme_style, ui_preset_key, UiStyleCache};

    // 1. Re-entrant `cached_theme_style` inside `build(theme)` must NOT panic on RefCell borrow.
    let theme = Theme::LIGHT;
    let outer_key = ui_preset_key("test.reentrant.outer", 1);
    let inner_key = ui_preset_key("test.reentrant.inner", 2);
    let outer = cached_theme_style(&theme, outer_key, |t| {
        let _nested = cached_theme_style(t, inner_key, |inner_t| {
            TypedStyle::new().bg(inner_t.surface.sunken)
        });
        TypedStyle::new().bg(t.surface.raised)
    });
    assert!(matches!(outer, nativeview_style::StyleSpec::Packed(_)));

    // 2. Bounded Clock eviction replaces ONE cold entry in-place instead of cliff-flushing all.
    let cache = UiStyleCache::with_capacity(2);
    let a = cache.get_or_build(&theme, 1, |_| TypedStyle::new().padding(4.0));
    let b = cache.get_or_build(&theme, 2, |_| TypedStyle::new().padding(8.0));
    // Touch `a` so it gets second-chance protection while `b` stays cold.
    let a_hit = cache.get_or_build(&theme, 1, |_| unreachable!("a must hit"));
    assert!(Arc::ptr_eq(&a, &a_hit));
    let _c = cache.get_or_build(&theme, 3, |_| TypedStyle::new().padding(12.0));
    assert_eq!(cache.len(), 2, "Clock eviction must keep capacity at 2, not flush to 1");
    let a_survived = cache.get_or_build(&theme, 1, |_| unreachable!("hot entry a must survive Clock eviction"));
    assert!(Arc::ptr_eq(&a, &a_survived));
    drop(b);

    // 3. Exhaustive `Theme::style_cache_key()` distinguishes elevation, motion, syntax, spacing.xl,
    //    and typography.display_lg mutations (and allocates 0 bytes).
    let base_key = theme.style_cache_key();
    let mut t_elev = theme;
    t_elev.elevation.raised = None;
    assert_ne!(t_elev.style_cache_key(), base_key, "elevation change must invalidate key");

    let mut t_motion = theme;
    t_motion.motion = t_motion.motion.reduced();
    assert_ne!(t_motion.style_cache_key(), base_key, "motion change must invalidate key");

    let mut t_syntax = theme;
    t_syntax.syntax.keyword = ColorRgba::rgb(1, 2, 3);
    assert_ne!(t_syntax.style_cache_key(), base_key, "syntax change must invalidate key");

    let mut t_spacing = theme;
    t_spacing.spacing.xl += 4.0;
    assert_ne!(t_spacing.style_cache_key(), base_key, "spacing.xl change must invalidate key");

    let mut t_typo = theme;
    t_typo.typography.display_lg.size += 2.0;
    assert_ne!(t_typo.style_cache_key(), base_key, "typography.display_lg change must invalidate key");

    let (_, allocs) = count_allocs(|| black_box(theme.style_cache_key()));
    assert_eq!(allocs, 0, "Theme::style_cache_key must allocate 0 bytes");
}

#[test]
fn card_nv_style_color_scheme_override_wins_across_theme_switches() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_reactive::LocalSignal;
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::{ColorSchemeHint, Visual};
    use nativeview_tables::TestIdExt;
    use nativeview_ui::{Card, PresentationPolicy, ThemeMode, UiProvider};
    use nativeview_view::{Node, Text};

    let mode_h: Rc<RefCell<Option<LocalSignal<ThemeMode>>>> = Rc::new(RefCell::new(None));
    let mh = Rc::clone(&mode_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mode = LocalSignal::new(ThemeMode::Dark);
        *mh.borrow_mut() = Some(mode);
        UiProvider::builder()
            .mode(mode)
            .presentation(PresentationPolicy::CUSTOM)
            .children(AnyView::new(
                Node::new()
                    .child(
                        Card::builder()
                            .test_id("card-override")
                            .nv_style(TypedStyle::new().color_scheme(ColorSchemeHint::Light))
                            .children(AnyView::new(Text("Forced Light")))
                            .build(),
                    )
                    .child(
                        Card::builder()
                            .test_id("card-default")
                            .children(AnyView::new(Text("Follows Theme")))
                            .build(),
                    ),
            ))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    let card_override = surface.store().find_by_test_id("card-override").expect("card-override");
    let card_default = surface.store().find_by_test_id("card-default").expect("card-default");

    assert_eq!(
        surface.store().try_row::<Visual>(card_override).unwrap().color_scheme(),
        ColorSchemeHint::Light,
        "explicit nv_style.color_scheme(Light) must override Dark UiProvider on Card"
    );
    assert_eq!(
        surface.store().try_row::<Visual>(card_default).unwrap().color_scheme(),
        ColorSchemeHint::Dark
    );

    // Flip Dark -> Light -> Dark: card-override MUST stay Light while card-default tracks theme.
    let mode = mode_h.borrow().expect("mode");
    surface.run_in_runtime(|| mode.set(ThemeMode::Light));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(
        surface.store().try_row::<Visual>(card_override).unwrap().color_scheme(),
        ColorSchemeHint::Light
    );
    assert_eq!(
        surface.store().try_row::<Visual>(card_default).unwrap().color_scheme(),
        ColorSchemeHint::Light
    );

    surface.run_in_runtime(|| mode.set(ThemeMode::Dark));
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(
        surface.store().try_row::<Visual>(card_override).unwrap().color_scheme(),
        ColorSchemeHint::Light,
        "explicit nv_style.color_scheme(Light) must survive Dark theme switch on Card"
    );
    assert_eq!(
        surface.store().try_row::<Visual>(card_default).unwrap().color_scheme(),
        ColorSchemeHint::Dark
    );
}
