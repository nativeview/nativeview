//! Track 3 & Track 4 benchmarks:
//! - 10k-node keyed `For` list reconciliation (single item update, single insert/remove, single
//!   swap reorder) on `ReactiveSurface` (exposing Win 4 / Leap 4).
//! - 10k-node localized layout mutations inside a definite-size `ContainerType::Size` container
//!   (both style/text mutation and child insert/remove, plus uncontained baseline — exposing Win 4
//!   / Leap 3).

use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;

use criterion::Criterion;
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_engine::Viewport;
use nativeview_layout::TaffyStoreLayout;
use nativeview_reactive::{LocalSignal, ReadSignal};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    core_realization_order, ContainerType, FlexDirection, Layout, TextContent,
};
use nativeview_test_support::measure_allocs;
use nativeview_view::prelude::*;

const VIEWPORT: Viewport = Viewport {
    width: 1280.0,
    height: 800.0,
    scale_factor: 1.0,
};

#[derive(Clone, PartialEq, Eq)]
struct RowItem {
    id: u32,
    tick: u32,
}

struct KeyedList10k {
    surface: ReactiveSurface,
    items: LocalSignal<Vec<RowItem>>,
    frame: u64,
    next_id: u32,
    inserted: bool,
}

impl KeyedList10k {
    fn new(count: usize) -> Self {
        let items_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<RowItem>>>));
        let ih = Rc::clone(&items_h);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let initial: Vec<RowItem> = (0..count as u32)
                .map(|id| RowItem { id, tick: 0 })
                .collect();
            let sig = LocalSignal::new(initial);
            *ih.borrow_mut() = Some(sig);
            Node::new().child(For::new(
                sig,
                |it: &RowItem| it.id,
                |row: ReadSignal<RowItem>| {
                    Node::new().opacity(move || row.with(|it| 0.5 + (it.tick % 50) as f32 * 0.01))
                },
            ))
        });
        surface.reconcile(FrameId(1));
        let items = items_h.borrow().expect("items signal initialized");
        Self {
            surface,
            items,
            frame: 1,
            next_id: count as u32 + 1,
            inserted: false,
        }
    }

    #[inline]
    fn reconcile_next(&mut self) -> usize {
        self.frame += 1;
        let changes = self.surface.reconcile(FrameId(self.frame));
        changes.touched.len() + changes.children.len() + changes.created.len() + changes.removed.len()
    }

    /// Updates a single item's payload in-place (keys and order unchanged).
    fn single_item_update(&mut self) -> usize {
        let idx = (self.frame as usize * 37) % 10_000;
        self.surface.run_in_runtime(|| {
            self.items.with_mut(|vec| {
                vec[idx].tick = vec[idx].tick.wrapping_add(1);
            });
        });
        let changed = self.reconcile_next();
        assert!(changed > 0, "single_item_update must mutate store");
        changed
    }

    /// Alternates inserting 1 new keyed item at midpoint and removing it (10,000 <-> 10,001).
    fn single_insert_or_remove(&mut self) -> usize {
        let mid = 5_000;
        let do_insert = !self.inserted;
        self.inserted = do_insert;
        let next_id = self.next_id;
        if do_insert {
            self.next_id = self.next_id.wrapping_add(1);
        }
        self.surface.run_in_runtime(|| {
            self.items.with_mut(|vec| {
                if do_insert {
                    vec.insert(mid, RowItem { id: next_id, tick: 1 });
                } else {
                    vec.remove(mid);
                }
            });
        });
        let changed = self.reconcile_next();
        assert!(changed > 0, "single_insert_or_remove must mutate store");
        changed
    }

    /// Swaps two keyed items in the 10k list without creating or destroying nodes.
    fn single_swap_reorder(&mut self) -> usize {
        let a = (self.frame as usize * 17) % 10_000;
        let b = (a + 4_999) % 10_000;
        self.surface.run_in_runtime(|| {
            self.items.with_mut(|vec| {
                vec.swap(a, b);
            });
        });
        let changed = self.reconcile_next();
        assert!(changed > 0, "single_swap_reorder must mutate store");
        changed
    }
}

