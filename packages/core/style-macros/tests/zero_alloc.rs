//! `CountingAlloc` zero-allocation proofs for expanded `tw!`, `define_tokens!`, and `recipe!`
//! steady-state hot paths.

use nativeview_style::{
    define_tokens, recipe, tw, StyleEnv, ThemeStyleCache, ThemeValues,
};
use nativeview_test_support::{measure_allocs, CountingAlloc};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

define_tokens! {
    pub mod bench_tokens {
        colors {
            surface_alt: #1e293b,
        }
        spacing {
            gutter: 20.0,
        }
    }
}

recipe! {
    pub struct ZeroAllocCard {
        slots: { root, title },
        base: {
            root: "flex-col gap-2 p-4 rounded-lg bg-card border border-border",
            title: "text-sm font-semibold text-card-foreground",
        },
        variants: {
            elevated: bool {
                true => { root: "bg-popover" },
            },
        },
        default_variants: { elevated: false },
    }
}

#[test]
fn themed_tw_cache_hits_and_token_lookups_perform_zero_allocations() {
    let theme = ThemeValues::light().with_override(&bench_tokens::defaults());
    let env = StyleEnv::default();
    let cache = ThemeStyleCache::new();

    let spec = tw!("flex-row items-center gap-2 p-4 rounded-lg bg-primary/90 text-primary-foreground");

    // Warm up the cache once.
    let first = spec.resolve_cached(&cache, &theme, &env);

    // Steady-state cache hit must perform 0 heap allocations.
    let (second, stats) = measure_allocs(|| spec.resolve_cached(&cache, &theme, &env));
    assert!(std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(stats.allocs, 0, "ThemeStyleCache hit allocated {} times", stats.allocs);

    // Direct `define_tokens!` ColorRef / LengthExpr resolution must perform 0 heap allocations.
    let ((col, len), tok_stats) = measure_allocs(|| {
        (
            bench_tokens::SURFACE_ALT_COLOR.resolve(&theme),
            bench_tokens::GUTTER_LEN.resolve_px(&theme, &env),
        )
    });
    assert_eq!(col.r, 0x1e);
    assert_eq!(len, 20.0);
    assert_eq!(tok_stats.allocs, 0, "token resolution allocated {} times", tok_stats.allocs);

    // Steady-state `recipe!` direct resolution for scalar/core properties performs 0 heap allocations.
    let props = ZeroAllocCardProps::default();
    let overrides = ZeroAllocCardSlots::default();
    let (resolved, rec_stats) =
        measure_allocs(|| ZeroAllocCard.resolve(&props, &overrides, &theme, &env));
    assert_eq!(resolved.root().layout().gap, 8.0);
    assert_eq!(
        rec_stats.allocs, 0,
        "ZeroAllocCard.resolve allocated {} times",
        rec_stats.allocs
    );

    // Steady-state `recipe!` `resolve_specs` (empty overrides) + `ThemeStyleCache` hit must
    // perform 0 heap allocations.
    let (specs, specs_stats) = measure_allocs(|| ZeroAllocCard.resolve_specs(&props, &overrides));
    assert_eq!(
        specs_stats.allocs, 0,
        "ZeroAllocCard.resolve_specs allocated {} times",
        specs_stats.allocs
    );
    let warm_card = specs.root.resolve_cached(&cache, &theme, &env);
    let (hit_card, hit_stats) =
        measure_allocs(|| specs.root.resolve_cached(&cache, &theme, &env));
    assert!(std::sync::Arc::ptr_eq(&warm_card, &hit_card));
    assert_eq!(
        hit_stats.allocs, 0,
        "ZeroAllocCard cache hit allocated {} times",
        hit_stats.allocs
    );
}
