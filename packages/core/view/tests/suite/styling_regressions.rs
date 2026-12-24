//! Adversarial regression tests for Slice S3 runtime styling in `nativeview-view`:
//! - `ScopedTheme` unmount cleanup (zero leaked effects, zero panics on post-unmount updates)
//! - Nested concurrent outer + inner `ScopedTheme` updates without infinite loops
//! - Reactive `.class(...)` transition clearing dropped `bg`, `border`, `is_group`, `state_rules`
//! - Standalone `.group()` / `.is_group(...)` protected by `OVERRIDE_IS_GROUP`
//! - Static `.class` + reactive `.style` AND reactive `.class` + static `.style` composition
//! - Ambient trait fallback reactivity (`ColorScheme`, `HighContrast`, `TextScale`, `UiDensity`,
//!   `SafeAreaInsets`, `KeyboardInsets` including `OS_ADJUSTS_RESIZE` and `!VISIBLE`)
//! - Reactive `ScopedTheme(env: Some -> None)` restoring descendant `SafeArea` insets
//! - Sibling `ScopedTheme` isolation, `StyleEnv` cache keying, non-adjacent epoch reuse
//!   invalidation, and zero-alloc steady-state nested `ScopedTheme::with_override` toggles.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_interop::traits::{
    ColorScheme, HighContrast, KeyboardInsetFlags, KeyboardInsets, PlatformOs, ReactiveTraitStore,
    SafeAreaEdges, SafeAreaInsets, TextScale, TraitStore, UiDensity,
};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::{Length, Rgba};
use nativeview_style::{
    LengthExpr, PlatformKind, SafeAreaEdge, SemanticColor, SemanticRadius, StyleEnv, StyleSpec,
    ThemeOverride, ThemeValues, TypedStyle,
};
use nativeview_tables::tables::{Interaction, Layout, TextContent, Visual};
use nativeview_tables::{StylePatchExt, TestIdExt};
use nativeview_test_support::count_allocs;
use nativeview_view::prelude::*;

#[inline]
fn rgba(c: ColorRgba) -> Rgba {
    Rgba::new(c.r, c.g, c.b, c.a)
}

