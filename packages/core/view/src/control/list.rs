//! Keyed list reconciler with one row signal per key ([`For`]).

use core::hash::Hash;
use core::marker::PhantomData;
use core::panic::Location;

use nativeview_reactive::{LocalSignal, ReadSignal, ScopeId};

use super::retain::RetainPolicy;
use super::rows::{RetainFactory, RowHooks, Staged, make_retain_factory, mount_keyed};
use crate::context::{ChildTarget, MountCx};
use crate::prop::{IntoProp, Prop};
use crate::view::View;

#[inline]
fn update_row_signal<T: Clone + 'static>(
    sig: LocalSignal<T>,
    next_item: &T,
    compare_eq: Option<fn(&T, &T) -> bool>,
) {
    let changed = match compare_eq {
        Some(eq_fn) => sig.with_untracked(|cur| !eq_fn(cur, next_item)),
        None => true,
    };
    if changed {
        let _ = sig.try_set(next_item.clone());
    }
}

/// Keyed list creating one [`LocalSignal<T>`] per live key and passing a `Copy`
/// [`ReadSignal<T>`] to `render_row`.
///
/// - [`For::new`] updates live rows via `set_if_changed` (requires `T: PartialEq`).
/// - [`For::new_uncompared`] updates live rows via `set` unconditionally (no `PartialEq` bound).
/// - Duplicate keys in a batch are deduplicated (first wins; debug-warned in debug builds).
/// - Reorders move the existing rows; an unchanged order touches no child list. Steady-state
///   updates allocate nothing.
/// - Rows whose key leaves the list are disposed, unless [`For::retain`] keeps them mounted but
///   hidden so they re-enter without being mounted again.
pub struct For<T: 'static, K, KF, VF, V> {
    each: Prop<Vec<T>>,
    key_fn: KF,
    render_row: VF,
    compare_eq: Option<fn(&T, &T) -> bool>,
    retain: Option<RetainFactory<K, LocalSignal<T>>>,
    place: &'static Location<'static>,
    _marker: PhantomData<fn() -> (K, V)>,
}

impl<T, K, KF, VF, V> For<T, K, KF, VF, V>
where
    T: PartialEq + Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    KF: Fn(&T) -> K + 'static,
    VF: Fn(ReadSignal<T>) -> V + 'static,
    V: View + 'static,
{
    /// Creates a keyed list updating matched rows via equality comparison (`set_if_changed`).
    #[track_caller]
    #[inline]
    pub fn new<M>(each: impl IntoProp<Vec<T>, M>, key_fn: KF, render_row: VF) -> Self {
        Self::with_compare(each.into_prop(), key_fn, render_row, Some(|a, b| a == b))
    }

    /// Creates a keyed list directly backed by a [`ReadSignal<Vec<T>>`] (or `Signal<Vec<T>>`),
    /// borrowing `&[T]` during reconciliation with zero `Vec<T>` cloning.
    #[track_caller]
    #[inline]
    pub fn from_signal(each: impl Into<ReadSignal<Vec<T>>>, key_fn: KF, render_row: VF) -> Self {
        Self::with_compare(
            Prop::Signal(each.into()),
            key_fn,
            render_row,
            Some(|a, b| a == b),
        )
    }
}

