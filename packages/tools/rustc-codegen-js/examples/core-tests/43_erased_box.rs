//! Type-erased boxes: values of different types behind one `*mut ()` and a destructor, the shape
//! `nativeview-reactive` keeps its signals in when it is compiled to JavaScript.
//!
//! A value that lives in JavaScript (`String`, `Rc`) has no bytes. A box is the slot that holds it,
//! and the erased pointer goes on naming that slot until it is cast back, so nothing here may pull
//! a type into linear memory.

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;

struct Slot {
    data: *mut (),
    drop_fn: unsafe fn(*mut ()),
}

unsafe fn drop_boxed<T>(ptr: *mut ()) {
    drop(unsafe { Box::from_raw(ptr.cast::<T>()) });
}

impl Slot {
    fn new<T>(value: T) -> Slot {
        Slot { data: Box::into_raw(Box::new(value)).cast(), drop_fn: drop_boxed::<T> }
    }

    fn get<T>(&self) -> &T {
        unsafe { &*self.data.cast_const().cast::<T>() }
    }

    fn get_mut<T>(&mut self) -> &mut T {
        unsafe { &mut *self.data.cast::<T>() }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        unsafe { (self.drop_fn)(self.data) };
    }
}

struct Noisy(i32);

impl Drop for Noisy {
    fn drop(&mut self) {
        print_i32(self.0);
    }
}

#[derive(Clone, Copy)]
struct Pair {
    a: i32,
    b: f64,
}

struct Wide {
    name: String,
    values: [i32; 12],
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    // A string, read, changed in place and replaced.
    let mut text = Slot::new(String::from("abc"));
    print_str(text.get::<String>());
    text.get_mut::<String>().push('d');
    print_str(text.get::<String>());
    *text.get_mut::<String>() = String::from("new");
    print_str(text.get::<String>());

    // A shared pointer keeps its identity and its count.
    let shared = Rc::new(Cell::new(1));
    let slot = Slot::new(Rc::clone(&shared));
    slot.get::<Rc<Cell<i32>>>().set(7);
    print_i32(shared.get());
    print_i32(Rc::strong_count(&shared) as i32);
    drop(slot);
    print_i32(Rc::strong_count(&shared) as i32);

    // A vector and an option.
    let mut list = Slot::new(alloc::vec![1i32, 2]);
    list.get_mut::<Vec<i32>>().push(3);
    print_i32(list.get::<Vec<i32>>().iter().sum());
    let mut maybe = Slot::new(Option::<String>::None);
    print_bool(maybe.get::<Option<String>>().is_none());
    *maybe.get_mut::<Option<String>>() = Some(String::from("some"));
    print_str(maybe.get::<Option<String>>().as_deref().unwrap_or("none"));

    // Plain values: narrower than a word, wider than one, and a struct.
    let mut small = Slot::new(5i32);
    *small.get_mut::<i32>() += 1;
    print_i32(*small.get::<i32>());
    let mut big = Slot::new(1u64 << 40);
    *big.get_mut::<u64>() += 2;
    print_bool(*big.get::<u64>() == (1u64 << 40) + 2);
    let mut flag = Slot::new(false);
    *flag.get_mut::<bool>() = true;
    print_bool(*flag.get::<bool>());
    let mut pair = Slot::new(Pair { a: 1, b: 2.5 });
    pair.get_mut::<Pair>().a = 9;
    print_i32(pair.get::<Pair>().a);
    print_bool(pair.get::<Pair>().b == 2.5);

    // A struct with a string and an array inside.
    let mut wide = Slot::new(Wide { name: String::from("wide"), values: [3; 12] });
    wide.get_mut::<Wide>().values[11] = 4;
    print_str(&wide.get::<Wide>().name);
    print_i32(wide.get::<Wide>().values.iter().sum());

    // Every destructor runs once, through the erased pointer, after the slots have moved.
    let mut slots: Vec<Slot> = Vec::new();
    for n in 100..103 {
        slots.push(Slot::new(Noisy(n)));
    }
    let moved = slots.swap_remove(0);
    print_i32(moved.get::<Noisy>().0);
    drop(slots);
    drop(moved);
}
