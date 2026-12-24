//! Low-level `rcgjs.hmap.*` marker bindings and compile-time Tier 1 dispatch traits
//! (`IsStdHasher`, `DirectKey`) for the JS-native `HashMap` / `HashSet` kernel.

use crate::any::TypeId;
use crate::boxed::Box;
use crate::hash::{BuildHasherDefault, DefaultHasher, RandomState};
use crate::num::NonZero;
use crate::rc::Rc;
use crate::string::String;
use crate::sync::Arc;

// ---------------------------------------------------------------------------
// Backend-intercepted `rcgjs.hmap.*` markers (Pass 1 & Pass 2)
// ---------------------------------------------------------------------------

#[unsafe(link_section = "rcgjs.hmap.new")]
#[inline(never)]
pub(crate) fn new() -> *mut () {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.len")]
#[inline(never)]
pub(crate) fn len(_raw: *mut ()) -> usize {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.clear")]
#[inline(never)]
pub(crate) fn clear(_raw: *mut ()) {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.key_prim")]
#[inline(never)]
pub(crate) fn key_prim<T>(_val: T) -> *mut () {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.key_str")]
#[inline(never)]
pub(crate) fn key_str(_s: &str) -> *mut () {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.key_typeid")]
#[inline(never)]
pub(crate) fn key_typeid(_tid: &TypeId) -> *mut () {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.wrap_key")]
#[inline(never)]
pub(crate) fn wrap_key(_key: *mut ()) -> *mut () {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.wrap_key")]
#[inline(never)]
pub(crate) fn wrap_hash(_hash: u64) -> *mut () {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.dget")]
#[inline(never)]
pub(crate) fn dget<E>(_raw: *mut (), _key: *mut ()) -> *mut E {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.dset")]
#[inline(never)]
pub(crate) fn dset<E>(_raw: *mut (), _key: *mut (), _ptr: *mut E) -> *mut E {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.ddel")]
#[inline(never)]
pub(crate) fn ddel<E>(_raw: *mut (), _key: *mut ()) -> *mut E {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.dset_tok")]
#[inline(never)]
pub(crate) fn dset_tok<E>(_raw: *mut (), _tok: *mut (), _ptr: *mut E) -> *mut E {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.ddel_tok")]
#[inline(never)]
pub(crate) fn ddel_tok<E>(_raw: *mut (), _tok: *mut ()) -> *mut E {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.blen")]
#[inline(never)]
pub(crate) fn blen(_raw: *mut (), _hash: u64) -> usize {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.bget")]
#[inline(never)]
pub(crate) fn bget<E>(_raw: *mut (), _hash: u64, _idx: usize) -> *mut E {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.bpush")]
#[inline(never)]
pub(crate) fn bpush<E>(_raw: *mut (), _hash: u64, _ptr: *mut E) -> usize {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.bdel")]
#[inline(never)]
pub(crate) fn bdel<E>(_raw: *mut (), _hash: u64, _idx: usize) -> *mut E {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.bpush_tok")]
#[inline(never)]
pub(crate) fn bpush_tok<E>(_raw: *mut (), _tok: *mut (), _ptr: *mut E) -> usize {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.bdel_tok")]
#[inline(never)]
pub(crate) fn bdel_tok<E>(_raw: *mut (), _tok: *mut (), _idx: usize) -> *mut E {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.entries")]
#[inline(never)]
pub(crate) fn entries(_raw: *mut ()) -> *mut () {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.pairs")]
#[inline(never)]
pub(crate) fn pairs(_raw: *mut ()) -> *mut () {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.del_kp")]
#[inline(never)]
pub(crate) fn del_kp<E>(_raw: *mut (), _key: *mut (), _ptr: *mut E) {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.arr_len")]
#[inline(never)]
pub(crate) fn arr_len(_arr: *mut ()) -> usize {
    unreachable!()
}

#[unsafe(link_section = "rcgjs.hmap.arr_get")]
#[inline(never)]
pub(crate) fn arr_get<E>(_arr: *mut (), _idx: usize) -> *mut E {
    unreachable!()
}

// ---------------------------------------------------------------------------
// Compile-time Tier 1 fast-path dispatch via `min_specialization`
// ---------------------------------------------------------------------------

/// `true` only for standard library hashers whose `Hash` contract is coherence-known
/// (`RandomState` and `BuildHasherDefault<DefaultHasher>`). Custom `BuildHasher`s always use
/// Tier 2 so user-defined `Hasher` side effects and custom hashing are 100% preserved.
pub(crate) trait IsStdHasher {
    fn is_std() -> bool;
}

impl<S> IsStdHasher for S {
    #[inline(always)]
    default fn is_std() -> bool {
        false
    }
}

impl IsStdHasher for RandomState {
    #[inline(always)]
    fn is_std() -> bool {
        true
    }
}

impl IsStdHasher for BuildHasherDefault<DefaultHasher> {
    #[inline(always)]
    fn is_std() -> bool {
        true
    }
}

/// Maps coherence-guaranteed stdlib primitive / string / `TypeId` keys to direct JS `Map` keys.
///
/// `family() == 0` selects Tier 2 (exact Rust `Hash` + `Eq`). Two types share a non-zero family
/// only when they produce identical JS `Map` keys for equal values (e.g., `String`, `str`, `&str`,
/// `Box<str>`, `Rc<str>`, `Arc<str>` all share family `1` and normalize to a JS `string`).
pub(crate) trait DirectKey {
    fn family() -> u8;
    fn to_js_key(&self) -> *mut ();
}

impl<T: ?Sized> DirectKey for T {
    #[inline(always)]
    default fn family() -> u8 {
        0
    }

    #[inline(always)]
    default fn to_js_key(&self) -> *mut () {
        core::ptr::null_mut()
    }
}

impl DirectKey for str {
    #[inline(always)]
    fn family() -> u8 {
        1
    }
    #[inline(always)]
    fn to_js_key(&self) -> *mut () {
        key_str(self)
    }
}

impl DirectKey for &str {
    #[inline(always)]
    fn family() -> u8 {
        1
    }
    #[inline(always)]
    fn to_js_key(&self) -> *mut () {
        key_str(*self)
    }
}

impl DirectKey for String {
    #[inline(always)]
    fn family() -> u8 {
        1
    }
    #[inline(always)]
    fn to_js_key(&self) -> *mut () {
        key_str(self.as_str())
    }
}

impl DirectKey for Box<str> {
    #[inline(always)]
    fn family() -> u8 {
        1
    }
    #[inline(always)]
    fn to_js_key(&self) -> *mut () {
        key_str(&**self)
    }
}

impl DirectKey for Rc<str> {
    #[inline(always)]
    fn family() -> u8 {
        1
    }
    #[inline(always)]
    fn to_js_key(&self) -> *mut () {
        key_str(&**self)
    }
}

impl DirectKey for Arc<str> {
    #[inline(always)]
    fn family() -> u8 {
        1
    }
    #[inline(always)]
    fn to_js_key(&self) -> *mut () {
        key_str(&**self)
    }
}

macro_rules! impl_direct_prim {
    ($($ty:ty => $fam:expr),+ $(,)?) => {
        $(
            impl DirectKey for $ty {
                #[inline(always)]
                fn family() -> u8 {
                    $fam
                }
                #[inline(always)]
                fn to_js_key(&self) -> *mut () {
                    key_prim(*self)
                }
            }
        )+
    };
}

impl_direct_prim!(
    bool => 2,
    char => 3,
    i8 => 4,
    i16 => 5,
    i32 => 6,
    i64 => 7,
    i128 => 8,
    isize => 9,
    u8 => 10,
    u16 => 11,
    u32 => 12,
    u64 => 13,
    u128 => 14,
    usize => 15,
);

macro_rules! impl_direct_nonzero {
    ($($ty:ty => $fam:expr),+ $(,)?) => {
        $(
            impl DirectKey for NonZero<$ty> {
                #[inline(always)]
                fn family() -> u8 {
                    $fam
                }
                #[inline(always)]
                fn to_js_key(&self) -> *mut () {
                    key_prim(self.get())
                }
            }
        )+
    };
}

impl_direct_nonzero!(
    i8 => 16,
    i16 => 17,
    i32 => 18,
    i64 => 19,
    i128 => 20,
    isize => 21,
    u8 => 22,
    u16 => 23,
    u32 => 24,
    u64 => 25,
    u128 => 26,
    usize => 27,
    char => 28,
);

impl DirectKey for TypeId {
    #[inline(always)]
    fn family() -> u8 {
        29
    }
    #[inline(always)]
    fn to_js_key(&self) -> *mut () {
        key_typeid(self)
    }
}

/// Whether a `HashMap<K, V, S>` stores entries in Tier 1 (direct JS `Map` key) mode.
#[inline(always)]
pub(crate) fn use_direct_storage<K, S>() -> bool {
    <S as IsStdHasher>::is_std() && <K as DirectKey>::family() != 0
}

/// Whether a lookup of `Q` in `HashMap<K, V, S>` can probe Tier 1 directly in O(1).
#[inline(always)]
pub(crate) fn use_direct_lookup<K, Q: ?Sized, S>() -> bool {
    let kf = <K as DirectKey>::family();
    <S as IsStdHasher>::is_std() && kf != 0 && kf == <Q as DirectKey>::family()
}
