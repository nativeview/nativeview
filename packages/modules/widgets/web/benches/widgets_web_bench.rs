//! Criterion micro-benchmarks for `nativeview-widgets-web`:
//! - `WidgetPreviewSurface::render_preview_matrix` across 7 widget families × Light/Dark/Tinted

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_tables::tables::{register_core_tables, TextContent};
    use nativeview_widgets::{
        register_widget_tables, ImageAccentMode, WidgetActionCodec, WidgetActionRow, WidgetFamily,
        WidgetStyleRow,
    };
    use nativeview_widgets_web::{
        WidgetPreviewAppearance, WidgetPreviewConfig, WidgetPreviewSurface,
    };

    fn bench_widgets_web_preview_matrix(c: &mut Criterion) {
        register_core_tables();
        register_widget_tables();

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(12);
        for i in 0..12u64 {
            let n = tx.create();
            tx.edit::<TextContent>(n).text("Widget item");
            WidgetStyleRow::write(
                &mut tx,
                n,
                &WidgetStyleRow::new()
                    .accentable(i % 2 == 0)
                    .privacy_sensitive(i % 3 == 0)
                    .image_accent_mode(ImageAccentMode::Accented),
            );
            WidgetActionRow::write(
                &mut tx,
                n,
                &WidgetActionRow {
                    action_id: 0x1000_0000_0000_0000 + i,
                    schema_hash: 0x2000_0000_0000_0000 + i,
                    flags: 0,
                    codec: WidgetActionCodec::NvCodec,
                    route: String::new(),
                    payload: vec![1, 2, 3, 4],
                },
            );
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let surface = WidgetPreviewSurface::new(WidgetPreviewConfig::new(WidgetFamily::SystemSmall));
        let configs = [
            WidgetPreviewConfig::new(WidgetFamily::SystemSmall)
                .with_appearance(WidgetPreviewAppearance::Light),
            WidgetPreviewConfig::new(WidgetFamily::SystemMedium)
                .with_appearance(WidgetPreviewAppearance::Dark),
            WidgetPreviewConfig::new(WidgetFamily::SystemLarge)
                .with_appearance(WidgetPreviewAppearance::Tinted)
                .with_privacy_redacted(true),
            WidgetPreviewConfig::new(WidgetFamily::AccessoryInline)
                .with_appearance(WidgetPreviewAppearance::Tinted),
        ];

        c.bench_function("widgets_web_preview_4_variants", |b| {
            b.iter(|| {
                let mut total_bytes = 0usize;
                for &cfg in &configs {
                    let mut html = String::with_capacity(1024);
                    surface.render_preview_html_for_into(black_box(&store), cfg, &mut html);
                    total_bytes += html.len();
                }
                black_box(total_bytes)
            });
        });
    }

    criterion_group!(benches, bench_widgets_web_preview_matrix);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
