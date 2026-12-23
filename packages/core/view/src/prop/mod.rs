//! 4-type marker-parameterized reactive prop system: [`Prop<T>`], [`OptProp<T>`], [`TextProp`],
//! and [`OptTextProp`].

pub(crate) mod interp;
mod into;
mod into_opt;
mod opt_text;
mod style_spec;
mod text;

use std::any::TypeId;
use std::borrow::Cow;

use nativeview_reactive::{CopyProp, FlatStr, Memo, ReadSignal, Signal};

pub use into::{markers, IntoProp};
pub use into_opt::IntoOptProp;
pub use opt_text::IntoOptTextProp;
pub use style_spec::{style_markers, IntoStyleSpecProp};
pub use text::IntoTextProp;

/// Required value prop: static value, reactive handle (`ReadSignal`/`Memo`), or derived closure.
pub enum Prop<T: 'static> {
    /// Constant value applied once on mount with zero effect allocation.
    Static(T),
    /// Reactive read-only signal handle.
    Signal(ReadSignal<T>),
    /// Reactive memoized derived handle.
    Memo(Memo<T>),
    /// Boxed reactive closure evaluated inside an effect.
    Derived(Box<dyn Fn() -> T>),
}

impl<T: Default + 'static> Default for Prop<T> {
    #[inline]
    fn default() -> Self {
        Self::Static(T::default())
    }
}

impl<T: 'static> Prop<T> {
    /// Returns `true` if this prop reads reactive state and must be bound to an effect.
    #[inline]
    pub fn is_reactive(&self) -> bool {
        !matches!(self, Self::Static(_))
    }

    /// Reads the current value by reference (subscribing the active reactive observer if reactive).
    #[track_caller]
    #[inline(always)]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        if let Self::Static(v) = self {
            return f(v);
        }
        let mut f = Some(f);
        let mut out: Option<R> = None;
        self.with_reactive_dyn(&mut |v| {
            if let Some(f) = f.take() {
                out = Some(f(v));
            }
        });
        match out {
            Some(r) => r,
            None => unreachable!(),
        }
    }

    #[track_caller]
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub(crate) fn with_reactive_dyn(&self, f: &mut dyn FnMut(&T)) {
        let handle = match self {
            Self::Static(v) => return f(v),
            Self::Signal(sig) => sig.erased(),
            Self::Memo(memo) => memo.erased(),
            Self::Derived(func) => {
                let val = func();
                return f(&val);
            }
        };
        handle.with_erased_ptr(TypeId::of::<T>(), &mut |ptr| {
            // SAFETY: `with_erased_ptr` verified `TypeId::of::<T>()`.
            f(unsafe { &*ptr.cast::<T>() });
        });
    }

    /// Reads a cloned copy of the current value (subscribing the active observer if reactive).
    #[track_caller]
    #[inline]
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        if let Self::Static(v) = self {
            return v.clone();
        }
        self.get_reactive()
    }

    #[track_caller]
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub(crate) fn get_reactive(&self) -> T
    where
        T: Clone,
    {
        if let Self::Derived(func) = self {
            return func();
        }
        let mut out: Option<T> = None;
        self.with_reactive_dyn(&mut |v| {
            out = Some(v.clone());
        });
        match out {
            Some(v) => v,
            None => unreachable!(),
        }
    }

    /// Converts this prop into an 8-byte `Copy` [`CopyProp<T>`] owned by the current scope and
    /// freed automatically on `ScopeId` dispose.
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub fn into_copy(self) -> CopyProp<T> {
        match self {
            Self::Static(v) => CopyProp::from_static(v),
            Self::Signal(sig) => CopyProp::from_read_signal(sig),
            Self::Memo(memo) => CopyProp::from_memo(memo),
            Self::Derived(func) => CopyProp::from_derived(func),
        }
    }
}

/// Optional value prop with zero-Box, zero-`T: Clone` `SignalSome` / `MemoSome` fast variants.
pub enum OptProp<T: 'static> {
    /// Constant optional value applied once on mount.
    Static(Option<T>),
    /// Reactive signal holding `Option<T>`.
    Signal(ReadSignal<Option<T>>),
    /// Reactive signal holding `T`, treated as always `Some(v)` without cloning.
    SignalSome(ReadSignal<T>),
    /// Reactive memo holding `Option<T>`.
    Memo(Memo<Option<T>>),
    /// Reactive memo holding `T`, treated as always `Some(v)` without cloning.
    MemoSome(Memo<T>),
    /// Boxed reactive closure returning `Option<T>`.
    Derived(Box<dyn Fn() -> Option<T>>),
}

