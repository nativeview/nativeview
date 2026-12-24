//! Ergonomic `nativeview-view` modifiers ([`NodeGlassExt`], [`GlassModifier`], [`glass_modifier`])
//! and [`GlassEffectContainer`] component for attaching `nv.glass` rows reactively.

use nativeview_abi::ColorRgba;
use nativeview_store::NodeId;
use nativeview_view::{
    component, table_cleanup, table_effect, AnyView, IntoProp, Modifier, ModifierList, MountCx,
    Node, Prop, View,
};

use crate::{Glass, GlassSpec, GLASS_DEFAULT_MERGE_SPACING};

/// Modifier attaching a [`GlassSpec`] (`nv.glass` row) to a node, or detaching it when `None`.
pub struct GlassModifier {
    spec: Prop<Option<GlassSpec>>,
}

/// Builds a reactive [`GlassModifier`] from any static or reactive `GlassSpec`.
#[inline]
pub fn glass_modifier<M>(spec: impl IntoProp<Option<GlassSpec>, M>) -> GlassModifier {
    GlassModifier {
        spec: spec.into_prop(),
    }
}

impl Modifier for GlassModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        match self.spec {
            Prop::Static(Some(spec)) => {
                spec.apply_to(cx.tx(), node);
            }
            Prop::Static(None) => {
                if cx.tx().store().has::<Glass>(node) {
                    cx.tx().detach::<Glass>(node);
                }
            }
            reactive => {
                let copy = reactive.into_copy();
                table_effect(
                    move || copy.get(),
                    |tx, nid, opt| match *opt {
                        Some(spec) => spec.apply_to(tx, nid),
                        None => {
                            if tx.store().has::<Glass>(nid) {
                                tx.detach::<Glass>(nid);
                            }
                        }
                    },
                )
                .apply(cx, node);
            }
        }
        table_cleanup(|tx, nid| {
            if tx.store().has::<Glass>(nid) {
                tx.detach::<Glass>(nid);
            }
        })
        .apply(cx, node);
    }
}

/// Ergonomic Liquid Glass modifiers on [`Node`].
pub trait NodeGlassExt: Sized {
    /// Attaches a static or reactive [`GlassSpec`] to this node (`None` detaches `nv.glass`).
    fn glass<M>(self, spec: impl IntoProp<Option<GlassSpec>, M>) -> Self;

    /// Attaches standard regular Liquid Glass (`GlassSpec::regular()`).
    #[inline]
    fn glass_regular(self) -> Self {
        self.glass(Some(GlassSpec::regular()))
    }

    /// Attaches clear Liquid Glass (`GlassSpec::clear()`).
    #[inline]
    fn glass_clear(self) -> Self {
        self.glass(Some(GlassSpec::clear()))
    }

    /// Attaches tinted Liquid Glass (`GlassSpec::tinted(color)`).
    #[inline]
    fn glass_tinted(self, color: impl Into<ColorRgba>) -> Self {
        self.glass(Some(GlassSpec::tinted(color)))
    }

    /// Marks this node as a Liquid Glass merging container (`GlassSpec::container(spacing)`).
    #[inline]
    fn glass_container(self, spacing: f32) -> Self {
        self.glass(Some(GlassSpec::container(spacing)))
    }
}

#[nativeview_view::origins(callers)]
impl NodeGlassExt for Node {
    #[inline]
    fn glass<M>(self, spec: impl IntoProp<Option<GlassSpec>, M>) -> Self {
        self.with(glass_modifier(spec))
    }
}

/// Container grouping descendant Liquid Glass elements so nearby shapes within `spacing` logical
/// pixels smoothly merge into a continuous silhouette (`UIGlassContainerEffect`,
/// `NSGlassEffectContainerView`, SwiftUI `GlassEffectContainer`, and smooth-union shader groups).
#[component]
pub fn GlassEffectContainer(
    #[prop(default = GLASS_DEFAULT_MERGE_SPACING)] spacing: Prop<f32>,
    #[prop(default = 0u32)] merge_group: Prop<u32>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let spacing = spacing.into_copy();
    let merge_group = merge_group.into_copy();
    Node::new()
        .with(with)
        .glass(move || {
            Some(GlassSpec::container(spacing.get()).merge_group(merge_group.get()))
        })
        .child(children)
}
