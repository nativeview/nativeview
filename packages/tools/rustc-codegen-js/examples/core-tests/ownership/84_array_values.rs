//! Arrays that are copied, swapped and replaced as a value, where one of the two places holds an array and the
//! other is a part of a longer one, in every combination.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// Each place as the source and as the target, with elements of every kind.
mod moves {
    use super::*;
    use core::hint::black_box as bb;
    // Arrays that are copied between a place that holds one and a window over elements.
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct P {
        x: i32,
        y: i32,
    }
    #[derive(Clone, PartialEq, Debug)]
    struct Nm {
        s: String,
        n: u32,
    }
    #[inline(never)]
    fn boxes() {
        let b = bb(Box::new([1u32, 2, 3])).clone();
        print_str(&format!("{b:?}"));
        print_str(&format!("{:?}", bb(vec![Box::new([7u32, 8]); 2])));
        let orig = bb(Some(Box::new([1u8; 2])));
        print_bool(orig.clone() == orig);
        print_str(&format!("{:?}", orig.clone()));
        let v: Vec<Box<[P; 2]>> = bb(vec![
            Box::new([P { x: 1, y: 2 }, P { x: 3, y: 4 }]),
            Box::new([P { x: 5, y: 6 }, P { x: 7, y: 8 }]),
        ]);
        let mut w = v.clone();
        w[0][1].x = 30;
        print_str(&format!("{v:?} {w:?}"));
        let n = bb(Box::new([
            Nm {
                s: "a".to_owned(),
                n: 1,
            },
            Nm {
                s: "b".to_owned(),
                n: 2,
            },
        ]));
        let mut m = n.clone();
        m[0].s.push('!');
        print_str(&format!("{n:?} {m:?}"));
        let b = bb(Box::new([[1u16, 2], [3, 4]])).clone();
        print_str(&format!("{b:?}"));
        let b = bb(Box::new([1.5f64, 2.5])).clone();
        print_str(&format!("{b:?}"));
        let b = bb(Box::new([1u64 << 40; 2])).clone();
        print_str(&format!("{b:?}"));
        let b = bb(Box::new([true, false])).clone();
        print_str(&format!("{b:?}"));
        let b = bb(Box::new([Some(1u32), None])).clone();
        print_str(&format!("{b:?}"));
        let b = bb(Box::new(["x", "y"])).clone();
        print_str(&format!("{b:?}"));
        let e = bb(Box::new([0u32; 0])).clone();
        print_usize(e.len());
    }
    #[inline(never)]
    fn counted() {
        let mut a = bb(Rc::new([1u8, 2]));
        let b = Rc::clone(&a);
        Rc::make_mut(&mut a)[0] = 9;
        print_str(&format!("{a:?} {b:?}"));
        let mut a = bb(Arc::new([P { x: 1, y: 2 }; 2]));
        let b = Arc::clone(&a);
        Arc::make_mut(&mut a)[1].y = 7;
        print_str(&format!("{a:?} {b:?}"));
        let mut a = bb(Rc::new([Nm {
            s: "q".to_owned(),
            n: 3,
        }]));
        let b = a.clone();
        Rc::make_mut(&mut a)[0].s.push('z');
        print_str(&format!("{a:?} {b:?}"));
        let mut a = bb(Rc::new([[1u32; 2]; 2]));
        let b = a.clone();
        Rc::make_mut(&mut a)[1][0] = 5;
        print_str(&format!("{a:?} {b:?}"));
        print_str(&format!("{:?}", Rc::unwrap_or_clone(a)));
        let mut only = Rc::new([4u8; 3]);
        Rc::make_mut(&mut only)[2] = 1;
        print_str(&format!("{only:?}"));
        let w = Rc::downgrade(&only);
        Rc::make_mut(&mut only)[0] = 2;
        print_bool(w.upgrade().is_none());
        print_str(&format!("{only:?}"));
    }
    #[inline(never)]
    unsafe fn copy<T>(from: *const T, to: *mut T, n: usize) {
        unsafe { ptr::copy_nonoverlapping(from, to, n) }
    }
    #[inline(never)]
    unsafe fn shift<T>(from: *const T, to: *mut T, n: usize) {
        unsafe { ptr::copy(from, to, n) }
    }
    macro_rules! raw {
        ($name:ident $t:ty, $a:expr, $b:expr, $z:expr) => {
            #[inline(never)]
            fn $name() {
                unsafe {
                    let (a, b, z): ($t, $t, $t) = ($a, $b, $z);
                    // plain to plain, plain to window, window to plain, window to window.
                    let x = bb([a, b]);
                    let mut y = bb([z, z]);
                    copy(&raw const x, &raw mut y, 1);
                    print_str(&format!("{y:?}"));
                    let mut v = bb(vec![z, z, z, z]);
                    copy(&raw const x, v.as_mut_ptr().cast::<[$t; 2]>().add(1), 1);
                    print_str(&format!("{v:?}"));
                    let mut y = bb([z, z]);
                    copy(v.as_ptr().add(1).cast::<[$t; 2]>(), &raw mut y, 1);
                    print_str(&format!("{y:?}"));
                    let mut w = bb(vec![z, z, z, z]);
                    copy(v.as_ptr().cast::<[$t; 2]>(), w.as_mut_ptr().cast(), 2);
                    print_str(&format!("{w:?}"));
                    shift(
                        w.as_ptr().cast::<[$t; 2]>().add(1),
                        w.as_mut_ptr().cast(),
                        1,
                    );
                    print_str(&format!("{w:?}"));
                    shift(
                        w.as_ptr().cast::<[$t; 2]>(),
                        w.as_mut_ptr().add(1).cast(),
                        1,
                    );
                    print_str(&format!("{w:?}"));
                    // Rows of an array of arrays, and heap blocks.
                    let mut rows = bb([[z, z], [z, z], [z, z]]);
                    copy(v.as_ptr().cast::<[$t; 2]>(), rows.as_mut_ptr().add(1), 2);
                    print_str(&format!("{rows:?}"));
                    copy(rows.as_ptr().add(1), w.as_mut_ptr().cast(), 2);
                    print_str(&format!("{w:?}"));
                    shift(rows.as_ptr().add(1), rows.as_mut_ptr(), 2);
                    print_str(&format!("{rows:?}"));
                    let mut hb = bb(Box::new([z, z]));
                    copy(&raw const x, &raw mut *hb, 1);
                    print_str(&format!("{hb:?}"));
                    let mut y = bb([z, z]);
                    copy(&raw const *hb, &raw mut y, 1);
                    y[0] = z;
                    print_str(&format!("{y:?} {hb:?}"));
                    // Swaps, replaces, reads and writes.
                    let mut p = bb([a, b]);
                    let mut q = bb([z, z]);
                    mem::swap(&mut p, &mut q);
                    print_str(&format!("{p:?} {q:?}"));
                    mem::swap(&mut *hb, &mut p);
                    print_str(&format!("{p:?} {hb:?}"));
                    let mut v = bb(vec![a, b, z, z]);
                    ptr::swap(
                        v.as_mut_ptr().cast::<[$t; 2]>(),
                        v.as_mut_ptr().add(2).cast(),
                    );
                    print_str(&format!("{v:?}"));
                    ptr::swap(v.as_mut_ptr().cast::<[$t; 2]>(), &raw mut q);
                    print_str(&format!("{v:?} {q:?}"));
                    ptr::swap_nonoverlapping(
                        v.as_mut_ptr().cast::<[$t; 2]>(),
                        v.as_mut_ptr().add(2).cast(),
                        1,
                    );
                    print_str(&format!("{v:?}"));
                    let old = ptr::replace(v.as_mut_ptr().cast::<[$t; 2]>(), [b, b]);
                    print_str(&format!("{old:?} {v:?}"));
                    let r = ptr::read(v.as_ptr().add(1).cast::<[$t; 2]>());
                    ptr::write(v.as_mut_ptr().add(2).cast::<[$t; 2]>(), r);
                    print_str(&format!("{r:?} {v:?}"));
                    v.as_mut_ptr().cast::<[$t; 2]>().write_unaligned([a, z]);
                    print_str(&format!(
                        "{v:?} {:?}",
                        v.as_ptr().cast::<[$t; 2]>().read_unaligned()
                    ));
                    let t = mem::replace(&mut *hb, [z, a]);
                    print_str(&format!("{t:?} {hb:?}"));
                    let (l, r) = v.split_at_mut(2);
                    l.first_chunk_mut::<2>().unwrap().swap_with_slice(r);
                    print_str(&format!("{v:?}"));
                    *v.first_chunk_mut::<2>().unwrap() = [z, b];
                    print_str(&format!("{v:?}"));
                    v.as_chunks_mut::<2>().0.swap(0, 1);
                    print_str(&format!("{v:?}"));
                    v.as_chunks_mut::<2>().0.reverse();
                    v.as_chunks_mut::<2>().0.copy_within(0..1, 1);
                    print_str(&format!("{v:?}"));
                }
            }
        };
    }
    raw!(raw_u32 u32, 1, 2, 9);
    fn u32() {
        raw_u32()
    }

