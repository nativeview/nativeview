// Validation of raw C-ABI carrier values (`u8` bools and fixed-size carrier arrays).

use std::mem::{ManuallyDrop, MaybeUninit};

use crate::DecodeError;

/// A C `bool` byte: exactly 0 or 1.
#[inline]
pub fn decode_bool(raw: u8) -> Result<bool, DecodeError> {
    match raw {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(DecodeError::OutOfRange("bool")),
    }
}

/// Decodes a fixed-size array of carriers element-wise, without allocating and without a
/// `Default` bound; it stops at the first failing element and drops the ones decoded before it.
pub fn decode_array<R, T, const N: usize>(
    raw: [R; N],
    mut decode: impl FnMut(R) -> Result<T, DecodeError>,
) -> Result<[T; N], DecodeError> {
    let mut out = InitPrefix::<T, N> {
        items: [const { MaybeUninit::uninit() }; N],
        len: 0,
    };
    for (slot, item) in out.items.iter_mut().zip(raw) {
        slot.write(decode(item)?);
        out.len += 1;
    }
    // `raw` has exactly `N` items, so every slot is written; the guard must not drop them now.
    let out = ManuallyDrop::new(out);
    // SAFETY: All `N` slots are initialized (the loop ran `N` times without an early return), and
    // `ManuallyDrop` hands their ownership to the returned array exactly once.
    Ok(unsafe { std::ptr::read(&out.items) }.map(|slot| {
        // SAFETY: Every slot is initialized, see above.
        unsafe { slot.assume_init() }
    }))
}

/// Slots of which the first `len` are initialized; dropping it drops exactly those.
struct InitPrefix<T, const N: usize> {
    items: [MaybeUninit<T>; N],
    len: usize,
}

impl<T, const N: usize> Drop for InitPrefix<T, N> {
    fn drop(&mut self) {
        for slot in self.items.iter_mut().take(self.len) {
            // SAFETY: The first `len` slots were written by `decode_array` and not moved out.
            unsafe { slot.assume_init_drop() };
        }
    }
}