#[test]
fn scoped_theme_unmount_cleans_up_effects_and_nested_concurrent_updates_avoid_loops() {
    static OVERRIDE_RUNS: AtomicUsize = AtomicUsize::new(0);
    static ENV_RUNS: AtomicUsize = AtomicUsize::new(0);
    static CHILD_RUNS: AtomicUsize = AtomicUsize::new(0);
    OVERRIDE_RUNS.store(0, Ordering::SeqCst);
    ENV_RUNS.store(0, Ordering::SeqCst);
    CHILD_RUNS.store(0, Ordering::SeqCst);

    fn box_spec(theme: &ThemeValues, env: &StyleEnv) -> TypedStyle {
        let pad = LengthExpr::SpaceStep(2.0).resolve_px(theme, env);
        TypedStyle::new()
            .padding(pad)
            .bg(theme.color(SemanticColor::Background))
            .border_color(theme.color(SemanticColor::Primary))
            .radius(theme.radius(SemanticRadius::Lg))
    }

    let spec = StyleSpec::Themed {
        id: 0x51A7_A001,
        resolve: box_spec,
    };
    let red = ColorRgba::rgb(0xEF, 0x44, 0x44);
    let emerald = ColorRgba::rgb(0x10, 0xB9, 0x81);

    let mounted_h: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let outer_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));
    let ov_h: Rc<RefCell<Option<LocalSignal<Option<ThemeOverride>>>>> = Rc::new(RefCell::new(None));
    let env_h: Rc<RefCell<Option<LocalSignal<StyleEnv>>>> = Rc::new(RefCell::new(None));
    let inner_scope_h: Rc<RefCell<Option<ThemeScope>>> = Rc::new(RefCell::new(None));
    let (mh, oh, ovh, eh, ish) = (
        Rc::clone(&mounted_h),
        Rc::clone(&outer_h),
        Rc::clone(&ov_h),
        Rc::clone(&env_h),
        Rc::clone(&inner_scope_h),
    );

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mounted = Signal::new(true);
        let outer = LocalSignal::new(ThemeValues::light());
        let ov = LocalSignal::new(Some(
            ThemeOverride::new().color(SemanticColor::Primary, red).base_radius(10.0),
        ));
        let env = LocalSignal::new(StyleEnv::new(PlatformKind::Ios));
        *mh.borrow_mut() = Some(mounted);
        *oh.borrow_mut() = Some(outer);
        *ovh.borrow_mut() = Some(ov);
        *eh.borrow_mut() = Some(env);

        let ish_branch = Rc::clone(&ish);
        Show::new(mounted, move || {
            let ish_inner = Rc::clone(&ish_branch);
            let spec_inner = spec.clone();
            ScopedTheme::builder()
                .theme(outer)
                .env(move || {
                    ENV_RUNS.fetch_add(1, Ordering::SeqCst);
                    Some(env.get())
                })
                .child(
                    ScopedTheme::with_override(move || {
                        OVERRIDE_RUNS.fetch_add(1, Ordering::SeqCst);
                        ov.get()
                    })
                    .child(LazyChildren::new(move || {
                        *ish_inner.borrow_mut() = use_theme_scope();
                        Node::new()
                            .test_id("nested-box")
                            .class(spec_inner)
                            .child(Text(move || {
                                CHILD_RUNS.fetch_add(1, Ordering::SeqCst);
                                let c = use_token(SemanticColor::Primary);
                                format!("{},{},{}", c.r, c.g, c.b)
                            }))
                    })),
                )
        })
    });

    surface.reconcile(FrameId(1));
    let inner_scope = inner_scope_h.borrow().clone().expect("inner scope captured");
    let node = surface.store().find_by_test_id("nested-box").expect("mounted");
    assert_eq!(surface.store().row::<Visual>(node).border_color(), rgba(red));
    assert_eq!(surface.store().row::<Visual>(node).border_radius(), 10.0);
    let ov_before = OVERRIDE_RUNS.load(Ordering::SeqCst);
    let env_before = ENV_RUNS.load(Ordering::SeqCst);
    let child_before = CHILD_RUNS.load(Ordering::SeqCst);
    assert!(ov_before >= 1 && env_before >= 1 && child_before >= 1);

    // Update outer theme + inner override + env concurrently in one batch: deterministic layering,
    // bounded effect execution (no infinite loops).
    let (outer, ov, env) = (
        outer_h.borrow().expect("outer"),
        ov_h.borrow().expect("ov"),
        env_h.borrow().expect("env"),
    );
    surface.run_in_runtime(|| {
        outer.set(ThemeValues::dark());
        ov.set(Some(
            ThemeOverride::new()
                .color(SemanticColor::Primary, emerald)
                .base_radius(18.0),
        ));
        env.set(StyleEnv {
            density_scale: 1.5,
            ..StyleEnv::new(PlatformKind::Web)
        });
    });
    surface.reconcile(FrameId(2));

    assert_eq!(
        surface.store().row::<Visual>(node).background(),
        rgba(ThemeValues::dark().color(SemanticColor::Background))
    );
    assert_eq!(surface.store().row::<Visual>(node).border_color(), rgba(emerald));
    assert_eq!(surface.store().row::<Visual>(node).border_radius(), 18.0);
    assert_eq!(surface.store().row::<Layout>(node).padding_top(), Length::points(12.0));
    assert!(OVERRIDE_RUNS.load(Ordering::SeqCst) - ov_before <= 2);
    assert!(ENV_RUNS.load(Ordering::SeqCst) - env_before <= 2);
    assert!(CHILD_RUNS.load(Ordering::SeqCst) - child_before <= 2);

    // Unmount entire nested ScopedTheme subtree via Show(false).
    let mounted = mounted_h.borrow().expect("mounted");
    surface.run_in_runtime(|| mounted.set(false));
    surface.reconcile(FrameId(3));

    assert!(surface.store().find_by_test_id("nested-box").is_none());
    // Inner ScopedTheme's LocalSignal is disposed upon unmount.
    let inner_sig_alive = surface.run_in_runtime(|| inner_scope.theme_signal().is_alive());
    assert!(!inner_sig_alive, "inner ScopedTheme signal must be disposed on unmount");

    // Mutating all former ScopedTheme signals post-unmount must run 0 disposed effects and never panic.
    let ov_after = OVERRIDE_RUNS.load(Ordering::SeqCst);
    let env_after = ENV_RUNS.load(Ordering::SeqCst);
    let child_after = CHILD_RUNS.load(Ordering::SeqCst);
    surface.run_in_runtime(|| {
        outer.set(ThemeValues::light());
        ov.set(None);
        env.set(StyleEnv::new(PlatformKind::Macos));
    });
    surface.reconcile(FrameId(4));
    assert_eq!(OVERRIDE_RUNS.load(Ordering::SeqCst), ov_after, "disposed override effect leaked");
    assert_eq!(ENV_RUNS.load(Ordering::SeqCst), env_after, "disposed env effect leaked");
    assert_eq!(CHILD_RUNS.load(Ordering::SeqCst), child_after, "disposed child effect leaked");
}

