//! Studio style resolution, run by every view on every render: the precomputed theme table
//! lookup (accent × polarity, then density and radius), the X-Ray overlay, layout metrics, and the
//! hashed author tone. Plus the store's change detection: one composer keystroke
//! (`update_masked` + domain publish) must cost the same at 5, 500, and 5 000 messages.

use std::hint::black_box;
use std::sync::{Arc, Mutex};

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use nve_studio_workspace::theme::{LayoutMetrics, XRayPalette, author_tone, studio_theme};
use nve_studio_workspace::ui::store::StudioStore;
use nve_studio_workspace::{
    AccentTheme, ChannelKind, ChatMessage, StudioConfig, WorkspaceState, create_surface_with_store,
};
use nve_system_env::{ColorScheme, ContrastLevel};
use nve_ui::Appearance;

fn bench_studio_style(c: &mut Criterion) {
    let config = StudioConfig {
        xray: true,
        ..StudioConfig::default()
    };
    let os = Appearance {
        scheme: ColorScheme::Dark,
        contrast: ContrastLevel::Standard,
    };
    let theme = studio_theme(&config, AccentTheme::Violet, os);

    c.bench_function("studio_theme_lookup", |b| {
        b.iter(|| {
            studio_theme(
                black_box(&config),
                black_box(AccentTheme::Violet),
                black_box(os),
            )
        })
    });
    c.bench_function("xray_palette_for_theme", |b| {
        b.iter(|| XRayPalette::for_theme(black_box(&theme)))
    });
    c.bench_function("layout_metrics_from_studio", |b| {
        b.iter(|| LayoutMetrics::from_studio(black_box(&config)))
    });
    c.bench_function("author_tone", |b| {
        b.iter(|| author_tone(black_box(&theme), black_box("Ada Lovelace")))
    });
    c.bench_function("use_studio_style_inputs_xray", |b| {
        b.iter(|| {
            let t = studio_theme(black_box(&config), AccentTheme::Violet, os);
            (
                XRayPalette::for_theme(&t),
                LayoutMetrics::from_studio(&config),
            )
        })
    });
}

fn bench_store_keystroke(c: &mut Criterion) {
    let mut group = c.benchmark_group("studio_store_keystroke_publish");
    for messages in [5usize, 500, 5_000] {
        let mut state = WorkspaceState::default();
        let seed = state.current.design_messages[0].clone();
        state.current.design_messages = (0..messages)
            .map(|i| ChatMessage { id: 1_000 + i as u32, body: format!("message {i}"), ..seed.clone() })
            .collect();
        let mut surface = create_surface_with_store(1, Arc::new(Mutex::new(state)));
        surface.reconcile(1);
        let store = surface.in_root_scope(StudioStore::from_root).expect("mounted Studio store");
        let mut flip = false;
        group.bench_function(BenchmarkId::from_parameter(messages), |b| {
            b.iter(|| {
                flip = !flip;
                let draft = if flip { "ab" } else { "a" };
                surface.in_root_scope(|| store.update_masked(|st| st.set_channel_draft(ChannelKind::Design, black_box(draft))))
            })
        });
    }
    group.finish();
}

criterion_group!(benches, bench_studio_style, bench_store_keystroke);
criterion_main!(benches);