struct ContainedTree10k {
    store: NodeStore,
    changes: ChangeSet,
    layout: TaffyStoreLayout,
    target_card: NodeId,
    target_leaf: NodeId,
    target_text: NodeId,
    card_children: Vec<NodeId>,
    ephemeral_child: Option<NodeId>,
    frame: usize,
}

impl ContainedTree10k {
    /// Builds 1,000 cards * 10 nodes = 10,001 nodes (each card is 300x64 definite size).
    fn new(contained: bool) -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let mut cards = Vec::with_capacity(1_000);
        let mut target_card = NodeId::NULL;
        let mut target_leaf = NodeId::NULL;
        let mut target_text = NodeId::NULL;
        let mut card_children = Vec::with_capacity(10);

        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column);
            for c in 0..1_000usize {
                let card = tx.create();
                let l = tx
                    .edit::<Layout>(card)
                    .width(Length::points(300.0))
                    .height(Length::points(64.0))
                    .flex_shrink(0.0);
                if contained {
                    l.container_type(ContainerType::Size);
                }
                let mut kids = Vec::with_capacity(9);
                for k in 0..8 {
                    let leaf = tx.create();
                    tx.edit::<Layout>(leaf)
                        .width(Length::points(30.0))
                        .height(Length::points(16.0));
                    if c == 500 && k == 0 {
                        target_card = card;
                        target_leaf = leaf;
                    }
                    kids.push(leaf);
                }
                let txt = tx.create();
                tx.edit::<TextContent>(txt).text("Card title");
                if c == 500 {
                    target_text = txt;
                }
                kids.push(txt);
                tx.set_children(card, &kids);
                if c == 500 {
                    card_children = kids;
                }
                cards.push(card);
            }
            tx.set_children(NodeId::ROOT, &cards);
            tx.commit_into(&mut changes);
        }

        let mut layout = TaffyStoreLayout::new();
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VIEWPORT));

        Self {
            store,
            changes,
            layout,
            target_card,
            target_leaf,
            target_text,
            card_children,
            ephemeral_child: None,
            frame: 0,
        }
    }

    fn edit_style_and_text(&mut self) -> usize {
        self.frame += 1;
        let h = 16.0 + (self.frame % 16) as f32;
        const LABELS: [&str; 4] = [
            "Card title A",
            "Card title BB",
            "Card title CCC",
            "Card title DDDD",
        ];
        let label = LABELS[self.frame & 3];
        {
            let mut tx = self.store.tx();
            tx.edit::<Layout>(self.target_leaf).height(Length::points(h));
            tx.edit::<TextContent>(self.target_text).text(label);
            tx.commit_into(&mut self.changes);
        }
        self.layout.sync_changes(&self.store, &self.changes);
        assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VIEWPORT));
        self.layout.changed_rects().map_or(0, <[NodeId]>::len)
    }

    fn insert_or_remove_child(&mut self) -> usize {
        self.frame += 1;
        {
            let mut tx = self.store.tx();
            if let Some(extra) = self.ephemeral_child.take() {
                tx.set_children(self.target_card, &self.card_children);
                tx.remove(extra);
            } else {
                let extra = tx.create();
                tx.edit::<Layout>(extra)
                    .width(Length::points(24.0))
                    .height(Length::points(12.0));
                let mut kids = Vec::with_capacity(self.card_children.len() + 1);
                kids.extend_from_slice(&self.card_children);
                kids.push(extra);
                tx.set_children(self.target_card, &kids);
                self.ephemeral_child = Some(extra);
            }
            tx.commit_into(&mut self.changes);
        }
        self.layout.sync_changes(&self.store, &self.changes);
        assert!(self.layout.compute_layout(&self.store, NodeId::ROOT, VIEWPORT));
        self.layout.changed_rects().map_or(0, <[NodeId]>::len)
    }
}