#[test]
fn reactive_class_transition_clears_dropped_fields_and_group_modifier_overrides_class() {
    let mode_h: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let style_sig_h: Rc<RefCell<Option<LocalSignal<TypedStyle>>>> = Rc::new(RefCell::new(None));
    let (mh, sh) = (Rc::clone(&mode_h), Rc::clone(&style_sig_h));

    let red = ColorRgba::rgb(0xDC, 0x26, 0x26);
    let blue = ColorRgba::rgb(0x25, 0x63, 0xEB);
    let green = ColorRgba::rgb(0x16, 0xA3, 0x4A);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mode = Signal::new(true);
        let style_sig = LocalSignal::new(TypedStyle::new().bg(blue).padding(24.0));
        *mh.borrow_mut() = Some(mode);
        *sh.borrow_mut() = Some(style_sig);

        Node::new()
            // 1. Reactive `.class(...)`: styleA (bg + border + is_group + state_rules) -> styleB (padding only).
            .child(Node::new().test_id("drop-fields").class(move || {
                if mode.get() {
                    TypedStyle::new()
                        .bg(red)
                        .border_width(2.0)
                        .border_color(blue)
                        .group()
                        .on_hover_with(|p| p.bg(green))
                } else {
                    TypedStyle::new().padding(20.0)
                }
            }))
            // 2. Standalone `.group()` must NEVER be overwritten or cleared by `.class(...)`.
            .child(
                Node::new()
                    .test_id("group-protected")
                    .group()
                    .class(move || {
                        if mode.get() {
                            TypedStyle::new().group().bg(red)
                        } else {
                            TypedStyle::new().is_group(false).padding(12.0)
                        }
                    }),
            )
            // 3. Static `.class(...)` + reactive `.style(...)`.
            .child(
                Node::new()
                    .test_id("static-cls-reactive-style")
                    .class(TypedStyle::new().bg(red).padding(8.0).radius(6.0))
                    .style(style_sig),
            )
            // 4. Reactive `.class(...)` + static `.style(...)`.
            .child(
                Node::new()
                    .test_id("reactive-cls-static-style")
                    .class(move || {
                        if mode.get() {
                            TypedStyle::new().bg(red).border_width(3.0).radius(12.0)
                        } else {
                            TypedStyle::new().padding(14.0)
                        }
                    })
                    .style(TypedStyle::new().bg(green)),
            )
    });

    surface.reconcile(FrameId(1));
    let drop_id = surface.store().find_by_test_id("drop-fields").expect("drop");
    let grp_id = surface.store().find_by_test_id("group-protected").expect("grp");
    let sc_rs = surface.store().find_by_test_id("static-cls-reactive-style").expect("sc_rs");
    let rc_ss = surface.store().find_by_test_id("reactive-cls-static-style").expect("rc_ss");

    assert_eq!(surface.store().row::<Visual>(drop_id).background(), rgba(red));
    assert_eq!(surface.store().row::<Visual>(drop_id).border_width(), 2.0);
    assert!(surface.store().row::<Interaction>(drop_id).is_group());
    assert!(!surface.store().row::<nativeview_tables::tables::Responsive>(drop_id).style_rules().is_none());
    assert!(surface.store().row::<Interaction>(grp_id).is_group());

    // Static class + reactive style: reactive style wins on bg/padding, static class supplies radius.
    assert_eq!(surface.store().row::<Visual>(sc_rs).background(), rgba(blue));
    assert_eq!(surface.store().row::<Layout>(sc_rs).padding_top(), Length::points(24.0));
    assert_eq!(surface.store().row::<Visual>(sc_rs).border_radius(), 6.0);

    // Reactive class + static style: static style wins on bg, reactive class supplies border/radius.
    assert_eq!(surface.store().row::<Visual>(rc_ss).background(), rgba(green));
    assert_eq!(surface.store().row::<Visual>(rc_ss).border_width(), 3.0);
    assert_eq!(surface.store().row::<Visual>(rc_ss).border_radius(), 12.0);

    // Flip mode=false and drop padding from reactive style.
    let mode = mode_h.borrow().expect("mode");
    let style_sig = style_sig_h.borrow().expect("style_sig");
    surface.run_in_runtime(|| {
        mode.set(false);
        style_sig.set(TypedStyle::new().opacity(0.5));
    });
    surface.reconcile(FrameId(2));

    // All dropped fields on `drop-fields` are cleanly cleared (Visual detached, is_group=false, state_rules=None).
    assert!(!surface.store().has::<Visual>(drop_id), "Visual table must detach when all visual fields drop");
    assert!(!surface.store().row::<Interaction>(drop_id).is_group());
    assert!(surface.store().row::<nativeview_tables::tables::Responsive>(drop_id).style_rules().is_none());
    assert_eq!(surface.store().row::<Layout>(drop_id).padding_top(), Length::points(20.0));

    // Standalone `.group()` survived both reactive drop and explicit `is_group(false)` in `.class(...)`.
    assert!(surface.store().row::<Interaction>(grp_id).is_group());
    assert_eq!(surface.store().row::<Layout>(grp_id).padding_top(), Length::points(12.0));

    // Static class bg/padding restored when reactive style dropped them, while new opacity applied.
    assert_eq!(surface.store().row::<Visual>(sc_rs).background(), rgba(red));
    assert_eq!(surface.store().row::<Layout>(sc_rs).padding_top(), Length::points(8.0));
    assert!((surface.store().row::<Visual>(sc_rs).opacity() - 0.5).abs() < 1e-6);

    // Reactive class cleared border_width & radius while preserving static style bg(green) + new padding(14).
    assert_eq!(surface.store().row::<Visual>(rc_ss).background(), rgba(green));
    assert_eq!(surface.store().row::<Visual>(rc_ss).border_width(), 0.0);
    assert_eq!(surface.store().row::<Visual>(rc_ss).border_radius(), 0.0);
    assert_eq!(surface.store().row::<Layout>(rc_ss).padding_top(), Length::points(14.0));
}

