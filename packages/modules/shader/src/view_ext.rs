//! Optional `nativeview-view` modifiers ([`ShaderModifier`], [`NodeShaderExt`], [`shader_modifier`]).

use nativeview_store::NodeId;
use nativeview_view::{IntoProp, LeafNode, Modifier, MountCx, Node, Prop, table_cleanup, table_effect};

use crate::{Shader, ShaderPreset, ShaderView};

/// Declarative modifier binding a reactive [`ShaderView`] onto a node (`nv.shader`).
pub struct ShaderModifier {
    spec: Prop<ShaderView>,
}

impl Modifier for ShaderModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        table_effect(self.spec, move |tx, n, view: &ShaderView| {
            view.write(tx, n);
        })
        .apply(cx, node);

        table_cleanup(move |tx, n| {
            if tx.store().is_live(n) && tx.store().has::<Shader>(n) {
                tx.detach::<Shader>(n);
            }
        })
        .apply(cx, node);
    }
}

/// Builds a [`ShaderModifier`] from a static or reactive [`ShaderView`].
#[inline]
pub fn shader_modifier<M>(spec: impl IntoProp<ShaderView, M>) -> ShaderModifier {
    ShaderModifier {
        spec: spec.into_prop(),
    }
}

/// Extension trait adding `.shader(...)` and `.shader_preset(...)` to `nativeview-view` [`Node`]
/// and [`LeafNode`].
pub trait NodeShaderExt: Sized {
    /// Attaches a full [`ShaderView`] (static or reactive) to this node.
    fn shader<M>(self, spec: impl IntoProp<ShaderView, M>) -> Self;

    /// Attaches a built-in [`ShaderPreset`] with default uniforms to this node.
    fn shader_preset(self, preset: ShaderPreset) -> Self {
        self.shader(ShaderView::preset(preset))
    }
}

#[nativeview_view::origins(callers)]
impl NodeShaderExt for Node {
    #[inline]
    fn shader<M>(self, spec: impl IntoProp<ShaderView, M>) -> Self {
        self.with(shader_modifier(spec))
    }
}

#[nativeview_view::origins(callers)]
impl NodeShaderExt for LeafNode {
    #[inline]
    fn shader<M>(self, spec: impl IntoProp<ShaderView, M>) -> Self {
        self.with(shader_modifier(spec))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_reactive::Signal;
    use nativeview_store::NodeId;
    use nativeview_view::{LeafNode, Node, ReactiveSurface};

    use super::*;
    use crate::{ShaderFlags, ShaderUniformValue, ShaderUniforms};

    #[test]
    fn node_and_leaf_shader_modifiers_mount_react_and_cleanup() {
        let mode_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
        let active_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
        let mode_cap = Rc::clone(&mode_slot);
        let active_cap = Rc::clone(&active_slot);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let mode = Signal::new(false);
            let active = Signal::new(true);
            mode_cap.set(Some(mode));
            active_cap.set(Some(active));

            Node::new()
                .child(Node::new().shader(move || {
                    if mode.get() {
                        ShaderView::preset(ShaderPreset::AuroraGlow)
                            .uniform_float("uIntensity", 1.75)
                            .animate(true)
                            .paused(true)
                    } else {
                        ShaderView::preset(ShaderPreset::MeshGradient)
                            .uniform_float("uSpeed", 1.25)
                            .time_s(0.5)
                            .animate(true)
                    }
                }))
                .child(LeafNode::new().shader_preset(ShaderPreset::NoiseGrain))
                .child(Node::new().when(active, || {
                    shader_modifier(ShaderView::preset(ShaderPreset::RippleWave))
                }))
        });

        surface.reconcile(FrameId(1));

        let root_children = surface.store().children(NodeId::ROOT);
        assert_eq!(root_children.len(), 1);
        let container = root_children[0];
        let children = surface.store().children(container);
        assert_eq!(children.len(), 3);

        let reactive_node = children[0];
        let leaf_node = children[1];
        let conditional_node = children[2];

        // Verify initial mount on Node, LeafNode, and conditional modifier.
        let r0 = surface
            .store()
            .try_row::<Shader>(reactive_node)
            .expect("reactive shader");
        assert_eq!(r0.preset(), ShaderPreset::MeshGradient);
        assert_eq!(r0.time_s(), 0.5);
        assert!(ShaderFlags(r0.shader_flags()).is_running());
        let u0 = surface
            .store()
            .resource::<ShaderUniforms>(r0.uniforms())
            .expect("uniforms");
        assert_eq!(u0.get("uSpeed"), Some(ShaderUniformValue::Float(1.25)));

        let r_leaf = surface
            .store()
            .try_row::<Shader>(leaf_node)
            .expect("leaf shader");
        assert_eq!(r_leaf.preset(), ShaderPreset::NoiseGrain);

        let r_cond = surface
            .store()
            .try_row::<Shader>(conditional_node)
            .expect("conditional shader");
        assert_eq!(r_cond.preset(), ShaderPreset::RippleWave);

        // Reactive update mutates Shader row + uniforms in place.
        let mode_sig = mode_slot.get().expect("mode signal");
        surface.in_root_scope(|| mode_sig.set(true));
        surface.reconcile(FrameId(2));

        let r1 = surface
            .store()
            .try_row::<Shader>(reactive_node)
            .expect("updated shader");
        assert_eq!(r1.preset(), ShaderPreset::AuroraGlow);
        assert!(ShaderFlags(r1.shader_flags()).paused());
        assert!(!ShaderFlags(r1.shader_flags()).is_running());
        let u1 = surface
            .store()
            .resource::<ShaderUniforms>(r1.uniforms())
            .expect("updated uniforms");
        assert_eq!(u1.get("uIntensity"), Some(ShaderUniformValue::Float(1.75)));

        // Disabling conditional modifier runs table_cleanup and detaches Shader on the live node.
        let active_sig = active_slot.get().expect("active signal");
        surface.in_root_scope(|| active_sig.set(false));
        surface.reconcile(FrameId(3));
        assert!(surface.store().is_live(conditional_node));
        assert!(!surface.store().has::<Shader>(conditional_node));
    }
}