impl<T: 'static> Default for OptProp<T> {
    #[inline]
    fn default() -> Self {
        Self::Static(None)
    }
}

impl<T: 'static> OptProp<T> {
    /// Returns `true` if this prop reads reactive state.
    #[inline]
    pub fn is_reactive(&self) -> bool {
        !matches!(self, Self::Static(_))
    }

    /// Reads the current `Option<&T>` (subscribing the active observer if reactive) with zero
    /// `T: Clone` requirement and zero allocation on `SignalSome`/`MemoSome`.
    #[track_caller]
    #[inline(always)]
    pub fn with<R>(&self, f: impl FnOnce(Option<&T>) -> R) -> R {
        if let Self::Static(opt) = self {
            return f(opt.as_ref());
        }
        let mut f = Some(f);
        let mut out: Option<R> = None;
        self.with_reactive_dyn(&mut |opt| {
            if let Some(f) = f.take() {
                out = Some(f(opt));
            }
        });
        match out {
            Some(r) => r,
            None => unreachable!(),
        }
    }

    #[track_caller]
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub(crate) fn with_reactive_dyn(&self, f: &mut dyn FnMut(Option<&T>)) {
        let (handle, is_opt) = match self {
            Self::Static(opt) => return f(opt.as_ref()),
            Self::Signal(sig) => (sig.erased(), true),
            Self::Memo(memo) => (memo.erased(), true),
            Self::SignalSome(sig) => (sig.erased(), false),
            Self::MemoSome(memo) => (memo.erased(), false),
            Self::Derived(func) => {
                let opt = func();
                return f(opt.as_ref());
            }
        };
        let tid = if is_opt {
            TypeId::of::<Option<T>>()
        } else {
            TypeId::of::<T>()
        };
        handle.with_erased_ptr(tid, &mut |ptr| {
            if is_opt {
                // SAFETY: `with_erased_ptr` verified `TypeId::of::<Option<T>>()`.
                f(unsafe { &*ptr.cast::<Option<T>>() }.as_ref());
            } else {
                // SAFETY: `with_erased_ptr` verified `TypeId::of::<T>()`.
                f(Some(unsafe { &*ptr.cast::<T>() }));
            }
        });
    }

    /// Reads a cloned `Option<T>`.
    #[track_caller]
    #[inline]
    pub fn get(&self) -> Option<T>
    where
        T: Clone,
    {
        if let Self::Static(opt) = self {
            return opt.clone();
        }
        self.get_reactive()
    }

    #[track_caller]
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub(crate) fn get_reactive(&self) -> Option<T>
    where
        T: Clone,
    {
        if let Self::Derived(func) = self {
            return func();
        }
        let mut out: Option<T> = None;
        self.with_reactive_dyn(&mut |opt| {
            out = opt.cloned();
        });
        out
    }

    /// Converts this optional prop into a scope-owned 8-byte `Copy` [`CopyProp<Option<T>>`].
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub fn into_copy(self) -> CopyProp<Option<T>>
    where
        T: Clone,
    {
        match self {
            Self::Static(opt) => CopyProp::from_static(opt),
            Self::Signal(sig) => CopyProp::from_read_signal(sig),
            Self::SignalSome(sig) => CopyProp::from_derived(move || Some(sig.get())),
            Self::Memo(memo) => CopyProp::from_memo(memo),
            Self::MemoSome(memo) => CopyProp::from_derived(move || Some(memo.get())),
            Self::Derived(func) => CopyProp::from_derived(func),
        }
    }
}

