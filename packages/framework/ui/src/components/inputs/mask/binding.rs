//! Controlled text bindings that keep shared-handle writes at the prop boundary.

use nativeview_reactive::{
    CopyProp, FieldSignal, FlatStr, LocalSignal, Memo, ReadSignal, SharedAtomHandle, SharedSignal,
    SharedSignalHandle, Signal, untrack,
};
use nativeview_view::{
    IntoOptTextProp, OptTextProp, TextProp,
    markers::{FnOptTextMarker, FnTextMarker},
};

use crate::components::inputs::mask::validation::ParentValue;

/// Optional zero-alloc version reader for shared-handle controlled bindings.
pub type SharedVersionFn = Box<dyn Fn() -> u64>;

/// Classification of the active controlled prop (`raw_value` or `value`) for distinguishing
/// explicit same-value refusals from incidental wakes (e.g. inactive `raw_value.set(None)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingKind {
    /// Direct reactive handle (`Signal<FlatStr>`, `LocalSignal`, `ReadSignal` over signal,
    /// `SharedSignal`, `SharedSignalHandle`, `SharedAtomHandle`) with an authoritative monotonic
    /// write version (`!= 0` while live).
    Direct(u64),
    /// `Memo` or `Static` prop: can never produce an explicit same-value refusal (immutable or
    /// equal-output deduplicated).
    NoSameValueRefusal,
    /// Fallback closure/other prop whose writes can only be observed via `reconcile_effect`'s
    /// `dirty_count`.
    Closure,
}

impl BindingKind {
    /// Returns `true` when this binding (`Memo` or `Static`) can never emit a same-value refusal.
    pub fn no_same_value_refusal(self) -> bool {
        matches!(self, Self::NoSameValueRefusal)
    }
}

// The standard optional-text conversion erases both shared handles and
// field projections into Derived. Preserve direct writes at the prop boundary.
#[doc(hidden)]
#[derive(Default)]
pub struct MaskBinding {
    pub(super) text: OptTextProp,
    shared_gen: Option<SharedVersionFn>,
}

impl MaskBinding {
    /// Wraps derived projections in a [`Memo`] so unrelated upstream mutations with equal output
    /// never invalidate pending edits or `user_owned`; direct signal handles (`LocalSignal`,
    /// `SharedSignal`, `FieldSignal`, `Signal<FlatStr>`) stay unwrapped so explicit same-value
    /// reassertions propagate to reconciliation.
    pub fn mount(self) -> (OptTextProp, Option<SharedVersionFn>) {
        let prop = match self.text {
            OptTextProp::Derived(read) if self.shared_gen.is_none() => {
                OptTextProp::MemoOptCow(Memo::new(read))
            }
            other => other,
        };
        (prop, self.shared_gen)
    }
}

/// Mounted controlled prop pair holding both `raw_value` and `value`, their refusal kinds, and
/// optional shared-handle version probes so direct-write checks stay O(1) and independent of
/// `reconcile_effect.deps`.
pub struct MountedBindings {
    raw_prop: OptTextProp,
    raw_gen: Option<SharedVersionFn>,
    raw_no_refusal: bool,
    val_prop: OptTextProp,
    val_gen: Option<SharedVersionFn>,
    val_no_refusal: bool,
}

impl MountedBindings {
    /// Mounts `raw_value` and `value` into a single tracked binding store.
    pub fn mount(raw_value: MaskBinding, value: MaskBinding) -> Self {
        let (raw_prop, raw_gen) = raw_value.mount();
        let (val_prop, val_gen) = value.mount();
        let raw_no_refusal = raw_gen.is_none() && is_no_same_value_refusal_prop(&raw_prop);
        let val_no_refusal = val_gen.is_none() && is_no_same_value_refusal_prop(&val_prop);
        Self {
            raw_prop,
            raw_gen,
            raw_no_refusal,
            val_prop,
            val_gen,
            val_no_refusal,
        }
    }

