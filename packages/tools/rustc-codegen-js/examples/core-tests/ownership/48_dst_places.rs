//! A wide pointer can name a JS record, an allocation slot or a byte address.
//! Exercise the same metadata through casts, projections, moves and layout queries.
#![no_std]
#![no_main]
#![allow(internal_features)]
#![feature(core_intrinsics, ptr_metadata)]

extern crate alloc;

#[path = "../prelude.rs"]
mod prelude;
use alloc::{alloc::{Layout, alloc, dealloc}, boxed::Box, rc::Rc};
use core::{cell::RefCell, intrinsics, mem::{self, ManuallyDrop, MaybeUninit}, ptr};
use prelude::*;

trait Measure {
    fn value(&self) -> i32;
}

#[repr(align(32))]
struct Aligned(i32);
impl Measure for Aligned {
    fn value(&self) -> i32 { self.0 }
}
impl Measure for i32 {
    fn value(&self) -> i32 { *self }
}

#[repr(C)]
struct Pair(i32, i32);
impl Measure for Pair {
    fn value(&self) -> i32 { self.0 + self.1 }
}

// Mentioning Pair forces hybrid lowering in the functions that use it.
fn bytes() -> Pair {
    // SAFETY: two consecutive i32s occupy all eight bytes.
    unsafe { mem::transmute::<u64, Pair>((40_u64 << 32) | 2) }
}

#[repr(C)]
struct Header<T: ?Sized> {
    prefix: u64,
    tail: T,
}

#[repr(C)]
struct ByteHeader<T: ?Sized> {
    tag: u8,
    tail: T,
}

#[repr(C)]
struct OnlyTail<T: ?Sized> {
    tail: T,
}

#[repr(transparent)]
struct Wrapper<T: ?Sized>(T);

#[derive(Copy, Clone)]
enum State { Empty, Ready }

#[repr(C)]
struct Fields<'a, T: ?Sized> {
    reference: &'a i32,
    state: State,
    pair: (i32, i32),
    tail: T,
}

fn hybrid_fields() {
    let a = 1;
    let b = bytes().value();
    let mut record = Fields {
        reference: &a, state: State::Empty, pair: (2, 3), tail: Aligned(13),
    };
    let p: &mut Fields<'_, dyn Measure> = &mut record;
    print_i32(*p.reference);
    print_bool(matches!(p.state, State::Empty));
    print_i32(p.pair.1);
    p.reference = &b;
    p.state = State::Ready;
    p.pair = (4, 5);
    print_i32(*record.reference);
    print_bool(matches!(record.state, State::Ready));
    print_i32(record.pair.0);
    let ints = [a, b];
    let receiver: &dyn Measure = &ints[1];
    let thin = ptr::from_ref(receiver) as *const ();
    print_bool(thin.addr() == ptr::from_ref(&ints[1]).addr());
}

fn hybrid_header() {
    let mut original = Header { prefix: 5, tail: Aligned(10) };
    let erased: &mut Header<dyn Measure> = &mut original;
    print_u64(erased.prefix);
    erased.prefix = bytes().value() as u64;
    print_u64(original.prefix);
}

fn transparent() {
    let item = Wrapper(Aligned(bytes().value()));
    let erased: &Wrapper<dyn Measure> = &item;
    print_i32(erased.0.value());
    let cell = RefCell::new(Aligned(11));
    let erased: &RefCell<dyn Measure> = &cell;
    print_i32(erased.borrow().value());
    let manual = ManuallyDrop::new(Aligned(12));
    let erased: &ManuallyDrop<dyn Measure> = &manual;
    print_i32(erased.value());
}

fn object_raw() {
    let mut original = Header { prefix: 7, tail: Aligned(9) };
    let erased: &mut Header<dyn Measure> = &mut original;
    let raw = ptr::from_mut(erased);
    let joined: *mut Header<dyn Measure> =
        ptr::from_raw_parts_mut(raw.cast::<()>(), ptr::metadata(raw));
    // SAFETY: both parts came from the same exclusive reference.
    unsafe {
        (*joined).prefix += 1;
        print_u64((*(joined as *const Header<dyn Measure>)).prefix);
        print_i32((*joined).tail.value());
    }
}

