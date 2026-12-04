//! Uniform, zero-module-coupling table attachment for Dioxus RSX (`nv_table`).
//!
//! Capability modules (`nativeview-svg`, `nativeview-canvas`, `nativeview-blur`, `nativeview-webview`, `nativeview-video`,
//! `nativeview-camera`, `nativeview-web-element`, `nativeview-web-html`, or any 3rd-party crate) implement
//! [`TableWriter`] or wrap a closure with [`table_attr_fn`] and pass it via `nv_table: ...`.
//! `NvMutationWriter` performs a single downcast to [`TableAttr`] and invokes
//! `TableWriter::write_to(tx, node_id)` directly on the live `NodeStore` transaction.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

use dioxus_core::{AttributeValue, IntoAttributeValue};
use nativeview_store::{NodeId, NvTable, TableSet, TableSlot, Transaction};

/// Attribute wire name recognized by [`crate::NvMutationWriter`] for extensible [`TableAttr`]s.
pub const NV_TABLE_ATTR: &str = "nv_table";

/// Trait implemented by capability crates and 3rd-party components to attach/update typed
/// `NodeStore` word tables directly inside a Dioxus commit transaction.
pub trait TableWriter: Any {
    /// Writes or updates one or more word tables on `node` inside `tx`.
    fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId);

    /// Optional cleanup invoked when the attribute is removed (`AttributeValue::None`).
    fn clear_from(&self, _tx: &mut Transaction<'_>, _node: NodeId) {}

    /// Whether `other` (same concrete writer type) would write identical state, letting Dioxus
    /// skip rewrites across renders. Closure writers cannot know and answer `false`.
    fn writes_same(&self, _other: &dyn TableWriter) -> bool {
        false
    }

    /// Primary [`TableSlot`] written by this writer, if single-table. Used by
    /// [`TableAttr::apply_diff`] to re-apply retained sibling writers (such as
    /// [`crate::TableListenerAttr`]) if another removed leaf detached that table.
    fn target_table(&self) -> Option<TableSlot> {
        None
    }

    /// Whether leaves of this concrete writer type compose additively (e.g.
    /// [`crate::TableListenerAttr`], whose `write_to` bitwise-ORs into `T::LISTENERS` and whose
    /// `clear_from` clears only its own bits). When `true`, [`TableAttr::apply_diff`] clears
    /// changed/removed `prev` leaves of this `TypeId` before re-applying `next` leaves so sibling
    /// bits stay intact across add/narrow/widen/remove updates.
    fn is_additive(&self) -> bool {
        false
    }
}

#[derive(Clone)]
pub(crate) struct TableLeaf {
    writer: Rc<dyn TableWriter>,
    kind_id: core::any::TypeId,
}

impl PartialEq for TableLeaf {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.writer, &other.writer)
            || (self.kind_id == other.kind_id && self.writer.writes_same(&*other.writer))
    }
}

#[derive(Clone)]
enum TableAttrRepr {
    Single(TableLeaf),
    Many(Rc<[TableLeaf]>),
}

/// Dioxus `IntoAttributeValue` payload carrying one or more composed [`TableWriter`] leaves into
/// RSX (`nv_table`).
#[derive(Clone)]
pub struct TableAttr {
    inner: TableAttrRepr,
}

impl TableAttr {
    #[inline]
    pub fn new<W: TableWriter>(writer: W) -> Self {
        Self {
            inner: TableAttrRepr::Single(TableLeaf {
                writer: Rc::new(writer),
                kind_id: core::any::TypeId::of::<W>(),
            }),
        }
    }

    /// Composes two [`TableAttr`] values into one flat leaf sequence (flattening nested `Many`s).
    ///
    /// Composed leaves with distinct concrete [`TableWriter`] types must target disjoint
    /// `NvTable`s so leaf-by-leaf diffing can retain unchanged leaves without overwriting or
    /// detaching a sibling leaf's table.
    pub fn chain(a: Self, b: Self) -> Self {
        Self::chain_non_empty(a, b, core::iter::empty())
    }

