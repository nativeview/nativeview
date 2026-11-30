//! The published `box_kinds` fact is engine-agnostic: the runtime resolves it from the shared
//! `StyleCascade`, so a Yoga-backed runtime publishes the same kind per node as the default
//! Taffy one, for every base-row and pseudo-state input Yoga supports (`@media` / `@container`
//! are Taffy-only), across commits that flip them.

#[path = "support/require_yoga.rs"]
mod require_yoga;

use nve_abi::{InteractionEvent, SceneFact};
use nve_engine::Viewport;
use nve_layout_yoga::YogaLayoutEngine;
use nve_runtime::{RuntimeBuilder, SurfaceRuntime};
use nve_store::wire::WireEncoder;
use nve_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nve_tables::StylePatchExt;
use nve_tables::interaction::{InteractionState, StateStyleRule};
use nve_tables::tables::{Display, InputKind, Interaction, Layout, Overlay, OverlayFlags, StateRules, TextInput};

fn box_kinds(rt: &SurfaceRuntime) -> Vec<u8> {
    let guard = rt.acquire_scene().expect("acquire");
    let v = guard.view();
    // SAFETY: reader lock held; the runtime guarantees `fact_count` entries.
    let table = unsafe { std::slice::from_raw_parts(v.facts, v.fact_count as usize) };
    let e = table[SceneFact::ALL.iter().position(|&f| f == SceneFact::BoxKinds).expect("registered")];
    // SAFETY: reader lock held; a per-node u8 fact borrows `count` bytes.
    unsafe { std::slice::from_raw_parts(e.data, e.count as usize) }.to_vec()
}

/// The same store edits fed to a Taffy and a Yoga runtime.
struct Pair {
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
    taffy: SurfaceRuntime,
    yoga: SurfaceRuntime,
}

impl Pair {
    fn new() -> Self {
        let vp = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };
        Self {
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
            taffy: RuntimeBuilder::new().viewport(vp).build(),
            yoga: RuntimeBuilder::new()
                .viewport(vp)
                .layout(Box::new(YogaLayoutEngine::new().expect("yoga")))
                .build(),
        }
    }

    /// Commits `f` to both runtimes and asserts they publish identical kinds.
    fn commit<R>(&mut self, what: &str, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let r = {
            let mut tx = self.store.tx();
            let r = f(&mut tx);
            tx.commit_into(&mut self.changes);
            r
        };
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.taffy.submit_nve2(&self.buf).expect("taffy submit");
        self.yoga.submit_nve2(&self.buf).expect("yoga submit");
        assert_eq!(box_kinds(&self.yoga), box_kinds(&self.taffy), "{what}: Yoga publishes Taffy's kinds");
        r
    }
}

#[test]
fn yoga_publishes_the_same_box_kinds_as_taffy() {
    if !require_yoga::require_yoga_or_skip() {
        return;
    }
    let mut p = Pair::new();
    let [none, contents, closed, hidden_input, guarded, plain] = p.commit("mount", |tx| {
        let ids = [(); 6].map(|_| tx.create());
        let [none, contents, closed, hidden_input, guarded, plain] = ids;
        tx.edit::<Layout>(none).display(Display::None);
        tx.edit::<Layout>(contents).display(Display::Contents);
        tx.edit::<Overlay>(closed).options(OverlayFlags::empty());
        tx.edit::<TextInput>(hidden_input).input_kind(InputKind::Hidden);
        tx.edit::<Layout>(guarded).height(Length::points(20.0));
        tx.edit::<Interaction>(guarded).listen(InteractionEvent::Press);
        tx.set_resource(
            guarded,
            Interaction::STATE_RULES,
            Some(StateRules::new(vec![StateStyleRule::new(
                InteractionState::DISABLED,
                RowPatch::new().display(Display::None),
            )])),
        );
        tx.edit::<Layout>(plain).height(Length::points(10.0));
        tx.set_children(NodeId::ROOT, &ids);
        ids
    });
    p.commit("flip every kind", |tx| {
        tx.edit::<Layout>(none).display(Display::Contents);
        tx.edit::<Layout>(contents).display(Display::Flex);
        tx.edit::<Overlay>(closed).options(OverlayFlags::OPEN);
        tx.edit::<TextInput>(hidden_input).input_kind(InputKind::Text);
        tx.edit::<Interaction>(guarded).disabled(true);
        tx.edit::<Layout>(plain).display(Display::None);
    });
    p.commit("flip back", |tx| {
        tx.edit::<Layout>(none).display(Display::None);
        tx.edit::<Overlay>(closed).options(OverlayFlags::empty());
        tx.edit::<Interaction>(guarded).disabled(false);
    });
}