fn byte_header() {
    let boxed: Box<ByteHeader<dyn Measure>> =
        Box::new(ByteHeader { tag: 3, tail: Aligned(bytes().value()) });
    let layout = Layout::for_value(&*boxed);
    let raw = Box::into_raw(boxed);
    // SAFETY: the concrete header has no destructor. Free the original allocation once.
    unsafe { dealloc(raw as *mut u8, layout) };
    print_usize(layout.size());
}

fn wrapped_byte_cast() {
    let mut dest = Aligned(0);
    let source = Aligned(bytes().value());
    let from = ptr::from_ref(&source as &dyn Measure);
    let to = ptr::from_mut(&mut dest as &mut dyn Measure);
    // SAFETY: identical concrete types, distinct allocations, padding copied untyped.
    unsafe {
        ptr::copy_nonoverlapping(
            from as *const MaybeUninit<u8>, to as *mut u8 as *mut _, mem::size_of::<Aligned>(),
        );
    }
    print_i32(dest.0);
}

fn nested() {
    let outer = Header { prefix: 1, tail: Header { prefix: 2, tail: Aligned(23) } };
    let wide: &Header<Header<dyn Measure>> = &outer;
    print_usize(mem::size_of_val(wide));
    print_bool(mem::size_of_val(wide) == mem::size_of::<Header<Header<Aligned>>>());
    print_usize(mem::align_of_val(wide));
    print_i32(wide.tail.tail.value());
    let small = Header { prefix: 8, tail: ByteHeader { tag: 1, tail: 2_i32 } };
    let small_wide: &Header<ByteHeader<dyn Measure>> = &small;
    print_usize(mem::size_of_val(small_wide));
    let boxed: Box<Header<dyn Measure>> = Box::new(outer.tail);
    let shared: Rc<Header<dyn Measure>> = Rc::from(boxed);
    print_u64(shared.prefix);
    print_i32(shared.tail.value());
    let raw = Rc::into_raw(shared.clone());
    // SAFETY: the raw count is consumed once with unchanged metadata.
    let restored = unsafe { Rc::from_raw(raw) };
    print_bool(Rc::ptr_eq(&restored, &shared));
    drop(shared);
    print_i32(restored.tail.value());
}

fn copy_bytes() {
    let source = bytes();
    let raw = ptr::from_ref(&source as &dyn Measure);
    let layout = Layout::new::<Header<Pair>>();
    // SAFETY: the allocation fits the header and Pair. Initialize both fields
    // before reading them, then release the allocation with the same layout.
    unsafe {
        let data = alloc(layout);
        let dst: *mut Header<dyn Measure> =
            ptr::from_raw_parts_mut(data.cast::<()>(), ptr::metadata(raw));
        (*dst).prefix = 19;
        ptr::copy(raw as *const u8, (&raw mut (*dst).tail) as *mut u8, mem::size_of::<Pair>());
        print_u64((*dst).prefix);
        print_i32((*dst).tail.value());
        dealloc(data, layout);
    }
}

fn hybrid_layout<T: ?Sized>(value: &T) {
    let pair = bytes();
    // SAFETY: metadata comes from a live reference. Call the intrinsics here
    // so the layout queries stay in the same hybrid function as Pair.
    unsafe {
        print_usize(intrinsics::size_of_val(value));
        print_usize(intrinsics::align_of_val(value));
    }
    core::hint::black_box(pair);
}

fn slices() {
    let arr = ManuallyDrop::new([2_u32, 4, 6]);
    hybrid_layout::<ManuallyDrop<[u32]>>(&arr);
    let text = "é🌱";
    // SAFETY: ManuallyDrop and its inner value have identical layout and metadata.
    let raw = ptr::from_ref(text) as *const ManuallyDrop<str>;
    hybrid_layout(unsafe { &*raw });
    let words = Header { prefix: 1, tail: [1_u32, 2, 3] };
    hybrid_layout::<Header<[u32]>>(&words);
    let encoded = Header { prefix: 2, tail: *b"abc" };
    let header: &Header<[u8]> = &encoded;
    // SAFETY: the bytes are valid UTF-8 and the metadata is the byte length.
    hybrid_layout(unsafe { &*(ptr::from_ref(header) as *const Header<str>) });
    let wrapped = Wrapper([bytes().value(), 8]);
    let slice: &Wrapper<[i32]> = &wrapped;
    print_i32(slice.0[1]);
    let data: &Header<[u32]> = &words;
    print_u32(data.tail[2]);
    // SAFETY: Wrapper is transparent and the original str remains live.
    let text_view = unsafe { &*(ptr::from_ref(text) as *const Wrapper<str>) };
    print_usize(text_view.0.len());
    // SAFETY: Wrapper<str> has identical UTF-8 bytes and length metadata to [u8].
    let text_bytes = unsafe { &*(ptr::from_ref(text_view) as *const [u8]) };
    print_usize(text_bytes.len());
    let outer = Header { prefix: 1, tail: Header { prefix: 2, tail: Aligned(3) } };
    hybrid_layout::<Header<Header<dyn Measure>>>(&outer);
}

