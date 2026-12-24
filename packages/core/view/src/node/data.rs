//! Ergonomic `data-*` attribute and named `group/<name>` / `peer/<name>` selector builders
//! ([`NodeDataExt`]) writing [`NodeSelectors`] onto `Responsive::selector_meta`.

use std::sync::Arc;

use crate::origins;
use nativeview_store::{NodeId, Transaction};
use nativeview_style::{OVERRIDE_DATA_ATTRS, OVERRIDE_GROUP_NAME, OVERRIDE_PEER_NAME};
use nativeview_tables::rules::{
    is_valid_data_attr_key, is_valid_data_attr_val, is_valid_selector_ident, AttrMatch,
    NodeSelectors,
};
use nativeview_tables::tables::{Interaction, Responsive};

use super::{ElementCore, LeafNode, Node, TextView};

fn read_existing_selectors(tx: &Transaction<'_>, node: NodeId) -> NodeSelectors {
    let mut out = NodeSelectors::new();
    let Some(view) = tx
        .store()
        .try_row::<Responsive>(node)
        .and_then(|r| tx.store().resource::<NodeSelectors>(r.selector_meta()))
    else {
        return out;
    };
    if let Some(g) = view.group_name() {
        out.group_name = Some(Arc::from(g));
    }
    if let Some(p) = view.peer_name() {
        out.peer_name = Some(Arc::from(p));
    }
    for attr in view.iter_attrs() {
        out.data_attrs.push(match attr.value {
            Some((_, v)) => AttrMatch::equals(attr.key, v),
            None => AttrMatch::exists(attr.key),
        });
    }
    out
}

fn upsert_data_attr(tx: &mut Transaction<'_>, node: NodeId, key: &str, value: Option<&str>) {
    if !is_valid_data_attr_key(key) || value.is_some_and(|v| !is_valid_data_attr_val(v)) {
        return;
    }
    let mut sel = read_existing_selectors(tx, node);
    let next = match value {
        Some(v) => AttrMatch::equals(key, v),
        None => AttrMatch::exists(key),
    };
    if let Some(slot) = sel.data_attrs.iter_mut().find(|a| a.key.as_ref() == key) {
        *slot = next;
    } else {
        sel.data_attrs.push(next);
    }
    tx.edit::<Responsive>(node).selector_meta(Some(&sel));
}

fn set_group_name(tx: &mut Transaction<'_>, node: NodeId, name: &str) {
    tx.edit::<Interaction>(node).is_group(true);
    if !is_valid_selector_ident(name) {
        return;
    }
    let mut sel = read_existing_selectors(tx, node);
    sel.group_name = Some(Arc::from(name));
    tx.edit::<Responsive>(node).selector_meta(Some(&sel));
}

fn set_peer_name(tx: &mut Transaction<'_>, node: NodeId, name: &str) {
    tx.edit::<Interaction>(node).is_peer(true);
    if !is_valid_selector_ident(name) {
        return;
    }
    let mut sel = read_existing_selectors(tx, node);
    sel.peer_name = Some(Arc::from(name));
    tx.edit::<Responsive>(node).selector_meta(Some(&sel));
}

#[origins(callers)]
impl ElementCore {
    pub(crate) fn push_data_attr(&mut self, key: Arc<str>, value: Option<Arc<str>>) {
        self.override_mask.extra |= OVERRIDE_DATA_ATTRS;
        self.push_static_mod(crate::modifier::table_fn(move |tx, node| {
            upsert_data_attr(tx, node, &key, value.as_deref());
        }));
    }

    pub(crate) fn push_group_named(&mut self, name: Arc<str>) {
        self.override_mask.extra |= OVERRIDE_GROUP_NAME;
        self.push_static_mod(crate::modifier::table_fn(move |tx, node| {
            set_group_name(tx, node, &name);
        }));
    }

    pub(crate) fn push_peer_named(&mut self, name: Arc<str>) {
        self.override_mask.extra |= OVERRIDE_PEER_NAME;
        self.push_static_mod(crate::modifier::table_fn(move |tx, node| {
            set_peer_name(tx, node, &name);
        }));
    }
}

/// Extension trait attaching custom `data-*` attributes and named `group/<name>` / `peer/<name>`
/// selector metadata onto [`Node`], [`LeafNode`], and [`TextView`] via `Responsive::selector_meta`.
pub trait NodeDataExt: Sized {
    /// Attaches a `data-<key>="<value>"` attribute for `data-[<key>=<value>]:` rules.
    fn data_attr(self, key: impl Into<Arc<str>>, value: impl Into<Arc<str>>) -> Self;

    /// Attaches a boolean `data-<key>` presence attribute for `data-[<key>]:` rules.
    fn data_flag(self, key: impl Into<Arc<str>>) -> Self;

    /// Marks this node as a named group ancestor (`group/<name>`).
    fn group_named(self, name: impl Into<Arc<str>>) -> Self;

    /// Marks this node as a named peer sibling (`peer/<name>`).
    fn peer_named(self, name: impl Into<Arc<str>>) -> Self;
}

