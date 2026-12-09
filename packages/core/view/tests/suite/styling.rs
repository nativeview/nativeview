//! End-to-end tests for Slice S3 runtime styling in `nativeview-view`:
//! `ScopedTheme`, `ThemeScope`, `ThemeStyleCache` sharing + `CountingAlloc` zero-alloc guards,
//! `.class(...)` composition with `.style(...)` and fast-lane overrides, `.group()` + `group-hover:`
//! through `HeadlessBackend`, `use_token`, `use_length_token`, and `StyleEnv` resolution.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::LazyLock;

use nativeview_abi::{ColorRgba, Dimension, FrameId, InteractionEvent, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_interop::traits::{
    ColorScheme, HighContrast, KeyboardInsetFlags, KeyboardInsets, Locale, PlatformOs, PointerKind,
    ReactiveTraitStore, ReducedMotion, SafeAreaInsets, ScaleFactor, TextScale, TraitStore,
    UiDensity,
};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::{Length, Rgba};
use nativeview_style::{
    cn, ColorRef, LengthExpr, PackedStyle, PlatformKind, SafeAreaEdge, SemanticColor,
    SemanticRadius, StyleEnv, StyleSpec, ThemeOverride, ThemeStyleCache, ThemeValues, TokenId,
    TypedStyle,
};
use nativeview_tables::tables::{DebugId, Interaction, Layout, TextContent, Typography, Visual};
use nativeview_tables::{StylePatchExt, TestIdExt};
use nativeview_test_support::count_allocs;
use nativeview_view::prelude::*;

#[inline]
fn rgba(c: ColorRgba) -> Rgba {
    Rgba::new(c.r, c.g, c.b, c.a)
}

#[test]
fn static_class_mounts_with_zero_effects_zero_cache_and_matches_style() {
    static STATIC_STYLE: LazyLock<TypedStyle> = LazyLock::new(|| {
        TypedStyle::row()
            .padding(12.0)
            .gap(6.0)
            .radius(8.0)
            .bg(ColorRgba::rgb(0x1E, 0x29, 0x3B))
    });
    let packed = PackedStyle::new_arc(
        TypedStyle::col()
            .padding(16.0)
            .radius(10.0)
            .bg(ColorRgba::rgb(0x0F, 0x17, 0x2A)),
    );
    let cache_h: Rc<RefCell<Option<Rc<RefCell<ThemeStyleCache>>>>> = Rc::new(RefCell::new(None));
    let ch = Rc::clone(&cache_h);
    let packed_for_mount = packed.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        ScopedTheme::new(ThemeValues::light()).child(LazyChildren::new(move || {
            *ch.borrow_mut() = Some(use_theme_style_cache());
            Node::new()
                .test_id("root")
                .class(StyleSpec::Static(&STATIC_STYLE))
                .child(LeafNode::new().test_id("packed").class(packed_for_mount))
                .child(
                    Text("Hello")
                        .test_id("tuple-text")
                        .data_slot("hero-label")
                        .class((
                            TypedStyle::new().font_size(18.0),
                            Some(TypedStyle::new().color(ColorRgba::rgb(0xEE, 0xF2, 0xFF))),
                        )),
                )
        }))
    });

    surface.reconcile(FrameId(1));

    // Zero reactive effects and zero ThemeStyleCache lookups for static non-themed `.class(...)`!
    #[cfg(feature = "probe")]
    assert_eq!(surface.probe().effects_run, 0);
    assert_eq!(surface.runtime().live_trigger_count(), 0);
    assert_eq!(cache_h.borrow().as_ref().expect("cache").borrow().len(), 0);

    let root = surface.store().find_by_test_id("root").expect("root");
    assert_eq!(surface.store().row::<Layout>(root).padding_top(), Length::points(12.0));
    assert_eq!(surface.store().row::<Layout>(root).row_gap(), Length::points(6.0));
    assert_eq!(surface.store().row::<Visual>(root).border_radius(), 8.0);
    assert_eq!(surface.store().row::<Visual>(root).background(), Rgba::rgb(0x1E, 0x29, 0x3B));

    let packed_id = surface.store().find_by_test_id("packed").expect("packed");
    assert_eq!(surface.store().row::<Layout>(packed_id).padding_top(), Length::points(16.0));
    assert_eq!(surface.store().row::<Visual>(packed_id).border_radius(), 10.0);
    assert_eq!(
        surface.store().row::<Visual>(packed_id).background(),
        Rgba::rgb(0x0F, 0x17, 0x2A)
    );

    let txt = surface.store().find_by_test_id("tuple-text").expect("text");
    assert_eq!(surface.store().row::<Typography>(txt).font_size(), 18.0);
    assert_eq!(surface.store().row::<Typography>(txt).color(), Rgba::rgb(0xEE, 0xF2, 0xFF));
    assert_eq!(surface.store().row::<DebugId>(txt).slot(), "hero-label");
}