    /// Composes two optional [`TableAttr`] values, returning `None` when both are `None`, the
    /// present side unchanged when only one is `Some`, or [`Self::chain`] when both are `Some`.
    #[inline]
    pub fn chain_opt(a: Option<Self>, b: Option<Self>) -> Option<Self> {
        match (a, b) {
            (Some(a), Some(b)) => Some(Self::chain(a, b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    /// Composes zero or more optional [`TableAttr`] values into one flat [`TableAttr`] (flattening
    /// nested `Many`s).
    ///
    /// Returns `None` when all items are `None` and returns the sole present item unchanged with
    /// zero allocations when only one item is `Some`. When two or more items are `Some` (with up
    /// to 8 total leaves), builds a single `Rc<[TableLeaf]>` directly with one heap allocation.
    pub fn chain_all(attrs: impl IntoIterator<Item = Option<Self>>) -> Option<Self> {
        let mut iter = attrs.into_iter().flatten();
        let first = iter.next()?;
        let Some(second) = iter.next() else {
            return Some(first);
        };
        Some(Self::chain_non_empty(first, second, iter))
    }

    fn chain_non_empty(
        first: Self,
        second: Self,
        rest: impl Iterator<Item = Self>,
    ) -> Self {
        const STACK_CAP: usize = 8;
        let mut stack: [Option<TableLeaf>; STACK_CAP] = [const { None }; STACK_CAP];
        let mut stack_len = 0usize;
        let mut spill: Vec<TableLeaf> = Vec::new();

        let mut push_attr = |attr: Self| match attr.inner {
            TableAttrRepr::Single(leaf) => {
                if spill.is_empty() && stack_len < STACK_CAP {
                    stack[stack_len] = Some(leaf);
                    stack_len += 1;
                } else {
                    if spill.is_empty() {
                        spill.reserve(STACK_CAP + 2);
                        for slot in &mut stack[..stack_len] {
                            if let Some(prev) = slot.take() {
                                spill.push(prev);
                            }
                        }
                    }
                    spill.push(leaf);
                }
            }
            TableAttrRepr::Many(leaves) => {
                if spill.is_empty() && stack_len + leaves.len() <= STACK_CAP {
                    for leaf in leaves.iter() {
                        stack[stack_len] = Some(leaf.clone());
                        stack_len += 1;
                    }
                } else {
                    if spill.is_empty() {
                        spill.reserve(stack_len + leaves.len() + 2);
                        for slot in &mut stack[..stack_len] {
                            if let Some(prev) = slot.take() {
                                spill.push(prev);
                            }
                        }
                    }
                    spill.extend(leaves.iter().cloned());
                }
            }
        };

        push_attr(first);
        push_attr(second);
        for attr in rest {
            push_attr(attr);
        }

        let rc_leaves: Rc<[TableLeaf]> = if spill.is_empty() {
            Rc::from_iter(
                stack
                    .into_iter()
                    .take(stack_len)
                    .map(|slot| slot.unwrap_or_else(|| unreachable!())),
            )
        } else {
            Rc::from(spill)
        };
        Self {
            inner: TableAttrRepr::Many(rc_leaves),
        }
    }

    #[inline]
    pub(crate) fn leaves(&self) -> &[TableLeaf] {
        match &self.inner {
            TableAttrRepr::Single(leaf) => core::slice::from_ref(leaf),
            TableAttrRepr::Many(leaves) => leaves,
        }
    }

    #[inline]
    pub fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        for leaf in self.leaves() {
            leaf.writer.write_to(tx, node);
        }
    }

    #[inline]
    pub fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
        for leaf in self.leaves().iter().rev() {
            leaf.writer.clear_from(tx, node);
        }
    }

    /// Re-applies any leaf targeting a table in `detached` (called after a sibling attribute's
    /// `clear_from` detached a shared table so retained writers such as `TableListenerAttr<T>` do
    /// not lose their subscriptions).
    #[inline]
    pub(crate) fn reapply_for_detached(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        detached: TableSet,
    ) {
        if detached.raw() == 0 {
            return;
        }
        for leaf in self.leaves() {
            if leaf
                .writer
                .target_table()
                .is_some_and(|slot| detached.contains(slot))
            {
                leaf.writer.write_to(tx, node);
            }
        }
    }

    /// Diffs `prev` against `next` leaf-by-leaf by concrete writer `TypeId`:
    /// - Calls `clear_from` on every `prev` leaf whose `kind_id` is absent in `next` (no stale
    ///   table leaks; zero spurious detach churn on retained leaves) and on changed additive leaf
    ///   groups (`TableListenerAttr<T>`) before re-applying their `next` leaves.
    /// - Tracks any tables detached by `clear_from` and re-applies retained leaves targeting those
    ///   tables so sibling removal never wipes retained `TableListenerAttr<T>` subscriptions.
    /// - Skips `write_to` on unchanged non-detached leaves.
    ///
    /// Returns `true` when `next` differed from `prev` and was applied.
    pub(crate) fn apply_diff(
        prev: Option<&Self>,
        next: &Self,
        tx: &mut Transaction<'_>,
        node: NodeId,
    ) -> bool {
        let Some(prev) = prev else {
            next.write_to(tx, node);
            return true;
        };
        if prev == next {
            return false;
        }
        let prev_leaves = prev.leaves();
        let next_leaves = next.leaves();
        let tables_before = tx.store().node_tables(node);

        for old in prev_leaves.iter().rev() {
            let absent_in_next = !next_leaves.iter().any(|n| n.kind_id == old.kind_id);
            if absent_in_next
                || (old.writer.is_additive()
                    && !leaves_of_kind_equal(prev_leaves, next_leaves, old.kind_id))
            {
                old.writer.clear_from(tx, node);
            }
        }

        let detached_tables = TableSet(tables_before.raw() & !tx.store().node_tables(node).raw());

        for new in next_leaves {
            let table_detached = detached_tables.raw() != 0
                && new
                    .writer
                    .target_table()
                    .is_some_and(|slot| detached_tables.contains(slot));
            if new.writer.is_additive() {
                if table_detached || !leaves_of_kind_equal(prev_leaves, next_leaves, new.kind_id) {
                    new.writer.write_to(tx, node);
                }
                continue;
            }
            let unique_in_next = next_leaves.iter().filter(|n| n.kind_id == new.kind_id).count() == 1;
            let unique_equal_in_prev = !table_detached
                && unique_in_next
                && prev_leaves.iter().filter(|o| o.kind_id == new.kind_id).count() == 1
                && prev_leaves
                    .iter()
                    .find(|o| o.kind_id == new.kind_id)
                    .is_some_and(|o| o == new);
            if !unique_equal_in_prev {
                new.writer.write_to(tx, node);
            }
        }
        true
    }
}

#[inline]
fn leaves_of_kind_equal(
    prev: &[TableLeaf],
    next: &[TableLeaf],
    kind_id: core::any::TypeId,
) -> bool {
    let mut p = prev.iter().filter(|l| l.kind_id == kind_id);
    let mut n = next.iter().filter(|l| l.kind_id == kind_id);
    loop {
        match (p.next(), n.next()) {
            (Some(a), Some(b)) if a == b => continue,
            (None, None) => return true,
            _ => return false,
        }
    }
}

impl std::fmt::Debug for TableAttr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.inner {
            TableAttrRepr::Single(_) => f.write_str("TableAttr(..)"),
            TableAttrRepr::Many(leaves) => write!(f, "TableAttr(Many({}))", leaves.len()),
        }
    }
}

