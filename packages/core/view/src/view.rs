//! Core [`View`] trait, type-erased [`AnyView`], remountable [`ChildrenFn`], and
//! [`AnchoredView<V>`] hot-patch anchor capture.

use core::marker::PhantomData;
use std::borrow::Cow;
use std::rc::Rc;

use nativeview_reactive::{throw_error, Callback, CapturedError};

use crate::context::{ChildTarget, MountCx};
use crate::node::{text_child, Text, TextView};
use crate::origins::WrittenBy;
use crate::prop::IntoTextProp;

/// A mountable UI description emitting zero or more `NodeStore` nodes or dynamic regions into
/// `target`.
pub trait View: Sized {
    /// Compile-time staticity guarantee: `true` only when this view (and its entire subtree)
    /// produces purely static markup with zero event handlers, reactive closures, signals,
    /// or dynamic control-flow regions.
    ///
    /// Defaults to `false` for safety; pure static leaf views (`()`, `&'static str`, `String`,
    /// `Cow<'static, str>`) set it to `true`, and `view!` / `#[component]` propagate it
    /// automatically as the conjunction of all children, props, and modifiers.
    const IS_STATIC: bool = false;

    /// Mounts this view into `target` using `cx`.
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>);
}

/// Zero-sized compile-time staticity witness used by `view!` and `#[component]` to propagate
/// [`View::IS_STATIC`] through monomorphization-firewall views (`Node`, `LeafNode`, `TextView`,
/// `AnyView`) on stable Rust without `generic_const_exprs`.
pub trait StaticWitness {
    /// `true` iff every constituent expression witnessed by this type is statically pure.
    const IS_STATIC: bool;
}

/// Witness proving a view or expression is statically pure (`true`).
#[derive(Debug, Clone, Copy, Default)]
pub struct StaticTrue;

impl StaticWitness for StaticTrue {
    const IS_STATIC: bool = true;
}

/// Witness marking a view or expression as dynamic / non-static (`false`).
#[derive(Debug, Clone, Copy, Default)]
pub struct StaticFalse;

impl StaticWitness for StaticFalse {
    const IS_STATIC: bool = false;
}

/// Conjunction witness evaluating to `A::IS_STATIC && B::IS_STATIC`.
pub struct StaticAnd<A, B>(PhantomData<fn() -> (A, B)>);

impl<A: StaticWitness, B: StaticWitness> StaticWitness for StaticAnd<A, B> {
    const IS_STATIC: bool = A::IS_STATIC && B::IS_STATIC;
}

/// Witness lifting any [`View`]'s compile-time [`View::IS_STATIC`] flag.
pub struct ViewWitness<V>(PhantomData<fn() -> V>);

impl<V: View> StaticWitness for ViewWitness<V> {
    const IS_STATIC: bool = V::IS_STATIC;
}

/// Witness lifting an [`IntoTextProp<M>`]'s compile-time [`IntoTextProp::IS_STATIC`] flag.
pub struct TextPropWitness<M, T>(PhantomData<fn() -> (M, T)>);

impl<M, T: IntoTextProp<M>> StaticWitness for TextPropWitness<M, T> {
    const IS_STATIC: bool = T::IS_STATIC;
}

/// Zero-cost transparent wrapper attaching a compile-time [`StaticWitness`] to any [`View`]
/// (`size_of::<WithStatic<V, W>>() == size_of::<V>()`).
#[repr(transparent)]
pub struct WithStatic<V, W> {
    /// Wrapped inner view.
    pub inner: V,
    _witness: PhantomData<fn() -> W>,
}

impl<V, W> WithStatic<V, W> {
    /// Wraps `inner` with compile-time staticity witness `W`.
    #[inline]
    pub const fn new(inner: V) -> Self {
        Self {
            inner,
            _witness: PhantomData,
        }
    }

    /// Unwraps and returns the inner view.
    #[inline]
    pub fn into_inner(self) -> V {
        self.inner
    }
}

impl<V: View, W: StaticWitness> View for WithStatic<V, W> {
    const IS_STATIC: bool = W::IS_STATIC;

    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        self.inner.mount(cx, target);
    }
}

/// Tags `inner` with compile-time staticity witness `_w` (zero runtime cost).
#[doc(hidden)]
#[inline]
pub fn tag_static<V: View, W: StaticWitness>(inner: V, _w: W) -> WithStatic<V, W> {
    WithStatic::new(inner)
}

/// Captures a [`ViewWitness<V>`] from a reference to `v` without moving it.
#[doc(hidden)]
#[inline]
pub const fn view_witness<V: View>(_: &V) -> ViewWitness<V> {
    ViewWitness(PhantomData)
}

/// Combines two [`StaticWitness`]es into their compile-time conjunction [`StaticAnd<A, B>`].
#[doc(hidden)]
#[inline]
pub fn and_witness<A: StaticWitness, B: StaticWitness>(_: A, _: B) -> StaticAnd<A, B> {
    StaticAnd(PhantomData)
}

/// Builds a [`TextView`] alongside its [`TextPropWitness<M, T>`] for `view!` staticity inference.
#[doc(hidden)]
#[inline]
#[crate::origins(callers)]
pub fn text_with_witness<M, T: IntoTextProp<M>>(content: T) -> (TextView, TextPropWitness<M, T>) {
    (Text(content), TextPropWitness(PhantomData))
}