#[test]
fn ambient_fallback_reacts_to_all_traits_and_respects_keyboard_flags_and_env_clear() {
    let mut raw = TraitStore::new();
    raw.set::<ColorScheme>(ColorScheme::Light);
    raw.set::<HighContrast>(false);
    raw.set::<PlatformOs>(PlatformOs::Android);
    raw.set::<TextScale>(1.0);
    raw.set::<UiDensity>(UiDensity::Comfortable);
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(40.0, 0.0, 20.0, 0.0));
    raw.set::<KeyboardInsets>(KeyboardInsets::new(280.0, 200, KeyboardInsetFlags::VISIBLE));

    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();
    let opt_env_h: Rc<RefCell<Option<LocalSignal<Option<StyleEnv>>>>> = Rc::new(RefCell::new(None));
    let oeh = Rc::clone(&opt_env_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let opt_env = LocalSignal::new(Some(StyleEnv {
            safe_insets: [99.0, 0.0, 0.0, 0.0],
            ..StyleEnv::new(PlatformKind::Ios)
        }));
        *oeh.borrow_mut() = Some(opt_env);

        TraitProvider::new(
            store_for_mount,
            Node::new()
                // Outside any ScopedTheme: pure ambient fallback.
                .child(
                    Text(|| {
                        let t = use_theme_values();
                        let e = use_style_env();
                        format!(
                            "d={} hc={} ts={:.2} den={:.2} top={:.0} kb={:.0}",
                            t.is_dark,
                            t.high_contrast,
                            e.sanitized_text_scale(),
                            e.sanitized_density_scale(),
                            e.safe_inset(SafeAreaEdge::Top),
                            e.sanitized_keyboard_bottom(),
                        )
                    })
                    .test_id("ambient-all"),
                )
                // Reactive `ScopedTheme(env: Some -> None)` above a `SafeArea(Top)`:
                // when `opt_env` becomes `None`, descendant `SafeArea` consumption must take effect.
                .child(
                    ScopedTheme::with_env(opt_env).child(
                        SafeArea::new().edges(SafeAreaEdges::TOP).child(
                            Text(|| format!("{:.0}", use_style_env().safe_inset(SafeAreaEdge::Top)))
                                .test_id("safe-descendant"),
                        ),
                    ),
                ),
        )
    });

    surface.reconcile(FrameId(1));
    let amb = surface.store().find_by_test_id("ambient-all").expect("amb");
    let safe_desc = surface.store().find_by_test_id("safe-descendant").expect("safe_desc");
    assert_eq!(
        surface.store().row::<TextContent>(amb).text(),
        "d=false hc=false ts=1.00 den=1.00 top=40 kb=280"
    );
    assert_eq!(surface.store().row::<TextContent>(safe_desc).text(), "99");

    // Mutate all traits AND set OS_ADJUSTS_RESIZE (Android adjustResize must yield kb=0.0, no double pad).
    let opt_env = opt_env_h.borrow().expect("opt_env");
    surface.run_in_runtime(|| {
        store.set::<ColorScheme>(ColorScheme::Dark);
        store.set::<HighContrast>(true);
        store.set::<TextScale>(1.5);
        store.set::<UiDensity>(UiDensity::Compact);
        store.set::<SafeAreaInsets>(SafeAreaInsets::new(52.0, 0.0, 34.0, 0.0));
        store.set::<KeyboardInsets>(KeyboardInsets::new(
            280.0,
            200,
            KeyboardInsetFlags::VISIBLE.union(KeyboardInsetFlags::OS_ADJUSTS_RESIZE),
        ));
        opt_env.set(None);
    });
    surface.reconcile(FrameId(2));

    assert_eq!(
        surface.store().row::<TextContent>(amb).text(),
        "d=true hc=true ts=1.50 den=0.80 top=52 kb=0"
    );
    // `SafeArea(Top)` consumed top safe-area inset -> descendant sees 0 instead of 52!
    assert_eq!(surface.store().row::<TextContent>(safe_desc).text(), "0");

    // Non-visible keyboard with residual height must also yield kb=0.0.
    surface.run_in_runtime(|| {
        store.set::<KeyboardInsets>(KeyboardInsets::new(260.0, 0, KeyboardInsetFlags::NONE));
    });
    surface.reconcile(FrameId(3));
    assert_eq!(
        surface.store().row::<TextContent>(amb).text(),
        "d=true hc=true ts=1.50 den=0.80 top=52 kb=0"
    );
}

