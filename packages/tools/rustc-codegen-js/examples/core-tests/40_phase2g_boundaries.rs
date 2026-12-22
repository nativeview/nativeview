//! End-to-end regression tests for Phase 2G `ByteSet` boundary & seed eliminations:
//! 1. `std::panic::catch_unwind` executes closures directly without `union Data<F, R>` seeds.
//! 2. 1-byte `EnumByteLayout::Niche` (`Result<(), ErrCode>`, `Option<ErrCode>`, `Option<bool>`)
//!    and `EnumByteLayout::Single` (`Result<Infallible, ErrCode>`) stay outside `ByteSet` while
//!    supporting by-value load/store, `&`/`&mut` live linear views, nested field mutation, and
//!    raw-pointer deref across hybrid linear-memory aggregates.
//! 3. Two-word `(usize, usize) <-> &dyn Fn` / `Box<dyn Fn>` via `transmute` and `transmute_copy`.
//! 4. Linear-unsized `Rc<dyn Trait>` drop & clone when the concrete payload lives in `ByteSet`.

#![no_main]

use std::cell::Cell;
use std::convert::Infallible;
use std::mem::{self, ManuallyDrop};
use std::rc::Rc;

#[allow(improper_ctypes)]
unsafe extern "C" {
    fn js_log_i32(x: i32);
    fn js_log_str(s: &str);
}

fn log_i(x: i32) {
    unsafe { js_log_i32(x) }
}

fn log_s(s: &str) {
    unsafe { js_log_str(s) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ErrCode {
    NoRuntime,
    WrongRuntime,
    Disposed,
    Cycle,
}

#[repr(C)]
union Punned {
    words: [u32; 2],
    bytes: [u8; 8],
}

/// Byte-backed aggregate (contains `Punned`) carrying 1-byte Niche and Single scalar enums.
struct LinHolder {
    pun: Punned,
    res: Result<(), ErrCode>,
    flag: Option<bool>,
    infallible_err: Result<Infallible, ErrCode>,
}

/// Pure Object-model sibling sharing the exact same enum types (must not be pulled into ByteSet).
struct PureSibling {
    res: Result<(), ErrCode>,
    flag: Option<bool>,
}

#[inline(never)]
fn inspect_res(r: &Result<(), ErrCode>) -> i32 {
    match r {
        Ok(()) => 100,
        Err(ErrCode::NoRuntime) => 101,
        Err(ErrCode::WrongRuntime) => 102,
        Err(ErrCode::Disposed) => 103,
        Err(ErrCode::Cycle) => 104,
    }
}

#[inline(never)]
fn flip_res(r: &mut Result<(), ErrCode>) {
    match r {
        Ok(()) => *r = Err(ErrCode::Disposed),
        Err(code) => {
            if *code == ErrCode::Disposed {
                *code = ErrCode::Cycle;
            } else {
                *r = Ok(());
            }
        }
    }
}

#[inline(never)]
fn flip_flag(f: &mut Option<bool>) {
    *f = match *f {
        None => Some(true),
        Some(true) => Some(false),
        Some(false) => None,
    };
}

trait Counter {
    fn bump(&self) -> i32;
}

struct LinCounter {
    _pun: Punned,
    n: Cell<i32>,
}

impl Counter for LinCounter {
    fn bump(&self) -> i32 {
        let next = self.n.get() + 1;
        self.n.set(next);
        next
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_entry() {
    // 1. Direct `catch_unwind` without `union Data<F, R>`.
    let cw = std::panic::catch_unwind(|| 40 + 2).unwrap();
    log_i(cw);

    // 2. 1-byte Niche & Single scalar enums inside a ByteSet aggregate.
    let mut h = LinHolder {
        pun: Punned { words: [0x1122_3344, 0x5566_7788] },
        res: Ok(()),
        flag: None,
        infallible_err: Err(ErrCode::WrongRuntime),
    };
    let low_byte = unsafe { h.pun.bytes[0] };
    log_i(i32::from(low_byte));
    log_i(inspect_res(&h.res));
    flip_res(&mut h.res);
    log_i(inspect_res(&h.res));
    flip_res(&mut h.res);
    log_i(inspect_res(&h.res));
    flip_res(&mut h.res);
    log_i(inspect_res(&h.res));

    // Raw-pointer read/write through `DualEnumPtr` + field projection.
    let raw_res: *mut Result<(), ErrCode> = &raw mut h.res;
    unsafe {
        *raw_res = Err(ErrCode::NoRuntime);
    }
    log_i(inspect_res(&h.res));

    flip_flag(&mut h.flag);
    log_i(if h.flag == Some(true) { 1 } else { 0 });
    flip_flag(&mut h.flag);
    log_i(if h.flag == Some(false) { 2 } else { 0 });
    flip_flag(&mut h.flag);
    log_i(if h.flag.is_none() { 3 } else { 0 });

    let Err(single_code) = h.infallible_err;
    log_i(if single_code == ErrCode::WrongRuntime { 202 } else { -1 });

    let mut sib = PureSibling { res: Err(ErrCode::Cycle), flag: Some(true) };
    flip_res(&mut sib.res);
    flip_flag(&mut sib.flag);
    assert!(sib.flag == Some(false));
    log_i(inspect_res(&sib.res));

    // 3. `(usize, usize) <-> &dyn Fn` (`transmute`) and `Box<dyn Fn>` (`transmute_copy`).
    let base = 7i32;
    let closure = |x: i32| x + base;
    let dyn_ref: &dyn Fn(i32) -> i32 = &closure;
    let (a, b): (usize, usize) = unsafe { mem::transmute(dyn_ref) };
    let rebuilt: &dyn Fn(i32) -> i32 = unsafe { mem::transmute((a, b)) };
    log_i(rebuilt(35));

    let boxed: Box<dyn Fn(i32) -> i32> = Box::new(move |x| x * 3 + 1);
    let md = ManuallyDrop::new(boxed);
    let (ba, bb): (usize, usize) = unsafe { mem::transmute_copy(&md) };
    let restored: Box<dyn Fn(i32) -> i32> = unsafe { mem::transmute_copy(&(ba, bb)) };
    log_i(restored(14));
    drop(restored);

    // 4. Linear-unsized `Rc<dyn Counter>` clone & drop.
    let rc_lin: Rc<LinCounter> = Rc::new(LinCounter {
        _pun: Punned { words: [1, 2] },
        n: Cell::new(9),
    });
    let rc_dyn: Rc<dyn Counter> = rc_lin;
    let rc_dyn2 = Rc::clone(&rc_dyn);
    log_i(rc_dyn.bump());
    log_i(rc_dyn2.bump());
    drop(rc_dyn);
    log_i(rc_dyn2.bump());
    drop(rc_dyn2);

    log_s("phase2g_ok");
}