pub fn bench_list_and_layout(c: &mut Criterion) {
    // Track 3: 10k-node keyed For reconciliation.
    let mut for_update = KeyedList10k::new(10_000);
    let mut for_insert = KeyedList10k::new(10_000);
    let mut for_swap = KeyedList10k::new(10_000);
    for _ in 0..4 {
        black_box(for_update.single_item_update());
        black_box(for_insert.single_insert_or_remove());
        black_box(for_swap.single_swap_reorder());
    }
    let (_, upd_allocs) = measure_allocs(|| {
        for _ in 0..16 {
            black_box(for_update.single_item_update());
        }
    });
    let (_, ins_allocs) = measure_allocs(|| {
        for _ in 0..16 {
            black_box(for_insert.single_insert_or_remove());
        }
    });
    let (_, swp_allocs) = measure_allocs(|| {
        for _ in 0..16 {
            black_box(for_swap.single_swap_reorder());
        }
    });
    eprintln!(
        "scale_for_10k/single_item_update: {:.2} allocs/frame ({:.1} B/frame)",
        upd_allocs.allocs as f64 / 16.0,
        upd_allocs.bytes as f64 / 16.0,
    );
    eprintln!(
        "scale_for_10k/single_insert_or_remove: {:.2} allocs/frame ({:.1} B/frame)",
        ins_allocs.allocs as f64 / 16.0,
        ins_allocs.bytes as f64 / 16.0,
    );
    eprintln!(
        "scale_for_10k/single_swap_reorder: {:.2} allocs/frame ({:.1} B/frame)",
        swp_allocs.allocs as f64 / 16.0,
        swp_allocs.bytes as f64 / 16.0,
    );

    let mut g_for = c.benchmark_group("scale_for_10k");
    g_for.sample_size(20);
    g_for.bench_function("single_item_update", |b| {
        b.iter(|| black_box(for_update.single_item_update()))
    });
    g_for.bench_function("single_insert_or_remove", |b| {
        b.iter(|| black_box(for_insert.single_insert_or_remove()))
    });
    g_for.bench_function("single_swap_reorder", |b| {
        b.iter(|| black_box(for_swap.single_swap_reorder()))
    });
    g_for.finish();

    // Track 4: 10k-node localized layout mutation inside definite-size container.
    let mut contained_edit = ContainedTree10k::new(true);
    let mut contained_struct = ContainedTree10k::new(true);
    let mut uncontained_edit = ContainedTree10k::new(false);
    for _ in 0..4 {
        black_box(contained_edit.edit_style_and_text());
        black_box(contained_struct.insert_or_remove_child());
        black_box(uncontained_edit.edit_style_and_text());
    }
    assert!(
        contained_edit.layout.boundary_pass_count() >= 4,
        "contained 10k edit must hit relayout containment boundary"
    );
    assert_eq!(uncontained_edit.layout.boundary_pass_count(), 0);

    let (_, c_allocs) = measure_allocs(|| {
        for _ in 0..32 {
            black_box(contained_edit.edit_style_and_text());
        }
    });
    let (_, s_allocs) = measure_allocs(|| {
        for _ in 0..32 {
            black_box(contained_struct.insert_or_remove_child());
        }
    });
    eprintln!(
        "scale_layout_10k/contained_style_text_edit: {:.2} allocs/frame ({:.1} B/frame)",
        c_allocs.allocs as f64 / 32.0,
        c_allocs.bytes as f64 / 32.0,
    );
    eprintln!(
        "scale_layout_10k/contained_child_insert_remove: {:.2} allocs/frame ({:.1} B/frame)",
        s_allocs.allocs as f64 / 32.0,
        s_allocs.bytes as f64 / 32.0,
    );

    let mut g_lay = c.benchmark_group("scale_layout_10k");
    g_lay.bench_function("contained_style_text_edit", |b| {
        b.iter(|| black_box(contained_edit.edit_style_and_text()))
    });
    g_lay.bench_function("contained_child_insert_remove", |b| {
        b.iter(|| black_box(contained_struct.insert_or_remove_child()))
    });
    g_lay.bench_function("uncontained_style_text_edit", |b| {
        b.iter(|| black_box(uncontained_edit.edit_style_and_text()))
    });
    g_lay.finish();
}