#[test]
fn thousand_siblings_share_one_cached_packed_style_and_toggle_zero_alloc() {
    static RESOLVE_CALLS: AtomicUsize = AtomicUsize::new(0);
    RESOLVE_CALLS.store(0, Ordering::SeqCst);

    fn card_style(theme: &ThemeValues, env: &StyleEnv) -> TypedStyle {
        RESOLVE_CALLS.fetch_add(1, Ordering::SeqCst);
        let pad = LengthExpr::SpaceStep(4.0).resolve_px(theme, env);
        TypedStyle::col()
            .padding(pad)
            .radius(theme.radius(SemanticRadius::Lg))
            .bg(theme.color(SemanticColor::Card))
            .border_color(theme.color(SemanticColor::Border))
            .border_width(1.0)
    }

    let card_spec = StyleSpec::Themed {
        id: 0x51A7_CA4D_0000_0001,
        resolve: card_style,
    };

    let theme_sig_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));
    let cache_h: Rc<RefCell<Option<Rc<RefCell<ThemeStyleCache>>>>> = Rc::new(RefCell::new(None));
    let first_ref_h: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let last_ref_h: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let (tsh, ch, frh, lrh) = (Rc::clone(&theme_sig_h), Rc::clone(&cache_h), Rc::clone(&first_ref_h), Rc::clone(&last_ref_h));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme_sig = LocalSignal::new(ThemeValues::light());
        let (first_ref, last_ref) = (use_node_ref(), use_node_ref());
        *tsh.borrow_mut() = Some(theme_sig);
        *frh.borrow_mut() = Some(first_ref);
        *lrh.borrow_mut() = Some(last_ref);
        ScopedTheme::new(theme_sig).child(LazyChildren::new(move || {
            *ch.borrow_mut() = Some(use_theme_style_cache());
            let mut container = Node::new();
            for i in 0..1000usize {
                let mut item = Node::new().class(card_spec.clone());
                if i == 0 { item = item.node_ref(first_ref); }
                else if i == 999 { item = item.node_ref(last_ref); }
                container = container.child(item);
            }
            container
        }))
    });

    surface.reconcile(FrameId(1));
    let cache = cache_h.borrow().clone().expect("cache captured");
    assert_eq!(RESOLVE_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(cache.borrow().len(), 1);
    let first = surface.run_in_runtime(|| first_ref_h.borrow().expect("first").get()).expect("mounted");
    let last = surface.run_in_runtime(|| last_ref_h.borrow().expect("last").get()).expect("mounted");
    let (light, dark) = (ThemeValues::light(), ThemeValues::dark());
    assert_eq!(surface.store().row::<Visual>(first).background(), rgba(light.color(SemanticColor::Card)));
    assert_eq!(surface.store().row::<Visual>(last).background(), rgba(light.color(SemanticColor::Card)));

    let sig = theme_sig_h.borrow().expect("theme sig");
    surface.run_in_runtime(|| sig.set(dark.clone()));
    surface.reconcile(FrameId(2));
    assert_eq!(RESOLVE_CALLS.load(Ordering::SeqCst), 2);
    assert_eq!(cache.borrow().len(), 2);
    assert_eq!(surface.store().row::<Visual>(first).background(), rgba(dark.color(SemanticColor::Card)));
    assert_eq!(surface.store().row::<Visual>(last).background(), rgba(dark.color(SemanticColor::Card)));

    // Warm one cycle so ChangeSet buffers for 1,000 updates are primed.
    surface.run_in_runtime(|| sig.set(light.clone()));
    surface.reconcile(FrameId(3));
    surface.run_in_runtime(|| sig.set(dark.clone()));
    surface.reconcile(FrameId(4));
    assert_eq!(RESOLVE_CALLS.load(Ordering::SeqCst), 2);

    // Steady-state 1,000-node cached theme toggle: 0 resolve calls AND 0 heap allocations!
    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| sig.set(light.clone()));
        surface.reconcile(FrameId(5));
        surface.run_in_runtime(|| sig.set(dark.clone()));
        surface.reconcile(FrameId(6));
    });
    assert_eq!(RESOLVE_CALLS.load(Ordering::SeqCst), 2);
    assert_eq!(allocs, 0, "steady-state 1,000-node cached theme toggle must allocate 0 bytes");
    assert_eq!(surface.store().row::<Visual>(first).background(), rgba(dark.color(SemanticColor::Card)));
}

