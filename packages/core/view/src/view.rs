//! Core [`View`] trait, type-erased [`AnyView`], remountable [`ChildrenFn`], and
//! [`AnchoredView<V>`] hot-patch anchor capture.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_reactive::{throw_error, Callback, CapturedError};

use crate::context::{ChildTarget, MountCx};
use crate::node::Text;

/// A mountable UI description emitting zero or more `NodeStore` nodes or dynamic regions into
/// `target`.
pub trait View: Sized {
    /// Mounts this view into `target` using `cx`.
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>);
}

type MountViewFn = Box<dyn FnOnce(&mut MountCx<'_>, &mut ChildTarget<'_>)>;

enum AnyViewInner {
    Empty,
    List(Vec<AnyView>),
    Boxed(MountViewFn),
}

/// Type-erased [`View`] with zero-vtable fast paths for empty views and flat child lists.
pub struct AnyView {
    inner: AnyViewInner,
}

impl AnyView {
    /// Wraps any `'static` [`View`] into an [`AnyView`] (an [`AnyView`] passes through unboxed,
    /// so an empty one stays [`Self::is_empty`]).
    pub fn new<V: View + 'static>(view: V) -> Self {
        let mut slot = Some(view);
        if let Some(any) = (&mut slot as &mut dyn std::any::Any).downcast_mut::<Option<AnyView>>() {
            return any.take().unwrap_or_else(Self::empty);
        }
        let Some(view) = slot else {
            return Self::empty();
        };
        Self {
            inner: AnyViewInner::Boxed(Box::new(move |cx, target| view.mount(cx, target))),
        }
    }

    /// Empty no-op [`AnyView`] (zero allocations, zero `funcref` vtable).
    #[inline]
    pub const fn empty() -> Self {
        Self {
            inner: AnyViewInner::Empty,
        }
    }

    /// Returns `true` for a view that mounts nothing ([`Self::empty`] or an empty list).
    #[inline]
    pub const fn is_empty(&self) -> bool {
        matches!(self.inner, AnyViewInner::Empty)
    }

    /// Wraps a flat list of [`AnyView`] children without boxing a per-tuple closure or vtable.
    #[inline]
    pub fn from_vec(views: Vec<AnyView>) -> Self {
        if views.is_empty() {
            Self::empty()
        } else {
            Self {
                inner: AnyViewInner::List(views),
            }
        }
    }
}

impl View for AnyView {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        match self.inner {
            AnyViewInner::Empty => {}
            AnyViewInner::List(views) => {
                for child in views {
                    if cx.scope_is_faulted() {
                        return;
                    }
                    child.mount(cx, target);
                }
            }
            AnyViewInner::Boxed(mount_fn) => mount_fn(cx, target),
        }
    }
}

/// Convenience conversion into [`AnyView`].
pub trait IntoAnyView {
    /// Type-erases `self` into an [`AnyView`].
    fn into_any_view(self) -> AnyView;
}

impl<V: View + 'static> IntoAnyView for V {
    #[inline]
    fn into_any_view(self) -> AnyView {
        AnyView::new(self)
    }
}

/// Cloneable factory producing a fresh [`AnyView`] on demand for conditionally mounted or
/// remounted children (e.g. `Dialog`, `Sheet`, `Dropdown`, `Disclosure`, `Tooltip`, `Tabs`).
#[derive(Clone)]
pub struct ChildrenFn {
    render: Rc<dyn Fn() -> AnyView>,
}

impl ChildrenFn {
    /// Wraps a repeatable render closure `Fn() -> V` into [`ChildrenFn`].
    pub fn new<V: View + 'static>(f: impl Fn() -> V + 'static) -> Self {
        Self {
            render: Rc::new(move || AnyView::new(f())),
        }
    }

    /// Empty no-op [`ChildrenFn`] sharing a single function pointer across all callers.
    pub fn empty() -> Self {
        fn empty_view() -> AnyView {
            AnyView::empty()
        }
        Self {
            render: Rc::new(empty_view),
        }
    }

    /// Invokes the child factory to produce a fresh [`AnyView`].
    #[inline]
    pub fn call(&self) -> AnyView {
        (self.render)()
    }
}

