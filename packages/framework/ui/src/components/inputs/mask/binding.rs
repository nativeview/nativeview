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

/// Mounted controlled prop pair holding both `raw_value` and `value`, their `Memo` flags, and
/// optional shared-handle version probes so direct-write checks stay O(1) and independent of
/// `reconcile_effect.deps`.
pub struct MountedBindings {
    raw_prop: OptTextProp,
    raw_gen: Option<SharedVersionFn>,
    raw_is_memo: bool,
    val_prop: OptTextProp,
    val_gen: Option<SharedVersionFn>,
    val_is_memo: bool,
}

impl MountedBindings {
    /// Mounts `raw_value` and `value` into a single tracked binding store.
    pub fn mount(raw_value: MaskBinding, value: MaskBinding) -> Self {
        let (raw_prop, raw_gen) = raw_value.mount();
        let (val_prop, val_gen) = value.mount();
        let raw_is_memo = is_memo_prop(&raw_prop);
        let val_is_memo = is_memo_prop(&val_prop);
        Self {
            raw_prop,
            raw_gen,
            raw_is_memo,
            val_prop,
            val_gen,
            val_is_memo,
        }
    }

    /// Reads the active controlled parent value and whether that binding is `Memo`-backed.
    pub fn read_parent(&self) -> (Option<ParentValue>, bool) {
        read_parent_value(
            &self.raw_prop,
            &self.val_prop,
            self.raw_is_memo,
            self.val_is_memo,
        )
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

    /// Returns the untracked direct write version of the binding currently represented by `parent`.
    pub fn active_direct_version(&self, parent: Option<&ParentValue>) -> u64 {
        let Some(p) = parent else {
            return 0;
        };
        let (raw_ver, val_ver) = self.direct_versions();
        if p.is_raw { raw_ver } else { val_ver }
    }
}

/// Reads the monotonic write version of a direct (non-`Memo`) controlled prop untracked and
/// without depending on whether `reconcile_effect` has already subscribed to it. Returns `0` for
/// static or `Memo`-backed props.
pub fn direct_prop_version(prop: &OptTextProp, shared_gen: Option<&SharedVersionFn>) -> u64 {
    if let Some(read_gen) = shared_gen {
        return untrack(read_gen);
    }
    match prop {
        OptTextProp::SignalFlat(s) => s.version(),
        OptTextProp::SignalString(s) => s.direct_version(),
        OptTextProp::SignalOptString(s) => s.direct_version(),
        OptTextProp::SignalCow(s) => s.direct_version(),
        OptTextProp::SignalOptCow(s) => s.direct_version(),
        OptTextProp::SignalStaticStr(s) => s.direct_version(),
        OptTextProp::SignalOptStaticStr(s) => s.direct_version(),
        _ => 0,
    }
}

/// Reads the active controlled parent value (`raw_value` takes priority over `value`) along with
/// whether that active binding is `Memo`-backed. When both bindings evaluate to `None`, reports
/// `true` iff at least one binding is present and every bound prop is `Memo`-backed.
pub fn read_parent_value(
    raw_value: &OptTextProp,
    value: &OptTextProp,
    raw_is_memo: bool,
    val_is_memo: bool,
) -> (Option<ParentValue>, bool) {
    let mut active_is_memo = false;
    let parent = raw_value.with_str(|raw| match raw {
        Some(text) => {
            active_is_memo = raw_is_memo;
            Some(ParentValue {
                text: text.to_owned(),
                is_raw: true,
            })
        }
        None => value.with_str(|formatted| match formatted {
            Some(text) => {
                active_is_memo = val_is_memo;
                Some(ParentValue {
                    text: text.to_owned(),
                    is_raw: false,
                })
            }
            None => {
                let has_raw = !matches!(raw_value, OptTextProp::Static(None));
                let has_val = !matches!(value, OptTextProp::Static(None));
                active_is_memo =
                    (has_raw || has_val) && (!has_raw || raw_is_memo) && (!has_val || val_is_memo);
                None
            }
        }),
    });
    (parent, active_is_memo)
}

/// Returns `true` when `prop` is backed by a [`Memo`] (directly or via [`ReadSignal`]) whose
/// equal outputs are deduplicated across unrelated upstream mutations.
pub fn is_memo_prop(prop: &OptTextProp) -> bool {
    match prop {
        OptTextProp::MemoString(_)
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
