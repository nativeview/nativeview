//! Zero-allocation guard for steady-state theme resolution and lookup ([INV:bench-and-alloc-guards]):
//! preset lookup, OS-following resolution, runtime accent re-derivation, `use_theme()` context
//! reads during re-renders, and the `Hex` `style:` bridge writing into a reused buffer.

use std::cell::Cell;
use std::fmt::Write as _;
use std::hint::black_box;

use dioxus_core::{Element, VirtualDom};
use dioxus_core_macro::component;
use nativeview_dioxus::rsx;
use dioxus_signals::{Signal, WritableExt};
use nativeview_abi::{ColorScheme, ContrastLevel};
use nativeview_dioxus::traits::{TextScale, TraitOverrides, TraitScope};
use nativeview_ui::{
    use_theme, Accent, AppBrand, Appearance, ColorHex, Polarity, Theme,
    ThemeConfig, ThemeProvider, Typography,
};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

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
        Appearance { scheme: ColorScheme::Light, contrast: ContrastLevel::High },
        Appearance { scheme: ColorScheme::Dark, contrast: ContrastLevel::High },
    ];
    let mut buf = String::with_capacity(64);
    let (checksum, allocs) = count_allocs(|| {
        let mut sum = 0u32;
        for _ in 0..200 {
            for brand in AppBrand::ALL {
                for os in appearances {
                    let theme = black_box(ThemeConfig::new(brand)).resolve(black_box(os));
                    let custom = theme.with_accent(black_box(Accent::VIOLET));
                    sum = sum.wrapping_add(custom.status.accent.solid.to_u32());
                    buf.clear();
                    let _ = write!(buf, "color: {};", theme.text.primary.hex());
                    sum = sum.wrapping_add(buf.len() as u32);
                }
            }
            for p in Polarity::ALL {
                sum = sum.wrapping_add(Theme::preset(p, AppBrand::Docs).surface.canvas.to_u32());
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
    assert_eq!(allocs, 0, "steady-state theme resolution and Dynamic Type scaling must not allocate");
}

thread_local! {
    static READ_ALLOCS: Cell<usize> = const { Cell::new(usize::MAX) };
    static FIRST_READ_ALLOCS: Cell<usize> = const { Cell::new(usize::MAX) };
    static RENDERS: Cell<usize> = const { Cell::new(0) };
}

#[component]
fn Reader() -> Element {
    // The first read registers this scope as a subscriber; measured separately so the initial
    // subscription cost is visible and re-render subscriptions are proven free.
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
    rsx! {}
}

thread_local! {
    static DARK: Cell<Option<Signal<bool>>> = const { Cell::new(None) };
}

#[component]
fn ThemedApp() -> Element {
    let dark = nativeview_dioxus::prelude::use_signal(|| false);
    DARK.with(|d| d.set(Some(dark)));
    let theme = if dark() { Theme::DARK } else { Theme::LIGHT };
    rsx! {
        ThemeProvider {
            theme,
            TraitScope {
                overrides: TraitOverrides::single::<TextScale>(1.5),
                Reader {}
            }
        }
    }
}

#[test]
fn use_theme_context_reads_allocate_nothing_across_rerenders() {
    let mut dom = VirtualDom::new(ThemedApp);
    dom.rebuild_in_place();
    assert_eq!(RENDERS.with(Cell::get), 1);
    assert_eq!(READ_ALLOCS.with(Cell::get), 0, "1,000 use_theme() reads must not allocate");

    // A theme switch re-renders the subscribed reader; its reads stay allocation-free.
    let dark = DARK.with(Cell::get).expect("signal registered");
    dom.in_runtime(|| {
        let mut dark = dark;
        dark.set(true);
    });
    dom.render_immediate_to_vec();
    // The provider's context write during its render is delivered on the next event pass.
    dom.process_events();
    dom.render_immediate_to_vec();
    assert_eq!(RENDERS.with(Cell::get), 2, "theme switch re-renders the reader once");
    assert_eq!(READ_ALLOCS.with(Cell::get), 0);
    // Dioxus clears a scope's subscriptions on every render, so the first read re-registers it:
    // a fixed per-render cost of at most one allocation, independent of the read count.
    let first = FIRST_READ_ALLOCS.with(Cell::get);
    assert!(first <= 1, "per-render use_theme() subscription allocated {first} times (max 1)");
}
