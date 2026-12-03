//! [INV:scene-facts-registered]: every registered scene fact, including one `nve new scene-fact`
//! just added, reads back through the validating Rust reader in its registered shape on every
//! frame: a per-node fact covers every node slot (`count == node_capacity`), a scalar one is one
//! element. A fact whose source yields a short or empty column (the reader, like every host
//! reader, rejects it) fails here.

use nve_abi::{SceneFact, SceneFactShape};
use nve_engine::Viewport;
use nve_runtime::{RuntimeBuilder, SurfaceRuntime};
use nve_store::wire::WireEncoder;
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nve_tables::tables::{Image, ImageFit, Layout, Overlay, OverlayFlags, OverlayLayer, TextInput, Visual};

/// Asserts every registered fact reads back in its registered shape; returns the node capacity.
fn assert_every_fact_readable(rt: &SurfaceRuntime) -> u32 {
    let guard = rt.acquire_scene().expect("acquire");
    let capacity = guard.view().node_capacity;
    for fact in SceneFact::ALL {
        let expected = match fact.shape() {
            SceneFactShape::PerNode => capacity * fact.elem().stride(),
            SceneFactShape::Scalar => fact.elem().stride(),
        };
        let facts = guard.facts().expect("the fact table resolves");
        assert_eq!(facts.bytes(fact).len() as u32, expected, "{fact:?}");
    }
    capacity
}

/// A store mirrored into a runtime through `NVE2` frames.
struct Session {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
    root_kids: Vec<NodeId>,
}

impl Session {
    /// Creates `count` nodes under the root through `edit` and submits the frame.
    fn add(&mut self, count: usize, edit: impl Fn(&mut Transaction<'_>, NodeId)) {
        let mut tx = self.store.tx();
        for _ in 0..count {
            let node = tx.create();
            edit(&mut tx, node);
            self.root_kids.push(node);
        }
        tx.set_children(NodeId::ROOT, &self.root_kids);
        tx.commit_into(&mut self.changes);
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.rt.submit_nve2(&self.buf).expect("submit");
    }
}

#[test]
fn every_registered_fact_is_readable_on_every_frame() {
    let mut s = Session {
        rt: RuntimeBuilder::new().viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 }).build(),
        store: NodeStore::new(),
        changes: ChangeSet::default(),
        enc: WireEncoder::default(),
        buf: Vec::new(),
        root_kids: Vec::new(),
    };
    assert_eq!(assert_every_fact_readable(&s.rt), 0, "the first, never-published view");

    // A plain tree, then a modal opened over it, then a store that grew.
    s.add(8, |tx, node| {
        tx.edit::<Layout>(node).width(Length::points(40.0)).height(Length::points(20.0));
    });
    let plain = assert_every_fact_readable(&s.rt);
    assert!(plain >= 9, "{plain}");
    s.add(1, |tx, node| {
        tx.edit::<Overlay>(node).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
    });
    let with_modal = assert_every_fact_readable(&s.rt);
    {
        let guard = s.rt.acquire_scene().expect("acquire");
        let modal = *s.root_kids.last().expect("modal");
        let facts = guard.facts().expect("valid fact table");
        assert_eq!(facts.node(SceneFact::TopmostModal), Some(modal));
        assert_eq!(facts.node(SceneFact::CloseTarget), Some(modal));
    }
    s.add(64, |_, _| {});
    assert!(assert_every_fact_readable(&s.rt) > with_modal, "per-node facts grow with the store");
}

fn read_value_gen(rt: &SurfaceRuntime, id: NodeId) -> u32 {
    let guard = rt.acquire_scene().expect("acquire");
    let facts = guard.facts().expect("facts");
    let bytes = facts.bytes(SceneFact::ValueGeneration);
    let base = id.index() * 4;
    u32::from_le_bytes([bytes[base], bytes[base + 1], bytes[base + 2], bytes[base + 3]])
}

fn read_image_dest_rect(rt: &SurfaceRuntime, id: NodeId) -> [f32; 4] {
    let guard = rt.acquire_scene().expect("acquire");
    let facts = guard.facts().expect("facts");
    let bytes = facts.bytes(SceneFact::ImageDestRect);
    let base = id.index() * 16;
    core::array::from_fn(|i| {
        let o = base + i * 4;
        f32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
    })
}