#[test]
fn sibling_scopes_env_changes_epoch_reuse_and_nested_toggle_zero_alloc() {
    static RESOLVES: AtomicUsize = AtomicUsize::new(0);
    RESOLVES.store(0, Ordering::SeqCst);

    fn env_and_theme_card(theme: &ThemeValues, env: &StyleEnv) -> TypedStyle {
        RESOLVES.fetch_add(1, Ordering::SeqCst);
        let pad = match env.platform {
            PlatformKind::Ios => 10.0,
            PlatformKind::Web => 18.0,
            _ => 14.0,
        };
        let border_w = if env.is_rtl { 4.0 } else { env.hairline_px() };
        TypedStyle::new()
            .padding(pad)
            .border_width(border_w)
            .bg(theme.color(SemanticColor::Primary))
    }

    let spec = StyleSpec::Themed {
        id: 0x51A7_B002,
        resolve: env_and_theme_card,
    };
    let color_a = ColorRgba::rgb(0xE1, 0x1D, 0x48);
    let color_b = ColorRgba::rgb(0x02, 0x84, 0xC7);
    let mutated_color = ColorRgba::rgb(0x93, 0x33, 0xEA);

    let root_sig_h: Rc<RefCell<Option<LocalSignal<ThemeValues>>>> = Rc::new(RefCell::new(None));
    let env_sig_h: Rc<RefCell<Option<LocalSignal<StyleEnv>>>> = Rc::new(RefCell::new(None));
    let (rsh, esh) = (Rc::clone(&root_sig_h), Rc::clone(&env_sig_h));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let root_theme = LocalSignal::new(ThemeValues::light());
        let env_sig = LocalSignal::new(StyleEnv {
            platform: PlatformKind::Ios,
            is_rtl: false,
            dpr: 2.0,
            ..StyleEnv::new(PlatformKind::Ios)
        });
        *rsh.borrow_mut() = Some(root_theme);
        *esh.borrow_mut() = Some(env_sig);

        ScopedTheme::builder()
            .theme(root_theme)
            .env(env_sig)
            .child(
                Node::new()
                    .child(Node::new().test_id("root-card").class(spec.clone()))
                    // Two sibling ScopedThemes at the same level with distinct ThemeOverrides.
                    .child(
                        ScopedTheme::with_override(
                            ThemeOverride::new().color(SemanticColor::Primary, color_a),
                        )
                        .child(Node::new().test_id("sib-a").class(spec.clone())),
                    )
                    .child(
                        ScopedTheme::with_override(
                            ThemeOverride::new().color(SemanticColor::Primary, color_b),
                        )
                        .child(Node::new().test_id("sib-b").class(spec)),
                    ),
            )
    });

    surface.reconcile(FrameId(1));
    let root_card = surface.store().find_by_test_id("root-card").expect("root");
    let sib_a = surface.store().find_by_test_id("sib-a").expect("sib_a");
    let sib_b = surface.store().find_by_test_id("sib-b").expect("sib_b");

    // Sibling scopes never collide.
    assert_eq!(
        surface.store().row::<Visual>(root_card).background(),
        rgba(ThemeValues::light().color(SemanticColor::Primary))
    );
    assert_eq!(surface.store().row::<Visual>(sib_a).background(), rgba(color_a));
    assert_eq!(surface.store().row::<Visual>(sib_b).background(), rgba(color_b));
    assert_eq!(surface.store().row::<Layout>(root_card).padding_top(), Length::points(10.0));
    assert!((surface.store().row::<Visual>(root_card).border_width() - 0.5).abs() < 1e-6);

    // StyleEnv changes (PlatformKind + is_rtl + dpr) produce distinct cached resolutions.
    let env_sig = env_sig_h.borrow().expect("env");
    surface.run_in_runtime(|| {
        env_sig.set(StyleEnv {
            platform: PlatformKind::Web,
            is_rtl: true,
            dpr: 3.0,
            ..StyleEnv::new(PlatformKind::Web)
        });
    });
    surface.reconcile(FrameId(2));
    assert_eq!(surface.store().row::<Layout>(root_card).padding_top(), Length::points(18.0));
    assert_eq!(surface.store().row::<Visual>(root_card).border_width(), 4.0);

    // Non-adjacent epoch reuse: light (epoch 1) -> dark (epoch 2) -> mutated light (STILL epoch 1!).
    // Cache MUST NOT serve the stale light primary color.
    let root_sig = root_sig_h.borrow().expect("root");
    surface.run_in_runtime(|| root_sig.set(ThemeValues::dark()));
    surface.reconcile(FrameId(3));
    assert_eq!(
        surface.store().row::<Visual>(root_card).background(),
        rgba(ThemeValues::dark().color(SemanticColor::Primary))
    );

    let mut mutated_light = ThemeValues::light();
    assert_eq!(mutated_light.epoch, ThemeValues::light().epoch);
    mutated_light.colors[SemanticColor::Primary.index()] = mutated_color;
    surface.run_in_runtime(|| root_sig.set(mutated_light.clone()));
    surface.reconcile(FrameId(4));
    assert_eq!(
        surface.store().row::<Visual>(root_card).background(),
        rgba(mutated_color),
        "non-adjacent reused epoch with mutated tokens must invalidate ThemeStyleCache"
    );

    // Warm dark <-> mutated_light across nested ScopedTheme::with_override siblings, then verify
    // steady-state toggle performs 0 resolver calls and 0 heap allocations.
    let dark = ThemeValues::dark();
    surface.run_in_runtime(|| root_sig.set(dark.clone()));
    surface.reconcile(FrameId(5));
    surface.run_in_runtime(|| root_sig.set(mutated_light.clone()));
    surface.reconcile(FrameId(6));
    let before = RESOLVES.load(Ordering::SeqCst);

    let ((), allocs) = count_allocs(|| {
        surface.run_in_runtime(|| root_sig.set(dark.clone()));
        surface.reconcile(FrameId(7));
        surface.run_in_runtime(|| root_sig.set(mutated_light.clone()));
        surface.reconcile(FrameId(8));
    });
    assert_eq!(
        RESOLVES.load(Ordering::SeqCst),
        before,
        "steady-state nested ScopedTheme::with_override toggle must hit ThemeStyleCache with 0 resolves"
    );
    assert_eq!(allocs, 0, "steady-state nested ScopedTheme::with_override toggle must allocate 0 bytes");
}
