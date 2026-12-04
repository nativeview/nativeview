//! Criterion `writer_steady_state`: `ReactiveSurface` (`nativeview-view`) steady-state mutation
//! throughput on a 32-item keyed list (same-value and changed attributes, all side tables, keyed
//! reorder, subtree remove + re-instantiate), reporting heap allocations per frame via a
//! thread-local counting allocator.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
nativeview_test_support::install_counting_allocator!();

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::cell::RefCell;
    use std::hint::black_box;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
    use nativeview_reactive::{LocalSignal, Signal};
    use nativeview_store::Rgba;
    use nativeview_style::TypedStyle;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::tables::Visual;
    use nativeview_tables::StylePatchExt;
    use nativeview_test_support::count_allocs;
    use nativeview_view::prelude::*;

    const ITEMS: usize = 32;
    const TABLE_BORDER: [Rgba; 2] = [Rgba::rgb(1, 2, 3), Rgba::rgb(4, 5, 6)];

    /// Pre-built typed values shared across lanes.
    struct Values {
        opacity: [f32; 2],
        z_index: [Option<i32>; 2],
        /// Different property sets so switching drops `border-radius` (restores default) and adds
        /// `border-width`, plus `:hover` and `@media` rules.
        typed_style: [TypedStyle; 2],
        inner_style: [TypedStyle; 2],
    }

    fn values() -> Values {
        Values {
            opacity: [0.5, 0.75],
            z_index: [Some(1), Some(2)],
            typed_style: [
                TypedStyle::new()
                    .flex_1()
                    .width_px(120.0)
                    .padding(8.0)
                    .bg(ColorRgba::rgb(0x1e, 0x29, 0x3b))
                    .radius(4.0)
                    .on_hover_with(|p| p.opacity(0.9))
                    .at_with(MediaQuery::compact(), |p| p.padding(6.0)),
                TypedStyle::new()
                    .flex_1()
                    .width_px(160.0)
                    .padding(12.0)
                    .bg(ColorRgba::rgb(0x33, 0x41, 0x55))
                    .border_width(2.0)
                    .on_hover_with(|p| p.opacity(0.9))
                    .at_with(MediaQuery::compact(), |p| p.padding(6.0)),
            ],
            inner_style: [
                TypedStyle::new().width_px(10.0).opacity(0.25),
                TypedStyle::new().width_px(20.0).opacity(0.75).radius(3.0),
            ],
        }
    }

    struct ReactiveList {
        surface: ReactiveSurface,
        opacities: Vec<Signal<f32>>,
        z_indices: Vec<Signal<Option<i32>>>,
        styles: Vec<LocalSignal<TypedStyle>>,
        borders: Vec<Signal<u8>>,
        keys: LocalSignal<Vec<usize>>,
        visible: Vec<Signal<bool>>,
        inner_pick: Vec<Signal<u8>>,
        frame: u64,
    }

    impl ReactiveList {
        fn mount(v: &Values) -> Self {
            let opacities_h = Rc::new(RefCell::new(Vec::<Signal<f32>>::with_capacity(ITEMS)));
            let z_h = Rc::new(RefCell::new(Vec::<Signal<Option<i32>>>::with_capacity(ITEMS)));
            let styles_h = Rc::new(RefCell::new(Vec::<LocalSignal<TypedStyle>>::with_capacity(
                ITEMS,
            )));
            let borders_h = Rc::new(RefCell::new(Vec::<Signal<u8>>::with_capacity(ITEMS)));
            let vis_h = Rc::new(RefCell::new(Vec::<Signal<bool>>::with_capacity(ITEMS)));
            let pick_h = Rc::new(RefCell::new(Vec::<Signal<u8>>::with_capacity(ITEMS)));
            let keys_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<usize>>>));

            let init_style = v.typed_style[0].clone();
            let init_opacity = v.opacity[0];
            let init_z = v.z_index[0];
            let inner_styles = v.inner_style.clone();

            let oh = Rc::clone(&opacities_h);
            let zh = Rc::clone(&z_h);
            let sh = Rc::clone(&styles_h);
            let bh = Rc::clone(&borders_h);
            let vh = Rc::clone(&vis_h);
            let ph = Rc::clone(&pick_h);
            let kh = Rc::clone(&keys_h);

            let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
                let mut opacities = Vec::with_capacity(ITEMS);
                let mut z_indices = Vec::with_capacity(ITEMS);
                let mut styles = Vec::with_capacity(ITEMS);
                let mut borders = Vec::with_capacity(ITEMS);
                let mut visible = Vec::with_capacity(ITEMS);
                let mut picks = Vec::with_capacity(ITEMS);

                for _ in 0..ITEMS {
                    opacities.push(Signal::new(init_opacity));
                    z_indices.push(Signal::new(init_z));
                    styles.push(LocalSignal::new(init_style.clone()));
                    borders.push(Signal::new(0u8));
                    visible.push(Signal::new(true));
                    picks.push(Signal::new(0u8));
                }

                let keys = LocalSignal::new((0..ITEMS).collect::<Vec<_>>());
                *oh.borrow_mut() = opacities.clone();
                *zh.borrow_mut() = z_indices.clone();
                *sh.borrow_mut() = styles.clone();
                *bh.borrow_mut() = borders.clone();
                *vh.borrow_mut() = visible.clone();
                *ph.borrow_mut() = picks.clone();
                *kh.borrow_mut() = Some(keys);

                Node::new().child(ForKeyed::new(keys, move |k| {
                    let vis = visible[k];
                    let op = opacities[k];
                    let zi = z_indices[k];
                    let st = styles[k];
                    let bd = borders[k];
                    let pk = picks[k];
                    let inner_s = inner_styles.clone();
                    Show::new(vis, move || {
                        let pick = usize::from(pk.get() % 2);
                        let inner_style = inner_s[pick].clone();
                        let inner_border = TABLE_BORDER[pick];
                        Node::new()
                            .opacity(op)
                            .z_index(zi)
                            .style(st)
                            .with(table_effect(bd, |tx, node, idx: &u8| {
                                tx.edit::<Visual>(node)
                                    .border_color(TABLE_BORDER[usize::from(*idx % 2)]);
                            }))
                            .child(Text("label"))
                            .child(
                                LeafNode::new()
                                    .style(inner_style)
                                    .with(table_fn(move |tx, node| {
                                        tx.edit::<Visual>(node).border_color(inner_border);
                                    })),
                            )
                    })
                }))
            });

            surface.reconcile(FrameId(1));

            Self {
                surface,
                opacities: opacities_h.borrow().clone(),
                z_indices: z_h.borrow().clone(),
                styles: styles_h.borrow().clone(),
                borders: borders_h.borrow().clone(),
                keys: keys_h.borrow().expect("keys"),
                visible: vis_h.borrow().clone(),
                inner_pick: pick_h.borrow().clone(),
                frame: 1,
            }
        }

        fn reconcile_next(&mut self) {
            self.frame += 1;
            self.surface.reconcile(FrameId(self.frame));
        }

        fn store_changed(&self) -> bool {
            let c = self.surface.last_changes();
            !(c.touched.is_empty()
                && c.children.is_empty()
                && c.created.is_empty()
                && c.removed.is_empty())
        }
    }

    type Lane = fn(&mut ReactiveList, &Values, usize);

    /// Re-sets attributes to the values they already hold (signals elide unchanged writes).
    fn same_value_attributes(list: &mut ReactiveList, v: &Values, _frame: usize) {
        list.surface.run_in_runtime(|| {
            for k in 0..ITEMS {
                list.opacities[k].set(v.opacity[0]);
                if list.styles[k].with_untracked(|cur| cur != &v.typed_style[0]) {
                    list.styles[k].set(v.typed_style[0].clone());
                }
            }
        });
        list.reconcile_next();
    }

    /// Alternates opacity + `TypedStyle` across all 32 items (real per-frame style churn).
    fn changed_attributes(list: &mut ReactiveList, v: &Values, frame: usize) {
        let pick = frame % 2;
        list.surface.run_in_runtime(|| {
            for k in 0..ITEMS {
                list.opacities[k].set(v.opacity[pick]);
                list.styles[k].set(v.typed_style[pick].clone());
            }
        });
        list.reconcile_next();
    }

    /// Alternates `TypedStyle`, standalone `opacity` + `z_index`, and `table_effect` border color
    /// across all 32 items — exercising every reactive attribute path each frame.
    fn all_side_tables_attributes(list: &mut ReactiveList, v: &Values, frame: usize) {
        let pick = frame % 2;
        list.surface.run_in_runtime(|| {
            for k in 0..ITEMS {
                list.styles[k].set(v.typed_style[pick].clone());
                list.opacities[k].set(v.opacity[pick]);
                list.z_indices[k].set(v.z_index[pick]);
                list.borders[k].set(pick as u8);
            }
        });
        list.reconcile_next();
    }

    /// Keyed reorder: moves one item before another via `ForKeyed`.
    fn keyed_reorder(list: &mut ReactiveList, _v: &Values, frame: usize) {
        let moved_key = (frame * 7) % ITEMS;
        let anchor_key = (frame * 13 + 1) % ITEMS;
        list.surface.run_in_runtime(|| {
            list.keys.with_mut(|order| {
                let moved_pos = order
                    .iter()
                    .position(|&k| k == moved_key)
                    .expect("moved key");
                let item = order.remove(moved_pos);
                let anchor_pos = order
                    .iter()
                    .position(|&k| k == anchor_key)
                    .expect("anchor key");
                let insert_pos = if anchor_pos == moved_pos {
                    (anchor_pos + 1) % (order.len() + 1)
                } else {
                    anchor_pos
                };
                order.insert(insert_pos, item);
            });
        });
        list.reconcile_next();
    }

    /// Removes one item subtree via `Show`, then re-instantiates it with alternating inner
    /// `TypedStyle` + `table_fn` border color.
    fn remove_and_reinstantiate(list: &mut ReactiveList, _v: &Values, frame: usize) {
        let k = frame % ITEMS;
        let pick = ((frame / ITEMS) % 2) as u8;
        list.surface.run_in_runtime(|| {
            list.visible[k].set(false);
        });
        list.reconcile_next();
        list.surface.run_in_runtime(|| {
            list.inner_pick[k].set(pick);
            list.visible[k].set(true);
        });
        list.reconcile_next();
    }

    /// `(name, lane, whether every frame changes the store)`.
    const LANES: [(&str, Lane, bool); 5] = [
        ("same_value_attributes_32", same_value_attributes, false),
        ("changed_attributes_32", changed_attributes, true),
        ("all_side_tables_32", all_side_tables_attributes, true),
        ("keyed_reorder", keyed_reorder, true),
        ("remove_and_reinstantiate", remove_and_reinstantiate, true),
    ];

    /// Frames between remounts. `NodeStore` retires a slot after 255 generations, so millions of
    /// remove + re-instantiate iterations would otherwise drift into fresh-slot allocation and
    /// table growth; every lane remounts a warmed surface (untimed) this often.
    const REMOUNT_EVERY: u64 = ITEMS as u64 * 128;

    fn mounted(lane: Lane, v: &Values) -> ReactiveList {
        let mut list = ReactiveList::mount(v);
        for i in 0..ITEMS * 4 {
            lane(&mut list, v, i);
        }
        list
    }

    fn bench_writer_steady_state(c: &mut Criterion) {
        let v = values();
        let mut group = c.benchmark_group("writer_steady_state");
        for (name, lane, changes) in LANES {
            let mut list = mounted(lane, &v);
            const FRAMES: usize = 256;
            let (_, allocs) = count_allocs(|| {
                for i in 0..FRAMES {
                    lane(&mut list, &v, ITEMS * 4 + i);
                    assert_eq!(list.store_changed(), changes, "{name}: frame {i}");
                }
            });
            eprintln!(
                "writer_steady_state/{name}: {:.2} heap allocs/frame",
                allocs as f64 / FRAMES as f64
            );
            let mut frame = ITEMS * 4 + FRAMES;
            let mut since_mount = FRAMES as u64;
            group.bench_function(name, |b| {
                b.iter_custom(|iters| {
                    let mut timed = Duration::ZERO;
                    let mut done = 0u64;
                    while done < iters {
                        if since_mount >= REMOUNT_EVERY {
                            list = mounted(lane, &v);
                            frame = ITEMS * 4;
                            since_mount = 0;
                        }
                        let n = (iters - done).min(REMOUNT_EVERY - since_mount);
                        let start = Instant::now();
                        for _ in 0..n {
                            lane(black_box(&mut list), &v, frame);
                            frame += 1;
                        }
                        timed += start.elapsed();
                        done += n;
                        since_mount += n;
                    }
                    timed
                })
            });
        }
        group.finish();
    }

    criterion_group!(benches, bench_writer_steady_state);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    // The per-frame allocation counts below are only meaningful if the counter is thread-scoped.
    nativeview_test_support::assert_counts_only_this_thread();
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