#[test]
fn nested_scoped_theme_partial_override_preserves_inner_overrides_on_outer_flip() {
    const BRAND_CHIP: TokenId = TokenId::of("studio.brand_chip");
    let custom_primary = ColorRgba::rgb(0xFF, 0x45, 0x00);
    let custom_chip = ColorRgba::rgb(0x10, 0xB9, 0x81);

    fn panel_spec(theme: &ThemeValues, _env: &StyleEnv) -> TypedStyle {
        TypedStyle::new()
            .bg(theme.color(SemanticColor::Background))
            .border_color(theme.color(SemanticColor::Primary))
            .color(theme.custom_color(BRAND_CHIP).unwrap_or(ColorRgba::BLACK))
            .radius(theme.radius(SemanticRadius::Lg))
    }

    let spec = StyleSpec::Themed {
        id: 0x51A7_0002,
        resolve: panel_spec,
    };
    let outer_sig_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));
    let osh = Rc::clone(&outer_sig_h);
    let inner_override = ThemeOverride::new()
        .dark(true)
        .color(SemanticColor::Primary, custom_primary)
        .base_radius(14.0)
        .custom_color(BRAND_CHIP, custom_chip);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let outer_theme = LocalSignal::new(ThemeValues::light());
        *osh.borrow_mut() = Some(outer_theme);
        ScopedTheme::new(outer_theme).child(
            Node::new()
                .test_id("outer-panel")
                .class(spec.clone())
                .child(
                    ScopedTheme::with_override(inner_override)
                        .child(Node::new().test_id("inner-panel").class(spec)),
                ),
        )
    });

    surface.reconcile(FrameId(1));
    let outer_id = surface.store().find_by_test_id("outer-panel").expect("outer");
    let inner_id = surface.store().find_by_test_id("inner-panel").expect("inner");
    let (light, dark) = (ThemeValues::light(), ThemeValues::dark());

    assert_eq!(surface.store().row::<Visual>(outer_id).background(), rgba(light.color(SemanticColor::Background)));
    assert_eq!(surface.store().row::<Visual>(outer_id).border_color(), rgba(light.color(SemanticColor::Primary)));
    assert_eq!(surface.store().row::<Visual>(outer_id).border_radius(), 8.0);
    assert_eq!(surface.store().row::<Visual>(inner_id).background(), rgba(light.color(SemanticColor::Background)));
    assert_eq!(surface.store().row::<Visual>(inner_id).border_color(), rgba(custom_primary));
    assert_eq!(surface.store().row::<Visual>(inner_id).border_radius(), 14.0);
    assert_eq!(surface.store().row::<Typography>(inner_id).color(), rgba(custom_chip));

    // Flip outer light -> dark: outer updates fully; inner inherits new dark background while
    // preserving explicit primary, base_radius, and custom token overrides.
    let outer_sig = outer_sig_h.borrow().expect("outer sig");
    surface.run_in_runtime(|| outer_sig.set(dark.clone()));
    surface.reconcile(FrameId(2));

    assert_eq!(surface.store().row::<Visual>(outer_id).background(), rgba(dark.color(SemanticColor::Background)));
    assert_eq!(surface.store().row::<Visual>(outer_id).border_color(), rgba(dark.color(SemanticColor::Primary)));
    assert_eq!(surface.store().row::<Visual>(inner_id).background(), rgba(dark.color(SemanticColor::Background)));
    assert_eq!(surface.store().row::<Visual>(inner_id).border_color(), rgba(custom_primary));
    assert_eq!(surface.store().row::<Visual>(inner_id).border_radius(), 14.0);
    assert_eq!(surface.store().row::<Typography>(inner_id).color(), rgba(custom_chip));
}