    /// Reads the active controlled parent value and its [`BindingKind`].
    pub fn read_parent(&self) -> (Option<ParentValue>, BindingKind) {
        let mut active_kind = BindingKind::Closure;
        let parent = self.raw_prop.with_str(|raw| match raw {
            Some(text) => {
                active_kind = prop_binding_kind(&self.raw_prop, self.raw_gen.as_ref());
                Some(ParentValue {
                    text: text.to_owned(),
                    is_raw: true,
                })
            }
            None => self.val_prop.with_str(|formatted| match formatted {
                Some(text) => {
                    active_kind = prop_binding_kind(&self.val_prop, self.val_gen.as_ref());
                    Some(ParentValue {
                        text: text.to_owned(),
                        is_raw: false,
                    })
                }
                None => {
                    let has_raw = !matches!(self.raw_prop, OptTextProp::Static(None));
                    let has_val = !matches!(self.val_prop, OptTextProp::Static(None));
                    active_kind = if (has_raw || has_val)
                        && (!has_raw || self.raw_no_refusal)
                        && (!has_val || self.val_no_refusal)
                    {
                        BindingKind::NoSameValueRefusal
                    } else {
                        BindingKind::Closure
                    };
                    None
                }
            }),
        });
        (parent, active_kind)
    }

    /// Returns `(raw_version, value_version)` directly from both props untracked and without
    /// depending on `reconcile_effect.deps`.
    pub fn direct_versions(&self) -> (u64, u64) {
        untrack(|| {
            (
                direct_prop_version(&self.raw_prop, self.raw_gen.as_ref()),
                direct_prop_version(&self.val_prop, self.val_gen.as_ref()),
            )
        })
    }
}

/// Classifies `prop` untracked into `Direct(version)`, `NoSameValueRefusal` (`Memo`/`Static`), or
/// `Closure`.
pub fn prop_binding_kind(prop: &OptTextProp, shared_gen: Option<&SharedVersionFn>) -> BindingKind {
    if let Some(read_gen) = shared_gen {
        return BindingKind::Direct(untrack(read_gen));
    }
    untrack(|| match prop {
        OptTextProp::Static(_)
        | OptTextProp::MemoString(_)
        | OptTextProp::MemoOptString(_)
        | OptTextProp::MemoCow(_)
        | OptTextProp::MemoOptCow(_)
        | OptTextProp::MemoStaticStr(_)
        | OptTextProp::MemoOptStaticStr(_) => BindingKind::NoSameValueRefusal,
        OptTextProp::SignalFlat(s) => BindingKind::Direct(s.version()),
        OptTextProp::SignalString(s) => signal_binding_kind(s.is_memo(), s.direct_version()),
        OptTextProp::SignalOptString(s) => signal_binding_kind(s.is_memo(), s.direct_version()),
        OptTextProp::SignalCow(s) => signal_binding_kind(s.is_memo(), s.direct_version()),
        OptTextProp::SignalOptCow(s) => signal_binding_kind(s.is_memo(), s.direct_version()),
        OptTextProp::SignalStaticStr(s) => signal_binding_kind(s.is_memo(), s.direct_version()),
        OptTextProp::SignalOptStaticStr(s) => signal_binding_kind(s.is_memo(), s.direct_version()),
        OptTextProp::Derived(_) => BindingKind::Closure,
    })
}

fn signal_binding_kind(is_memo: bool, ver: u64) -> BindingKind {
    if is_memo {
        BindingKind::NoSameValueRefusal
    } else {
        BindingKind::Direct(ver)
    }
}

/// Reads the monotonic write version of a direct (non-`Memo`) controlled prop untracked and
/// without depending on whether `reconcile_effect` has already subscribed to it. Returns `0` for
/// static or `Memo`-backed props.
pub fn direct_prop_version(prop: &OptTextProp, shared_gen: Option<&SharedVersionFn>) -> u64 {
    match prop_binding_kind(prop, shared_gen) {
        BindingKind::Direct(v) => v,
        BindingKind::NoSameValueRefusal | BindingKind::Closure => 0,
    }
}

