//! Zero-per-row-signal keyed list reconciler ([`ForKeyed`]) where each item is its own key.

use core::hash::Hash;
use core::marker::PhantomData;
use core::ops::Range;
use core::panic::Location;

use nativeview_reactive::{ReadSignal, ScopeId};

use super::range::ForKeyedRange;
use super::retain::RetainPolicy;
use super::rows::{RetainFactory, RowHooks, make_retain_factory, mount_keyed};
use crate::context::{ChildTarget, MountCx};
use crate::prop::{IntoProp, Prop};
use crate::view::View;

/// Zero-per-row-signal keyed list where `key == item` (`K: Eq + Hash + Clone`).
///
/// Ideal for lists of IDs, handles, or virtualized windows (see [`ForKeyed::range`]). Shares
/// [`crate::For`]'s reconciliation, including [`ForKeyed::retain`].
pub struct ForKeyed<K: 'static, VF, V> {
    each: Prop<Vec<K>>,
    render_row: VF,
    retain: Option<RetainFactory<K, ()>>,
    place: &'static Location<'static>,
    _marker: PhantomData<fn() -> V>,
}

impl<K, VF, V> ForKeyed<K, VF, V>
where
    K: Eq + Hash + Clone + 'static,
    VF: Fn(K) -> V + 'static,
    V: View + 'static,
{
    /// Creates a keyed list reconciler mounting `render_row(key)` once per unique key in `each`.
    #[track_caller]
    #[inline]
    pub fn new<M>(each: impl IntoProp<Vec<K>, M>, render_row: VF) -> Self {
        Self {
            each: each.into_prop(),
            render_row,
            retain: None,
            place: Location::caller(),
            _marker: PhantomData,
        }
    }

    /// Signal-backed variant borrowing `&[K]` with zero `Vec<K>` clone during reconciliation.
    #[track_caller]
    #[inline]
    pub fn from_signal(each: impl Into<ReadSignal<Vec<K>>>, render_row: VF) -> Self {
        Self {
            each: Prop::Signal(each.into()),
            render_row,
            retain: None,
            place: Location::caller(),
            _marker: PhantomData,
        }
    }

    /// Keeps rows whose key leaves the list mounted but hidden; see [`crate::For::retain`].
    #[inline]
    #[must_use]
    pub fn retain(mut self, policy: RetainPolicy) -> Self {
        self.retain = Some(make_retain_factory(policy));
        self
    }
}

impl<VF, V> ForKeyed<usize, VF, V>
where
    VF: Fn(usize) -> V + 'static,
    V: View + 'static,
{
    /// Zero-`Vec` range-based keyed list ideal for `VirtualList` `start..end` windows!
    #[track_caller]
    #[inline]
    pub fn range<M>(range: impl IntoProp<Range<usize>, M>, render_row: VF) -> ForKeyedRange<VF, V> {
        ForKeyedRange {
            range: range.into_prop(),
            render_row,
            place: Location::caller(),
            _marker: PhantomData,
        }
    }
}

struct KeyedHooks<VF>(VF);

impl<K, VF, V> RowHooks<K, ()> for KeyedHooks<VF>
where
    K: Clone,
    VF: Fn(K) -> V,
    V: View,
{
    type Extra = ();
    type View = V;

    #[inline]
    fn prepare(&self, _scope: ScopeId, _item: ()) {}

    #[inline]
    fn render(&self, key: &K, _extra: &()) -> V {
        (self.0)(key.clone())
    }

    #[inline]
    fn reuse(&self, _extra: &(), _item: ()) {}
}

impl<K, VF, V> View for ForKeyed<K, VF, V>
where
    K: Eq + Hash + Clone + 'static,
    VF: Fn(K) -> V + 'static,
    V: View + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        mount_keyed(
            cx,
            target,
            self.place,
            self.each,
            self.retain,
            |rows, keys: &[K]| {
                for (idx, key) in keys.iter().enumerate() {
                    rows.stage(idx, key.clone(), || ());
                }
            },
            KeyedHooks(self.render_row),
        );
    }
}
