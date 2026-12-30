//! What `#[track_caller]` tells a function: the line and column of the call that is responsible,
//! as native rustc has them.
//!
//! A location is a hidden argument, so every way to make a call has to pass one: directly, through
//! another `#[track_caller]` function (which hands on its own), by function pointer and through a
//! trait object (whose shim names the definition). Under `-Zinline-mir` the function that made the
//! call may be gone, and only the scope of the statement still says whose it was. A function that
//! touches byte-backed memory is lowered again at link time and has to give the same answers.

#![no_std]
#![no_main]

extern crate alloc;

mod prelude;
use core::panic::Location;
use prelude::*;

type Loc = &'static Location<'static>;

fn show(name: &str, at: Loc) {
    print_str(name);
    print_u32(at.line());
    print_u32(at.column());
    print_bool(at.file() == Location::caller().file());
}

#[track_caller]
#[inline(never)]
fn here() -> Loc {
    Location::caller()
}

#[track_caller]
fn outer() -> Loc {
    here()
}

#[inline(always)]
#[track_caller]
fn inlined() -> Loc {
    outer()
}

#[inline(always)]
fn silent() -> Loc {
    inlined()
}

#[inline(always)]
#[track_caller]
fn mixed() -> (Loc, Loc) {
    (silent(), Location::caller())
}

macro_rules! by_macro {
    ($call:expr) => {
        $call
    };
    () => {
        here()
    };
}

struct Step(u32);

impl Step {
    #[track_caller]
    fn next(self, log: &mut Vec<Loc>) -> Step {
        log.push(Location::caller());
        Step(self.0 + 1)
    }
}

trait Tracked {
    #[track_caller]
    fn provided(&self) -> Loc {
        Location::caller()
    }
    fn plain(&self) -> Loc;
}

impl Tracked for u8 {
    #[track_caller]
    fn plain(&self) -> Loc {
        outer()
    }
}

/// These four are lowered at link time, because a `Pair` is bytes.
#[inline(never)]
fn linear(pair: &Pair) -> (i32, Loc) {
    (pair.0, here())
}

#[inline(never)]
fn linear_own(pair: &Pair) -> (i32, Loc) {
    (pair.1, Location::caller())
}

#[inline(never)]
#[track_caller]
fn linear_tracked(pair: &Pair) -> (i32, Loc) {
    (pair.0, here())
}

#[inline(never)]
#[track_caller]
fn linear_tracked_own(pair: &Pair) -> (i32, Loc) {
    (pair.1, Location::caller())
}

fn direct() {
    show("here", here());
    show("caller", Location::caller());
    show("outer", outer());
    show("inlined", inlined());
    show("silent", silent());
    let (first, second) = mixed();
    show("mixed", first);
    show("mixed own", second);
    show("macro", by_macro!());
    show("macro argument", by_macro!(outer()));
}

fn chains() {
    let mut log = Vec::new();
    let last = Step(0).next(&mut log).next(&mut log)
        .next(&mut log)
        .next(
            &mut log,
        );
    print_u32(last.0);
    for at in log {
        show("step", at);
    }
}

fn indirect() {
    let closure = || here();
    show("closure", closure());
    let pointer: fn() -> Loc = here;
    show("pointer", pointer());
    let object: &dyn Tracked = &1_u8;
    show("object", object.plain());
    show("object provided", object.provided());
    show("method", 1_u8.plain());
    show("method provided", 1_u8.provided());
    let by_core = Some(()).map(|()| here());
    show("inside of map", by_core.unwrap());
}

fn in_linear_memory() {
    let pair = bytes();
    for (name, (value, at)) in [
        ("linear", linear(&pair)),
        ("linear own", linear_own(&pair)),
        ("linear tracked", linear_tracked(&pair)),
        ("linear tracked own", linear_tracked_own(&pair)),
    ] {
        print_i32(value);
        show(name, at);
    }
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    direct();
    chains();
    indirect();
    in_linear_memory();
}