    raw!(raw_u8 u8, 1, 2, 9);
    fn u8() {
        raw_u8()
    }

    raw!(raw_u64 u64, 1 << 40, 2, 9);
    fn u64() {
        raw_u64()
    }

    raw!(raw_f64 f64, 1.5, 2.5, 0.0);
    fn f64() {
        raw_f64()
    }

    raw!(raw_bool bool, true, true, false);
    fn bool() {
        raw_bool()
    }

    raw!(raw_pair P, P { x: 1, y: 2 }, P { x: 3, y: 4 }, P { x: 0, y: 0 });
    fn pair() {
        raw_pair()
    }

    raw!(raw_row [u16; 2], [1, 2], [3, 4], [0, 0]);
    fn row() {
        raw_row()
    }

    raw!(raw_text &'static str, "a", "b", "z");
    fn text() {
        raw_text()
    }

    raw!(raw_some Option<u32>, Some(1), Some(2), None);
    fn some() {
        raw_some()
    }

    pub(super) const CASES: &[Case] = &[
        ("boxes", boxes),
        ("counted", counted),
        ("u32", u32),
        ("u8", u8),
        ("u64", u64),
        ("f64", f64),
        ("bool", bool),
        ("pair", pair),
        ("row", row),
        ("text", text),
        ("some", some),
    ];
}

/// What was swapped is not shared.
mod swaps {
    use super::*;
    use core::hint::black_box as bb;
    #[inline(never)]
    fn swaps() {
        let mut hb = bb(Box::new([1u32, 2]));
        let mut p = bb([9u32, 9]);
        mem::swap(&mut *hb, &mut p);
        print_str(&format!("{p:?} {hb:?}"));
    }
    #[inline(never)]
    fn locals() {
        let mut q = bb([1u32, 2]);
        let mut p = bb([9u32, 9]);
        mem::swap(&mut q, &mut p);
        print_str(&format!("{p:?} {q:?}"));
    }
    pub(super) const CASES: &[Case] = &[("swaps", swaps), ("locals", locals)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(moves::CASES);
    run(swaps::CASES);
}
