//! An open `nv.overlay` card mounted inside a paragraph (under a link run) is a box for runtime
//! consumers too: `FrameTickHook::on_layout` sees it and its content as `NV_BOX_KIND_BOX`, and a
//! `Typography` edit on the paragraph root or on the link run dirties the card's inheriting text.

use std::sync::{Arc, Mutex};

use nativeview_abi::{NvLayoutRect, NV_BOX_KIND_BOX, NV_BOX_KIND_NONE};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, Transaction};
use nativeview_tables::tables::{
    Accessibility, AriaRole, Layout, Overlay, OverlayFlags, OverlayLayer, TextContent, Typography,
};
use nv_runtime::{FrameTickHook, RuntimeBuilder, SurfaceRuntime, TickDemand};

type Kinds = Arc<Mutex<Vec<u8>>>;

struct KindsSpy(Kinds);

impl FrameTickHook for KindsSpy {
    fn demand(&self) -> TickDemand {
        TickDemand::Idle
    }
    fn tick(&mut self, _: &mut Transaction<'_>, _: f32, _: u64) -> TickDemand {
        TickDemand::Idle
    }
    fn on_layout(&mut self, _: &NodeStore, _: &[NvLayoutRect], kinds: &[u8], _: u32) -> TickDemand {
        *self.0.lock().expect("lock") = kinds.to_vec();
        TickDemand::Idle
    }
}

struct Session {
    rt: SurfaceRuntime,
    store: NodeStore,
    enc: WireEncoder,
}

impl Session {
    fn submit(&mut self, edit: impl FnOnce(&mut Transaction<'_>)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        edit(&mut tx);
        tx.commit_into(&mut changes);
        let mut buf = Vec::new();
        self.enc.encode(&self.store, &changes, &mut buf);
        self.rt.submit_nv02(&buf).expect("submit");
        self.rt.tick(0.0).expect("frame");
    }

    fn dirty(&self) -> Vec<u32> {
        let guard = self.rt.acquire_scene().expect("acquire");
        let v = guard.view();
        if v.dirty_count == 0 {
            return Vec::new();
        }
        // SAFETY: the guard keeps the published slices alive.
        unsafe { std::slice::from_raw_parts(v.dirty_indices, v.dirty_count as usize) }.to_vec()
    }
}

#[test]
fn open_overlay_inside_paragraph_is_a_box_and_inherits_typography_through_its_run() {
    let kinds: Kinds = Arc::default();
    let mut s = Session {
        rt: RuntimeBuilder::new()
            .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
            .tick_hook(Box::new(KindsSpy(Arc::clone(&kinds))))
            .build(),
        store: NodeStore::new(),
        enc: WireEncoder::default(),
    };
    let ids: Arc<Mutex<Vec<NodeId>>> = Arc::default();
    let out = Arc::clone(&ids);
    s.submit(move |tx| {
        let [p, link, label, card, card_text] = [(); 5].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[link]);
        tx.set_children(link, &[label, card]);
        tx.set_children(card, &[card_text]);
        tx.edit::<Layout>(p).width(Length::points(320.0));
        tx.edit::<TextContent>(p).text("See ");
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        tx.edit::<Typography>(link).font_weight(700);
        tx.edit::<TextContent>(label).text("MemoryCameraBackend");
        tx.edit::<Overlay>(card).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
        tx.edit::<Layout>(card).width(Length::points(200.0));
        tx.edit::<TextContent>(card_text).text("Quick doc");
        *out.lock().expect("lock") = vec![p, link, card, card_text];
    });
    let [p, link, card, card_text] = ids.lock().expect("lock")[..].try_into().expect("4 ids");

    let k = kinds.lock().expect("lock").clone();
    assert_eq!(k[p.index()], NV_BOX_KIND_BOX);
    assert_eq!(k[link.index()], NV_BOX_KIND_NONE, "inline runs generate no box");
    assert_eq!(k[card.index()], NV_BOX_KIND_BOX, "the open card is a laid-out box");
    assert_eq!(k[card_text.index()], NV_BOX_KIND_BOX, "and so is its content");

    let text = card_text.index() as u32;
    s.submit(|tx| {
        tx.edit::<Typography>(link).color(Rgba::rgb(9, 9, 9));
    });
    assert!(s.dirty().contains(&text), "a link run's typography reaches the card text");
    s.submit(|tx| {
        tx.edit::<Typography>(p).color(Rgba::rgb(4, 4, 4));
    });
    assert!(s.dirty().contains(&text), "the paragraph root's typography reaches the card text");
}