#[test]
fn use_token_and_use_length_token_update_reactively() {
    let theme_sig_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));
    let env_sig_h: Rc<RefCell<Option<LocalSignal<StyleEnv>>>> = Rc::new(RefCell::new(None));
    let (tsh, esh) = (Rc::clone(&theme_sig_h), Rc::clone(&env_sig_h));
    let light_only = ColorRgba::rgb(0x11, 0x22, 0x33);
    let dark_only = ColorRgba::rgb(0xAA, 0xBB, 0xCC);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme_sig = LocalSignal::new(ThemeValues::light());
        let env_sig = LocalSignal::new(StyleEnv {
            platform: PlatformKind::Ios,
            safe_insets: [47.0, 0.0, 34.0, 0.0],
            dpr: 2.0,
            ..StyleEnv::new(PlatformKind::Ios)
        });
        *tsh.borrow_mut() = Some(theme_sig);
        *esh.borrow_mut() = Some(env_sig);

        ScopedTheme::builder()
            .theme(theme_sig)
            .env(env_sig)
            .child(LazyChildren::new(move || {
                Node::new()
                    .test_id("token-box")
                    .bg(move || use_token(SemanticColor::Primary))
                    .border_color(move || use_token(ColorRef::light_dark(light_only, dark_only)))
                    .width(move || Length::points(use_length_token(LengthExpr::SpaceStep(4.0))))
                    .height(move || {
                        Length::points(use_length_token(LengthExpr::SafeArea(SafeAreaEdge::Top)))
                    })
                    .child(
                        Text(move || {
                            let rem = use_length_token(LengthExpr::Rem(1.0));
                            let kb = use_length_token(LengthExpr::KeyboardBottom);
                            let hair = use_length_token(LengthExpr::Hairline);
                            format!("{rem:.1}:{kb:.1}:{hair:.2}")
                        })
                        .test_id("metrics"),
                    )
            }))
    });

    surface.reconcile(FrameId(1));
    let box_id = surface.store().find_by_test_id("token-box").expect("box");
    let metrics_id = surface.store().find_by_test_id("metrics").expect("metrics");
    let (light, dark) = (ThemeValues::light(), ThemeValues::dark());

    assert_eq!(
        surface.store().row::<Visual>(box_id).background(),
        rgba(light.color(SemanticColor::Primary))
    );
    assert_eq!(surface.store().row::<Visual>(box_id).border_color(), rgba(light_only));
    assert_eq!(surface.store().row::<Layout>(box_id).width(), Length::points(16.0));
    assert_eq!(surface.store().row::<Layout>(box_id).height(), Length::points(47.0));
    assert_eq!(surface.store().row::<TextContent>(metrics_id).text(), "16.0:0.0:0.50");

    let (tsig, esig) = (theme_sig_h.borrow().expect("t"), env_sig_h.borrow().expect("e"));
    surface.run_in_runtime(|| {
        tsig.set(dark.clone());
        esig.set(StyleEnv {
            platform: PlatformKind::Ios,
            safe_insets: [59.0, 0.0, 34.0, 0.0],
            keyboard_bottom: 300.0,
            dpr: 4.0,
            text_scale: 1.5,
            density_scale: 0.8,
            ..StyleEnv::new(PlatformKind::Ios)
        });
    });
    surface.reconcile(FrameId(2));

    assert_eq!(
        surface.store().row::<Visual>(box_id).background(),
        rgba(dark.color(SemanticColor::Primary))
    );
    assert_eq!(surface.store().row::<Visual>(box_id).border_color(), rgba(dark_only));
    assert!((surface.store().row::<Layout>(box_id).width().value() - 12.8).abs() < 1e-4);
    assert_eq!(surface.store().row::<Layout>(box_id).height(), Length::points(59.0));
    assert_eq!(surface.store().row::<TextContent>(metrics_id).text(), "24.0:300.0:0.25");
}

