//! Ergonomic `nativeview-view` modifiers ([`NodeGlassExt`], [`GlassModifier`], [`glass_modifier`])
//! and [`GlassEffectContainer`] component for attaching `nv.glass` rows reactively.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, Transaction};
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
        // Several glass modifiers can sit on one node (a button's variant and its caller's own):
        // `None` takes back only the glass this one attached.
        let attached = Rc::new(Cell::new(false));
        let detach = {
            let attached = Rc::clone(&attached);
            move |tx: &mut Transaction<'_>, node: NodeId| {
                if attached.replace(false) && tx.store().has::<Glass>(node) {
                    tx.detach::<Glass>(node);
                }
            }
        };
        match self.spec {
            Prop::Static(None) => return,
            Prop::Static(Some(spec)) => {
                spec.apply_to(cx.tx(), node);
                attached.set(true);
            }
            reactive => {
                let copy = reactive.into_copy();
                let detach = detach.clone();
                table_effect(
                    move || copy.get(),
                    move |tx, nid, opt| match *opt {
                        Some(spec) => {
                            spec.apply_to(tx, nid);
                            attached.set(true);
                        }
                        None => detach(tx, nid),
                    },
                )
                .apply(cx, node);
            }
        }
        table_cleanup(detach).apply(cx, node);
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
