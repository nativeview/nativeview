//! Structs that are written one field at a time where nothing was before.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// `MaybeUninit`, and arrays of it.
mod stack {
    use super::*;
    use core::hint::black_box as bb;
    #[derive(Debug, Clone, PartialEq)]
    struct Conf {
        name: String,
        level: u32,
        on: bool,
        at: Pt,
        more: Option<Box<u32>>,
        wide: u64,
        list: [u16; 3],
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Pt {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    #[derive(Debug)]
    struct Sole {
        only: String,
    }
    // A struct that is written one field at a time.
    #[inline(never)]
    unsafe fn fill(p: *mut Conf, n: u32) {
        unsafe {
            ptr::addr_of_mut!((*p).name).write(format!("c{n}"));
            (&raw mut (*p).level).write(n);
            ptr::addr_of_mut!((*p).on).write(n % 2 == 0);
            (&raw mut (*p).at.x).write(1);
            (&raw mut (*p).at.y).write(-1);
            ptr::addr_of_mut!((*p).more).write(Some(Box::new(n + 1)));
            (*p).wide = 1 << 40;
            for i in 0..3 {
                (&raw mut (*p).list[i]).write(i as u16 + 5)
            }
        }
    }
    #[inline(never)]
    fn stack() {
        unsafe {
            let mut u = MaybeUninit::<Conf>::uninit();
            fill(u.as_mut_ptr(), 1);
            let c = u.assume_init();
            print_str(&format!("{c:?}"));
            let mut u = MaybeUninit::<Conf>::uninit();
            let p = u.as_mut_ptr();
            ptr::addr_of_mut!((*p).at).write(Pt { x: 3, y: 4 });
            ptr::addr_of_mut!((*p).name).write("n".to_owned());
            (*p).level = 2;
            (*p).on = true;
            (*p).wide = 3;
            (*p).list = [1, 2, 3];
            (&raw mut (*p).more).write(None);
            let r = u.assume_init_mut();
            r.level += 1;
            print_str(&format!("{r:?}"));
            u.assume_init_drop();
            let mut u = MaybeUninit::<Sole>::uninit();
            (&raw mut (*u.as_mut_ptr()).only).write("o".to_owned());
            print_str(&u.assume_init().only);
            let mut t = MaybeUninit::<(u32, String)>::uninit();
            (&raw mut (*t.as_mut_ptr()).0).write(5);
            (&raw mut (*t.as_mut_ptr()).1).write("t".to_owned());
            let t = t.assume_init();
            print_str(&t.1);
            print_u32(t.0);
            let mut p = MaybeUninit::<Pt>::uninit();
            (*p.as_mut_ptr()).x = 1;
            (*p.as_mut_ptr()).y = 2;
            print_i32(p.assume_init().y);
            let mut p = MaybeUninit::<Pt>::uninit();
            (&raw mut (*p.as_mut_ptr()).y).write(8);
            (&raw mut (*p.as_mut_ptr()).x).write(7);
            print_str(&format!("{:?}", p.assume_init()));
            let mut a: [MaybeUninit<Conf>; 3] = [const { MaybeUninit::uninit() }; 3];
            for (i, u) in a.iter_mut().enumerate() {
                fill(u.as_mut_ptr(), i as u32)
            }
            let a: [Conf; 3] = mem::transmute(a);
            print_str(&format!("{} {:?}", a[2].name, a[1].more));
            let mut n = MaybeUninit::<[[u32; 2]; 2]>::uninit();
            for i in 0..4 {
                n.as_mut_ptr().cast::<u32>().add(i).write(i as u32)
            }
            print_str(&format!("{:?}", n.assume_init()));
            let mut n = MaybeUninit::<[Pt; 2]>::uninit();
            for i in 0..2 {
                (&raw mut (*n.as_mut_ptr())[i].x).write(i as i32);
                (&raw mut (*n.as_mut_ptr())[i].y).write(9)
            }
            print_str(&format!("{:?}", n.assume_init()));
            struct Outer {
                inner: MaybeUninit<Conf>,
                k: u32,
            }
            let mut o = Outer {
                inner: MaybeUninit::uninit(),
                k: 4,
            };
            fill(o.inner.as_mut_ptr(), 6);
            print_str(&o.inner.assume_init_ref().name);
            o.inner.assume_init_drop();
            print_u32(o.k);
        }
    }
    #[inline(never)]
    fn heap() {
        unsafe {
            let mut b = Box::<Conf>::new_uninit();
            fill(b.as_mut_ptr(), 2);
            let b = b.assume_init();
            print_str(&format!("{b:?}"));
            drop(b);
            let mut b = Box::<Pt>::new_uninit();
            (&raw mut (*b.as_mut_ptr()).x).write(5);
            (*b.as_mut_ptr()).y = 6;
            print_str(&format!("{:?}", b.assume_init()));
            let mut r = Rc::<Conf>::new_uninit();
            fill(Rc::get_mut(&mut r).unwrap().as_mut_ptr(), 3);
            print_str(&r.assume_init().name);
            let mut r = Arc::<Pt>::new_uninit();
            let p = Arc::get_mut(&mut r).unwrap().as_mut_ptr();
            (*p).x = 1;
            (*p).y = 2;
            print_i32(r.assume_init().y);
            let mut v: Vec<Conf> = Vec::with_capacity(4);
            for i in 0..3 {
                let s = v.spare_capacity_mut();
                fill(s[0].as_mut_ptr(), i);
                let l = v.len();
                v.set_len(l + 1)
            }
            print_str(&format!(
                "{}",
                v.iter().map(|c| c.name.as_str()).collect::<String>()
            ));
            print_u32(v.iter().map(|c| *c.more.as_deref().unwrap()).sum());
            v.push(v[0].clone());
            v.push(v[1].clone());
            print_usize(v.len());
            drop(v);
            let mut v: Vec<Pt> = Vec::with_capacity(2);
            let p = v.as_mut_ptr();
            (&raw mut (*p.add(1)).x).write(3);
            (&raw mut (*p.add(1)).y).write(4);
            (&raw mut (*p).x).write(1);
            (*p).y = 2;
            v.set_len(2);
            print_str(&format!("{v:?}"));
            let l = core::alloc::Layout::new::<Conf>();
            let p = alloc::alloc::alloc(l).cast::<Conf>();
            fill(p, 7);
            print_str(&(*p).name);
            ptr::drop_in_place(p);
            alloc::alloc::dealloc(p.cast(), l);
            let mut b = Box::<[Conf]>::new_uninit_slice(2);
            fill(b[1].as_mut_ptr(), 1);
            fill(b[0].as_mut_ptr(), 0);
            let b = b.assume_init();
            print_str(&b[1].name);
            drop(b);
            let mut b = Box::<[Pt; 2]>::new_uninit();
            (*b.as_mut_ptr())[1].x = 5;
            (*b.as_mut_ptr())[1].y = 6;
            (*b.as_mut_ptr())[0] = Pt { x: 1, y: 1 };
            print_str(&format!("{:?}", b.assume_init()));
            let mut z = Box::<Pt>::new_zeroed();
            (*z.as_mut_ptr()).x = 5;
            print_str(&format!("{:?}", z.assume_init()));
            let mut z = MaybeUninit::<Pt>::zeroed();
            (*z.as_mut_ptr()).y = 5;
            print_str(&format!("{:?}", z.assume_init()));
        }
    }
    // Counted slices of arrays.
    #[derive(Debug, Clone, PartialEq)]
    struct Nm {
        s: String,
    }
    #[inline(never)]
    fn counted() {
        let r: Rc<[[u32; 2]]> = bb(vec![[1, 2], [3, 4], [5, 6]]).into();
        print_str(&format!("{r:?} {}", r.len()));
        let r: Rc<[[u8; 3]]> = (0..4).map(|i| [i; 3]).collect();
        print_str(&format!("{r:?}"));
        let r: Arc<[u32]> = Arc::from(Box::new([1u32, 2, 3]) as Box<[u32]>);
        print_str(&format!("{r:?}"));
        let r: Arc<[u32; 3]> = Arc::from(bb(Box::new([1u32, 2, 3])));
        print_str(&format!("{r:?}"));
        let r: Rc<[[u16; 2]; 2]> = Rc::from(bb(Box::new([[1u16, 2], [3, 4]])));
        print_str(&format!("{r:?}"));
        let s: Rc<[[u16; 2]]> = r.clone();
        print_usize(s.len());
        drop(r);
        print_u32(s[1][1] as u32);
        let r: Rc<[[Nm; 2]]> =
            bb(vec![[Nm { s: "a".to_owned() }, Nm { s: "b".to_owned() }]]).into();
        print_str(&format!("{r:?}"));
        let r: Arc<[[(u32, u64); 2]]> = [[(1, 2), (3, 4)], [(5, 6), (7, 8)]].into();
        print_u64(r[1][1].1);
        let r: Rc<[[u32; 2]]> = Rc::from(&[[1u32, 2], [3, 4]][..]);
        print_str(&format!("{r:?}"));
        let mut r: Rc<[[u32; 2]]> = Rc::from([[1u32, 2], [3, 4]]);
        Rc::get_mut(&mut r).unwrap()[1][0] = 30;
        print_str(&format!("{r:?}"));
        let w = Rc::downgrade(&r);
        print_usize(w.upgrade().unwrap().len());
        drop(r);
        print_bool(w.upgrade().is_none());
        let r: Rc<[[[u8; 2]; 2]]> = vec![[[1u8, 2], [3, 4]]; 2].into();
        print_u32(r[1][1][1] as u32);
        let r: Arc<[[&str; 1]]> = vec![["x"], ["y"]].into();
        print_str(r[1][0]);
        let r: Rc<[[f64; 2]]> = Vec::<[f64; 2]>::new().into();
        print_usize(r.len());
        let r: Rc<[[bool; 2]]> = [[true, false]; 2].iter().copied().collect();
        print_bool(r[1][0]);
        let r: Rc<[Option<u32>; 2]> = Rc::from(Box::new([Some(1), None]));
        print_bool(r[0].is_some());
        let r: Arc<[[u32; 2]]> = Arc::from(bb(vec![[1u32, 2]]).into_boxed_slice());
        print_u32(r[0][1]);
        let mut r: Arc<[[u32; 2]]> = Arc::from(vec![[1u32, 2], [3, 4]]);
        let k = r.clone();
        Arc::make_mut(&mut r)[0][0] = 9;
        print_str(&format!("{r:?} {k:?}"));
        let r: Rc<Nm> = Rc::from(Box::new(Nm {
            s: "boxed".to_owned(),
        }));
        print_str(&r.s);
        let r: Rc<u32> = Rc::from(Box::new(5));
        print_u32(*r);
        let r: Arc<str> = Arc::from("s".to_owned().into_boxed_str());
        print_str(&r);
        let c: Rc<[[u32; 2]]> = Vec::from([[1u32, 2]; 3])
            .into_iter()
            .filter(|a| a[0] == 1)
            .collect();
        print_usize(c.as_flattened().len());
    }
    pub(super) const CASES: &[Case] = &[("stack", stack)];
}

/// `Box::new_uninit`, `Rc::new_uninit`, and what a `Vec` has to spare.
mod heap {
    use super::*;
    use core::hint::black_box as bb;
    #[derive(Debug, Clone, PartialEq)]
    struct Conf {
        name: String,
        level: u32,
        on: bool,
        at: Pt,
        more: Option<Box<u32>>,
        wide: u64,
        list: [u16; 3],
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Pt {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    #[derive(Debug)]
    struct Sole {
        only: String,
    }
    // A struct that is written one field at a time.
    #[inline(never)]
    unsafe fn fill(p: *mut Conf, n: u32) {
        unsafe {
            ptr::addr_of_mut!((*p).name).write(format!("c{n}"));
            (&raw mut (*p).level).write(n);
            ptr::addr_of_mut!((*p).on).write(n % 2 == 0);
            (&raw mut (*p).at.x).write(1);
            (&raw mut (*p).at.y).write(-1);
            ptr::addr_of_mut!((*p).more).write(Some(Box::new(n + 1)));
            (*p).wide = 1 << 40;
            for i in 0..3 {
                (&raw mut (*p).list[i]).write(i as u16 + 5)
            }
        }
    }
    #[inline(never)]
    fn stack() {
        unsafe {
            let mut u = MaybeUninit::<Conf>::uninit();
            fill(u.as_mut_ptr(), 1);
            let c = u.assume_init();
            print_str(&format!("{c:?}"));
            let mut u = MaybeUninit::<Conf>::uninit();
            let p = u.as_mut_ptr();
            ptr::addr_of_mut!((*p).at).write(Pt { x: 3, y: 4 });
            ptr::addr_of_mut!((*p).name).write("n".to_owned());
            (*p).level = 2;
            (*p).on = true;
            (*p).wide = 3;
            (*p).list = [1, 2, 3];
            (&raw mut (*p).more).write(None);
            let r = u.assume_init_mut();
            r.level += 1;
            print_str(&format!("{r:?}"));
            u.assume_init_drop();
            let mut u = MaybeUninit::<Sole>::uninit();
            (&raw mut (*u.as_mut_ptr()).only).write("o".to_owned());
            print_str(&u.assume_init().only);
            let mut t = MaybeUninit::<(u32, String)>::uninit();
            (&raw mut (*t.as_mut_ptr()).0).write(5);
            (&raw mut (*t.as_mut_ptr()).1).write("t".to_owned());
            let t = t.assume_init();
            print_str(&t.1);
            print_u32(t.0);
            let mut p = MaybeUninit::<Pt>::uninit();
            (*p.as_mut_ptr()).x = 1;
            (*p.as_mut_ptr()).y = 2;
            print_i32(p.assume_init().y);
            let mut p = MaybeUninit::<Pt>::uninit();
            (&raw mut (*p.as_mut_ptr()).y).write(8);
            (&raw mut (*p.as_mut_ptr()).x).write(7);
            print_str(&format!("{:?}", p.assume_init()));
            let mut a: [MaybeUninit<Conf>; 3] = [const { MaybeUninit::uninit() }; 3];
            for (i, u) in a.iter_mut().enumerate() {
                fill(u.as_mut_ptr(), i as u32)
            }
            let a: [Conf; 3] = mem::transmute(a);
            print_str(&format!("{} {:?}", a[2].name, a[1].more));
            let mut n = MaybeUninit::<[[u32; 2]; 2]>::uninit();
            for i in 0..4 {
                n.as_mut_ptr().cast::<u32>().add(i).write(i as u32)
            }
            print_str(&format!("{:?}", n.assume_init()));
            let mut n = MaybeUninit::<[Pt; 2]>::uninit();
            for i in 0..2 {
                (&raw mut (*n.as_mut_ptr())[i].x).write(i as i32);
                (&raw mut (*n.as_mut_ptr())[i].y).write(9)
            }
            print_str(&format!("{:?}", n.assume_init()));
            struct Outer {
                inner: MaybeUninit<Conf>,
                k: u32,
            }
            let mut o = Outer {
                inner: MaybeUninit::uninit(),
                k: 4,
            };
            fill(o.inner.as_mut_ptr(), 6);
            print_str(&o.inner.assume_init_ref().name);
            o.inner.assume_init_drop();
            print_u32(o.k);
        }
    }
    #[inline(never)]
    fn heap() {
        unsafe {
            let mut b = Box::<Conf>::new_uninit();
            fill(b.as_mut_ptr(), 2);
            let b = b.assume_init();
            print_str(&format!("{b:?}"));
            drop(b);
            let mut b = Box::<Pt>::new_uninit();
            (&raw mut (*b.as_mut_ptr()).x).write(5);
            (*b.as_mut_ptr()).y = 6;
            print_str(&format!("{:?}", b.assume_init()));
            let mut r = Rc::<Conf>::new_uninit();
            fill(Rc::get_mut(&mut r).unwrap().as_mut_ptr(), 3);
            print_str(&r.assume_init().name);
            let mut r = Arc::<Pt>::new_uninit();
            let p = Arc::get_mut(&mut r).unwrap().as_mut_ptr();
            (*p).x = 1;
            (*p).y = 2;
            print_i32(r.assume_init().y);
            let mut v: Vec<Conf> = Vec::with_capacity(4);
            for i in 0..3 {
                let s = v.spare_capacity_mut();
                fill(s[0].as_mut_ptr(), i);
                let l = v.len();
                v.set_len(l + 1)
            }
            print_str(&format!(
                "{}",
                v.iter().map(|c| c.name.as_str()).collect::<String>()
            ));
            print_u32(v.iter().map(|c| *c.more.as_deref().unwrap()).sum());
            v.push(v[0].clone());
            v.push(v[1].clone());
            print_usize(v.len());
            drop(v);
            let mut v: Vec<Pt> = Vec::with_capacity(2);
            let p = v.as_mut_ptr();
            (&raw mut (*p.add(1)).x).write(3);
            (&raw mut (*p.add(1)).y).write(4);
            (&raw mut (*p).x).write(1);
            (*p).y = 2;
            v.set_len(2);
            print_str(&format!("{v:?}"));
            let l = core::alloc::Layout::new::<Conf>();
            let p = alloc::alloc::alloc(l).cast::<Conf>();
            fill(p, 7);
            print_str(&(*p).name);
            ptr::drop_in_place(p);
            alloc::alloc::dealloc(p.cast(), l);
            let mut b = Box::<[Conf]>::new_uninit_slice(2);
            fill(b[1].as_mut_ptr(), 1);
            fill(b[0].as_mut_ptr(), 0);
            let b = b.assume_init();
            print_str(&b[1].name);
            drop(b);
            let mut b = Box::<[Pt; 2]>::new_uninit();
            (*b.as_mut_ptr())[1].x = 5;
            (*b.as_mut_ptr())[1].y = 6;
            (*b.as_mut_ptr())[0] = Pt { x: 1, y: 1 };
            print_str(&format!("{:?}", b.assume_init()));
            let mut z = Box::<Pt>::new_zeroed();
            (*z.as_mut_ptr()).x = 5;
            print_str(&format!("{:?}", z.assume_init()));
            let mut z = MaybeUninit::<Pt>::zeroed();
            (*z.as_mut_ptr()).y = 5;
            print_str(&format!("{:?}", z.assume_init()));
        }
    }
    // Counted slices of arrays.
    #[derive(Debug, Clone, PartialEq)]
    struct Nm {
        s: String,
    }
    #[inline(never)]
    fn counted() {
        let r: Rc<[[u32; 2]]> = bb(vec![[1, 2], [3, 4], [5, 6]]).into();
        print_str(&format!("{r:?} {}", r.len()));
        let r: Rc<[[u8; 3]]> = (0..4).map(|i| [i; 3]).collect();
        print_str(&format!("{r:?}"));
        let r: Arc<[u32]> = Arc::from(Box::new([1u32, 2, 3]) as Box<[u32]>);
        print_str(&format!("{r:?}"));
        let r: Arc<[u32; 3]> = Arc::from(bb(Box::new([1u32, 2, 3])));
        print_str(&format!("{r:?}"));
        let r: Rc<[[u16; 2]; 2]> = Rc::from(bb(Box::new([[1u16, 2], [3, 4]])));
        print_str(&format!("{r:?}"));
        let s: Rc<[[u16; 2]]> = r.clone();
        print_usize(s.len());
        drop(r);
        print_u32(s[1][1] as u32);
        let r: Rc<[[Nm; 2]]> =
            bb(vec![[Nm { s: "a".to_owned() }, Nm { s: "b".to_owned() }]]).into();
        print_str(&format!("{r:?}"));
        let r: Arc<[[(u32, u64); 2]]> = [[(1, 2), (3, 4)], [(5, 6), (7, 8)]].into();
        print_u64(r[1][1].1);
        let r: Rc<[[u32; 2]]> = Rc::from(&[[1u32, 2], [3, 4]][..]);
        print_str(&format!("{r:?}"));
        let mut r: Rc<[[u32; 2]]> = Rc::from([[1u32, 2], [3, 4]]);
        Rc::get_mut(&mut r).unwrap()[1][0] = 30;
        print_str(&format!("{r:?}"));
        let w = Rc::downgrade(&r);
        print_usize(w.upgrade().unwrap().len());
        drop(r);
        print_bool(w.upgrade().is_none());
        let r: Rc<[[[u8; 2]; 2]]> = vec![[[1u8, 2], [3, 4]]; 2].into();
        print_u32(r[1][1][1] as u32);
        let r: Arc<[[&str; 1]]> = vec![["x"], ["y"]].into();
        print_str(r[1][0]);
        let r: Rc<[[f64; 2]]> = Vec::<[f64; 2]>::new().into();
        print_usize(r.len());
        let r: Rc<[[bool; 2]]> = [[true, false]; 2].iter().copied().collect();
        print_bool(r[1][0]);
        let r: Rc<[Option<u32>; 2]> = Rc::from(Box::new([Some(1), None]));
        print_bool(r[0].is_some());
        let r: Arc<[[u32; 2]]> = Arc::from(bb(vec![[1u32, 2]]).into_boxed_slice());
        print_u32(r[0][1]);
        let mut r: Arc<[[u32; 2]]> = Arc::from(vec![[1u32, 2], [3, 4]]);
        let k = r.clone();
        Arc::make_mut(&mut r)[0][0] = 9;
        print_str(&format!("{r:?} {k:?}"));
        let r: Rc<Nm> = Rc::from(Box::new(Nm {
            s: "boxed".to_owned(),
        }));
        print_str(&r.s);
        let r: Rc<u32> = Rc::from(Box::new(5));
        print_u32(*r);
        let r: Arc<str> = Arc::from("s".to_owned().into_boxed_str());
        print_str(&r);
        let c: Rc<[[u32; 2]]> = Vec::from([[1u32, 2]; 3])
            .into_iter()
            .filter(|a| a[0] == 1)
            .collect();
        print_usize(c.as_flattened().len());
    }
    pub(super) const CASES: &[Case] = &[("heap", heap)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(stack::CASES);
    run(heap::CASES);
}
