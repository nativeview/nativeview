//! `CountingAlloc` zero-allocation proofs for expanded `tw!`, `define_tokens!`, and `recipe!`
//! steady-state hot paths.

use std::hint::black_box;

use nativeview_style::{
    define_tokens, recipe, tw, StyleEnv, StyleSpec, ThemeStyleCache, ThemeValues,
};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn counting_alloc_positive_control_detects_heap_allocation() {
    let (_, stats) = measure_allocs(|| black_box(Box::new(0u8)));
    assert!(
        stats.allocs >= 1,
        "CountingAlloc positive control must observe at least 1 allocation, got {stats:?}"
    );
}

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
            tone: {
                Default => { root: "bg-card" },
                Muted => { root: "bg-muted" },
            },
            elevated: bool {
                true => { root: "bg-popover" },
            },
        },
        default_variants: { tone: Default, elevated: false },
    }
}

#[test]
fn recipe_enum_all_and_as_str_perform_zero_allocations() {
    use nativeview_style::VariantCases;

    let ((cases, names, label), stats) = measure_allocs(|| {
        let cases = black_box(ZeroAllocCardTone::ALL);
        let names = black_box(ZeroAllocCardTone::VARIANT_NAMES);
        let label = black_box(cases[1].as_str());
        let trait_label = black_box(<ZeroAllocCardTone as VariantCases>::ALL[0].case_name());
        assert_eq!(trait_label, "Default");
        (cases, names, label)
    });
    assert_eq!(cases.len(), 2);
    assert_eq!(names, &["Default", "Muted"]);
    assert_eq!(label, "Muted");
    assert_eq!(stats.allocs, 0, "recipe enum ALL/as_str allocated {} times", stats.allocs);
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
    let (second, stats) = measure_allocs(|| black_box(spec.resolve_cached(&cache, &theme, &env)));
    assert!(std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(stats.allocs, 0, "ThemeStyleCache hit allocated {} times", stats.allocs);

    // Direct `define_tokens!` ColorRef / LengthExpr resolution must perform 0 heap allocations.
    let ((col, len), tok_stats) = measure_allocs(|| {
        (
            black_box(bench_tokens::SURFACE_ALT_COLOR.resolve(&theme)),
            black_box(bench_tokens::GUTTER_LEN.resolve_px(&theme, &env)),
        )
    });
    assert_eq!(col.r, 0x1e);
    assert_eq!(len, 20.0);
    assert_eq!(tok_stats.allocs, 0, "token resolution allocated {} times", tok_stats.allocs);

    // Steady-state `recipe!` direct resolution for scalar/core properties performs 0 heap allocations.
    let props = ZeroAllocCardProps::default();
    let overrides = ZeroAllocCardSlots::default();
    let (resolved, rec_stats) =
        measure_allocs(|| black_box(ZeroAllocCard.resolve(&props, &overrides, &theme, &env)));
    assert_eq!(resolved.root().layout().gap, 8.0);
    assert_eq!(
        rec_stats.allocs, 0,
        "ZeroAllocCard.resolve allocated {} times",
        rec_stats.allocs
    );

    // Steady-state `recipe!` `resolve_specs` (empty overrides) + per-slot methods +
    // `ThemeStyleCache` hit must perform 0 heap allocations.
    let (specs, specs_stats) =
        measure_allocs(|| black_box(ZeroAllocCard.resolve_specs(&props, &overrides)));
    assert_eq!(
        specs_stats.allocs, 0,
        "ZeroAllocCard.resolve_specs allocated {} times",
        specs_stats.allocs
    );
    let ((slot_root, slot_title), slot_stats) = measure_allocs(|| {
        (
            black_box(ZeroAllocCard.root(props)),
            black_box(ZeroAllocCard.title(props)),
        )
    });
    assert_eq!(
        slot_stats.allocs, 0,
        "ZeroAllocCard per-slot methods allocated {} times",
        slot_stats.allocs
    );
    let warm_card = specs.root.resolve_cached(&cache, &theme, &env);
    let (hit_card, hit_stats) =
        measure_allocs(|| black_box(slot_root.resolve_cached(&cache, &theme, &env)));
    assert!(std::sync::Arc::ptr_eq(&warm_card, &hit_card));
    assert_eq!(
        hit_stats.allocs, 0,
        "ZeroAllocCard cache hit allocated {} times",
        hit_stats.allocs
    );
    let _ = slot_title;
}

recipe! {
    pub struct StaticChip {
        slots: { root, label },
        base: {
            root: "flex-row items-center gap-[8px] px-[12px] py-[4px] bg-white rounded-[8px] hover:bg-slate-100",
            label: "font-semibold text-slate-900",
        },
        variants: {
            compact: bool {
                true => { root: "px-[6px] py-[2px]" },
            },
        },
        default_variants: { compact: false },
    }
}

#[expect(clippy::extra_unused_type_parameters, reason = "the statics of `tw!` have to compile in generic functions")]
fn generic_static_tw<T>() -> StyleSpec {
    tw!("flex gap-[8px] p-[16px] bg-white rounded-[8px] hover:bg-slate-100")
}

#[expect(clippy::extra_unused_type_parameters, reason = "the statics of `tw!` have to compile in generic functions")]
fn generic_const_tw<T>() -> StyleSpec {
    tw!("flex items-center bg-card text-card-foreground border border-border")
}

#[test]
fn const_packed_tw_performs_zero_allocations_even_on_first_call() {
    let (simple, simple_first_stats) =
        measure_allocs(|| black_box(tw!("flex items-center opacity-90 shadow-none")));
    let StyleSpec::ConstPacked(simple_ptr) = simple else {
        panic!("expected StyleSpec::ConstPacked for pure-scalar tw!, got {simple:?}");
    };
    assert!(!simple_ptr.has_semantic_colors());
    assert_eq!(
        simple_first_stats.allocs, 0,
        "first-ever ConstPacked scalar tw! must allocate 0 times (no OnceLock/Arc), got {}",
        simple_first_stats.allocs
    );

    let (sem, sem_first_stats) = measure_allocs(|| {
        black_box(tw!("flex-col bg-card text-card-foreground border border-border"))
    });
    let StyleSpec::ConstPacked(sem_ptr) = sem else {
        panic!("expected StyleSpec::ConstPacked for pure-semantic tw!, got {sem:?}");
    };
    assert!(sem_ptr.has_semantic_colors());
    assert!(sem.is_pure_semantic());
    assert_eq!(
        sem_first_stats.allocs, 0,
        "first-ever ConstPacked semantic tw! must allocate 0 times, got {}",
        sem_first_stats.allocs
    );

    let g_u32 = generic_const_tw::<u32>();
    let g_str = generic_const_tw::<&str>();
    assert!(matches!(g_u32, StyleSpec::ConstPacked(_)));
    assert!(matches!(g_str, StyleSpec::ConstPacked(_)));
}

#[test]
fn static_tw_and_static_recipe_perform_zero_allocations_after_warmup() {
    let eval_static = || tw!("flex gap-[8px] p-[16px] bg-white rounded-[8px] hover:bg-slate-100");
    let eval_simple_static = || tw!("flex items-center");
    let eval_tw_prompt = || tw!("flex gap-2 p-4 bg-white rounded-lg hover:bg-slate-100");

    // 1. Warm up OnceLock once for rule-bearing static tw! (`StyleSpec::Packed`) and verify
    //    pure-scalar tw! lowers to AOT `StyleSpec::ConstPacked` with stable &'static pointer.
    let first_static = eval_static();
    let StyleSpec::Packed(first_arc) = first_static else {
        panic!("expected StyleSpec::Packed for rule-bearing static tw!, got {first_static:?}");
    };
    let first_simple = eval_simple_static();
    let StyleSpec::ConstPacked(first_simple_ptr) = first_simple else {
        panic!(
            "expected StyleSpec::ConstPacked for tw!(\"flex items-center\"), got {first_simple:?}"
        );
    };
    let _ = eval_tw_prompt();

    // 2. 1,000 steady-state evaluations must perform 0 heap allocations.
    let (_, static_stats) = measure_allocs(|| {
        for _ in 0..1_000 {
            let spec = black_box(eval_static());
            let StyleSpec::Packed(arc) = spec else {
                panic!("expected StyleSpec::Packed");
            };
            assert!(std::sync::Arc::ptr_eq(&first_arc, &arc));
        }
    });
    assert_eq!(
        static_stats.allocs, 0,
        "static tw! 1,000x loop allocated {} times",
        static_stats.allocs
    );

    let (_, simple_static_stats) = measure_allocs(|| {
        for _ in 0..1_000 {
            let spec = black_box(eval_simple_static());
            let StyleSpec::ConstPacked(ptr) = spec else {
                panic!("expected StyleSpec::ConstPacked for tw!(\"flex items-center\")");
            };
            assert!(std::ptr::eq(first_simple_ptr, ptr));
        }
    });
    assert_eq!(
        simple_static_stats.allocs, 0,
        "tw!(\"flex items-center\") 1,000x loop allocated {} times",
        simple_static_stats.allocs
    );

    let (_, prompt_stats) = measure_allocs(|| {
        for _ in 0..1_000 {
            let spec = black_box(eval_tw_prompt());
            assert!(!spec.is_empty());
        }
    });
    assert_eq!(
        prompt_stats.allocs, 0,
        "tw!(\"flex gap-2 p-4 bg-white rounded-lg hover:bg-slate-100\") 1,000x loop allocated {} times",
        prompt_stats.allocs
    );

    // Scrollbars static tw! lowers to `StyleSpec::Packed` with 0 steady-state allocs after warmup.
    let eval_scrollbars = || tw!("overflow-x-auto scrollbar-none");
    let first_sb = eval_scrollbars();
    let StyleSpec::Packed(first_sb_arc) = first_sb else {
        panic!("expected StyleSpec::Packed for tw!(\"overflow-x-auto scrollbar-none\"), got {first_sb:?}");
    };
    let (_, sb_stats) = measure_allocs(|| {
        for _ in 0..1_000 {
            let spec = black_box(eval_scrollbars());
            let StyleSpec::Packed(arc) = spec else {
                panic!("expected StyleSpec::Packed");
            };
            assert!(std::sync::Arc::ptr_eq(&first_sb_arc, &arc));
        }
    });
    assert_eq!(
        sb_stats.allocs, 0,
        "tw!(\"overflow-x-auto scrollbar-none\") 1,000x loop allocated {} times",
        sb_stats.allocs
    );

    // 3. Static tw! inside a generic function must compile and return StyleSpec::Packed.
    let g_u32 = generic_static_tw::<u32>();
    let g_str = generic_static_tw::<&str>();
    assert!(matches!(g_u32, StyleSpec::Packed(_)));
    assert!(matches!(g_str, StyleSpec::Packed(_)));

    // 4. Static recipe! emits Packed (rule-bearing root) and ConstPacked (pure-scalar label)
    //    and performs 0 allocs across 1,000 calls after warmup.
    let props = StaticChipProps { compact: true };
    let overrides = StaticChipSlots::default();
    let warm = StaticChip.resolve_specs(&props, &overrides);
    assert!(matches!(warm.root, StyleSpec::Packed(_)));
    assert!(matches!(warm.label, StyleSpec::ConstPacked(_)));

    let (_, recipe_stats) = measure_allocs(|| {
        for _ in 0..1_000 {
            let specs = black_box(StaticChip.resolve_specs(&props, &overrides));
            assert!(matches!(specs.root, StyleSpec::Packed(_)));
            assert!(matches!(specs.label, StyleSpec::ConstPacked(_)));
            let root = black_box(StaticChip.root(props));
            let label = black_box(StaticChip.label(props));
            assert!(matches!(root, StyleSpec::Packed(_)));
            assert!(matches!(label, StyleSpec::ConstPacked(_)));
        }
    });
    assert_eq!(
        recipe_stats.allocs, 0,
        "static recipe! 1,000x resolve_specs allocated {} times",
        recipe_stats.allocs
    );
}

recipe! {
    pub struct FlatZeroAllocCard for ZeroAllocCard {
        base: {
            root: "flex-col p-2 rounded-none bg-surface",
            title: "text-xs font-medium text-foreground",
        },
        variants: {
            elevated: bool {
                true => { root: "bg-popover" },
            },
        },
    }
}

#[test]
fn recipe_for_override_performs_zero_allocations() {
    let theme = ThemeValues::light();
    let env = StyleEnv::default();
    let cache = ThemeStyleCache::new();
    let props = ZeroAllocCardProps {
        elevated: true,
        ..ZeroAllocCardProps::default()
    };
    let overrides = ZeroAllocCardSlots::default();

    let (specs, specs_stats) =
        measure_allocs(|| black_box(FlatZeroAllocCard.resolve_specs(&props, &overrides)));
    assert_eq!(
        specs_stats.allocs, 0,
        "FlatZeroAllocCard.resolve_specs allocated {} times",
        specs_stats.allocs
    );
    let ((slot_root, slot_title), slot_stats) = measure_allocs(|| {
        (
            black_box(FlatZeroAllocCard.root(props)),
            black_box(FlatZeroAllocCard.title(props)),
        )
    });
    assert_eq!(
        slot_stats.allocs, 0,
        "FlatZeroAllocCard per-slot methods allocated {} times",
        slot_stats.allocs
    );
    let _ = (slot_root, slot_title);

    let (resolved, resolve_stats) =
        measure_allocs(|| black_box(FlatZeroAllocCard.resolve(&props, &overrides, &theme, &env)));
    assert_eq!(resolved.root().style().border_radius, 0.0);
    assert_eq!(resolved.root().layout().gap, 0.0);
    assert_eq!(
        resolve_stats.allocs, 0,
        "FlatZeroAllocCard.resolve allocated {} times",
        resolve_stats.allocs
    );

    let warm = specs.root.resolve_cached(&cache, &theme, &env);
    let (hit, hit_stats) =
        measure_allocs(|| black_box(specs.root.resolve_cached(&cache, &theme, &env)));
    assert!(std::sync::Arc::ptr_eq(&warm, &hit));
    assert_eq!(
        hit_stats.allocs, 0,
        "FlatZeroAllocCard cache hit allocated {} times",
        hit_stats.allocs
    );
}