impl From<Callback<(), AnyView>> for ChildrenFn {
    #[inline]
    fn from(cb: Callback<(), AnyView>) -> Self {
        Self {
            render: Rc::new(move || cb.try_call(()).unwrap_or_else(AnyView::empty)),
        }
    }
}

impl View for ChildrenFn {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.call().mount(cx, target);
    }
}

/// Zero-overhead lazy child closure emitted by `view!` for component `{ ... }` bodies.
///
/// Implements [`View`] for any `FnOnce() -> V + 'static` (so move-only `AnyView` / `String`
/// children work effortlessly) AND implements [`IntoChildrenFn`] whenever `F: Fn() -> V + 'static`
/// (so repeatable `ChildrenFn` slots work with identical `Comp { ... }` syntax!).
pub struct LazyChildren<F>(pub F);

impl<F> LazyChildren<F> {
    /// Wraps a lazy child-builder closure `f`.
    #[inline]
    pub const fn new(f: F) -> Self {
        Self(f)
    }
}

impl<V: View + 'static, F: FnOnce() -> V + 'static> View for LazyChildren<F> {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        (self.0)().mount(cx, target);
    }
}

/// Disjoint marker types for [`IntoChildrenFn`].
pub mod children_markers {
    use core::marker::PhantomData;

    /// Marker for identity `ChildrenFn -> ChildrenFn` conversions.
    pub struct IdentityMarker;
    /// Marker for `Callback<(), AnyView>` conversions.
    pub struct CallbackMarker;
    /// Marker for repeatable `Fn() -> V` closures.
    pub struct FnViewMarker<V>(PhantomData<fn() -> V>);
    /// Marker for repeatable `LazyChildren<F>` wrappers.
    pub struct LazyChildrenMarker<V>(PhantomData<fn() -> V>);
}

/// Ergonomic conversion into [`ChildrenFn`] from [`ChildrenFn`], `Callback<(), AnyView>`,
/// repeatable `Fn() -> V` closures, and `view!`-emitted [`LazyChildren`].
pub trait IntoChildrenFn<M> {
    /// Converts `self` into a repeatable [`ChildrenFn`].
    fn into_children_fn(self) -> ChildrenFn;
}

impl IntoChildrenFn<children_markers::IdentityMarker> for ChildrenFn {
    #[inline]
    fn into_children_fn(self) -> ChildrenFn {
        self
    }
}

impl IntoChildrenFn<children_markers::CallbackMarker> for Callback<(), AnyView> {
    #[inline]
    fn into_children_fn(self) -> ChildrenFn {
        ChildrenFn::from(self)
    }
}

impl<V: View + 'static, F: Fn() -> V + 'static> IntoChildrenFn<children_markers::FnViewMarker<V>>
    for F
{
    #[inline]
    fn into_children_fn(self) -> ChildrenFn {
        ChildrenFn::new(self)
    }
}

impl<V: View + 'static, F: Fn() -> V + 'static>
    IntoChildrenFn<children_markers::LazyChildrenMarker<V>> for LazyChildren<F>
{
    #[inline]
    fn into_children_fn(self) -> ChildrenFn {
        ChildrenFn::new(self.0)
    }
}

/// Always-compiled anchor wrapper capturing the first root [`nativeview_store::NodeId`] emitted
/// by `inner` and registering it in `HotPatchIndex` under `key`.
///
/// Compiles to a zero-cost inline no-op registration when `not(feature = "hot-reload")`.
pub struct AnchoredView<V> {
    /// Collision-free `xxh64` template identity key registered in `HotPatchIndex`.
    pub key: u64,
    /// Wrapped inner view whose first mounted node is anchored under `key`.
    pub inner: V,
}