impl PartialEq for TableAttr {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (&self.inner, &other.inner) {
            (TableAttrRepr::Many(a), TableAttrRepr::Many(b)) if Rc::ptr_eq(a, b) => true,
            _ => self.leaves() == other.leaves(),
        }
    }
}

impl IntoAttributeValue for TableAttr {
    #[inline]
    fn into_value(self) -> AttributeValue {
        AttributeValue::Any(Rc::new(self))
    }
}

struct FnTableWriter<F>(F);

impl<F> TableWriter for FnTableWriter<F>
where
    F: Fn(&mut Transaction<'_>, NodeId) + 'static,
{
    #[inline]
    fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.0)(tx, node);
    }
}

/// Wraps a closure `Fn(&mut Transaction<'_>, NodeId)` into an RSX-ready [`TableAttr`].
#[inline]
pub fn table_attr_fn<F>(f: F) -> TableAttr
where
    F: Fn(&mut Transaction<'_>, NodeId) + 'static,
{
    TableAttr::new(FnTableWriter(f))
}

struct FnClearTableWriter<W, C> {
    write: W,
    clear: C,
}

impl<W, C> TableWriter for FnClearTableWriter<W, C>
where
    W: Fn(&mut Transaction<'_>, NodeId) + 'static,
    C: Fn(&mut Transaction<'_>, NodeId) + 'static,
{
    #[inline]
    fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.write)(tx, node);
    }

    #[inline]
    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.clear)(tx, node);
    }
}

