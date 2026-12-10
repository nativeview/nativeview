//! Commits a style's staged state/responsive/container rules, lowering pending resources and
//! base-relative `border_shape` edits into interned row patches.

use std::sync::Arc;

use nativeview_store::{RowPatch, Transaction, TxCore};

use super::{PendingStylePatch, ShapeBase};
use crate::TypedStyle;


/// O(1) pointer-identity fast-path equality check for `Arc`-shared rule vectors.
#[inline]
pub(crate) fn arc_rules_eq<T: PartialEq>(a: &Option<Arc<Vec<T>>>, b: &Option<Arc<Vec<T>>>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => Arc::ptr_eq(x, y) || x == y,
        (None, None) => true,
        _ => false,
    }
}

/// `true` when `prev` committed the same staged rules as `next` and none of them resolves its
/// `border_shape` against a base shape that changed since.
pub(crate) fn staged_rules_unchanged<T: PartialEq>(
    prev: &TypedStyle,
    next: &TypedStyle,
    a: &Option<Arc<Vec<T>>>,
    b: &Option<Arc<Vec<T>>>,
    patch: impl Fn(&T) -> &PendingStylePatch,
) -> bool {
    arc_rules_eq(a, b)
        && (prev.shape_base() == next.shape_base()
            || !b.as_ref().is_some_and(|rules| rules.iter().any(|r| patch(r).depends_on_shape_base())))
}

pub(crate) fn commit_staged_rules<'p, Q: Copy + 'p, R>(
    tx: &mut Transaction<'_>,
    base: ShapeBase<'_>,
    rules: impl Iterator<Item = (Q, &'p PendingStylePatch)> + Clone,
    make: impl Fn(Q, RowPatch) -> R,
    commit: impl FnOnce(&mut TxCore<'_>, Arc<[R]>),
) {
    if rules.clone().any(|(_, p)| p.has_pending_resources() || p.depends_on_shape_base()) {
        tx.with_temp_resources(|scope| {
            let lowered = rules.map(|(q, p)| make(q, p.lower_into(base, scope))).collect();
            commit(&mut scope.tx(), lowered);
        });
    } else {
        commit(tx, rules.map(|(q, p)| make(q, p.patch.clone())).collect());
    }
}
