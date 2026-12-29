use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::color::mix_oklab;
use nativeview_style::tokens::{
    ColorRef, LengthExpr, PlatformKind, SafeAreaEdge, SemanticColor, SemanticRadius, StyleEnv,
    ThemeValues, TokenId,
};
use nativeview_style::{cn, tw, StyleOverrideMask, StyleSpec, ThemeStyleCache, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::register_core_tables;
use nativeview_tables::StylePatchExt;

fn bench_style_masked_apply(c: &mut Criterion) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    let mut overrides = StyleOverrideMask::new();
    overrides.mark_width().mark_opacity();
    let base = TypedStyle::new()
        .width_px(120.0)
        .height_px(40.0)
        .padding(12.0)
        .bg(ColorRgba::rgb(20, 30, 40))
        .on_hover_with(|p| p.bg(ColorRgba::rgb(40, 50, 60)))
        .at_with(MediaQuery::compact(), |p| p.padding(8.0));
    let alt = base.clone().bg(ColorRgba::rgb(50, 60, 70));

    c.bench_function("style_masked_apply_with_prev", |b| {
        b.iter(|| {
            let next = black_box(&alt).clone();
            let mut tx = store.tx();
            next.apply_to_tx_with_prev(Some(black_box(&base)), &mut tx, node, Some(&overrides));
            tx.commit_into(&mut changes);
        });
    });
}

fn bench_token_resolution_and_cache(c: &mut Criterion) {
    let theme = ThemeValues::dark();
    let env = StyleEnv {
        platform: PlatformKind::Ios,
        safe_insets: [47.0, 0.0, 34.0, 0.0],
        dpr: 3.0,
        text_scale: 1.15,
        density_scale: 1.0,
        ..StyleEnv::default()
    };

    let color_expr = ColorRef::Semantic(SemanticColor::Primary).alpha(0.8);
    let len_expr = LengthExpr::CalcAdd {
        base_safe: SafeAreaEdge::Top,
        offset_px: 12.0,
    };

    c.bench_function("token_resolve_color_and_length", |b| {
        b.iter(|| {
            let col = black_box(&color_expr).resolve(black_box(&theme));
            let px = black_box(&len_expr).resolve_px(black_box(&theme), black_box(&env));
            black_box((col, px))
        });
    });

    let primary = theme.color(SemanticColor::Primary);
    let surface = theme.color(SemanticColor::Surface);
    c.bench_function("color_mix_oklab", |b| {
        b.iter(|| mix_oklab(black_box(primary), black_box(surface), black_box(0.65)));
    });

    fn resolve_card(t: &ThemeValues, e: &StyleEnv) -> TypedStyle {
        TypedStyle::col()
            .padding(LengthExpr::SpaceStep(4.0).resolve_px(t, e))
            .radius(LengthExpr::Radius(SemanticRadius::Lg).resolve_px(t, e))
            .bg(t.color(SemanticColor::Card))
            .color(t.color(SemanticColor::CardForeground))
    }

    let cache = ThemeStyleCache::new();
    let expr_id = TokenId::of("bench.card").raw();
    let _ = cache.get_or_resolve(expr_id, &theme, &env, resolve_card);

    c.bench_function("theme_style_cache_hit", |b| {
        b.iter(|| {
            black_box(cache.get_or_resolve(
                black_box(expr_id),
                black_box(&theme),
                black_box(&env),
                resolve_card,
            ))
        });
    });

    let base_s = TypedStyle::row().padding(12.0).gap(8.0).radius(8.0);
    let active_s = TypedStyle::new()
        .bg(primary)
        .color(theme.color(SemanticColor::PrimaryForeground));
    let extra_s = TypedStyle::new().opacity(0.95);

    c.bench_function("style_spec_cn_tuple_merge", |b| {
        b.iter(|| {
            black_box(cn((
                black_box(&base_s).clone(),
                Some(black_box(&active_s).clone()),
                black_box(&extra_s).clone(),
            )))
        });
    });
}

fn bench_tw_static_eval_10k(c: &mut Criterion) {
    let eval_packed = || tw!("flex gap-[8px] p-[16px] bg-white rounded-[8px] hover:bg-slate-100");
    let eval_const = || {
        tw!("flex-col items-center p-[16px] gap-[8px] bg-card text-card-foreground border border-border rounded-[8px] opacity-90")
    };
    // Warm up OnceLock once before measuring steady-state 10k evaluations.
    let _ = black_box(eval_packed());

    c.bench_function("tw_static_eval_10k", |b| {
        b.iter(|| {
            for _ in 0..10_000 {
                black_box(eval_packed());
            }
        });
    });

    c.bench_function("tw_const_packed_eval_10k", |b| {
        b.iter(|| {
            for _ in 0..10_000 {
                black_box(eval_const());
            }
        });
    });
}