#[test]
fn style_env_synthesizes_from_ambient_traits_and_respects_scoped_override() {
    let mut raw = TraitStore::new();
    raw.set::<ColorScheme>(ColorScheme::Dark);
    raw.set::<HighContrast>(true);
    raw.set::<PlatformOs>(PlatformOs::Ios);
    raw.set::<Locale>(Locale::new("ar-SA"));
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0));
    raw.set::<KeyboardInsets>(KeyboardInsets::new(260.0, 250, KeyboardInsetFlags::VISIBLE));
    raw.set::<ScaleFactor>(3.0);
    raw.set::<TextScale>(1.25);
    raw.set::<UiDensity>(UiDensity::Spacious);
    raw.set::<ReducedMotion>(true);
    raw.set::<PointerKind>(PointerKind::Coarse);

    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            Node::new()
                .child(
                    Text(|| {
                        let t = use_theme_values();
                        let e = use_style_env();
                        format!(
                            "dark={} hc={} plat={} rtl={} top={} kb={} dpr={} ts={} den={} rm={} coarse={}",
                            t.is_dark,
                            t.high_contrast,
                            e.platform.as_str(),
                            e.is_rtl,
                            e.safe_inset(SafeAreaEdge::Top),
                            e.sanitized_keyboard_bottom(),
                            e.sanitized_dpr(),
                            e.sanitized_text_scale(),
                            e.sanitized_density_scale(),
                            e.reduced_motion,
                            e.coarse_pointer,
                        )
                    })
                    .test_id("ambient"),
                )
                .child(
                    ScopedTheme::with_env(StyleEnv::new(PlatformKind::Web)).child(
                        // Nested ScopedTheme without `env:` inherits parent's `env` override.
                        ScopedTheme::with_override(ThemeOverride::new().base_radius(12.0)).child(
                            Text(|| {
                                let e = use_style_env();
                                format!("plat={} rtl={}", e.platform.as_str(), e.is_rtl)
                            })
                            .test_id("emulated"),
                        ),
                    ),
                ),
        )
    });

    surface.reconcile(FrameId(1));
    let ambient = surface.store().find_by_test_id("ambient").expect("ambient");
    let emulated = surface.store().find_by_test_id("emulated").expect("emulated");
    assert_eq!(
        surface.store().row::<TextContent>(ambient).text(),
        "dark=true hc=true plat=ios rtl=true top=59 kb=260 dpr=3 ts=1.25 den=1.15 rm=true coarse=true"
    );
    assert_eq!(surface.store().row::<TextContent>(emulated).text(), "plat=web rtl=false");

    surface.run_in_runtime(|| {
        store.set::<ColorScheme>(ColorScheme::Light);
        store.set::<HighContrast>(false);
        store.set::<Locale>(Locale::EN_US);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface.store().row::<TextContent>(ambient).text(),
        "dark=false hc=false plat=ios rtl=false top=59 kb=260 dpr=3 ts=1.25 den=1.15 rm=true coarse=true"
    );
    assert_eq!(surface.store().row::<TextContent>(emulated).text(), "plat=web rtl=false");
}