/// Required string prop with zero-allocation static `&'static str`, zero-allocation
/// `Signal<FlatStr>`, and zero-allocation `ReadSignal<String>` / `Memo<String>` reads.
pub enum TextProp {
    /// Constant borrowed or owned string.
    Static(Cow<'static, str>),
    /// Reactive slab-backed [`FlatStr`] signal read without allocation.
    SignalFlat(Signal<FlatStr>),
    /// Reactive `ReadSignal<String>`.
    SignalString(ReadSignal<String>),
    /// Reactive `ReadSignal<Cow<'static, str>>`.
    SignalCow(ReadSignal<Cow<'static, str>>),
    /// Reactive `ReadSignal<&'static str>`.
    SignalStaticStr(ReadSignal<&'static str>),
    /// Reactive `Memo<String>`.
    MemoString(Memo<String>),
    /// Reactive `Memo<Cow<'static, str>>`.
    MemoCow(Memo<Cow<'static, str>>),
    /// Reactive `Memo<&'static str>`.
    MemoStaticStr(Memo<&'static str>),
    /// Boxed reactive closure returning `Cow<'static, str>`.
    Derived(Box<dyn Fn() -> Cow<'static, str>>),
}

impl Default for TextProp {
    #[inline]
    fn default() -> Self {
        Self::Static(Cow::Borrowed(""))
    }
}

impl TextProp {
    /// Returns `true` if this text prop is reactive.
    #[inline]
    pub fn is_reactive(&self) -> bool {
        !matches!(self, Self::Static(_))
    }

    /// Reads the current string slice `&str` without allocating on `Static`, `SignalFlat`,
    /// `SignalString`, `SignalCow`, `SignalStaticStr`, `MemoString`, `MemoCow`, or `MemoStaticStr`.
    #[track_caller]
    #[inline]
    pub fn with_str<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        if let Self::Static(c) = self {
            return f(c.as_ref());
        }
        let mut f = Some(f);
        let mut out: Option<R> = None;
        self.with_str_reactive_dyn(&mut |s| {
            if let Some(f) = f.take() {
                out = Some(f(s));
            }
        });
        match out {
            Some(r) => r,
            None => unreachable!(),
        }
    }

    #[track_caller]
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    #[cfg_attr(not(target_arch = "wasm32"), inline)]
    pub(crate) fn with_str_reactive_dyn(&self, f: &mut dyn FnMut(&str)) {
        match self {
            Self::Static(c) => f(c.as_ref()),
            Self::SignalFlat(sig) => sig.with_view(|s| f(s)),
            Self::SignalString(sig) => read_signal_as_str(*sig, f),
            Self::SignalCow(sig) => read_signal_as_str(*sig, f),
            Self::SignalStaticStr(sig) => read_signal_as_str(*sig, f),
            Self::MemoString(memo) => memo_as_str(*memo, f),
            Self::MemoCow(memo) => memo_as_str(*memo, f),
            Self::MemoStaticStr(memo) => memo_as_str(*memo, f),
            Self::Derived(func) => {
                let c = func();
                f(c.as_ref());
            }
        }
    }

    /// Materializes a [`Cow<'static, str>`].
    #[track_caller]
    #[inline]
    pub fn get(&self) -> Cow<'static, str> {
        if let Self::Static(c) = self {
            return c.clone();
        }
        self.get_reactive()
    }

    #[track_caller]
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    #[cfg_attr(not(target_arch = "wasm32"), inline)]
    fn get_reactive(&self) -> Cow<'static, str> {
        match self {
            Self::Static(c) => c.clone(),
            Self::SignalFlat(sig) => sig.with_view(|s| Cow::Owned(s.to_owned())),
            Self::SignalString(sig) => {
                let mut out = String::new();
                read_signal_as_str(*sig, &mut |s| out = s.to_owned());
                Cow::Owned(out)
            }
            Self::SignalCow(sig) => sig.get(),
            Self::SignalStaticStr(sig) => Cow::Borrowed(sig.get()),
            Self::MemoString(memo) => {
                let mut out = String::new();
                memo_as_str(*memo, &mut |s| out = s.to_owned());
                Cow::Owned(out)
            }
            Self::MemoCow(memo) => memo.get(),
            Self::MemoStaticStr(memo) => Cow::Borrowed(memo.get()),
            Self::Derived(func) => func(),
        }
    }

    /// Converts into a scope-owned `CopyProp<Cow<'static, str>>` freed on `ScopeId` dispose.
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub fn into_copy(self) -> CopyProp<Cow<'static, str>> {
        match self {
            Self::Static(c) => CopyProp::from_static(c),
            Self::SignalCow(sig) => CopyProp::from_read_signal(sig),
            Self::MemoCow(memo) => CopyProp::from_memo(memo),
            Self::Derived(func) => CopyProp::from_derived(func),
            other => CopyProp::from_derived(move || other.get_reactive()),
        }
    }
}

/// Optional string prop where `Option<String>` is the sole `Option<_>` conversion impl so bare
/// `None` infers cleanly with zero type annotations.
pub enum OptTextProp {
    /// Constant optional string.
    Static(Option<Cow<'static, str>>),
    /// Reactive `Signal<FlatStr>` treated as `Some(&str)`.
    SignalFlat(Signal<FlatStr>),
    /// Reactive `ReadSignal<String>` treated as `Some(&str)`.
    SignalString(ReadSignal<String>),
    /// Reactive `ReadSignal<Option<String>>`.
    SignalOptString(ReadSignal<Option<String>>),
    /// Reactive `ReadSignal<Cow<'static, str>>` treated as `Some(&str)`.
    SignalCow(ReadSignal<Cow<'static, str>>),
    /// Reactive `ReadSignal<Option<Cow<'static, str>>>`.
    SignalOptCow(ReadSignal<Option<Cow<'static, str>>>),
    /// Reactive `ReadSignal<&'static str>` treated as `Some(&str)`.
    SignalStaticStr(ReadSignal<&'static str>),
    /// Reactive `ReadSignal<Option<&'static str>>`.
    SignalOptStaticStr(ReadSignal<Option<&'static str>>),
    /// Reactive `Memo<String>` treated as `Some(&str)`.
    MemoString(Memo<String>),
    /// Reactive `Memo<Option<String>>`.
    MemoOptString(Memo<Option<String>>),
    /// Reactive `Memo<Cow<'static, str>>` treated as `Some(&str)`.
    MemoCow(Memo<Cow<'static, str>>),
    /// Reactive `Memo<Option<Cow<'static, str>>>`.
    MemoOptCow(Memo<Option<Cow<'static, str>>>),
    /// Reactive `Memo<&'static str>` treated as `Some(&str)`.
    MemoStaticStr(Memo<&'static str>),
    /// Reactive `Memo<Option<&'static str>>`.
    MemoOptStaticStr(Memo<Option<&'static str>>),
    /// Boxed reactive closure returning `Option<Cow<'static, str>>`.
    Derived(Box<dyn Fn() -> Option<Cow<'static, str>>>),
}

impl Default for OptTextProp {
    #[inline]
    fn default() -> Self {
        Self::Static(None)
    }
}

impl OptTextProp {
    /// Returns `true` if this optional text prop is reactive.
    #[inline]
    pub fn is_reactive(&self) -> bool {
        !matches!(self, Self::Static(_))
    }

    /// Reads the current `Option<&str>` with zero allocations on static, flat, signal, and memo
    /// variants.
    #[track_caller]
    #[inline]
    pub fn with_str<R>(&self, f: impl FnOnce(Option<&str>) -> R) -> R {
        if let Self::Static(opt) = self {
            return f(opt.as_deref());
        }
        let mut f = Some(f);
        let mut out: Option<R> = None;
        self.with_str_reactive_dyn(&mut |s| {
            if let Some(f) = f.take() {
                out = Some(f(s));
            }
        });
        match out {
            Some(r) => r,
            None => unreachable!(),
        }
    }

    #[track_caller]
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    #[cfg_attr(not(target_arch = "wasm32"), inline)]
    pub(crate) fn with_str_reactive_dyn(&self, f: &mut dyn FnMut(Option<&str>)) {
        match self {
            Self::Static(opt) => f(opt.as_deref()),
            Self::SignalFlat(sig) => sig.with_view(|s| f(Some(s))),
            Self::SignalString(sig) => read_signal_as_str(*sig, &mut |s| f(Some(s))),
            Self::SignalOptString(sig) => read_signal_opt_str(*sig, f),
            Self::SignalCow(sig) => read_signal_as_str(*sig, &mut |s| f(Some(s))),
            Self::SignalOptCow(sig) => read_signal_opt_str(*sig, f),
            Self::SignalStaticStr(sig) => read_signal_as_str(*sig, &mut |s| f(Some(s))),
            Self::SignalOptStaticStr(sig) => read_signal_opt_str(*sig, f),
            Self::MemoString(memo) => memo_as_str(*memo, &mut |s| f(Some(s))),
            Self::MemoOptString(memo) => memo_opt_str(*memo, f),
            Self::MemoCow(memo) => memo_as_str(*memo, &mut |s| f(Some(s))),
            Self::MemoOptCow(memo) => memo_opt_str(*memo, f),
            Self::MemoStaticStr(memo) => memo_as_str(*memo, &mut |s| f(Some(s))),
            Self::MemoOptStaticStr(memo) => memo_opt_str(*memo, f),
            Self::Derived(func) => {
                let opt = func();
                f(opt.as_deref());
            }
        }
    }

    /// Materializes `Option<Cow<'static, str>>`.
    #[track_caller]
    #[inline]
    pub fn get(&self) -> Option<Cow<'static, str>> {
        if let Self::Static(opt) = self {
            return opt.clone();
        }
        self.get_reactive()
    }

    #[track_caller]
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    #[cfg_attr(not(target_arch = "wasm32"), inline)]
    fn get_reactive(&self) -> Option<Cow<'static, str>> {
        match self {
            Self::Static(opt) => opt.clone(),
            Self::SignalFlat(sig) => sig.with_view(|s| Some(Cow::Owned(s.to_owned()))),
            Self::SignalString(sig) => {
                let mut out = String::new();
                read_signal_as_str(*sig, &mut |s| out = s.to_owned());
                Some(Cow::Owned(out))
            }
            Self::SignalOptString(sig) => {
                let mut out = None;
                read_signal_opt_str(*sig, &mut |opt| out = opt.map(|s| Cow::Owned(s.to_owned())));
                out
            }
            Self::SignalCow(sig) => Some(sig.get()),
            Self::SignalOptCow(sig) => sig.get(),
            Self::SignalStaticStr(sig) => Some(Cow::Borrowed(sig.get())),
            Self::SignalOptStaticStr(sig) => sig.get().map(Cow::Borrowed),
            Self::MemoString(memo) => {
                let mut out = String::new();
                memo_as_str(*memo, &mut |s| out = s.to_owned());
                Some(Cow::Owned(out))
            }
            Self::MemoOptString(memo) => {
                let mut out = None;
                memo_opt_str(*memo, &mut |opt| out = opt.map(|s| Cow::Owned(s.to_owned())));
                out
            }
            Self::MemoCow(memo) => Some(memo.get()),
            Self::MemoOptCow(memo) => memo.get(),
            Self::MemoStaticStr(memo) => Some(Cow::Borrowed(memo.get())),
            Self::MemoOptStaticStr(memo) => memo.get().map(Cow::Borrowed),
            Self::Derived(func) => func(),
        }
    }

    /// Converts into a scope-owned `CopyProp<Option<Cow<'static, str>>>` freed on `ScopeId` dispose.
    #[cfg_attr(target_arch = "wasm32", inline(never))]
    pub fn into_copy(self) -> CopyProp<Option<Cow<'static, str>>> {
        match self {
            Self::Static(opt) => CopyProp::from_static(opt),
            Self::SignalOptCow(sig) => CopyProp::from_read_signal(sig),
            Self::MemoOptCow(memo) => CopyProp::from_memo(memo),
            Self::Derived(func) => CopyProp::from_derived(func),
            other => CopyProp::from_derived(move || other.get_reactive()),
        }
    }
}

#[track_caller]
#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn read_signal_as_str<S: AsRef<str> + 'static>(
    sig: ReadSignal<S>,
    f: &mut dyn FnMut(&str),
) {
    sig.with(|s| f(s.as_ref()));
}

#[track_caller]
#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn memo_as_str<S: AsRef<str> + 'static>(memo: Memo<S>, f: &mut dyn FnMut(&str)) {
    memo.with(|s| f(s.as_ref()));
}

#[track_caller]
#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn read_signal_opt_str<S: AsRef<str> + 'static>(
    sig: ReadSignal<Option<S>>,
    f: &mut dyn FnMut(Option<&str>),
) {
    sig.with(|opt| f(opt.as_ref().map(AsRef::as_ref)));
}

#[track_caller]
#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn memo_opt_str<S: AsRef<str> + 'static>(
    memo: Memo<Option<S>>,
    f: &mut dyn FnMut(Option<&str>),
) {
    memo.with(|opt| f(opt.as_ref().map(AsRef::as_ref)));
}