fn stride() {
    let a = [1_i32, 2];
    let r: &dyn Measure = &a[1];
    let raw = ptr::from_ref(r);
    print_bool(raw.addr() % mem::align_of_val(r) == 0);
    print_usize(raw.addr() - ptr::from_ref(&a[0]).addr());
}

fn offset_zero() {
    let single = OnlyTail { tail: Aligned(31) };
    let erased: &OnlyTail<dyn Measure> = &single;
    let base: *const OnlyTail<dyn Measure> = erased;
    // SAFETY: this changes only the type of the data pointer.
    let raw = unsafe { mem::transmute::<_, *const dyn Measure>(base) };
    // SAFETY: repr(C) puts the only field at offset zero, with the same vtable.
    print_i32(unsafe { (*raw).value() });
    let nested = OnlyTail { tail: Header { prefix: 55, tail: Aligned(31) } };
    let nested_ref: &OnlyTail<Header<dyn Measure>> = &nested;
    // SAFETY: OnlyTail is repr(C) with Header at offset zero.
    let header = unsafe {
        mem::transmute::<*const OnlyTail<Header<dyn Measure>>, *const Header<dyn Measure>>(
            nested_ref,
        )
    };
    print_u64(unsafe { (*header).prefix });
    print_i32(unsafe { (*header).tail.value() });
}

fn hybrid_offset_zero() {
    let single = OnlyTail { tail: Aligned(bytes().value()) };
    let erased: &OnlyTail<dyn Measure> = &single;
    let base: *const OnlyTail<dyn Measure> = erased;
    // SAFETY: this changes only the type of the data pointer.
    let raw = unsafe { mem::transmute::<_, *const dyn Measure>(base) };
    // SAFETY: same offset-zero cast with a hybrid caller.
    print_i32(unsafe { (*raw).value() });
    let nested = OnlyTail { tail: Header { prefix: 66, tail: Aligned(bytes().value()) } };
    let nested_ref: &OnlyTail<Header<dyn Measure>> = &nested;
    // SAFETY: OnlyTail is repr(C) with Header at offset zero in hybrid lowering.
    let header = unsafe {
        mem::transmute::<*const OnlyTail<Header<dyn Measure>>, *const Header<dyn Measure>>(
            nested_ref,
        )
    };
    print_u64(unsafe { (*header).prefix });
    print_i32(unsafe { (*header).tail.value() });
}

#[repr(C)]
struct LinTail<T: ?Sized> {
    pair: Pair,
    tail: T,
}

enum Msg {
    Empty,
    Val(i32),
}

#[repr(C)]
struct MsgHeader<T: ?Sized> {
    msg: Msg,
    tail: T,
}

#[inline(never)]
fn sum_u32(xs: &[u32]) -> u32 {
    let mut acc = 0_u32;
    for &x in xs {
        acc = acc.wrapping_add(x);
    }
    acc
}

#[inline(never)]
fn bump_u32(xs: &mut [u32]) {
    xs[0] = xs[0].wrapping_add(1);
    xs[2] = xs[2].wrapping_add(2);
}

#[inline(never)]
fn count_true(xs: &[bool]) -> usize {
    let mut n = 0;
    for &b in xs {
        if b {
            n += 1;
        }
    }
    n
}

#[inline(never)]
fn flip_second(xs: &mut [bool]) {
    xs[1] = !xs[1];
}