#[test]
fn class_style_and_fast_lane_override_precedence_and_reactive_class_clearing() {
    fn themed_card(theme: &ThemeValues, _env: &StyleEnv) -> TypedStyle {
        TypedStyle::new()
            .padding(16.0)
            .radius(8.0)
            .bg(theme.color(SemanticColor::Card))
            .border_color(theme.color(SemanticColor::Border))
    }

    let themed = StyleSpec::Themed {
        id: 0x51A7_0003,
        resolve: themed_card,
    };
    let forced_bg = ColorRgba::rgb(0xDC, 0x26, 0x26);
    let theme_sig_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));
    let active_sig_h: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let style_opt_h: Rc<RefCell<Option<LocalSignal<Option<TypedStyle>>>>> =
        Rc::new(RefCell::new(None));
    let (tsh, ash, soh) = (
        Rc::clone(&theme_sig_h),
        Rc::clone(&active_sig_h),
        Rc::clone(&style_opt_h),
    );

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let theme_sig = LocalSignal::new(ThemeValues::light());
        let active = Signal::new(true);
        let style_opt = LocalSignal::new(Some(TypedStyle::new().padding(28.0)));
        *tsh.borrow_mut() = Some(theme_sig);
        *ash.borrow_mut() = Some(active);
        *soh.borrow_mut() = Some(style_opt);

        ScopedTheme::new(theme_sig).child(
            Node::new()
                .child(
                    Node::new()
                        .test_id("layered")
                        .class(themed.clone())
                        .style_opt(style_opt)
                        .bg(forced_bg),
                )
                .child(Node::new().test_id("reactive-cls").class(move || {
                    if active.get() {
                        cn((themed.clone(), TypedStyle::new().opacity(0.6).border_width(2.0)))
                    } else {
                        StyleSpec::Empty
                    }
                })),
        )
    });

    surface.reconcile(FrameId(1));
    let layered = surface.store().find_by_test_id("layered").expect("layered");
    let rcls = surface.store().find_by_test_id("reactive-cls").expect("rcls");
    let (light, dark) = (ThemeValues::light(), ThemeValues::dark());

    assert_eq!(surface.store().row::<Visual>(layered).background(), rgba(forced_bg));
    assert_eq!(surface.store().row::<Layout>(layered).padding_top(), Length::points(28.0));
    assert_eq!(surface.store().row::<Visual>(layered).border_radius(), 8.0);
    assert_eq!(
        surface.store().row::<Visual>(layered).border_color(),
        rgba(light.color(SemanticColor::Border))
    );

    let tsig = theme_sig_h.borrow().expect("tsig");
    surface.run_in_runtime(|| tsig.set(dark.clone()));
    surface.reconcile(FrameId(2));
    assert_eq!(surface.store().row::<Visual>(layered).background(), rgba(forced_bg));
    assert_eq!(surface.store().row::<Layout>(layered).padding_top(), Length::points(28.0));
    assert_eq!(
        surface.store().row::<Visual>(layered).border_color(),
        rgba(dark.color(SemanticColor::Border))
    );

    // Clear `.style_opt` -> `None`: underlying `.class` padding(16.0) is cleanly restored.
    let sosig = style_opt_h.borrow().expect("sosig");
    surface.run_in_runtime(|| sosig.set(None));
    surface.reconcile(FrameId(3));
    assert_eq!(surface.store().row::<Layout>(layered).padding_top(), Length::points(16.0));
    assert_eq!(surface.store().row::<Visual>(layered).background(), rgba(forced_bg));

    // Reactive class active=true -> active=false clears opacity/border_width back to defaults.
    assert!((surface.store().row::<Visual>(rcls).opacity() - 0.6).abs() < 1e-6);
    assert_eq!(surface.store().row::<Visual>(rcls).border_width(), 2.0);
    let asig = active_sig_h.borrow().expect("asig");
    surface.run_in_runtime(|| asig.set(false));
    surface.reconcile(FrameId(4));
    assert!((surface.store().row::<Visual>(rcls).opacity() - 1.0).abs() < 1e-6);
    assert_eq!(surface.store().row::<Visual>(rcls).border_width(), 0.0);
}

