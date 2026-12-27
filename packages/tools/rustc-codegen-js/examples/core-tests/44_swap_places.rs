//! `mem::swap` between places of every kind, repeated, with writes in between.
//!
//! The shape that matters is a queue drained by swapping it with an empty one that the caller
//! keeps: if one swap left both places holding the same object, clearing the drained queue before
//! the next round would clear the live one as well.

#![allow(internal_features)]
#![feature(core_intrinsics, ptr_metadata)]
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

use alloc::vec::Vec;
use core::mem;

#[derive(Default)]
struct Queue {
    events: Vec<i32>,
    total: i32,
}

struct Lock {
    data: Queue,
}

/// `mem::swap(&mut lock.data, out)` once it has been inlined: the field's own place on one side
/// and a reference on the other. `HostEventEmitter::drain_into` is this, through a `MutexGuard`.
fn drain_inlined(lock: &mut Lock, out: &mut Queue) {
    out.events.clear();
    out.total = 0;
    unsafe { core::intrinsics::typed_swap_nonoverlapping(&raw mut lock.data, out) };
}

struct Reader {
    scratch: Queue,
}

fn drain(lock: &mut Lock, out: &mut Queue) {
    out.events.clear();
    out.total = 0;
    mem::swap(&mut lock.data, out);
}

fn show(queue: &Queue) {
    print_i32(queue.events.len() as i32);
    print_i32(queue.total);
}

enum Shape {
    Dot,
    Line { from: i32, to: i32 },
}

fn size(shape: &Shape) -> i32 {
    match shape {
        Shape::Dot => 0,
        Shape::Line { from, to } => to - from,
    }
}

trait DefaultMarker {
    fn tag(&self) -> i32 {
        77
    }
}

struct UnitA;
struct UnitB;
impl DefaultMarker for UnitA {}
impl DefaultMarker for UnitB {}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    // A field and a field behind a reference, round after round.
    let mut lock = Lock { data: Queue::default() };
    let mut reader = Reader { scratch: Queue::default() };
    for round in 1..4 {
        for n in 0..round {
            lock.data.events.push(n);
            lock.data.total += n + 10;
        }
        drain(&mut lock, &mut reader.scratch);
        show(&reader.scratch);
        show(&lock.data);
    }

    // The same without the call in between.
    for round in 1..4 {
        for n in 0..round {
            lock.data.events.push(n);
            lock.data.total += n + 10;
        }
        drain_inlined(&mut lock, &mut reader.scratch);
        show(&reader.scratch);
        show(&lock.data);
    }

    // A field and a local.
    let mut local = Queue { events: alloc::vec![7], total: 7 };
    mem::swap(&mut lock.data, &mut local);
    lock.data.total += 1;
    show(&lock.data);
    show(&local);

    // Two elements, and an element with a local.
    let mut queues: Vec<Queue> = Vec::new();
    for n in 1..4 {
        queues.push(Queue { events: alloc::vec![n; n as usize], total: n });
    }
    queues.swap(0, 2);
    queues[0].total += 100;
    mem::swap(&mut queues[1], &mut local);
    local.events.push(5);
    for queue in &queues {
        show(queue);
    }
    show(&local);

    // Values of different shapes.
    let (mut a, mut b) = (Shape::Dot, Shape::Line { from: 2, to: 9 });
    mem::swap(&mut a, &mut b);
    print_i32(size(&a));
    print_i32(size(&b));
    mem::swap(&mut a, &mut b);
    if let Shape::Line { to, .. } = &mut b {
        *to = 4;
    }
    print_i32(size(&a));
    print_i32(size(&b));

    // `ptr::swap_nonoverlapping` & `slice::swap` on non-byte Struct arrays.
    let mut qs: [Queue; 4] = [
        Queue { events: alloc::vec![1], total: 10 },
        Queue { events: alloc::vec![2, 3], total: 20 },
        Queue { events: alloc::vec![4, 5, 6], total: 30 },
        Queue { events: alloc::vec![7, 8, 9, 10], total: 40 },
    ];
    unsafe {
        let base = qs.as_mut_ptr();
        core::ptr::swap_nonoverlapping(base, base.add(2), 2);
    }
    qs.swap(0, 3);
    for q in &qs {
        show(q);
    }

    // `ptr::swap_nonoverlapping` & `slice::swap` on ZST slices.
    let mut zsts = [(), (), (), ()];
    unsafe {
        let zp = zsts.as_mut_ptr();
        core::ptr::swap_nonoverlapping(zp, zp.add(2), 2);
    }
    zsts.swap(0, 3);
    print_i32(zsts.len() as i32);

    // `ptr::swap_nonoverlapping` & `slice::swap` on ByteSet scalars (seeded via `to_ne_bytes`).
    let mut words: [u32; 4] = [0x1122_3344, 0x5566_7788, 0x99aa_bbcc, 0xddee_ff00];
    let byte_probe = words[0].to_ne_bytes()[0] as i32;
    unsafe {
        let wp = words.as_mut_ptr();
        core::ptr::swap_nonoverlapping(wp, wp.add(2), 2);
    }
    words.swap(1, 2);
    print_i32(byte_probe);
    for w in words {
        print_i32(w as i32);
    }

    // Distinct concrete unit types sharing a default-method trait must keep distinct vtable metadata.
    let ua1 = UnitA;
    let ua2 = UnitA;
    let ub = UnitB;
    let da1: &dyn DefaultMarker = &ua1;
    let da2: &dyn DefaultMarker = &ua2;
    let db: &dyn DefaultMarker = &ub;
    print_i32(da1.tag() + db.tag());
    print_i32(i32::from(core::ptr::metadata(da1) == core::ptr::metadata(da2)));
    print_i32(i32::from(core::ptr::metadata(da1) != core::ptr::metadata(db)));
}