fn bench_const_packed_vs_typed_style_apply(c: &mut Criterion) {
    register_core_tables();
    let light = ThemeValues::light();
    let env = StyleEnv::default();

    let spec_a = tw!(
        "flex-col items-center p-[16px] gap-[8px] bg-card text-card-foreground border border-border rounded-[8px] opacity-95"
    );
    let spec_b = tw!(
        "flex-row justify-between p-[12px] gap-[4px] bg-red-500 text-white rounded-[4px] opacity-80"
    );
    assert!(
        matches!(spec_a, StyleSpec::ConstPacked(_)),
        "expected ConstPacked for spec_a"
    );
    assert!(
        matches!(spec_b, StyleSpec::ConstPacked(_)),
        "expected ConstPacked for spec_b"
    );
    let (&StyleSpec::ConstPacked(cp_a), &StyleSpec::ConstPacked(cp_b)) = (&spec_a, &spec_b) else {
        return;
    };
    let typed_a = spec_a.resolve(&light, &env);
    let typed_b = spec_b.resolve(&light, &env);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        tx.set_root_token_palette(light.colors);
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    c.bench_function("const_packed_mount_apply", |b| {
        b.iter(|| {
            let mut tx = store.tx();
            black_box(cp_a).apply_to_tx(&mut tx, node);
            tx.commit_into(&mut changes);
        });
    });

    c.bench_function("typed_style_mount_apply", |b| {
        b.iter(|| {
            let mut tx = store.tx();
            black_box(&typed_a).apply_to_tx(&mut tx, node);
            tx.commit_into(&mut changes);
        });
    });

    c.bench_function("typed_style_build_and_mount", |b| {
        b.iter(|| {
            let built = TypedStyle::col()
                .align_items(nativeview_abi::FlexAlign::Center)
                .padding(16.0)
                .gap(8.0)
                .bg(black_box(&light).color(SemanticColor::Card))
                .bind_bg_semantic(SemanticColor::Card, None)
                .color(black_box(&light).color(SemanticColor::CardForeground))
                .bind_color_semantic(SemanticColor::CardForeground, None)
                .border(1.0, black_box(&light).color(SemanticColor::Border))
                .bind_border_color_semantic(SemanticColor::Border, None)
                .radius(8.0)
                .opacity(0.95);
            let mut tx = store.tx();
            built.apply_to_tx(&mut tx, node);
            tx.commit_into(&mut changes);
        });
    });

    c.bench_function("const_packed_identity_skip", |b| {
        b.iter(|| {
            let mut tx = store.tx();
            let applied =
                black_box(cp_a).apply_with_prev(Some(black_box(cp_a)), None, &mut tx, node, None, None);
            black_box(applied);
            tx.commit_into(&mut changes);
        });
    });

    c.bench_function("const_packed_switch_a_b_a", |b| {
        b.iter(|| {
            let mut tx = store.tx();
            black_box(cp_b).apply_with_prev(Some(black_box(cp_a)), None, &mut tx, node, None, None);
            black_box(cp_a).apply_with_prev(Some(black_box(cp_b)), None, &mut tx, node, None, None);
            tx.commit_into(&mut changes);
        });
    });

    c.bench_function("typed_style_switch_a_b_a", |b| {
        b.iter(|| {
            let mut tx = store.tx();
            black_box(&typed_a).clear_diff_from(Some(black_box(&typed_b)), &mut tx, node, None);
            black_box(&typed_b).apply_to_tx_with_prev(Some(black_box(&typed_a)), &mut tx, node, None);
            black_box(&typed_b).clear_diff_from(Some(black_box(&typed_a)), &mut tx, node, None);
            black_box(&typed_a).apply_to_tx_with_prev(Some(black_box(&typed_b)), &mut tx, node, None);
            tx.commit_into(&mut changes);
        });
    });
}

criterion_group!(
    benches,
    bench_style_masked_apply,
    bench_token_resolution_and_cache,
    bench_tw_static_eval_10k,
    bench_const_packed_vs_typed_style_apply
);
criterion_main!(benches);