/// Value-keyed writer for one table `T`: equal values across renders skip the rewrite, and
/// removing the attribute detaches `T`.
struct ValueTableWriter<T, V> {
    value: V,
    write: fn(&mut Transaction<'_>, NodeId, &V),
    table: PhantomData<fn() -> T>,
}

impl<T: NvTable, V: PartialEq + 'static> TableWriter for ValueTableWriter<T, V> {
    #[inline]
    fn write_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        (self.write)(tx, node, &self.value);
    }

    #[inline]
    fn clear_from(&self, tx: &mut Transaction<'_>, node: NodeId) {
        tx.detach::<T>(node);
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "type-erased Dioxus attribute diff: one downcast per changed `nv_table` attribute, after the writer TypeIds matched (never per node)"
    )]
    fn writes_same(&self, other: &dyn TableWriter) -> bool {
        (other as &dyn Any)
            .downcast_ref::<Self>()
            .is_some_and(|o| o.value == self.value && std::ptr::fn_addr_eq(o.write, self.write))
    }

    #[inline]
    fn target_table(&self) -> Option<TableSlot> {
        Some(T::slot())
    }
}

/// RSX-ready [`TableAttr`] writing `value` into table `T` via `write`. Unlike closure writers it
/// is compared by value (no rewrite when unchanged) and detaches `T` when the attribute is
/// removed, e.g. `nv_table: table_attr::<Motion, _>(specs, |tx, n, s| write_transitions(tx, n, s))`.
#[inline]
pub fn table_attr<T: NvTable, V: PartialEq + 'static>(
    value: V,
    write: fn(&mut Transaction<'_>, NodeId, &V),
) -> TableAttr {
    TableAttr::new(ValueTableWriter::<T, V> { value, write, table: PhantomData })
}

/// Wraps paired `(write, clear)` closures into an RSX-ready [`TableAttr`] that cleans up its
/// table state when replaced or removed.
#[inline]
pub fn table_attr_fn_with_clear<W, C>(write: W, clear: C) -> TableAttr
where
    W: Fn(&mut Transaction<'_>, NodeId) + 'static,
    C: Fn(&mut Transaction<'_>, NodeId) + 'static,
{
    TableAttr::new(FnClearTableWriter { write, clear })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn chain_all_handles_empty_single_nested_and_spill_above_stack_cap() {
        assert!(TableAttr::chain_all([None, None]).is_none());

        let single = TableAttr::chain_all([None, Some(table_attr_fn(|_, _| {})), None])
            .expect("sole Some");
        assert_eq!(single.leaves().len(), 1);

        let a = table_attr_fn(|_, _| {});
        let b = table_attr_fn(|_, _| {});
        let c = table_attr_fn(|_, _| {});
        let flat = TableAttr::chain_all([Some(a), None, Some(b), Some(c)]).expect("3 leaves");
        assert_eq!(flat.leaves().len(), 3);

        // Nested Many + spill beyond 8 leaves preserves exact order and fires every leaf.
        let calls = Rc::new(Cell::new(0usize));
        let make = |c: &Rc<Cell<usize>>| {
            let c = Rc::clone(c);
            table_attr_fn(move |_, _| c.set(c.get() + 1))
        };
        let nested = TableAttr::chain(make(&calls), make(&calls));
        let many: Vec<Option<TableAttr>> = core::iter::once(Some(nested))
            .chain((0..9).map(|_| Some(make(&calls))))
            .collect();
        let spilled = TableAttr::chain_all(many).expect("11 leaves");
        assert_eq!(spilled.leaves().len(), 11);

        let mut store = nativeview_store::NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        spilled.write_to(&mut tx, n);
        assert_eq!(calls.get(), 11);
    }
}
