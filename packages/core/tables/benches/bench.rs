//! Criterion micro-benchmarks for `nativeview-tables` hot paths: zero-copy `RowPatchView` snapshot
//! application, direct `NodeStore` patch commits, 2D affine transforms, gradient sampling, and
//! per-frame corner-shape interpolation + outline emission, and per-frame filter list
//! interpolation + lowering.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::ColorRgba;
    use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, RowPatch, RowPatchView};
    use nativeview_tables::{
        affine_concat, affine_map_point, apply_patch_view_to_layout,
        apply_patch_view_to_layout_ext, apply_patch_view_to_visual, sample_gradient_stops,
        transform_from_patch_view, GradientStop, LayoutExt, LayoutSnapshot, StylePatchExt,
        Transform2D, VisualSnapshot,
    };

    fn bench_row_patch_apply(c: &mut Criterion) {
        nativeview_tables::tables::register_core_tables();
        let patch_a = RowPatch::new()
            .bg(ColorRgba::rgb(15, 23, 42))
            .opacity(0.85)
            .radius(8.0)
            .flex_row()
            .width_px(240.0)
            .padding(16.0)
            .rotate(12.0);
        let patch_b = RowPatch::new()
            .bg(ColorRgba::rgb(37, 99, 235))
            .opacity(0.95)
            .radius(12.0)
            .flex_col()
            .width_px(320.0)
            .padding(12.0)
            .rotate(0.0);
        let mut words_a = Vec::new();
        assert!(patch_a.write_words(&mut words_a));
        let view_a = RowPatchView::from_words(&words_a).expect("valid patch view");
        let mut words_b = Vec::new();
        assert!(patch_b.write_words(&mut words_b));
        let view_b = RowPatchView::from_words(&words_b).expect("valid patch view");

        c.bench_function("tables_row_patch_view_snapshots", |b| {
            b.iter(|| {
                let mut vis = VisualSnapshot::default();
                let mut lay = LayoutSnapshot::default();
                let mut ext = LayoutExt::default();
                apply_patch_view_to_visual(black_box(view_a), &mut vis);
                apply_patch_view_to_layout(black_box(view_a), &mut lay);
                apply_patch_view_to_layout_ext(black_box(view_a), &mut ext);
                let tf = transform_from_patch_view(black_box(view_a));
                black_box((vis.background.to_u32(), lay.gap, ext.aspect_ratio, tf.is_some()))
            });
        });

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.apply_row_patch(n, view_a);
            tx.commit_into(&mut changes);
            n
        };
        let mut toggle = false;
        c.bench_function("tables_row_patch_apply_tx", |b| {
            b.iter(|| {
                toggle = !toggle;
                let p = if toggle { view_b } else { view_a };
                let mut tx = store.tx();
                tx.apply_row_patch(node, black_box(p));
                tx.commit_into(&mut changes);
                black_box(changes.touched.len())
            });
        });
    }

    fn bench_transform_and_paint(c: &mut Criterion) {
        let stops = [
            GradientStop {
                offset: 0.0,
                color: ColorRgba::rgb(37, 99, 235),
            },
            GradientStop {
                offset: 0.5,
                color: ColorRgba::rgb(139, 92, 246),
            },
            GradientStop {
                offset: 1.0,
                color: ColorRgba::rgb(16, 185, 129),
            },
        ];

        c.bench_function("tables_transform2d_concat_map", |b| {
            let t1 = Transform2D {
                translate_x: 24.0,
                translate_y: 12.0,
                scale_x: 1.25,
                scale_y: 1.25,
                rotate_deg: 15.0,
                ..Transform2D::IDENTITY
            };
            let t2 = Transform2D {
                translate_x: -8.0,
                translate_y: 32.0,
                scale_x: 0.9,
                scale_y: 0.9,
                rotate_deg: -5.0,
                ..Transform2D::IDENTITY
            };
            b.iter(|| {
                let m1 = black_box(&t1).to_matrix_2d(100.0, 50.0);
                let m2 = black_box(&t2).to_matrix_2d(100.0, 50.0);
                let m = affine_concat(black_box(&m1), black_box(&m2));
                black_box(affine_map_point(&m, 50.0, 25.0))
            });
        });

        c.bench_function("tables_sample_gradient_16", |b| {
            b.iter(|| {
                let mut acc = 0u32;
                for i in 0..16 {
                    let t = i as f32 / 15.0;
                    acc = acc.wrapping_add(sample_gradient_stops(black_box(&stops), t).to_u32());
                }
                black_box(acc)
            });
        });
    }

    /// One animation frame of a corner-shape transition: interpolate a four-kind `Inset` toward
    /// a squircle rect and emit its outline (what every backend does per frame).
    fn bench_corner_morph(c: &mut Criterion) {
        use nativeview_tables::shape::{emit_box_shape, BoxShape, CornerSpec, DimCoord, PathVerb};
        let from = BoxShape::Inset {
            top: DimCoord::px(2.0),
            right: DimCoord::ZERO,
            bottom: DimCoord::px(2.0),
            left: DimCoord::ZERO,
            corners: [CornerSpec::round(12.0), CornerSpec::scoop(12.0), CornerSpec::notch(8.0), CornerSpec::bevel(10.0)],
        };
        let to = BoxShape::Rect { corners: [CornerSpec::squircle(28.0); 4] };
        c.bench_function("tables_corner_morph_lerp_emit", |b| {
            let mut i = 0u32;
            b.iter(|| {
                i = (i + 1) % 61;
                let shape = black_box(&from).lerp(black_box(&to), i as f32 / 60.0).expect("rect-like");
                let mut acc = 0.0f32;
                emit_box_shape(&shape, 0.0, 0.0, 240.0, 96.0, 0.0, |v| {
                    if let PathVerb::CubicTo { x, y, .. } = v {
                        acc += x + y;
                    }
                });
                black_box(acc)
            });
        });
    }

    /// One animation frame of a filter transition: interpolate two 4-function lists, lower the
    /// result, and encode the published `nv.res.filter_list` payload.
    fn bench_filter_frame(c: &mut Criterion) {
        use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
        let from = FilterList::from([Filter::Blur(0.0), Filter::Contrast(1.0), Filter::HueRotate(0.0), Filter::Saturate(1.0)]);
        let to = FilterList::from([Filter::Blur(12.0), Filter::Contrast(1.6), Filter::HueRotate(180.0), Filter::Saturate(2.4)]);
        let mut words = Vec::with_capacity(FilterListRes::MAX_WORDS);
        c.bench_function("tables_filter_interpolate_lower_encode", |b| {
            let mut i = 0u32;
            b.iter(|| {
                i = (i + 1) % 61;
                let list = black_box(&from).interpolate(black_box(&to), i as f32 / 60.0).expect("same kinds");
                words.clear();
                FilterListRes::encode(&list, &mut words);
                black_box(words.len())
            });
        });
        let eight: FilterList = [
            Filter::Blur(3.0), Filter::Brightness(1.2), Filter::Contrast(0.9), Filter::Grayscale(0.3),
            Filter::HueRotate(40.0), Filter::Invert(0.1), Filter::Saturate(1.5), Filter::Sepia(0.2),
        ]
        .into();
        c.bench_function("tables_filter_lower_8", |b| b.iter(|| black_box(black_box(&eight).lower())));
    }

    fn build_semantic_bench_tree(node_count: usize) -> (NodeStore, String) {
        use nativeview_tables::tables::{
            Accessibility, AriaRelations, AriaRole, DebugId, Display, Layout, TextContent,
            register_core_tables,
        };
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let target_label = format!("Action Label {}", (node_count / 10 - 1) * 10);
        {
            let mut tx = store.tx();
            let mut children = Vec::with_capacity(node_count);
            for i in 0..node_count {
                let n = tx.create();
                if i % 10 == 0 {
                    tx.edit::<DebugId>(n).id(&format!("lbl-{i}"));
                    tx.edit::<Layout>(n).display(Display::None);
                    tx.edit::<TextContent>(n).text(&format!("Action Label {i}"));
                } else if i % 10 == 1 {
                    tx.edit::<Accessibility>(n)
                        .role(Some(AriaRole::Button))
                        .relations(Some(&AriaRelations {
                            labelled_by: format!("lbl-{}", i - 1),
                            ..Default::default()
                        }));
                } else {
                    tx.edit::<TextContent>(n).text("Body copy");
                }
                children.push(n);
            }
            tx.set_children(NodeId::ROOT, &children);
            tx.commit_into(&mut changes);
        }
        (store, target_label)
    }

    fn bench_semantics_queries(c: &mut Criterion) {
        use core::ops::ControlFlow;
        use nativeview_tables::semantics::SemanticScratch;
        use nativeview_tables::semantics_query::{RoleQuery, SemanticTree, TextMatch};
        use nativeview_tables::tables::AriaRole;

        let (store_1k, label_1k) = build_semantic_bench_tree(1_000);
        let mut scratch_1k = SemanticScratch::with_capacity(1_000);
        let query_1k = RoleQuery::new(AriaRole::Button).name(TextMatch::Exact(&label_1k));
        c.bench_function("semantics_visit_by_role_1k_labelledby", |b| {
            b.iter(|| {
                let mut found = None;
                SemanticTree::new(black_box(&store_1k)).visit_by_role(
                    black_box(query_1k),
                    &mut scratch_1k,
                    |id| {
                        found = Some(id);
                        ControlFlow::Break(())
                    },
                );
                black_box(found)
            });
        });

        c.bench_function("semantics_find_by_role_1k_labelledby", |b| {
            b.iter(|| {
                black_box(
                    SemanticTree::new(black_box(&store_1k))
                        .find_by_role(AriaRole::Button, black_box(label_1k.as_str())),
                )
            });
        });

        let (store_10k, label_10k) = build_semantic_bench_tree(10_000);
        let mut scratch_10k = SemanticScratch::with_capacity(10_000);
        let query_10k = RoleQuery::new(AriaRole::Button).name(TextMatch::Exact(&label_10k));
        c.bench_function("semantics_visit_by_role_10k_labelledby", |b| {
            b.iter(|| {
                let mut found = None;
                SemanticTree::new(black_box(&store_10k)).visit_by_role(
                    black_box(query_10k),
                    &mut scratch_10k,
                    |id| {
                        found = Some(id);
                        ControlFlow::Break(())
                    },
                );
                black_box(found)
            });
        });

        // 200 text paragraphs, each with 20 nested inline spans and no semantic inline child:
        // role matching must not walk every paragraph's inline subtree.
        let store_para = build_nested_paragraph_tree(200, 20);
        let mut scratch_para = SemanticScratch::with_capacity(5_000);
        c.bench_function("semantics_visit_by_role_200_nested_paragraphs", |b| {
            b.iter(|| {
                let mut count = 0usize;
                SemanticTree::new(black_box(&store_para)).visit_by_role(
                    RoleQuery::new(AriaRole::Text),
                    &mut scratch_para,
                    |_| {
                        count += 1;
                        ControlFlow::Continue(())
                    },
                );
                black_box(count)
            });
        });
    }

    fn build_nested_paragraph_tree(paragraphs: usize, depth: usize) -> NodeStore {
        use nativeview_tables::tables::{Display, Layout, TextContent, register_core_tables};
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let mut roots = Vec::with_capacity(paragraphs);
            for _ in 0..paragraphs {
                let para = tx.create();
                tx.edit::<TextContent>(para).text("Paragraph ");
                let mut parent = para;
                for _ in 0..depth {
                    let span = tx.create();
                    tx.edit::<Layout>(span).display(Display::Inline);
                    tx.edit::<TextContent>(span).text("styled ");
                    tx.set_children(parent, &[span]);
                    parent = span;
                }
                roots.push(para);
            }
            tx.set_children(NodeId::ROOT, &roots);
            tx.commit_into(&mut changes);
        }
        store
    }

    criterion_group!(
        benches,
        bench_row_patch_apply,
        bench_transform_and_paint,
        bench_corner_morph,
        bench_filter_frame,
        bench_semantics_queries
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
