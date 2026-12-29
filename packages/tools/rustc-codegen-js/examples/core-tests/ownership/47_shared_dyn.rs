//! Moving a boxed trait object into a shared allocation keeps its concrete receiver,
//! layout and destructor. Each section observes both the live and final owner.
#![no_std]
#![no_main]
#![feature(ptr_metadata)]

extern crate alloc;

#[path = "../prelude.rs"]
mod prelude;
use alloc::{boxed::Box, rc::Rc, sync::Arc};
use core::{cell::Cell, mem, pin::Pin, ptr};
use prelude::*;

#[repr(align(16))]
struct Guard<'a>(&'a Cell<i32>, i32);
impl Guard<'_> {
    fn value(&self) -> i32 {
        self.1
    }
}
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

trait Measure {
    fn value(&self) -> i32;
}

#[repr(align(32))]
struct Aligned<'a>(Guard<'a>);

impl Measure for Aligned<'_> {
    fn value(&self) -> i32 {
        self.0.value()
    }
}

// The transmute in this separate function forces a byte-backed concrete
// receiver through the same trait object as an ordinary JS record.
#[repr(C)]
struct Pair(i32, i32);

impl Measure for Pair {
    fn value(&self) -> i32 {
        self.0 + self.1
    }
}

#[repr(C)]
struct Header<T: ?Sized> {
    prefix: u64,
    tail: T,
}

fn linear_receiver() {
    // SAFETY: two consecutive 32-bit integers have no padding or invalid bits.
    let pair = unsafe { mem::transmute::<u64, Pair>((40_u64 << 32) | 2) };
    let boxed: Box<dyn Measure> = Box::new(pair);
    let rc: Rc<dyn Measure> = Rc::from(boxed);
    print_i32(rc.value());
    let raw = Rc::into_raw(rc.clone());
    // SAFETY: the raw count is consumed once and its vtable is unchanged.
    let restored = unsafe { Rc::from_raw(raw) };
    drop(rc);
    print_i32(restored.value());

    // Force raw-parts construction, metadata and layout through hybrid lowering
    // in the same function that observes Pair as bytes.
    let drops = Cell::new(0);
    let original = Header { prefix: 5, tail: Aligned(Guard(&drops, 10)) };
    let erased: &Header<dyn Measure + '_> = &original;
    let raw = ptr::from_ref(erased);
    let joined: *const Header<dyn Measure + '_> =
        ptr::from_raw_parts(raw.cast::<()>(), ptr::metadata(raw));
    // SAFETY: both halves come from the same live reference.
    let rebuilt = unsafe { &*joined };
    print_usize(mem::size_of_val(rebuilt));
    print_usize(mem::align_of_val(rebuilt));
    print_i32(rebuilt.tail.value());
}

fn layout<T: ?Sized>(value: &T) {
    print_usize(mem::size_of_val(value));
    let align = mem::align_of_val(value);
    print_usize(align);
    print_bool(ptr::from_ref(value).addr() % align == 0);
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let drops = Cell::new(0);
    let zst: Box<dyn Fn(i32) -> i32> = Box::new(|x| x + 1);
    let rc: Rc<dyn Fn(i32) -> i32> = Rc::from(zst);
    layout(&*rc);
    print_i32(rc(3) + rc.clone()(4));
    let zst: Box<dyn Fn(i32) -> i32> = Box::new(|x| x * 2);
    let arc: Arc<dyn Fn(i32) -> i32> = Arc::from(zst);
    print_i32(arc(5) + arc.clone()(6));

    let cap = Guard(&drops, 7);
    let boxed: Box<dyn Fn(i32) -> i32 + '_> = Box::new(move |x| x + cap.value());
    let rc: Rc<dyn Fn(i32) -> i32 + '_> = Rc::from(boxed);
    layout(&*rc);
    let weak = Rc::downgrade(&rc);
    let clone = rc.clone();
    print_usize(Rc::strong_count(&rc));
    print_i32(rc(1));
    drop(rc);
    print_i32(clone(2));
    print_i32(drops.get());
    print_i32(weak.upgrade().map_or(-1, |f| f(3)));
    drop(clone);
    print_i32(drops.get());
    print_bool(weak.upgrade().is_none());

    let cap = Guard(&drops, 11);
    let boxed: Box<dyn Fn(i32) -> i32 + '_> = Box::new(move |x| x * cap.value());
    let arc: Arc<dyn Fn(i32) -> i32 + '_> = Arc::from(boxed);
    let weak = Arc::downgrade(&arc);
    let clone = arc.clone();
    print_usize(Arc::strong_count(&arc));
    print_i32(arc(2));
    drop(arc);
    print_i32(clone(3));
    print_i32(drops.get());
    print_i32(weak.upgrade().map_or(-1, |f| f(4)));
    drop(clone);
    print_i32(drops.get());
    print_bool(weak.upgrade().is_none());

    let custom: Box<dyn Measure + '_> = Box::new(Aligned(Guard(&drops, 42)));
    let rc: Rc<dyn Measure + '_> = Rc::from(custom);
    layout(&*rc);
    let raw = Rc::into_raw(rc.clone());
    // SAFETY: this is the data pointer and vtable of one owned raw strong count.
    let restored = unsafe { Rc::from_raw(ptr::from_raw_parts(raw.cast::<()>(), ptr::metadata(raw))) };
    print_bool(Rc::ptr_eq(&rc, &restored));
    drop(rc);
    // SAFETY: the pointee stays in the same allocation until it is dropped.
    let pinned: Pin<Rc<dyn Measure + '_>> = unsafe { Pin::new_unchecked(restored) };
    print_i32(pinned.value());
    drop(pinned);
    print_i32(drops.get());

    let custom: Box<dyn Measure + '_> = Box::new(Aligned(Guard(&drops, 53)));
    let arc: Arc<dyn Measure + '_> = Arc::from(custom);
    let raw = Arc::into_raw(arc.clone());
    // SAFETY: same raw strong count, consumed once.
    let restored = unsafe { Arc::from_raw(raw) };
    print_bool(Arc::ptr_eq(&arc, &restored));
    drop(arc);
    print_i32(restored.value());
    drop(restored);
    print_i32(drops.get());

    let mut total = 4;
    let cb: Box<dyn FnMut(i32) -> i32> = Box::new(move |i| { total += i; total });
    let mut rc: Rc<dyn FnMut(i32) -> i32> = Rc::from(cb);
    if let Some(cb) = Rc::get_mut(&mut rc) {
        print_i32(cb(1));
        print_i32(cb(2));
    }

    // A shared owner can't call a by-value receiver, but must drop it exactly once.
    let cap = Guard(&drops, 0);
    let once: Box<dyn FnOnce() + '_> = Box::new(move || drop(cap));
    let arc: Arc<dyn FnOnce() + '_> = Arc::from(once);
    let clone = arc.clone();
    drop(arc);
    print_i32(drops.get());
    drop(clone);
    print_i32(drops.get());
    linear_receiver();
}
