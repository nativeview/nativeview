//! Pointers that are masked, moved by bytes, or put together from an address and a length after they went
//! through `*const ()`, which says nothing about what they point at. And pointers as a word, in a type
//! that holds none.
#![no_std]
#![no_main]
#![allow(internal_features)]
#![feature(core_intrinsics, ptr_mask, ptr_metadata, set_ptr_value)]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use core::num::NonZeroUsize;
use prelude::*;

/// `ptr::mask` stays in the allocation it started in.
mod masks {
    use super::*;
    use core::hint::black_box as bb;
    static NUMS: [u32; 4] = [10, 20, 30, 40];
    #[repr(align(16))]
    #[derive(Clone, Copy)]
    struct Wide16([u32; 8]);
    #[derive(Clone, Copy)]
    struct Two {
        a: u64,
        b: u32,
    }
    macro_rules! masks {
        ($name:ident $lin:expr) => {
            #[inline(never)]
            fn $name() {
                unsafe {
                    if $lin {
                        print_i32(bb(bytes()).0)
                    }
                    let a = bb(Wide16([1, 2, 3, 4, 5, 6, 7, 8]));
                    let p = a.0.as_ptr();
                    print_u32(*p.add(3).mask(!7));
                    print_u32(*p.add(7).mask(!15));
                    print_u32(*p.add(6).mask(!0));
                    print_u32(*p.add(6).mask(!3));
                    print_bool(p.add(5).mask(!15) == p.add(4));
                    print_usize(p.add(7).mask(!15).offset_from(p) as usize);
                    print_u32(*p.cast::<u8>().add(23).mask(!7).cast::<u32>());
                    print_u32(*p.cast::<u8>().add(23).mask(!7) as u32);
                    print_u32(*p.cast::<u16>().add(11).mask(!3) as u32);
                    print_u32(*p.cast::<u64>().add(3).mask(!15) as u32);
                    print_u32(*core::intrinsics::ptr_mask::<u32>(p.add(7), !15));
                    print_u32(
                        *core::intrinsics::ptr_mask::<()>(p.add(7).cast(), !15).cast::<u32>(),
                    );
                    print_u32(
                        *core::intrinsics::ptr_mask::<u8>(p.add(7).cast(), !15).cast::<u32>(),
                    );
                    print_u32(
                        *core::intrinsics::ptr_mask::<u16>(p.add(7).cast(), !3).add(1) as u32,
                    );
                    print_bool(p.mask(0).is_null());
                    print_bool(ptr::null::<u32>().mask(!0).is_null());
                    print_usize(p.add(1).mask(7).addr());
                    print_usize(ptr::without_provenance::<u32>(0x1237).mask(!0xf).addr());
                    let mut m = bb(Wide16([0; 8]));
                    let q = m.0.as_mut_ptr();
                    *q.add(3).mask(!7) = 9;
                    *q.cast::<u8>().add(29).mask(!3) = 5;
                    print_u32(m.0[2] + m.0[7]);
                    let tagged = p.add(2).map_addr(|at| at | 3);
                    print_usize(tagged.addr() & 3);
                    print_u32(*tagged.mask(!3));
                    print_u32(*tagged.map_addr(|at| at & !3));
                    let pairs = bb([Two { a: 1, b: 2 }, Two { a: 3, b: 4 }, Two { a: 5, b: 6 }]);
                    let r = pairs.as_ptr();
                    print_u32((*r.add(2).mask(!7)).b);
                    print_u32((*core::intrinsics::ptr_mask::<Two>(r.add(1), !7)).a as u32);
                    print_u32(*(&raw const (*r.add(1)).b).mask(!3));
                    let v = bb(alloc::vec![7_u32, 8, 9]);
                    let s: *const [u32] = &raw const v[1..];
                    print_usize(s.mask(!3).len());
                    print_u32((&*s.mask(!3))[1]);
                    print_u32(*(&raw const NUMS[3]).mask(!3));
                    let z = bb(Box::new(77_u64));
                    print_u64(*(&raw const *z).mask(!7));
                    let d: *const dyn Fn() -> u32 = &|| 5;
                    let _ = d.mask(!0);
                    let t = bb([true, false, true]);
                    print_bool(*t.as_ptr().add(2).mask(!0));
                    let l = bb([Pair(1, 2), Pair(3, 4), Pair(5, 6)]);
                    let lp = l.as_ptr();
                    print_i32((*lp.add(2).mask(!3)).1);
                    print_i32(*lp.add(1).cast::<u8>().add(7).mask(!3).cast::<i32>());
                    print_i32((*core::intrinsics::ptr_mask::<Pair>(lp.add(1), !3)).0);
                }
            }
        };
    }
    masks!(masks_objects false);
    masks!(masks_linear true);
    fn objects() {
        masks_objects()
    }

