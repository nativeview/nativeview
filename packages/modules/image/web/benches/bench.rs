//! Criterion micro-benchmarks for `nativeview-image-web`: `ImageWebSystem` SSR `<img>` tag, sanitized
//! `src`/`alt` attribute, and `object-fit`/`image-rendering` emission across a 32-image `NodeStore`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::WebBackend;
    use nativeview_image::{Image, ImageFit, ImageSampling, ImageSrc};
    use nativeview_image_web::ImageWebSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    fn bench_image_web_ssr(c: &mut Criterion) {
        let fits = [
            ImageFit::Cover,
            ImageFit::Contain,
            ImageFit::Fill,
            ImageFit::None,
            ImageFit::ScaleDown,
        ];
        let samplings = [
            ImageSampling::Auto,
            ImageSampling::Nearest,
            ImageSampling::Linear,
            ImageSampling::High,
        ];

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(32);
        for i in 0..32usize {
            let n = tx.create();
            let alt = format!("Gallery image #{i} & preview");
            tx.edit::<Image>(n)
                .src(Some(&ImageSrc::Url(format!("https://cdn.nv.dev/img_{i}.png"))))
                .alt(&alt)
                .fit(fits[i % fits.len()])
                .sampling(samplings[i % samplings.len()]);
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut web = WebBackend::new();
        web.table_registry_mut().register(ImageWebSystem::new());

        c.bench_function("image_web_ssr_render_32_images", |b| {
            b.iter(|| {
                let html = web.render_html(black_box(&store));
                black_box(html.len())
            });
        });
    }

    criterion_group!(benches, bench_image_web_ssr);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
