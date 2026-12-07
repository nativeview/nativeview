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

impl NodeShaderExt for Node {
    #[inline]
    fn shader<M>(self, spec: impl IntoProp<ShaderView, M>) -> Self {
        self.with(shader_modifier(spec))
    }
}

impl NodeShaderExt for LeafNode {
    #[inline]
    fn shader<M>(self, spec: impl IntoProp<ShaderView, M>) -> Self {
        self.with(shader_modifier(spec))
    }
}