#[test]
fn value_generation_bumps_only_on_value_edit_attach_or_epoch_reset() {
    let mut s = Session {
        rt: RuntimeBuilder::new().viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 }).build(),
        store: NodeStore::new(),
        changes: ChangeSet::default(),
        enc: WireEncoder::default(),
        buf: Vec::new(),
        root_kids: Vec::new(),
    };

    let (input, sibling) = {
        let mut tx = s.store.tx();
        let input = tx.create();
        let sibling = tx.create();
        tx.edit::<Layout>(input).width(Length::points(120.0)).height(Length::points(32.0));
        tx.edit::<TextInput>(input).value("hello").placeholder("Enter");
        tx.edit::<Layout>(sibling).width(Length::points(50.0)).height(Length::points(50.0));
        tx.set_children(NodeId::ROOT, &[input, sibling]);
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("frame 1");
        (input, sibling)
    };
    let g1 = read_value_gen(&s.rt, input);
    assert_eq!(g1, 1, "initial TextInput attach starts at generation 1");
    assert_eq!(read_value_gen(&s.rt, sibling), 0, "non-TextInput slot is 0");

    // Frame 2: unrelated Visual edit on sibling + placeholder-only edit on TextInput must NOT bump.
    {
        let mut tx = s.store.tx();
        tx.edit::<Visual>(sibling).opacity(0.5);
        tx.edit::<TextInput>(input).placeholder("New placeholder");
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("frame 2");
    }
    assert_eq!(
        read_value_gen(&s.rt, input),
        g1,
        "unrelated edits and non-value TextInput edits must NOT bump value_generation"
    );

    // Frame 3: viewport resize relayout must NOT bump value_generation.
    s.rt.set_viewport(Viewport { width: 500.0, height: 300.0, scale_factor: 1.0 }).expect("resize");
    assert_eq!(read_value_gen(&s.rt, input), g1, "relayout must NOT bump value_generation");

    // Frame 4: mutating `TextInput::value` bumps value_generation by 1.
    {
        let mut tx = s.store.tx();
        tx.edit::<TextInput>(input).value("world");
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("frame 4");
    }
    assert_eq!(read_value_gen(&s.rt, input), 2, "TextInput::value mutation must bump generation");

    // Frame 5: detaching TextInput resets generation to 0.
    {
        let mut tx = s.store.tx();
        tx.detach::<TextInput>(input);
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("frame 5");
    }
    assert_eq!(read_value_gen(&s.rt, input), 0, "detached TextInput resets generation to 0");

    // Frame 6: re-attaching TextInput bumps generation from 0 to 1.
    {
        let mut tx = s.store.tx();
        tx.edit::<TextInput>(input).value("again");
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("frame 6");
    }
    assert_eq!(read_value_gen(&s.rt, input), 1, "re-attached TextInput bumps to 1");
}

#[test]
fn image_dest_rect_fact_preserves_unclipped_cover_and_oversized_none() {
    let mut s = Session {
        rt: RuntimeBuilder::new().viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 }).build(),
        store: NodeStore::new(),
        changes: ChangeSet::default(),
        enc: WireEncoder::default(),
        buf: Vec::new(),
        root_kids: Vec::new(),
    };
    let (cover, none_big) = {
        let mut tx = s.store.tx();
        let cover = tx.create();
        let none_big = tx.create();
        tx.edit::<Layout>(cover).width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Image>(cover)
            .fit(ImageFit::Cover)
            .intrinsic_width(Some(200))
            .intrinsic_height(Some(100));
        tx.edit::<Layout>(none_big).width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Image>(none_big)
            .fit(ImageFit::None)
            .intrinsic_width(Some(300))
            .intrinsic_height(Some(200));
        tx.set_children(NodeId::ROOT, &[cover, none_big]);
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("submit");
        (cover, none_big)
    };
    assert_eq!(read_image_dest_rect(&s.rt, cover), [-50.0, 0.0, 200.0, 100.0]);
    assert_eq!(read_image_dest_rect(&s.rt, none_big), [-100.0, -50.0, 300.0, 200.0]);
}