impl<T, K, KF, VF, V> For<T, K, KF, VF, V>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    KF: Fn(&T) -> K + 'static,
    VF: Fn(ReadSignal<T>) -> V + 'static,
    V: View + 'static,
{
    #[track_caller]
    #[inline]
    fn with_compare(
        each: Prop<Vec<T>>,
        key_fn: KF,
        render_row: VF,
        compare_eq: Option<fn(&T, &T) -> bool>,
    ) -> Self {
        Self {
            each,
            key_fn,
            render_row,
            compare_eq,
            retain: None,
            place: Location::caller(),
            _marker: PhantomData,
        }
    }

    /// Creates a keyed list for `!PartialEq` item types (updates matched rows unconditionally).
    #[track_caller]
    #[inline]
    pub fn new_uncompared<M>(each: impl IntoProp<Vec<T>, M>, key_fn: KF, render_row: VF) -> Self {
        Self::with_compare(each.into_prop(), key_fn, render_row, None)
    }

    /// Signal-backed variant of [`Self::new_uncompared`] borrowing `&[T]` with zero `Vec<T>` clone.
    #[track_caller]
    #[inline]
    pub fn from_signal_uncompared(
        each: impl Into<ReadSignal<Vec<T>>>,
        key_fn: KF,
        render_row: VF,
    ) -> Self {
        Self::with_compare(Prop::Signal(each.into()), key_fn, render_row, None)
    }

    /// Keeps rows whose key leaves the list mounted but hidden, up to `policy.max_hidden`.
    ///
    /// A hidden row is detached from the tree, so it takes no part in layout, paint, hit testing,
    /// focus order, accessibility, or find-in-page, and its scope is suspended, so its effects do
    /// no work. When its key returns, the row is moved back into position, receives the current
    /// item, and runs the effects that became dirty while hidden once; nested state (signals,
    /// `FlatState`, scroll offsets) is kept. Beyond `max_hidden`, and on OS memory pressure, the
    /// least recently hidden rows are disposed.
    ///
    /// Use it for lists whose items are filtered, sorted, or paged out of a stable set, such as a
    /// catalog behind filter chips: toggling a filter then shows and hides existing rows instead
    /// of mounting and disposing them. Rows that embed documents (iframes, web views) reload them
    /// when re-shown, as detaching from the tree does on the web. Has no effect on a static
    /// `each`.
    ///
    /// ```rust
    /// use nativeview_reactive::Signal;
    /// use nativeview_view::{For, Node, RetainPolicy, Text};
    ///
    /// # nativeview_tables::tables::register_core_tables();
    /// # let mut surface = nativeview_view::ReactiveSurface::new(
    /// #     nativeview_abi::SurfaceId::from_raw_or_null(1), || {
    /// let visible = Signal::new(vec![1u32, 2, 3]);
    /// Node::new().child(
    ///     For::from_signal(visible, |id| *id, |id| Node::new().child(Text(move || format!("Item {}", id.get()))))
    ///         .retain(RetainPolicy::new(512)),
    /// )
    /// # });
    /// # surface.reconcile(nativeview_abi::FrameId(1));
    /// ```
    #[inline]
    #[must_use]
    pub fn retain(mut self, policy: RetainPolicy) -> Self {
        self.retain = Some(make_retain_factory(policy));
        self
    }
}

struct ForHooks<T: 'static, VF> {
    render_row: VF,
    compare_eq: Option<fn(&T, &T) -> bool>,
}

impl<T, K, VF, V> RowHooks<K, T> for ForHooks<T, VF>
where
    T: Clone + 'static,
    VF: Fn(ReadSignal<T>) -> V,
    V: View,
{
    type Extra = LocalSignal<T>;
    type View = V;

    #[inline]
    fn prepare(&self, scope: ScopeId, item: T) -> LocalSignal<T> {
        LocalSignal::new_in_scope(scope, item)
    }

    #[inline]
    fn render(&self, _key: &K, sig: &LocalSignal<T>) -> V {
        (self.render_row)(sig.read_only())
    }

    #[inline]
    fn reuse(&self, sig: &LocalSignal<T>, item: T) {
        update_row_signal(*sig, &item, self.compare_eq);
    }
}

impl<T, K, KF, VF, V> View for For<T, K, KF, VF, V>
where
    T: Clone + 'static,
    K: Eq + Hash + Clone + 'static,
    KF: Fn(&T) -> K + 'static,
    VF: Fn(ReadSignal<T>) -> V + 'static,
    V: View + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let key_fn = self.key_fn;
        let compare_eq = self.compare_eq;
        mount_keyed(
            cx,
            target,
            self.place,
            self.each,
            self.retain,
            move |rows, items: &[T]| {
                for (idx, item) in items.iter().enumerate() {
                    if let Staged::Matched(old) = rows.stage(idx, key_fn(item), || item.clone()) {
                        update_row_signal(rows.row(old).extra, item, compare_eq);
                    }
                }
            },
            ForHooks {
                render_row: self.render_row,
                compare_eq,
            },
        );
    }
}
