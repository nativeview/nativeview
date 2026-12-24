//! `mem::swap` between places of every kind, repeated, with writes in between.
//!
//! The shape that matters is a queue drained by swapping it with an empty one that the caller
//! keeps: if one swap left both places holding the same object, clearing the drained queue before
//! the next round would clear the live one as well.

#![allow(internal_features)]
#![feature(core_intrinsics)]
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
}
