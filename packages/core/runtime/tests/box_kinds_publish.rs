//! The published `box_kinds` scene fact (`NVE_BOX_KIND_*` per node slot) is each node's own
//! effective `display` under the full cascade, which hosts read instead of the raw
//! `nve.layout.display` base row:
//! - a failing `show_on` gate hides a node whose base row says `flex` (the kitchen sink's mobile
//!   nav at desktop width, which GTK / Qt used to keep visible as a 0x0 subtree);
//! - viewport resizes flip it, and the flipping node joins `dirty_indices` (hosts re-read its
//!   visibility; its rect alone would not tell them);
//! - raw `display: none` / `contents`, a closed overlay and a hidden text input map to their kinds;
//! - the kind is per node, not inherited: descendants of a hidden root keep their own kind (the
//!   root's native view hides them; kept-alive closed overlays keep their subtree unchanged).

use nve_abi::{SceneFact, NVE_BOX_KIND_BOX, NVE_BOX_KIND_CONTENTS, NVE_BOX_KIND_NONE};
use nve_engine::Viewport;
use nve_runtime::{RuntimeBuilder, SurfaceRuntime};
use nve_store::wire::WireEncoder;
use nve_store::{ChangeSet, Length, NodeId, NodeStore};
use nve_tables::media::MediaQuery;
use nve_tables::tables::{Display, InputKind, Layout, Overlay, OverlayFlags, Responsive, TextInput};

fn viewport(width: f32) -> Viewport {
    Viewport { width, height: 600.0, scale_factor: 1.0 }
}

/// The `box_kinds` column and the frame's `dirty_indices`.
fn read(rt: &SurfaceRuntime) -> (Vec<u8>, Vec<u32>) {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    // SAFETY: reader lock held; runtime guarantees `fact_count` entries.
    let table = unsafe { std::slice::from_raw_parts(v.facts, v.fact_count as usize) };
    let e = table[SceneFact::ALL.iter().position(|&f| f == SceneFact::BoxKinds).expect("registered")];
    assert_eq!((e.fact_id.0, e.stride, e.count), (SceneFact::BoxKinds.id(), 1, v.node_capacity));
    // SAFETY: reader lock held; a per-node u8 fact borrows `node_capacity` bytes.
    let kinds = unsafe { std::slice::from_raw_parts(e.data, e.count as usize) }.to_vec();
    let dirty = if v.dirty_count == 0 {
        Vec::new()
    } else {
        // SAFETY: reader lock held; runtime guarantees `dirty_count` indices.
        unsafe { std::slice::from_raw_parts(v.dirty_indices, v.dirty_count as usize) }.to_vec()
    };
    (kinds, dirty)
}

#[test]
fn box_kinds_follow_the_effective_cascade_per_node() {
    let mut rt = RuntimeBuilder::new().viewport(viewport(1280.0)).build();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let n = {
        let mut tx = store.tx();
        let ids: Vec<NodeId> = (0..9).map(|_| tx.create()).collect();
        let [mobile_nav, nav_label, plain, raw_none, raw_none_child, contents, closed, closed_child, hidden_input] =
            ids[..].try_into().expect("9 nodes");
        let (widths, env) = Responsive::pack_media_query(MediaQuery::max_width(899));
        tx.edit::<Layout>(mobile_nav).display(Display::Flex).height(Length::points(40.0));
        tx.edit::<Responsive>(mobile_nav).show_on_widths(widths).show_on_env(env);
        tx.edit::<Layout>(nav_label).height(Length::points(20.0));
        tx.edit::<Layout>(plain).height(Length::points(10.0));
        tx.edit::<Layout>(raw_none).display(Display::None);
        tx.edit::<Layout>(contents).display(Display::Contents);
        tx.edit::<Overlay>(closed).options(OverlayFlags::empty());
        tx.edit::<TextInput>(hidden_input).input_kind(InputKind::Hidden);
        tx.set_children(mobile_nav, &[nav_label]);
        tx.set_children(raw_none, &[raw_none_child]);
        tx.set_children(closed, &[closed_child]);
        tx.set_children(NodeId::ROOT, &[mobile_nav, plain, raw_none, contents, closed, hidden_input]);
        tx.commit_into(&mut changes);
        ids
    };
    enc.encode(&store, &changes, &mut buf);
    rt.submit_nve2(&buf).expect("submit");
    let [mobile_nav, nav_label, plain, raw_none, raw_none_child, contents, closed, closed_child, hidden_input] =
        n[..].try_into().expect("9 nodes");

    let (kinds, _) = read(&rt);
    let kind = |id: NodeId| kinds[id.index()];
    assert_eq!(kind(NodeId::ROOT), NVE_BOX_KIND_BOX);
    assert_eq!(kind(mobile_nav), NVE_BOX_KIND_NONE, "show_on max-width 899 fails at 1280 although the row says flex");
    assert_eq!(kind(plain), NVE_BOX_KIND_BOX);
    assert_eq!(kind(raw_none), NVE_BOX_KIND_NONE);
    assert_eq!(kind(contents), NVE_BOX_KIND_CONTENTS);
    assert_eq!(kind(closed), NVE_BOX_KIND_NONE, "a closed overlay generates no box");
    assert_eq!(kind(hidden_input), NVE_BOX_KIND_NONE, "a hidden text input generates no box");
    for child in [nav_label, raw_none_child, closed_child] {
        assert_eq!(kind(child), NVE_BOX_KIND_BOX, "per node: the hidden root's view hides {child:?}");
    }

    // Narrow viewport: the gate passes, the strip is a box again and is re-listed for hosts.
    rt.set_viewport(viewport(600.0)).expect("resize");
    rt.tick(0.0).expect("frame");
    let (kinds, dirty) = read(&rt);
    assert_eq!(kinds[mobile_nav.index()], NVE_BOX_KIND_BOX);
    assert!(dirty.contains(&(mobile_nav.index() as u32)), "a kind flip dirties the node: {dirty:?}");
    assert!(!dirty.contains(&(plain.index() as u32)), "an unchanged kind is not re-listed: {dirty:?}");

    // Wide again: hidden again, and dirty again.
    rt.set_viewport(viewport(1280.0)).expect("resize");
    rt.tick(0.0).expect("frame");
    let (kinds, dirty) = read(&rt);
    assert_eq!(kinds[mobile_nav.index()], NVE_BOX_KIND_NONE);
    assert!(dirty.contains(&(mobile_nav.index() as u32)), "{dirty:?}");

    // Opening the overlay makes it a box.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(closed).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    buf.clear();
    enc.encode(&store, &changes, &mut buf);
    rt.submit_nve2(&buf).expect("open");
    let (kinds, _) = read(&rt);
    assert_eq!(kinds[closed.index()], NVE_BOX_KIND_BOX);
    assert_eq!(kinds[closed_child.index()], NVE_BOX_KIND_BOX);
}
