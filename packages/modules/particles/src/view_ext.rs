//! Ergonomic `nativeview-view` modifiers ([`NodeParticlesExt`], [`ParticlesModifier`],
//! [`particles_modifier`]) and overlay [`ParticleEmitter`] component (`PointerEvents::None` by
//! default so overlays never block taps or clicks underneath).

use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Interaction, PointerEvents};
use nativeview_view::{
    component, table_cleanup, table_effect, IntoProp, Modifier, ModifierList, MountCx, Node, Prop,
    View,
};

use crate::{ParticleSpec, Particles};

/// Modifier attaching a [`ParticleSpec`] (`nv.particles` row) to a node, or detaching when `None`.
pub struct ParticlesModifier {
    spec: Prop<Option<ParticleSpec>>,
}

/// Builds a reactive [`ParticlesModifier`] from any static or reactive `ParticleSpec`.
#[inline]
pub fn particles_modifier<M>(spec: impl IntoProp<Option<ParticleSpec>, M>) -> ParticlesModifier {
    ParticlesModifier {
        spec: spec.into_prop(),
    }
}

impl Modifier for ParticlesModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        match self.spec {
            Prop::Static(Some(spec)) => {
                spec.apply_to(cx.tx(), node);
            }
            Prop::Static(None) => {
                if cx.tx().store().has::<Particles>(node) {
                    cx.tx().detach::<Particles>(node);
                }
            }
            reactive => {
                let copy = reactive.into_copy();
                table_effect(
                    move || copy.get(),
                    |tx, nid, opt| match *opt {
                        Some(spec) => spec.apply_to(tx, nid),
                        None => {
                            if tx.store().has::<Particles>(nid) {
                                tx.detach::<Particles>(nid);
                            }
                        }
                    },
                )
                .apply(cx, node);
            }
        }
        table_cleanup(|tx, nid| {
            if tx.store().has::<Particles>(nid) {
                tx.detach::<Particles>(nid);
            }
        })
        .apply(cx, node);
    }
}

/// Ergonomic particle emitter modifiers on [`Node`].
pub trait NodeParticlesExt: Sized {
    /// Attaches a static or reactive [`ParticleSpec`] (`None` detaches `nv.particles`).
    fn particles<M>(self, spec: impl IntoProp<Option<ParticleSpec>, M>) -> Self;
}

#[nativeview_view::origins(callers)]
impl NodeParticlesExt for Node {
    #[inline]
    fn particles<M>(self, spec: impl IntoProp<Option<ParticleSpec>, M>) -> Self {
        self.with(particles_modifier(spec))
    }
}

struct HitTestModifier(PointerEvents);

impl Modifier for HitTestModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.tx().edit::<Interaction>(node).pointer_events(Some(self.0));
    }
}

/// Non-interactive particle emitter overlay component (`PointerEvents::None` by default so clicks
/// and taps pass cleanly through to interactive controls underneath).
#[component]
pub fn ParticleEmitter(
    #[prop(default = ParticleSpec::confetti())] spec: Prop<ParticleSpec>,
    #[prop(default = 0u32)] burst_seq: Prop<u32>,
    #[prop(default = PointerEvents::None)] hit_test: PointerEvents,
    #[prop(default)] test_id: Option<&'static str>,
    #[prop(default)] style: Option<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let spec = spec.into_copy();
    let burst_seq = burst_seq.into_copy();
    let mut node = Node::new()
        .with(with)
        .with(HitTestModifier(hit_test))
        .particles(move || {
            let mut s = spec.get();
            let seq = burst_seq.get();
            if seq > s.burst_seq {
                s = s.burst_seq(seq);
            }
            Some(s)
        });
    if let Some(st) = style {
        node = node.style(st);
    }
    if let Some(tid) = test_id {
        node = node.test_id(tid);
    }
    node
}