#[test]
fn value_generation_handles_placeholder_attach_epoch_reset_recycling_and_merged_pumps() {
    use nve_runtime::{AppFrame, FrameTickHook, RuntimeApp};

    // 1. Placeholder-only initial attach, epoch reset (`reset = true`), and node removal + index
    //    recycling (into both a plain node and a fresh TextInput).
    let mut s = Session {
        rt: RuntimeBuilder::new()
            .viewport(Viewport {
                width: 400.0,
                height: 300.0,
                scale_factor: 1.0,
            })
            .build(),
        store: NodeStore::new(),
        changes: ChangeSet::default(),
        enc: WireEncoder::default(),
        buf: Vec::new(),
        root_kids: Vec::new(),
    };

    // Frame 1: placeholder-only TextInput attach (value stays default "") + plain sibling.
    let (ph_input, plain) = {
        let mut tx = s.store.tx();
        let ph = tx.create();
        let pl = tx.create();
        tx.edit::<Layout>(ph).width(Length::points(100.0)).height(Length::points(30.0));
        tx.edit::<TextInput>(ph).placeholder("Email");
        tx.edit::<Layout>(pl).width(Length::points(40.0)).height(Length::points(40.0));
        tx.set_children(NodeId::ROOT, &[ph, pl]);
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("frame 1");
        (ph, pl)
    };
    let g_init = read_value_gen(&s.rt, ph_input);
    assert_eq!(g_init, 1, "placeholder-only initial TextInput attach must start at generation 1");
    assert_eq!(read_value_gen(&s.rt, plain), 0);

    // Frame 2: subsequent placeholder-only edit on already-attached TextInput must NOT bump.
    {
        let mut tx = s.store.tx();
        tx.edit::<TextInput>(ph_input).placeholder("Work email");
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("frame 2");
    }
    assert_eq!(read_value_gen(&s.rt, ph_input), g_init);

    // Frame 3: full keyframe re-submit triggers epoch reset (`reset = true`): live TextInput bumps
    // while non-TextInput stays 0.
    {
        let mut fresh_enc = WireEncoder::default();
        let mut kf = Vec::new();
        fresh_enc.encode_full(&s.store, &mut kf);
        s.rt.submit_nve2(&kf).expect("keyframe epoch reset");
        s.enc = fresh_enc;
    }
    let g_after_reset = read_value_gen(&s.rt, ph_input);
    assert_eq!(
        g_after_reset,
        g_init + 1,
        "epoch reset (reset=true) must bump live TextInput generation"
    );
    assert_eq!(read_value_gen(&s.rt, plain), 0, "epoch reset keeps plain node at 0");

    // Frame 4: remove `ph_input` -> slot clears to 0.
    let recycled_slot = ph_input.index();
    {
        let mut tx = s.store.tx();
        tx.set_children(NodeId::ROOT, &[plain]);
        tx.remove(ph_input);
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("remove ph_input");
    }
    assert_eq!(read_value_gen(&s.rt, ph_input), 0, "removed TextInput slot resets to 0");

    // Frame 5: recycle `recycled_slot` into a PLAIN node -> stays 0.
    let recycled_plain = {
        let mut tx = s.store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(20.0)).height(Length::points(20.0));
        tx.set_children(NodeId::ROOT, &[plain, n]);
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("recycle into plain");
        n
    };
    assert_eq!(recycled_plain.index(), recycled_slot, "free-list recycled index");
    assert_eq!(read_value_gen(&s.rt, recycled_plain), 0, "recycled plain node stays 0");

    // Frame 6+7: remove plain node, then recycle the same index into a new TextInput -> bumps to 1.
    {
        let mut tx = s.store.tx();
        tx.set_children(NodeId::ROOT, &[plain]);
        tx.remove(recycled_plain);
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("remove recycled plain");
    }
    let recycled_ti = {
        let mut tx = s.store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(80.0)).height(Length::points(28.0));
        tx.edit::<TextInput>(n).placeholder("Recycled");
        tx.set_children(NodeId::ROOT, &[plain, n]);
        tx.commit_into(&mut s.changes);
        s.buf.clear();
        s.enc.encode(&s.store, &s.changes, &mut s.buf);
        s.rt.submit_nve2(&s.buf).expect("recycle into TextInput");
        n
    };
    assert_eq!(recycled_ti.index(), recycled_slot);
    assert_eq!(
        read_value_gen(&s.rt, recycled_ti),
        1,
        "slot recycled into fresh TextInput must bump to 1"
    );

    // 2. Multi-pump `ChangeSet::merge_from` (DirectApp commit + FrameTickHook commit in one tick):
    //    app creates & sets TextInput value on tick 1; on tick 2 app removes it and tick hook
    //    immediately recycles that exact slot into a placeholder-only TextInput before publish.
    struct RecycleInputApp {
        store: NodeStore,
        changes: ChangeSet,
        input: Option<NodeId>,
        step: u8,
        dirty: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }
    impl RuntimeApp for RecycleInputApp {
        fn render_frame(&mut self, _frame_id: nve_abi::FrameId) -> AppFrame<'_> {
            self.step += 1;
            let mut tx = self.store.tx();
            match self.step {
                1 => {
                    let n = tx.create();
                    tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(24.0));
                    tx.edit::<TextInput>(n).value("v1");
                    tx.set_children(NodeId::ROOT, &[n]);
                    self.input = Some(n);
                }
                2 => {
                    let old = self.input.take().expect("created on tick 1");
                    tx.set_children(NodeId::ROOT, &[]);
                    tx.remove(old);
                }
                _ => return AppFrame::Clean,
            }
            tx.commit_into(&mut self.changes);
            AppFrame::Direct {
                changes: &self.changes,
            }
        }
        fn dispatch_events(&mut self, _events: nve_abi::ValidatedEvents<'_>) -> bool {
            false
        }
        fn poll_async_work(&mut self) -> bool {
            self.dirty.swap(false, std::sync::atomic::Ordering::AcqRel)
        }
        fn direct_store(&self) -> Option<&NodeStore> {
            Some(&self.store)
        }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
            Some(&mut self.store)
        }
    }
    struct RecycleIntoInputHook {
        recycled: std::sync::Arc<std::sync::Mutex<Option<NodeId>>>,
    }
    impl FrameTickHook for RecycleIntoInputHook {
        fn tick(&mut self, tx: &mut Transaction<'_>, _dt_s: f32) -> bool {
            if tx.store().children(NodeId::ROOT).is_empty() {
                let n = tx.create();
                tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(24.0));
                tx.edit::<TextInput>(n).placeholder("reborn");
                tx.set_children(NodeId::ROOT, &[n]);
                *self.recycled.lock().expect("lock") = Some(n);
                return true;
            }
            false
        }
    }

    let dirty_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let recycled_out = std::sync::Arc::new(std::sync::Mutex::new(None));
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        })
        .app(Box::new(RecycleInputApp {
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            input: None,
            step: 0,
            dirty: dirty_flag.clone(),
        }))
        .tick_hook(Box::new(RecycleIntoInputHook {
            recycled: recycled_out.clone(),
        }))
        .build();

    assert!(rt.tick(0.016).expect("tick 1"));
    let first_id = NodeId::new(2, 0);
    let g1 = read_value_gen(&rt, first_id);
    assert_eq!(g1, 1);

    // Tick 2 merges app's remove + hook's recycle-into-placeholder-TextInput via ChangeSet::merge_from.
    dirty_flag.store(true, std::sync::atomic::Ordering::Release);
    assert!(rt.tick(0.016).expect("tick 2"));
    let reborn = recycled_out.lock().expect("lock").expect("hook recycled node");
    assert_eq!(reborn.index(), first_id.index(), "hook recycled same slot");
    let g2 = read_value_gen(&rt, reborn);
    assert!(
        g2 > g1,
        "merged remove + recycle into placeholder-only TextInput must bump generation ({g2} > {g1})"
    );
}