    fn linear() {
        masks_linear()
    }

    pub(super) const CASES: &[Case] = &[("objects", objects), ("linear", linear)];
}

/// A struct behind a `*const ()`, a struct next to it, and what is in either.
mod erased {
    use super::*;
    use core::hint::black_box as bb;
    #[derive(Clone, Copy)]
    struct Two {
        a: u64,
        b: u32,
    }
    #[derive(Clone, Copy)]
    struct Deep {
        two: Two,
        c: u8,
    }
    fn structs() {
        unsafe {
            let pairs = bb([Two { a: 1, b: 2 }, Two { a: 3, b: 4 }, Two { a: 5, b: 6 }]);
            let r = pairs.as_ptr();
            let e: *const () = r.add(1).cast();
            print_u32((*e.cast::<Two>()).b);
            print_u64(*e.cast::<u64>());
            print_u32((*e.cast::<u8>().add(16).cast::<Two>()).b);
            print_u32((*e.cast::<u8>().sub(16).cast::<Two>()).b);
            print_u32((*e.byte_add(16).cast::<Two>()).b);
            print_u64(*e.byte_add(16).cast::<u64>());
            print_usize(e.byte_add(16).addr() - r.addr());
            print_usize(e.cast::<u8>().addr() - r.addr());
            print_bool(e.cast::<u8>().add(16).cast::<Two>() == r.add(2));
            print_u32(*(&raw const (*r.add(2)).b).cast::<()>().cast::<u32>());
            print_u32(
                *(&raw const (*r.add(2)).b)
                    .cast::<()>()
                    .cast::<u8>()
                    .cast::<u32>(),
            );
            print_u32(
                *(&raw const (*r.add(2)).b)
                    .cast::<()>()
                    .byte_add(0)
                    .cast::<u32>(),
            );
            print_u32(*e.cast::<u8>().add(16).cast::<()>().cast::<u64>() as u32);
            let deep = bb([
                Deep {
                    two: pairs[0],
                    c: 1,
                },
                Deep {
                    two: pairs[1],
                    c: 2,
                },
            ]);
            let d: *const () = deep.as_ptr().add(1).cast();
            print_u64(*d.cast::<u64>());
            print_u32((*d.cast::<Two>()).b);
            print_u32((*d.cast::<Deep>()).c as u32);
            print_u32((*d.byte_sub(24).cast::<Two>()).b);
            print_u32((*d.byte_sub(24).cast::<Deep>()).c as u32);
            let mut nums = bb([1_u32, 2, 3, 4]);
            let n: *mut () = nums.as_mut_ptr().add(1).cast();
            print_u32(*n.byte_add(4).cast::<u32>());
            *n.byte_add(8).cast::<u32>() = 9;
            print_u32(nums[3]);
            print_u32(*n.cast::<u8>().add(1) as u32);
            print_u32(*n.cast::<u16>().add(2) as u32);
            let boxed = Box::into_raw(Box::new(Two { a: 7, b: 8 }));
            let x: *mut () = boxed.cast();
            print_u64(*x.cast::<u64>());
            print_u32((*x.cast::<u8>().cast::<Two>()).b);
            drop(Box::from_raw(x.cast::<u8>().cast::<Two>()));
        }
    }

    pub(super) const CASES: &[Case] = &[("structs", structs)];
}