#[test]
fn headless_backend_end_to_end_group_hover_and_scoped_theme() {
    fn group_card(theme: &ThemeValues, _env: &StyleEnv) -> TypedStyle {
        TypedStyle::col()
            .width(Dimension::Points(200.0))
            .height(Dimension::Points(80.0))
            .padding(12.0)
            .bg(theme.color(SemanticColor::Card))
    }

    fn group_badge(theme: &ThemeValues, _env: &StyleEnv) -> TypedStyle {
        let primary = theme.color(SemanticColor::Primary);
        TypedStyle::new()
            .width(Dimension::Points(60.0))
            .height(Dimension::Points(24.0))
            .bg(theme.color(SemanticColor::Muted))
            .on_group_hover_with(|p| p.bg(primary))
    }

    let card_spec = StyleSpec::Themed {
        id: 0x51A7_0010,
        resolve: group_card,
    };
    let badge_spec = StyleSpec::Themed {
        id: 0x51A7_0011,
        resolve: group_badge,
    };

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        ScopedTheme::new(ThemeValues::dark()).child(
            Node::new()
                .test_id("card")
                .data_slot("group-card")
                .group()
                .class(card_spec)
                .child(
                    LeafNode::new()
                        .test_id("badge")
                        .data_slot("group-badge")
                        .class(badge_spec),
                ),
        )
    });

    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("headless commit");

    let card = surface.store().find_by_test_id("card").expect("card");
    let badge = surface.store().find_by_test_id("badge").expect("badge");
    assert!(surface.store().row::<Interaction>(card).is_group());
    assert_eq!(surface.store().row::<DebugId>(card).slot(), "group-card");
    assert_eq!(surface.store().row::<DebugId>(badge).slot(), "group-badge");

    let dark = ThemeValues::dark();
    assert_eq!(
        backend.effective_visual(surface.store(), badge).background,
        dark.color(SemanticColor::Muted)
    );

    // Move pointer over card (outside badge, inside group parent): badge transitions to themed
    // primary color via `StyleCascade` `GROUP_HOVER` with zero re-renders!
    let (res, _) =
        backend.dispatch_mouse(surface.store(), InteractionEvent::PointerMove, 150.0, 50.0);
    assert!(res.changed);
    assert_eq!(
        backend.effective_visual(surface.store(), badge).background,
        dark.color(SemanticColor::Primary)
    );
}

#[cfg(feature = "macros")]
#[test]
fn view_macro_scoped_theme_and_class_integration() {
    fn themed_surface(theme: &ThemeValues, _env: &StyleEnv) -> TypedStyle {
        TypedStyle::col()
            .padding(10.0)
            .bg(theme.color(SemanticColor::Surface))
    }

    let surface_spec = StyleSpec::Themed {
        id: 0x51A7_0020,
        resolve: themed_surface,
    };

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        view! {
            ScopedTheme(theme: ThemeValues::dark()) {
                Node(test_id: "macro-card", data_slot: "surface", is_group: true, class: surface_spec) {
                    Text("Macro OK", test_id: "macro-text", class: TypedStyle::new().font_size(15.0))
                }
            }
        }
    });

    surface.reconcile(FrameId(1));
    let card = surface.store().find_by_test_id("macro-card").expect("card");
    let txt = surface.store().find_by_test_id("macro-text").expect("txt");

    assert!(surface.store().row::<Interaction>(card).is_group());
    assert_eq!(surface.store().row::<DebugId>(card).slot(), "surface");
    assert_eq!(
        surface.store().row::<Visual>(card).background(),
        rgba(ThemeValues::dark().color(SemanticColor::Surface))
    );
    assert_eq!(surface.store().row::<Typography>(txt).font_size(), 15.0);
    assert_eq!(surface.store().row::<TextContent>(txt).text(), "Macro OK");
}