/// Extracts the [`View`] return type from a `#[component]` render function item (0–16 args) so
/// `impl View for Component` computes `const IS_STATIC` from its `-> impl View` body automatically.
#[doc(hidden)]
pub trait FnViewReturn<Args> {
    /// Concrete return type of the render function.
    type Ret: View;
}

macro_rules! impl_fn_view_return {
    ($($A:ident),*) => {
        impl<$($A,)* R: View, F: FnOnce($($A,)*) -> R> FnViewReturn<($($A,)*)> for F {
            type Ret = R;
        }
    };
}

impl_fn_view_return!();
impl_fn_view_return!(A0);
impl_fn_view_return!(A0, A1);
impl_fn_view_return!(A0, A1, A2);
impl_fn_view_return!(A0, A1, A2, A3);
impl_fn_view_return!(A0, A1, A2, A3, A4);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5, A6);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5, A6, A7);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5, A6, A7, A8);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13, A14);
impl_fn_view_return!(A0, A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12, A13, A14, A15);

/// Evaluates `<F::Ret as View>::IS_STATIC` at compile time from a `#[component]` render fn item.
#[doc(hidden)]
#[inline]
pub const fn fn_view_is_static<Args, F: FnViewReturn<Args>>(_: &F) -> bool {
    <F::Ret as View>::IS_STATIC
}

/// Zero-overhead direct-mount [`View`] closure emitted by `view!`.
///
/// Mounts children directly into `MountCx` / `ChildTarget` without allocating intermediate
/// `Node`, `SmallVec<[AnyView; 4]>`, `Vec<AnyView>`, or per-child `AnyView` boxes.
pub struct ViewFn<F>(pub F);

impl<F: FnOnce(&mut MountCx<'_>, &mut ChildTarget<'_>)> ViewFn<F> {
    /// Constructs a [`ViewFn`] with higher-ranked `(&mut MountCx<'_>, &mut ChildTarget<'_>)`
    /// closure signature inference.
    #[inline]
    pub const fn new(f: F) -> Self {
        Self(f)
    }
}

impl<F: FnOnce(&mut MountCx<'_>, &mut ChildTarget<'_>)> View for ViewFn<F> {
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        (self.0)(cx, target);
    }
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
    ///
    /// What has no place of its own in the source, such as a string, leads to the caller.
    #[crate::origins(callers)]
    pub fn new<V: View + 'static>(view: V) -> Self {
        Self::written_by(WrittenBy::here(), view)
    }

    /// [`Self::new`] for a view that the engine passes on, whose caller is not where it was
    /// written.
    pub(crate) fn passed_on<V: View + 'static>(view: V) -> Self {
        Self::written_by(WrittenBy::PASSED_ON, view)
    }

    /// Wraps `view`. What has no place of its own leads to `by`.
    fn written_by<V: View + 'static>(by: WrittenBy, view: V) -> Self {
        let mut slot = Some(view);
        if let Some(any) = (&mut slot as &mut dyn std::any::Any).downcast_mut::<Option<AnyView>>() {
            return any.take().unwrap_or_else(Self::empty);
        }
        #[cfg(feature = "origins")]
        if let Some(any) = (&mut slot as &mut dyn std::any::Any)
            .downcast_mut::<Option<crate::origins::Placed<AnyView>>>()
        {
            return any.take().map_or_else(Self::empty, |placed| placed.view);
        }
        let Some(view) = slot else {
            return Self::empty();
        };
        Self {
            inner: AnyViewInner::Boxed(Box::new(move |cx, target| {
                let _writer = by.enter();
                view.mount(cx, target);
            })),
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

#[crate::origins(callers)]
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
    #[crate::origins(callers)]
    pub fn new<V: View + 'static>(f: impl Fn() -> V + 'static) -> Self {
        let by = WrittenBy::here();
        Self {
            render: Rc::new(move || AnyView::written_by(by, f())),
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
            render: Rc::new(move || cb.try_render(()).unwrap_or_else(AnyView::empty)),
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
    const IS_STATIC: bool = V::IS_STATIC;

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

#[crate::origins(callers)]
impl<V: View + 'static, F: Fn() -> V + 'static> IntoChildrenFn<children_markers::FnViewMarker<V>>
    for F
{
    #[inline]
    fn into_children_fn(self) -> ChildrenFn {
        ChildrenFn::new(self)
    }
}

#[crate::origins(callers)]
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
    const IS_STATIC: bool = V::IS_STATIC;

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
    const IS_STATIC: bool = true;

    #[inline]
    fn mount(self, _cx: &mut MountCx<'_>, _target: &mut ChildTarget<'_>) {}
}

impl View for &'static str {
    const IS_STATIC: bool = true;

    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        text_child(self).mount(cx, target);
    }
}

impl View for String {
    const IS_STATIC: bool = true;

    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        text_child(self).mount(cx, target);
    }
}

impl View for Cow<'static, str> {
    const IS_STATIC: bool = true;

    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        text_child(self).mount(cx, target);
    }
}

impl<V: View> View for Option<V> {
    const IS_STATIC: bool = V::IS_STATIC;

    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        if let Some(v) = self {
            v.mount(cx, target);
        }
    }
}

impl<V: View, E: Into<CapturedError>> View for Result<V, E> {
    const IS_STATIC: bool = V::IS_STATIC;

    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        match self {
            Ok(v) => v.mount(cx, target),
            Err(err) => throw_error(err),
        }
    }
}

impl<V: View> View for Vec<V> {
    const IS_STATIC: bool = V::IS_STATIC;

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
            const IS_STATIC: bool = $($T::IS_STATIC)&&+;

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
