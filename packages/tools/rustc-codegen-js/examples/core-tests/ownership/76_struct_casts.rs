//! A pointer to a struct as a pointer to another one: a table of callbacks as the header that all of them
//! start with, or with a callback that this one does not have, and structs that differ in the names of
//! their fields, in the type of one, or in how they say that there is no pointer. None of
//! it takes linear memory. The same in there is `77_struct_casts_in_memory`.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

pub(crate) mod casts {
    use super::*;
    use core::ffi::c_void;
    use core::hint::black_box as bb;
    type Tear = unsafe extern "C" fn(*mut c_void, u32) -> u32;
    type Shot = unsafe extern "C" fn(*const c_void) -> u32;
    unsafe extern "C" fn tear(ctx: *mut c_void, by: u32) -> u32 {
        unsafe {
            *ctx.cast::<u32>() += by;
            *ctx.cast::<u32>()
        }
    }
    unsafe extern "C" fn shot(ctx: *const c_void) -> u32 {
        unsafe { *ctx.cast::<u32>() * 2 }
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Header {
        version: u32,
        size: u32,
        flags: u32,
        reserved: u32,
        hash: u64,
    }
    #[repr(C)]
    #[derive(Default)]
    pub(crate) struct CtxPrefix {
        version: u32,
        size: u32,
        flags: u32,
        reserved: u32,
        hash: u64,
        ctx: *mut c_void,
    }
    #[repr(C)]
    #[derive(Default)]
    pub(crate) struct TearPrefix {
        version: u32,
        size: u32,
        flags: u32,
        reserved: u32,
        hash: u64,
        ctx: *mut c_void,
        on_tear: Option<Tear>,
    }
    /// Tables that have the callback of `TearPrefix`, and ones that have something else in its place.
    #[repr(C)]
    struct WithTear {
        version: u32,
        size: u32,
        flags: u32,
        reserved: u32,
        hash: u64,
        ctx: *mut c_void,
        on_tear: Option<Tear>,
        shot: Shot,
    }
    #[repr(C)]
    struct NoTear {
        version: u32,
        size: u32,
        flags: u32,
        reserved: u32,
        hash: u64,
        ctx: *mut c_void,
        shot: Shot,
        again: Option<Shot>,
    }
    #[repr(C)]
    struct OnlyShot {
        version: u32,
        size: u32,
        flags: u32,
        reserved: u32,
        hash: u64,
        ctx: *mut c_void,
        maybe: Option<Shot>,
    }
    #[repr(C)]
    struct Kept<T> {
        ops: T,
        arg: *mut c_void,
        drop: unsafe fn(*mut c_void),
    }
    #[inline]
    unsafe fn on_tear(ops: *const c_void, size: usize, has: bool) -> Option<Option<Tear>> {
        if ops.is_null() || size < 32 || !has {
            return None;
        }
        let p = ops.cast::<TearPrefix>();
        if !p.is_aligned() {
            return None;
        }
        Some(unsafe { (*p).on_tear })
    }
    #[inline]
    unsafe fn context(ops: *const c_void) -> Option<*mut c_void> {
        let p = ops.cast::<CtxPrefix>();
        if ops.is_null() || !p.is_aligned() {
            return None;
        }
        Some(unsafe { (*p).ctx })
    }
    unsafe fn free<T>(ops: *const c_void) {
        let kept = unsafe { Box::from_raw(ops.cast_mut().cast::<Kept<T>>()) };
        let (arg, by) = (kept.arg, kept.drop);
        drop(kept);
        unsafe { by(arg) }
    }
    unsafe fn drop_word(p: *mut c_void) {
        let b = unsafe { Box::from_raw(p.cast::<u32>()) };
        print_u32(*b)
    }
    struct Owned<T> {
        ops: ptr::NonNull<T>,
        ctx: *mut c_void,
        has: bool,
        free: unsafe fn(*const c_void),
    }
    impl<T> Owned<T> {
        fn new(ops: T, arg: *mut c_void, has: bool) -> Self {
            let raw = Box::into_raw(Box::new(Kept {
                ops,
                arg,
                drop: drop_word,
            }));
            let ops = raw.cast::<T>();
            let ctx = unsafe { context(ops.cast::<c_void>()) }.unwrap();
            Self {
                ops: ptr::NonNull::new(ops).unwrap(),
                ctx,
                has,
                free: free::<T>,
            }
        }
        fn header(&self) -> Header {
            unsafe { *self.ops.as_ptr().cast::<c_void>().cast::<Header>() }
        }
        fn tear(&self) -> u32 {
            let ops = self.ops.as_ptr().cast::<c_void>();
            match unsafe { on_tear(ops, mem::size_of::<T>(), self.has) } {
                Some(Some(f)) => unsafe { f(self.ctx, 5) },
                Some(None) => 1000,
                None => 2000,
            }
        }
    }
    impl<T> Drop for Owned<T> {
        fn drop(&mut self) {
            unsafe { (self.free)(self.ops.as_ptr().cast()) }
        }
    }
    #[inline(never)]
    fn tables() {
        let ctx = || Box::into_raw(Box::new(bb(20_u32))).cast::<c_void>();
        let c = ctx();
        let a = Owned::new(
            WithTear {
                version: 1,
                size: 40,
                flags: 7,
                reserved: 0,
                hash: 1 << 40,
                ctx: c,
                on_tear: Some(tear),
                shot,
            },
            c,
            true,
        );
        print_u32(a.tear());
        print_u32(a.header().flags);
        print_u64(a.header().hash);
        print_u32(unsafe { (a.ops.as_ref().shot)(a.ctx) });
        let c = ctx();
        let b = Owned::new(
            NoTear {
                version: 2,
                size: 40,
                flags: 8,
                reserved: 0,
                hash: 1 << 41,
                ctx: c,
                shot,
                again: None,
            },
            c,
            false,
        );
        print_u32(b.tear());
        print_u32(b.header().version);
        print_u32(unsafe { (b.ops.as_ref().shot)(b.ctx) });
        let c = ctx();
        let d = Owned::new(
            OnlyShot {
                version: 3,
                size: 32,
                flags: 9,
                reserved: 0,
                hash: 5,
                ctx: c,
                maybe: Some(shot),
            },
            c,
            false,
        );
        print_u32(d.tear());
        print_u32(d.header().size);
    }
    // The same offsets under other names.
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug, Default)]
    pub(crate) struct Size {
        width: f32,
        height: f32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Vector {
        x: f32,
        y: f32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Rect {
        at: Vector,
        size: Size,
        tag: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Frame {
        origin: Vector,
        extent: Vector,
        bits: i32,
    }
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Flat {
        x: f32,
        y: f32,
        w: f32,
    }
    #[repr(C)]
    struct Named<'a> {
        text: &'a str,
        next: Option<&'a u32>,
        n: u32,
    }
    #[repr(C)]
    struct Labeled<'a> {
        label: &'a str,
        link: *const u32,
        count: i32,
    }
    #[inline(never)]
    fn renamed() {
        unsafe {
            let mut size = bb(Size {
                width: 1.5,
                height: 2.5,
            });
            let v: *mut Vector = (&raw mut size).cast();
            print_f64((*v).x as f64);
            (*v).y = 7.25;
            print_f64(size.height as f64);
            let read = *v;
            size.width = 9.0;
            print_f64(read.x as f64);
            *v = Vector { x: -1.0, y: -2.0 };
            print_f64((size.width + size.height) as f64);
            print_bool(v.cast::<Size>() == &raw mut size);
            print_bool(v.addr() == (&raw const size).addr());
            let r: &mut Vector = &mut *v;
            r.x = 3.0;
            mem::swap(r, &mut Vector { x: 8.0, y: 9.0 });
            print_f64((size.width * size.height) as f64);
            let mut rects = bb([
                Rect {
                    at: Vector { x: 1.0, y: 2.0 },
                    size: Size {
                        width: 3.0,
                        height: 4.0,
                    },
                    tag: !0,
                },
                Rect {
                    at: Vector { x: 5.0, y: 6.0 },
                    size: Size {
                        width: 7.0,
                        height: 8.0,
                    },
                    tag: 3,
                },
            ]);
            let f: *mut Frame = rects.as_mut_ptr().add(1).cast();
            print_f64((*f).origin.y as f64);
            print_f64((*f).extent.x as f64);
            print_i32((*f).bits);
            (*f).origin.x = 50.0;
            (*f).extent.y = 80.0;
            (*f).bits = -1;
            print_f64(rects[1].at.x as f64);
            print_f64(rects[1].size.height as f64);
            print_u32(rects[1].tag);
            print_i32((*rects.as_ptr().cast::<Frame>()).bits);
            let copy = *f;
            rects[1].tag = 4;
            print_i32(copy.bits);
            print_bool((*f).bits == 4);
            print_str(&format!("{:?}", *f));
            print_i32((*f.sub(1)).bits);
            print_f64((*f.sub(1)).extent.x as f64);
            let flat: *const Flat = (&raw const rects[1]).cast();
            print_f64((*flat).w as f64);
            print_f64((*flat).x as f64);
            let k = 6;
            let named = Named {
                text: bb("abc"),
                next: Some(&k),
                n: 5,
            };
            let l: *const Labeled = (&raw const named).cast();
            print_str((*l).label);
            print_u32(*(*l).link);
            print_i32((*l).count);
            let none = Named {
                text: "",
                next: None,
                n: !0,
            };
            let l: *const Labeled = (&raw const none).cast();
            print_bool((*l).link.is_null());
            print_i32((*l).count);
            let list = bb(vec![
                Size {
                    width: 1.0,
                    height: 2.0,
                },
                Size {
                    width: 3.0,
                    height: 4.0,
                },
            ]);
            let s: &[Vector] = core::slice::from_raw_parts(list.as_ptr().cast(), 2);
            print_f64(s.iter().map(|v| (v.x * v.y) as f64).sum());
            print_bool(s[1] == Vector { x: 3.0, y: 4.0 });
            let sizes: *const [Size] = &raw const list[..];
            let vs = &*(sizes as *const [Vector]);
            print_f64(vs[0].y as f64);
            let boxed = Box::new(Size {
                width: 5.0,
                height: 6.0,
            });
            let b: Box<Vector> = Box::from_raw(Box::into_raw(boxed).cast());
            print_f64(b.y as f64);
            let moved = *b;
            print_f64(moved.x as f64);
        }
    }
    // A pointer that may be null, and an enum of one or nothing.
    type Step = fn(u32) -> u32;
    type Pace = fn(u32) -> u32;
    fn twice(n: u32) -> u32 {
        n * 2
    }
    fn next(n: u32) -> u32 {
        n + 1
    }
    #[derive(Clone, Copy)]
    enum Call {
        Nothing,
        With(Step),
    }
    #[repr(C)]
    struct Always {
        n: u32,
        step: Step,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(crate) struct Perhaps {
        count: u32,
        step: Option<Pace>,
    }
    #[repr(C)]
    struct Called {
        times: u32,
        call: Call,
    }
    #[repr(C)]
    #[derive(Default)]
    pub(crate) struct Refers<'a> {
        n: u32,
        to: Option<&'a u32>,
        held: Option<ptr::NonNull<u32>>,
    }
    #[repr(C)]
    struct Points {
        n: u32,
        at: *const u32,
        kept: *mut u32,
    }
    fn run(step: Option<Pace>) -> u32 {
        step.map_or(0, |step| step(10))
    }
    fn call(call: Call) -> u32 {
        match call {
            Call::Nothing => 0,
            Call::With(step) => step(20),
        }
    }
    #[inline(never)]
    fn optional() {
        unsafe {
            let mut always = bb([Always { n: 1, step: twice }, Always { n: 2, step: next }]);
            let p: *mut Perhaps = always.as_mut_ptr().cast();
            print_u32(run((*p).step));
            print_u32(run((*p.add(1)).step));
            let copy = *p;
            (*p).step = Some(next);
            print_u32((always[0].step)(5));
            print_u32(run(copy.step));
            print_bool((*p).step.is_some());
            if let Some(step) = &mut (*p).step {
                *step = twice
            }
            print_u32((always[0].step)(6));
            let old = (*p).step.replace(next);
            print_u32(run(old) + (always[0].step)(7));
            mem::swap(&mut *p, &mut *p.add(1));
            print_u32(always[0].n * 100 + (always[0].step)(8) + (always[1].step)(9));
            let mut perhaps = bb(vec![
                Perhaps {
                    count: 3,
                    step: None,
                },
                Perhaps {
                    count: 4,
                    step: Some(twice),
                },
            ]);
            let c: *mut Called = perhaps.as_mut_ptr().cast();
            print_u32(call((*c).call));
            print_u32(call((*c.add(1)).call));
            (*c).call = Call::With(next);
            (*c.add(1)).call = Call::Nothing;
            print_u32(run(perhaps[0].step));
            print_bool(perhaps[1].step.is_none());
            c.add(1).write(Called {
                times: 9,
                call: Call::With(twice),
            });
            print_u32(perhaps[1].count + run(perhaps[1].step));
            let bare: *mut Always = perhaps.as_mut_ptr().cast();
            print_u32(((*bare).step)(1));
            (*bare).step = twice;
            print_u32(run(perhaps[0].step));
            let taken = perhaps[0].step.take();
            print_u32(run(taken));
            print_bool(matches!((*c).call, Call::Nothing));
            let (one, mut two) = (bb(11_u32), bb(22_u32));
            let mut refers = bb(Refers {
                n: 5,
                to: Some(&one),
                held: None,
            });
            let q: *mut Points = (&raw mut refers).cast();
            print_u32(*(*q).at);
            print_bool((*q).kept.is_null());
            (*q).kept = &raw mut two;
            (*q).at = ptr::null();
            print_bool(refers.to.is_none());
            *refers.held.unwrap().as_ptr() += 1;
            print_u32(two);
            print_u32((*q).n);
            (*q).at = &raw const one;
            print_u32(*refers.to.unwrap());
            let mut points = bb(Points {
                n: 6,
                at: ptr::null(),
                kept: &raw mut two,
            });
            let r: *mut Refers = (&raw mut points).cast();
            print_bool((*r).to.is_none());
            print_u32(*(*r).held.unwrap().as_ptr());
            (*r).to = Some(&one);
            (*r).held = None;
            print_u32(*points.at);
            print_bool(points.kept.is_null());
            print_u32((*r).to.take().copied().unwrap());
            print_bool(points.at.is_null());
        }
    }
    #[repr(C)]
    struct Bare {
        version: u32,
        size: u32,
        flags: u32,
        reserved: u32,
        hash: u64,
        ctx: *mut c_void,
        stop: Tear,
    }
    #[repr(C)]
    struct Other {
        version: u32,
        size: u32,
        flags: u32,
        reserved: u32,
        hash: u64,
        ctx: *mut c_void,
        shot: Option<Shot>,
    }
    unsafe fn stop<T>(table: &T, by: u32) -> u32 {
        let prefix = (table as *const T).cast::<TearPrefix>();
        unsafe {
            (*prefix)
                .on_tear
                .map_or(1000, |stop| stop((*prefix).ctx, by))
        }
    }
    #[inline(never)]
    fn prefixes() {
        unsafe {
            let mut n = bb(30_u32);
            let ctx = (&raw mut n).cast::<c_void>();
            let mut a = bb(Bare {
                version: 4,
                size: 40,
                flags: 1,
                reserved: 0,
                hash: 7,
                ctx,
                stop: tear,
            });
            print_u32(stop(&a, 5));
            print_u32(stop(&a, 6));
            let p = (&raw mut a).cast::<TearPrefix>();
            print_u32((*p).version);
            (*p).flags = 3;
            print_u32(a.flags);
            let b = bb(Other {
                version: 5,
                size: 40,
                flags: 1,
                reserved: 0,
                hash: 8,
                ctx,
                shot: None,
            });
            print_u32(stop(&b, 5));
            print_u64((*(&raw const b).cast::<Header>()).hash);
            let c = bb(WithTear {
                version: 6,
                size: 40,
                flags: 7,
                reserved: 0,
                hash: 1 << 40,
                ctx,
                on_tear: None,
                shot,
            });
            print_u32(stop(&c, 1));
            let d = bb(WithTear {
                on_tear: Some(tear),
                ..c
            });
            print_u32(stop(&d, 1));
            print_u32((a.stop)(d.ctx, 2));
            print_u32(n);
        }
    }
    pub(super) const CASES: &[Case] = &[
        ("tables", tables),
        ("renamed", renamed),
        ("optional", optional),
        ("prefixes", prefixes),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(casts::CASES);
}
