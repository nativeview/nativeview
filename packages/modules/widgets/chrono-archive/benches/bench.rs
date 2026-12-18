//! Criterion benchmarks for `nativeview-chrono-archive`: encoding a widget state's `DisplayList`
//! protobuf, the `bplist00` timeline manifest round trip, and the variable-blur alpha mask PNG.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_widgets_chrono_archive::png::generate_vertical_alpha_mask_png;
    use nativeview_widgets_chrono_archive::{
        decode_bplist, encode_archived_state, encode_bplist, ColorHdr, DlContent, DlEffect,
        DlItem, PlistValue, Rect,
    };
    use nativeview_store::Rgba;

    /// 64 colored tiles, each wrapped in an opacity and a translation effect (a typical
    /// medium-size widget: rows of icons, labels, and backgrounds).
    fn widget_items() -> Vec<DlItem> {
        (0..64u32)
            .map(|i| {
                let tile = DlItem::content(
                    i * 3 + 1,
                    Rect::size_only(40.0, 40.0),
                    DlContent::Color(ColorHdr::from_rgba(Rgba::rgb(
                        (i * 4) as u8,
                        128,
                        255 - (i * 4) as u8,
                    ))),
                );
                let opacity = DlItem::effect(
                    i * 3 + 2,
                    Rect::size_only(40.0, 40.0),
                    DlEffect::Opacity(0.5 + (i % 2) as f32 * 0.5),
                    vec![tile],
                );
                DlItem::effect(
                    i * 3 + 3,
                    Rect::size_only(40.0, 40.0),
                    DlEffect::Affine {
                        a: 1.0,
                        b: 0.0,
                        c: 0.0,
                        d: 1.0,
                        tx: (i % 8) as f32 * 44.0,
                        ty: (i / 8) as f32 * 44.0,
                    },
                    vec![opacity],
                )
            })
            .collect()
    }

    fn manifest() -> PlistValue {
        PlistValue::Dict(
            (0..32)
                .map(|i| {
                    (
                        format!("state{i}"),
                        PlistValue::Dict(vec![
                            ("chunk".into(), PlistValue::UInt(i)),
                            ("date".into(), PlistValue::Date(760_000_000.0 + i as f64 * 60.0)),
                            ("kind".into(), PlistValue::String("timeline".into())),
                            ("relevance".into(), PlistValue::Real(0.5)),
                        ]),
                    )
                })
                .collect(),
        )
    }

    fn bench_chrono_archive(c: &mut Criterion) {
        let items = widget_items();
        c.bench_function("encode_archived_state_64_tiles", |b| {
            b.iter(|| black_box(encode_archived_state(364.0, 170.0, black_box(&items))));
        });

        let manifest = manifest();
        let encoded = encode_bplist(&manifest).expect("encode manifest");
        c.bench_function("bplist_encode_manifest_32_states", |b| {
            b.iter(|| encode_bplist(black_box(&manifest)).expect("encode manifest"));
        });
        c.bench_function("bplist_decode_manifest_32_states", |b| {
            b.iter(|| decode_bplist(black_box(&encoded)).expect("decode manifest"));
        });

        c.bench_function("variable_blur_mask_png_64x256", |b| {
            b.iter(|| black_box(generate_vertical_alpha_mask_png(64, 256, 0.0, 1.0)));
        });
    }

    criterion_group!(benches, bench_chrono_archive);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