/// Slices and strings made of a `*const ()` and a length.
mod rebuilt {
    use super::*;
    use core::hint::black_box as bb;
    #[derive(Clone, Copy)]
    struct Two {
        a: u64,
        b: u32,
    }
    /// Fat pointers put together from a pointer to nothing and a length.
    macro_rules! rebuilt {
        ($name:ident $lin:expr) => {
            #[inline(never)]
            fn $name() {
                unsafe {
                    if $lin {
                        print_i32(bb(bytes()).0)
                    }
                    let v = bb(alloc::vec![7_u32, 8, 9]);
                    let p: *const () = v.as_ptr().add(1).cast();
                    let s: *const [u32] = ptr::from_raw_parts(p, bb(2));
                    print_u32((&*s)[1]);
                    print_usize(s.len());
                    let b: *const [u8] = ptr::from_raw_parts(p, bb(5));
                    print_u32((&*b)[4] as u32);
                    print_u32((&*b)[0] as u32);
                    let h: *const [u16] = ptr::from_raw_parts(p, bb(3));
                    print_u32((&*h)[2] as u32);
                    let t = bb([Two { a: 1, b: 2 }, Two { a: 3, b: 4 }, Two { a: 5, b: 6 }]);
                    let q: *const () = t.as_ptr().add(1).cast();
                    let s: *const [Two] = ptr::from_raw_parts(q, bb(2));
                    print_u32((&*s)[1].b);
                    print_u64((&*s).iter().map(|two| two.a).sum());
                    let s: *const [Two] = ptr::from_raw_parts(q.byte_add(16), bb(1));
                    print_u32((&*s)[0].b);
                    let text = bb(alloc::string::String::from("héllo wörld"));
                    let c: *const () = text.as_ptr().add(3).cast();
                    let s: *const str = ptr::from_raw_parts(c, bb(3));
                    print_str(&*s);
                    let n: *const () = (&raw const *v).cast();
                    let _ = n;
                    let word = bb([0x6c6c_6548_u32, 0x216f]);
                    let w: *const str = ptr::from_raw_parts(word.as_ptr().cast::<()>(), bb(6));
                    print_str(&*w);
                    let mut m = bb([1_u32, 2, 3]);
                    let k: *mut [u32] =
                        ptr::from_raw_parts_mut(m.as_mut_ptr().add(1).cast::<()>(), bb(2));
                    (&mut *k)[1] = 30;
                    (&mut *k)[0] = 20;
                    print_u32(m.iter().sum());
                    let l = bb([Pair(1, 2), Pair(3, 4), Pair(5, 6)]);
                    let s: *const [Pair] =
                        ptr::from_raw_parts(l.as_ptr().add(1).cast::<()>(), bb(2));
                    print_i32((&*s)[1].1);
                    let s: *const [i32] =
                        ptr::from_raw_parts(l.as_ptr().add(1).cast::<()>(), bb(4));
                    print_i32((&*s)[3]);
                    let e: *const [u32] =
                        ptr::from_raw_parts(ptr::dangling::<u32>().cast::<()>(), 0);
                    print_usize(e.len());
                    for x in &*e {
                        print_u32(*x)
                    }
                    let units: *const [()] = ptr::from_raw_parts(p, bb(4));
                    print_usize(units.len());
                    let rows = bb([[1_u8, 2], [3, 4], [5, 6]]);
                    let s: *const [[u8; 2]] =
                        ptr::from_raw_parts(rows.as_ptr().add(1).cast::<()>(), bb(2));
                    print_u32((&*s)[1][0] as u32);
                    let s: *const [u8] = (&raw const rows[1..])
                        .cast::<u8>()
                        .sub(1)
                        .cast::<()>()
                        .cast::<u8>()
                        .with_metadata_of(&raw const rows[0][..]);
                    print_u32((&*s)[1] as u32);
                }
            }
        };
    }
    rebuilt!(rebuilt_objects false);
    rebuilt!(rebuilt_linear true);
    fn objects() {
        rebuilt_objects()
    }

    fn linear() {
        rebuilt_linear()
    }

    pub(super) const CASES: &[Case] = &[("objects", objects), ("linear", linear)];
}