impl<V> AnchoredView<V> {
    /// Wraps `inner` with hot-patch anchor key `key`.
    #[inline]
    pub const fn new(key: u64, inner: V) -> Self {
        Self { key, inner }
    }
}

impl<V: View> View for AnchoredView<V> {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        #[cfg(feature = "hot-reload")]
        {
            let mut captured = None;
            target.with_anchor_capture(&mut captured, |sub| {
                self.inner.mount(cx, sub);
            });
            if let Some(node) = captured {
                cx.register_hot_patch_anchor(node, self.key);
            }
        }
        #[cfg(not(feature = "hot-reload"))]
        {
            let _ = self.key;
            self.inner.mount(cx, target);
        }
    }
}

// ===========================================================================
// Standard View Impls
// ===========================================================================

impl View for () {
    #[inline]
    fn mount(self, _cx: &mut MountCx<'_>, _target: &mut ChildTarget<'_>) {}
}

impl View for &'static str {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        Text(self).mount(cx, target);
    }
}

impl View for String {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        Text(self).mount(cx, target);
    }
}

impl View for Cow<'static, str> {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        Text(self).mount(cx, target);
    }
}

impl<V: View> View for Option<V> {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        if let Some(v) = self {
            v.mount(cx, target);
        }
    }
}

impl<V: View, E: Into<CapturedError>> View for Result<V, E> {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        match self {
            Ok(v) => v.mount(cx, target),
            Err(err) => throw_error(err),
        }
    }
}

impl<V: View> View for Vec<V> {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        for item in self {
            if cx.scope_is_faulted() {
                return;
            }
            item.mount(cx, target);
        }
    }
}

macro_rules! impl_view_tuple {
    ($(($idx:tt, $T:ident)),+ $(,)?) => {
        impl<$($T: View),+> View for ($($T,)+) {
            fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
                $(
                    if cx.scope_is_faulted() {
                        return;
                    }
                    self.$idx.mount(cx, target);
                )+
            }
        }
    };
}

impl_view_tuple!((0, V0));
impl_view_tuple!((0, V0), (1, V1));
impl_view_tuple!((0, V0), (1, V1), (2, V2));
impl_view_tuple!((0, V0), (1, V1), (2, V2), (3, V3));
impl_view_tuple!((0, V0), (1, V1), (2, V2), (3, V3), (4, V4));
impl_view_tuple!((0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5));
impl_view_tuple!((0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5), (6, V6));
impl_view_tuple!(
    (0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5), (6, V6), (7, V7)
);
impl_view_tuple!(
    (0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5), (6, V6), (7, V7), (8, V8)
);
impl_view_tuple!(
    (0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5), (6, V6), (7, V7),
    (8, V8), (9, V9)
);
impl_view_tuple!(
    (0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5), (6, V6), (7, V7),
    (8, V8), (9, V9), (10, V10)
);
impl_view_tuple!(
    (0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5), (6, V6), (7, V7),
    (8, V8), (9, V9), (10, V10), (11, V11)
);
impl_view_tuple!(
    (0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5), (6, V6), (7, V7),
    (8, V8), (9, V9), (10, V10), (11, V11), (12, V12)
);
impl_view_tuple!(
    (0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5), (6, V6), (7, V7),
    (8, V8), (9, V9), (10, V10), (11, V11), (12, V12), (13, V13)
);
impl_view_tuple!(
    (0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5), (6, V6), (7, V7),
    (8, V8), (9, V9), (10, V10), (11, V11), (12, V12), (13, V13), (14, V14)
);
impl_view_tuple!(
    (0, V0), (1, V1), (2, V2), (3, V3), (4, V4), (5, V5), (6, V6), (7, V7),
    (8, V8), (9, V9), (10, V10), (11, V11), (12, V12), (13, V13), (14, V14), (15, V15)
);