macro_rules! impl_node_data_ext {
    ($ty:ident) => {
        #[origins(callers)]
        impl NodeDataExt for $ty {
            #[inline]
            fn data_attr(mut self, key: impl Into<Arc<str>>, value: impl Into<Arc<str>>) -> Self {
                self.core.push_data_attr(key.into(), Some(value.into()));
                self
            }

            #[inline]
            fn data_flag(mut self, key: impl Into<Arc<str>>) -> Self {
                self.core.push_data_attr(key.into(), None);
                self
            }

            #[inline]
            fn group_named(mut self, name: impl Into<Arc<str>>) -> Self {
                self.core.push_group_named(name.into());
                self
            }

            #[inline]
            fn peer_named(mut self, name: impl Into<Arc<str>>) -> Self {
                self.core.push_peer_named(name.into());
                self
            }
        }
    };
}

impl_node_data_ext!(Node);
impl_node_data_ext!(LeafNode);
impl_node_data_ext!(TextView);

#[cfg(test)]
mod tests {
    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_tables::rules::{AttrMatch, NodeSelectors};
    use nativeview_tables::tables::{Interaction, Responsive};

    use super::*;
    use crate::{Node, ReactiveSurface};

    #[test]
    fn node_data_ext_writes_and_merges_node_selectors() {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            Node::new()
                .group_named("card")
                .peer_named("toggle")
                .data_attr("state", "open")
                .data_flag("active")
        });
        surface.reconcile(FrameId(1));
        let store = surface.store();
        let node = store
            .live_nodes()
            .find(|&id| store.try_row::<Responsive>(id).is_some_and(|r| r.has_selector_meta()))
            .expect("node with selector_meta");
        assert!(store.row::<Interaction>(node).is_group());
        assert!(store.row::<Interaction>(node).is_peer());
        let sel = store
            .resource::<NodeSelectors>(store.row::<Responsive>(node).selector_meta())
            .expect("NodeSelectors resource");
        assert_eq!(sel.group_name(), Some("card"));
        assert_eq!(sel.peer_name(), Some("toggle"));
        let attrs: Vec<_> = sel
            .iter_attrs()
            .map(|a| match a.value {
                Some((_, v)) => AttrMatch::equals(a.key, v),
                None => AttrMatch::exists(a.key),
            })
            .collect();
        assert_eq!(
            attrs,
            vec![AttrMatch::equals("state", "open"), AttrMatch::exists("active")]
        );
    }

    #[test]
    fn reactive_class_updates_and_clears_group_name_without_losing_data_attrs_and_ignores_invalid() {
        use nativeview_reactive::LocalSignal;
        use nativeview_style::{IntoStyleSpec, StyleSpec, TypedStyle};

        let class_sig_h = std::rc::Rc::new(std::cell::RefCell::new(None::<LocalSignal<StyleSpec>>));
        let h = std::rc::Rc::clone(&class_sig_h);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let sig = LocalSignal::new(TypedStyle::new().group_named("card").into_style_spec());
            *h.borrow_mut() = Some(sig);
            Node::new()
                .data_attr("state", "open")
                .data_attr("nv-bad", "ignored")
                .data_attr("bad\tval", "nope")
                .class(sig)
        });
        surface.reconcile(FrameId(1));

        let find_node = |store: &nativeview_store::NodeStore| {
            store
                .live_nodes()
                .find(|&id| store.try_row::<Responsive>(id).is_some_and(|r| r.has_selector_meta()))
                .expect("node with selector_meta")
        };
        let node = find_node(surface.store());
        let sel1 = surface
            .store()
            .resource::<NodeSelectors>(surface.store().row::<Responsive>(node).selector_meta())
            .expect("sel1");
        assert_eq!(sel1.group_name(), Some("card"));
        assert_eq!(sel1.iter_attrs().count(), 1, "invalid data attrs must not poison valid attrs");
        assert_eq!(sel1.iter_attrs().next().unwrap().key, "state");

        // Switch reactive class from `group/card` -> `group/row`: updates group_name while preserving data-state.
        let sig = class_sig_h.borrow().unwrap();
        surface.run_in_runtime(|| sig.set(TypedStyle::new().group_named("row").into_style_spec()));
        surface.reconcile(FrameId(2));
        let sel2 = surface
            .store()
            .resource::<NodeSelectors>(surface.store().row::<Responsive>(node).selector_meta())
            .expect("sel2");
        assert_eq!(sel2.group_name(), Some("row"));
        assert_eq!(sel2.iter_attrs().next().unwrap().key, "state");

        // Drop group_name from reactive class: clears group_name while keeping standalone data-state="open".
        surface.run_in_runtime(|| sig.set(TypedStyle::new().into_style_spec()));
        surface.reconcile(FrameId(3));
        let sel3 = surface
            .store()
            .resource::<NodeSelectors>(surface.store().row::<Responsive>(node).selector_meta())
            .expect("sel3");
        assert_eq!(sel3.group_name(), None);
        assert_eq!(sel3.iter_attrs().next().unwrap().key, "state");
    }
}