/// Returns `true` when `prop` is `Static` or backed by a [`Memo`] (directly or via
/// [`ReadSignal`]) and therefore can never emit an explicit same-value refusal.
pub fn is_no_same_value_refusal_prop(prop: &OptTextProp) -> bool {
    match prop {
        OptTextProp::Static(_)
        | OptTextProp::MemoString(_)
        | OptTextProp::MemoOptString(_)
        | OptTextProp::MemoCow(_)
        | OptTextProp::MemoOptCow(_)
        | OptTextProp::MemoStaticStr(_)
        | OptTextProp::MemoOptStaticStr(_) => true,
        OptTextProp::SignalString(s) => s.is_memo(),
        OptTextProp::SignalOptString(s) => s.is_memo(),
        OptTextProp::SignalCow(s) => s.is_memo(),
        OptTextProp::SignalOptCow(s) => s.is_memo(),
        OptTextProp::SignalStaticStr(s) => s.is_memo(),
        OptTextProp::SignalOptStaticStr(s) => s.is_memo(),
        _ => false,
    }
}

// Keep conversion, subscription and ownership in IntoOptTextProp.
macro_rules! bindings {
    ($($ty:ty),+ $(,)?) => {$(
        impl From<$ty> for MaskBinding {
            fn from(input: $ty) -> Self {
                Self { text: input.into_opt_text_prop(), shared_gen: None }
            }
        }
    )+};
}

macro_rules! shared_bindings {
    ($($ty:ty),+ $(,)?) => {$(
        impl From<$ty> for MaskBinding {
            fn from(input: $ty) -> Self {
                let probe = input.clone();
                Self {
                    text: input.into_opt_text_prop(),
                    shared_gen: Some(Box::new(move || probe.generation())),
                }
            }
        }
    )+};
}

type Text = std::borrow::Cow<'static, str>;
bindings!(TextProp, OptTextProp, String, Option<String>, &'static str, Text, Signal<FlatStr>);
macro_rules! handles {
    ($($handle:ident),+) => {$(
        bindings!($handle<String>, $handle<Option<String>>, $handle<Text>,
            $handle<Option<Text>>, $handle<&'static str>, $handle<Option<&'static str>>);
    )+};
}
handles!(LocalSignal, ReadSignal, Memo, CopyProp);
bindings!(FieldSignal<String>, FieldSignal<Option<String>>, FieldSignal<Text>, FieldSignal<Option<Text>>);
shared_bindings!(SharedSignal<String>, SharedSignal<Option<String>>,
    SharedSignalHandle<String>, SharedSignalHandle<Option<String>>,
    SharedAtomHandle<String>, SharedAtomHandle<Option<String>>);

trait Projection {
    type Marker;
}
impl Projection for String {
    type Marker = FnTextMarker<Self>;
}
impl Projection for &'static str {
    type Marker = FnTextMarker<Self>;
}
impl Projection for Text {
    type Marker = FnTextMarker<Self>;
}
impl<S> Projection for Option<S> {
    type Marker = FnOptTextMarker<S>;
}

impl<F, R: Projection> From<F> for MaskBinding
where
    F: Fn() -> R + IntoOptTextProp<R::Marker>,
{
    fn from(read: F) -> Self {
        read.into_opt_text_prop().into()
    }
}

#[cfg(feature = "origins")]
impl nativeview_view::origins::template::LiveScalar for MaskBinding {
    fn from_live_expr(expr: &nativeview_view::__macro_support::LiveExpr) -> Result<Self, String> {
        use nativeview_view::origins::template::{LiveProp, LivePropL7TextProp};
        (&&&&&&LiveProp::<OptTextProp>::new())
            .nv_live_parse(expr)
            .map(Self::from)
    }
}