/// `Option<NonZeroUsize>`, an array of bytes and a `MaybeUninit<usize>` get the address.
mod words {
    use super::*;
    use core::hint::black_box as bb;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Halves {
        a: u16,
        b: u16,
    }
    #[derive(Clone, Copy)]
    struct Two {
        a: u64,
        b: u32,
    }
    /// The word of a pointer as something that holds no pointer, and back.
    macro_rules! words {
        ($name:ident $lin:expr) => {
            #[inline(never)]
            fn $name() {
                unsafe {
                    if $lin {
                        print_i32(bb(bytes()).0)
                    }
                    let p = ptr::NonNull::<u32>::dangling();
                    print_usize(p.as_ptr() as usize);
                    print_usize(p.addr().get());
                    let v = bb(vec![7_u32, 8, 9]);
                    let q = ptr::NonNull::new(v.as_ptr().cast_mut()).unwrap();
                    let at = q.as_ptr().add(1);
                    print_bool(q.addr().get() == v.as_ptr() as usize);
                    print_bool(q.addr().get() == v.as_ptr().addr());
                    print_usize(ptr::NonNull::new_unchecked(at).addr().get() - q.addr().get());
                    let n: Option<NonZeroUsize> = mem::transmute(at);
                    print_bool(n.map(|n| n.get()) == Some(at as usize));
                    let r: *const u32 = mem::transmute(n);
                    print_u32(*r);
                    print_bool(r == at);
                    let n: Option<NonZeroUsize> = mem::transmute(ptr::null::<u32>());
                    print_bool(n.is_none());
                    let r: *const u32 = mem::transmute(n);
                    print_bool(r.is_null());
                    let h: [u8; mem::size_of::<usize>()] = mem::transmute(at);
                    print_bool(usize::from_ne_bytes(h) == at as usize);
                    let r: *const u32 = mem::transmute(h);
                    print_u32(*r);
                    let u: MaybeUninit<usize> = mem::transmute(at);
                    print_bool(u.assume_init() == at as usize);
                    let r: *const u32 = mem::transmute(u);
                    print_u32(*r);
                    let pairs = bb([Two { a: 1, b: 2 }, Two { a: 3, b: 4 }]);
                    let t: *const Two = &raw const pairs[1];
                    let n: Option<NonZeroUsize> = mem::transmute(t);
                    print_bool(n.unwrap().get() == t.addr());
                    let r: *const Two = mem::transmute(n);
                    print_u32((*r).b);
                    print_u64((*r).a);
                    let r: &Two = mem::transmute(n);
                    print_u32(r.b);
                    let e: *const () = t.cast();
                    let n: Option<NonZeroUsize> = mem::transmute(e);
                    print_bool(n.unwrap().get() == t.addr());
                    let l = bb([Pair(1, 2), Pair(3, 4)]);
                    let t: *const Pair = &raw const l[1];
                    let n: Option<NonZeroUsize> = mem::transmute(t);
                    print_bool(n.unwrap().get() == t.addr());
                    let r: *const Pair = mem::transmute(n);
                    print_i32((*r).1);
                    let b = Box::new(77_u32);
                    let n: NonZeroUsize = mem::transmute(b);
                    print_bool(n.get() != 0);
                    let b: Box<u32> = mem::transmute(n);
                    print_u32(*b);
                    let o: Option<ptr::NonNull<u32>> = mem::transmute(at);
                    print_u32(*o.unwrap().as_ptr());
                    let o: Option<&u32> = mem::transmute(at);
                    print_u32(*o.unwrap());
                    let w: ManuallyDrop<*const u32> = mem::transmute(at);
                    print_u32(**w);
                    print_usize(p.map_addr(|a| a.checked_add(4).unwrap()).addr().get());
                    print_u32(*q.map_addr(|a| a.checked_add(8).unwrap()).as_ptr());
                    print_u32(*q.with_addr(NonZeroUsize::new(at.addr()).unwrap()).as_ptr());
                }
            }
        };
    }
    words!(words_objects false);
    words!(words_linear true);
    fn objects() {
        words_objects()
    }

    fn linear() {
        words_linear()
    }

    pub(super) const CASES: &[Case] = &[("objects", objects), ("linear", linear)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(masks::CASES);
    run(erased::CASES);
    run(rebuilt::CASES);
    run(words::CASES);
}
