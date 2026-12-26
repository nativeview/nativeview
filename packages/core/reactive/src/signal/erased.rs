//! Type-erased slab materialization hooks, `Display` formatting, and handle size assertions for
//! [`Signal`].

use core::fmt;
use std::cell::RefCell;

use crate::ids::{ReactiveError, SlotId};
use crate::state_slab::{FlatStateOwned, StateSlab};

use super::{
    Callback, CopyProp, LocalSignal, ReadSignal, Signal, StoredValue, Trigger, WriteSignal,
};

pub(super) unsafe fn materialize_flat_owned<U: FlatStateOwned>(
    slab: &StateSlab,
    slot_idx: u32,
    out: *mut (),
) {
    let val = U::from_slab(slab.slot_data(slot_idx));
    // SAFETY: Caller verified `rust_type_id == TypeId::of::<U>()` and `out` is aligned `MaybeUninit<U>`.
    unsafe { out.cast::<U>().write(val) };
}

pub(super) fn with_flat_owned<U: FlatStateOwned>(
    slab_cell: &RefCell<StateSlab>,
    id: SlotId,
    f: &mut dyn FnMut(*const ()),
) -> Result<(), ReactiveError> {
    let val = {
        let slab = slab_cell
            .try_borrow()
            .map_err(|_| ReactiveError::BorrowConflict)?;
        if !slab.is_alive(id) {
            return Err(ReactiveError::Disposed);
        }
        U::from_slab(slab.slot_data(id.index))
    };
    f(core::ptr::from_ref(&val).cast::<()>());
    Ok(())
}

impl<T: FlatStateOwned + fmt::Display> fmt::Display for Signal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.try_read() {
            Ok(v) => fmt::Display::fmt(&v, f),
            Err(_) => Ok(()),
        }
    }
}

const _: () = {
    assert!(size_of::<Signal<i32>>() == 16);
    assert!(size_of::<Option<Signal<i32>>>() == 16);
    assert!(size_of::<Signal<String>>() == 16);
    assert!(size_of::<LocalSignal<String>>() == 16);
    assert!(size_of::<StoredValue<String>>() == 16);
    assert!(size_of::<ReadSignal<i32>>() == 16);
    assert!(size_of::<WriteSignal<i32>>() == 16);
    assert!(size_of::<Trigger>() == 16);
    assert!(size_of::<Option<Trigger>>() == 16);
    assert!(size_of::<CopyProp<i32>>() == 16);
    assert!(size_of::<Callback<i32, ()>>() == 16);
};
