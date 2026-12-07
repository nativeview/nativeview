//! [INV:scene-facts-registered]: every registered scene fact, including one `nv new scene-fact`
//! just added, reads back through the validating Rust reader in its registered shape on every
//! frame: a per-node fact covers every node slot (`count == node_capacity`), a scalar one is one
//! element. A fact whose source yields a short or empty column (the reader, like every host
//! reader, rejects it) fails here.

use nativeview_abi::{SceneFact, SceneFactShape};
use nativeview_engine::Viewport;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{Layout, Overlay, OverlayFlags, OverlayLayer};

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

/// A store mirrored into a runtime through `NV02` frames.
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
        self.rt.submit_nv02(&self.buf).expect("submit");
    }
}

#[test]
fn every_registered_fact_is_readable_on_every_frame() {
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
    assert_eq!(
        assert_every_fact_readable(&s.rt),
        0,
        "the first, never-published view"
    );

    // A plain tree, then a modal opened over it, then a store that grew.
    s.add(8, |tx, node| {
        tx.edit::<Layout>(node)
            .width(Length::points(40.0))
            .height(Length::points(20.0));
    });
    let plain = assert_every_fact_readable(&s.rt);
    assert!(plain >= 9, "{plain}");
    s.add(1, |tx, node| {
        tx.edit::<Overlay>(node)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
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
    assert!(
        assert_every_fact_readable(&s.rt) > with_modal,
        "per-node facts grow with the store"
    );
}

#[test]
fn back_handler_fact_tracks_keydown_default_actions_and_live_listeners() {
    use nativeview_abi::{EventSet, InteractionEvent, ValidatedEvent};
    use nativeview_engine::ext::input::{DefaultAction, Disposition, KEY_DOWN};
    use nativeview_tables::tables::Interaction;
    use nv_runtime::RuntimeInputCtx;

    struct DummyBackAction;
    impl<'a> DefaultAction<RuntimeInputCtx<'a>> for DummyBackAction {
        fn run(&mut self, _event: &ValidatedEvent<'_>, _ctx: &mut RuntimeInputCtx<'a>) -> Disposition {
            Disposition::ConsumedPreventDefault
        }
    }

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
    s.add(1, |_, _| {});
    let child = s.root_kids[0];

    let read_back_handler = |rt: &SurfaceRuntime| -> u32 {
        let g = rt.acquire_scene().expect("acquire");
        let f = g.facts().expect("facts");
        let bytes = f.bytes(SceneFact::BackHandler);
        u32::from_le_bytes(bytes.try_into().expect("4 bytes"))
    };

    assert_eq!(read_back_handler(&s.rt), 0, "default scene has no back handler");

    // 1. Installing a KeyDown DefaultAction (e.g. TvRuntimeInput::with_on_back) publishes 1.
    let hook = s
        .rt
        .add_default_action(KEY_DOWN, Box::new(DummyBackAction))
        .expect("add_default_action");
    let _ = s.rt.tick(0.0).expect("tick");
    assert_eq!(read_back_handler(&s.rt), 1, "KeyDown default action sets back_handler = 1");

    assert!(s.rt.remove_default_action(hook).expect("remove"));
    let _ = s.rt.tick(0.0).expect("tick");
    assert_eq!(read_back_handler(&s.rt), 0, "removing default action clears back_handler = 0");

    // 2. Adding a live KeyDown listener on a node sets back_handler = 1; detaching clears it.
    {
        let mut tx = s.store.tx();
        tx.edit::<Interaction>(child)
            .listeners(EventSet::one(InteractionEvent::KeyDown));
        tx.commit_into(&mut s.changes);
    }
    s.buf.clear();
    s.enc.encode(&s.store, &s.changes, &mut s.buf);
    s.rt.submit_nv02(&s.buf).expect("submit");
    assert_eq!(read_back_handler(&s.rt), 1, "live KeyDown listener sets back_handler = 1");

    {
        let mut tx = s.store.tx();
        tx.detach::<Interaction>(child);
        tx.commit_into(&mut s.changes);
    }
    s.buf.clear();
    s.enc.encode(&s.store, &s.changes, &mut s.buf);
    s.rt.submit_nv02(&s.buf).expect("submit");
    assert_eq!(read_back_handler(&s.rt), 0, "detaching KeyDown listener clears back_handler = 0");

    // 3. Interleaving: adding a KeyDown listener while a DefaultAction is active must still
    //    keep back_handler = 1 after the DefaultAction is removed on a frame with no store delta.
    let hook2 = s
        .rt
        .add_default_action(KEY_DOWN, Box::new(DummyBackAction))
        .expect("add_default_action");
    let _ = s.rt.tick(0.0).expect("tick");
    assert_eq!(read_back_handler(&s.rt), 1);

    {
        let mut tx = s.store.tx();
        tx.edit::<Interaction>(child)
            .listeners(EventSet::one(InteractionEvent::KeyDown));
        tx.commit_into(&mut s.changes);
    }
    s.buf.clear();
    s.enc.encode(&s.store, &s.changes, &mut s.buf);
    s.rt.submit_nv02(&s.buf).expect("submit");
    assert_eq!(read_back_handler(&s.rt), 1);

    assert!(s.rt.remove_default_action(hook2).expect("remove"));
    let _ = s.rt.tick(0.0).expect("tick");
    assert_eq!(
        read_back_handler(&s.rt),
        1,
        "removing DefaultAction while a KeyDown listener was attached mid-flight must keep back_handler = 1"
    );
}