#[inline(never)]
fn copy_mixed_u32(lin: &mut [u32], js: &mut [u32]) {
    // SAFETY: distinct slices of length >= 3; exercises ptr::copy both ways across representations.
    unsafe {
        ptr::copy(lin.as_ptr(), js.as_mut_ptr().add(1), 3);
        ptr::copy(js.as_ptr(), lin.as_mut_ptr(), 3);
    }
}

#[inline(never)]
fn shift_u32_right(xs: &mut [u32]) {
    // SAFETY: xs has length >= 3; overlapping Object-mode ptr::copy on a linear U32 view.
    unsafe {
        ptr::copy(xs.as_ptr(), xs.as_mut_ptr().add(1), 2);
    }
}

fn linear_tail_slices_and_copy() {
    let mut words = LinTail { pair: bytes(), tail: [0x1122_3344_u32, 0x5566_7788, 0x99aa_bbcc] };
    let wide: &mut LinTail<[u32]> = &mut words;
    print_u32(sum_u32(&wide.tail));
    bump_u32(&mut wide.tail);
    print_u32(sum_u32(&wide.tail));
    print_u32(words.tail[0]);

    let mut js_buf = [0x0102_0304_u32, 0, 0, 0];
    let wide2: &mut LinTail<[u32]> = &mut words;
    // Direct hybrid ptr::copy between numeric linear pointer and JS array in both directions.
    // SAFETY: distinct buffers; 3 u32 elements fit in both.
    unsafe {
        ptr::copy(wide2.tail.as_ptr(), js_buf.as_mut_ptr().add(1), 3);
    }
    print_u32(js_buf[1]);
    print_u32(js_buf[3]);
    let src_js = [0xa1a2_a3a4_u32, 0xb1b2_b3b4, 0xc1c2_c3c4];
    // SAFETY: distinct buffers; 3 u32 elements fit in both.
    unsafe {
        ptr::copy(src_js.as_ptr(), wide2.tail.as_mut_ptr(), 3);
    }
    print_u32(sum_u32(&wide2.tail));
    copy_mixed_u32(&mut wide2.tail, &mut js_buf);
    print_u32(js_buf[2]);
    print_u32(words.tail[0]);
    let wide3: &mut LinTail<[u32]> = &mut words;
    shift_u32_right(&mut wide3.tail);
    print_u32(words.tail[1]);
    print_u32(words.tail[2]);

    let mut flags = LinTail { pair: bytes(), tail: [true, false, true] };
    let wide_flags: &mut LinTail<[bool]> = &mut flags;
    print_usize(count_true(&wide_flags.tail));
    flip_second(&mut wide_flags.tail);
    print_usize(count_true(&wide_flags.tail));
    print_bool(flags.tail[1]);
}

fn object_nested_slice_tail() {
    let nested = Header { prefix: 10, tail: Header { prefix: 20, tail: [7_u32, 8, 9] } };
    let wide: &Header<Header<[u32]>> = &nested;
    print_u64(wide.prefix);
    print_u64(wide.tail.prefix);
    print_u32(wide.tail.tail[2]);
    print_usize(mem::size_of_val(wide));
    print_usize(mem::size_of_val(&wide.tail));
    let rc: Rc<Header<[u32]>> = Rc::new(Header { prefix: 30, tail: [1_u32, 2, 3] });
    print_u64(rc.prefix);
    print_u32(rc.tail[1]);
}

fn hybrid_payload_enum_header() {
    let mut rec = MsgHeader { msg: Msg::Empty, tail: Aligned(bytes().value()) };
    let wide: &mut MsgHeader<dyn Measure> = &mut rec;
    wide.msg = Msg::Val(77);
    let got = match wide.msg {
        Msg::Empty => -1,
        Msg::Val(v) => v,
    };
    print_i32(got);
    wide.msg = Msg::Empty;
    print_bool(matches!(rec.msg, Msg::Empty));
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    hybrid_fields();
    hybrid_header();
    transparent();
    object_raw();
    byte_header();
    wrapped_byte_cast();
    nested();
    copy_bytes();
    slices();
    stride();
    offset_zero();
    hybrid_offset_zero();
    linear_tail_slices_and_copy();
    object_nested_slice_tail();
    hybrid_payload_enum_header();
}
