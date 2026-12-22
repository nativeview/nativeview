//! Ergonomic `data-*` attribute and named `group/<name>` / `peer/<name>` selector builders
//! ([`NodeDataExt`]) writing [`NodeSelectors`] onto `Responsive::selector_meta`.

use std::sync::Arc;

use nativeview_store::{NodeId, Transaction};
use nativeview_style::OVERRIDE_SELECTOR_META;
use nativeview_tables::rules::{AttrMatch, NodeSelectors};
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
    let mut sel = read_existing_selectors(tx, node);
    sel.group_name = Some(Arc::from(name));
    tx.edit::<Responsive>(node).selector_meta(Some(&sel));
}

fn set_peer_name(tx: &mut Transaction<'_>, node: NodeId, name: &str) {
    tx.edit::<Interaction>(node).is_peer(true);
    let mut sel = read_existing_selectors(tx, node);
    sel.peer_name = Some(Arc::from(name));
    tx.edit::<Responsive>(node).selector_meta(Some(&sel));
}

impl ElementCore {
    pub(crate) fn push_data_attr(&mut self, key: Arc<str>, value: Option<Arc<str>>) {
        self.override_mask.extra |= OVERRIDE_SELECTOR_META;
        self.push_static_mod(crate::modifier::table_fn(move |tx, node| {
            upsert_data_attr(tx, node, &key, value.as_deref());
        }));
    }

    pub(crate) fn push_group_named(&mut self, name: Arc<str>) {
        self.override_mask.extra |= OVERRIDE_SELECTOR_META;
        self.push_static_mod(crate::modifier::table_fn(move |tx, node| {
            set_group_name(tx, node, &name);
        }));
    }

    pub(crate) fn push_peer_named(&mut self, name: Arc<str>) {
        self.override_mask.extra |= OVERRIDE_SELECTOR_META;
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
}
