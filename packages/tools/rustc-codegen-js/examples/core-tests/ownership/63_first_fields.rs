//! A pointer to an aggregate is one to its first field as well, all the way down, and in `#[repr(C)]` back
//! again. Through `*const ()` and `*const c_void` neither type is known where the pointer is cast, so the
//! place is found by the fields the target has.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// The functions take an erased pointer and are not inlined.
mod fields {
    use super::*;

    #[inline(never)]
    fn first_field(p: *const core::ffi::c_void) -> (u32, u64) {
        let h = unsafe { &*p.cast::<Head>() };
        (h.id, h.hash)
    }
    #[inline(never)]
    fn first_id(p: *const core::ffi::c_void) -> u32 {
        unsafe { *p.cast::<u32>() }
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Head {
        id: u32,
        size: u32,
        hash: u64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Sub {
        head: Head,
        extra: u32,
    }
    #[repr(C)]
    struct Owner {
        sub: Sub,
        tag: u32,
    }
    fn first_field_case() {
        let head = Head {
            id: 7,
            size: 1,
            hash: 1 << 40,
        };
        let sub = Sub { head, extra: 5 };
        let raw = Box::into_raw(Box::new(Owner { sub, tag: 9 }));
        let all = [
            Owner { sub, tag: 1 },
            Owner {
                sub: Sub {
                    head: Head { id: 8, ..head },
                    extra: 6,
                },
                tag: 2,
            },
        ];
        unsafe {
            for p in [
                raw.cast::<core::ffi::c_void>().cast_const(),
                (&raw const (*raw).sub).cast(),
                (&raw const (*raw).sub.head).cast(),
                all.as_ptr().cast(),
                all.as_ptr().add(1).cast(),
                all.as_ptr()
                    .cast::<u8>()
                    .add(mem::size_of::<Owner>())
                    .cast(),
            ] {
                let (id, hash) = first_field(p);
                print_u32(id);
                print_u32((hash >> 40) as u32);
                print_u32(first_id(p));
                print_u32((*p.cast::<Sub>()).extra);
            }
            (*raw.cast::<core::ffi::c_void>().cast::<Head>()).id = 70;
            print_u32((*raw).sub.head.id);
            print_u32(
                (*raw
                    .cast::<Sub>()
                    .cast::<core::ffi::c_void>()
                    .cast::<Owner>())
                .tag,
            );
            print_u32((*raw.cast::<Sub>().cast::<()>().cast::<Owner>()).tag);
            drop(Box::from_raw(raw));
        }
    }

    struct Named {
        name: String,
        id: u32,
    }
    #[repr(C)]
    struct Holder {
        named: Named,
        next: Option<Box<u32>>,
    }
    #[inline(never)]
    fn name_of<'a>(p: *const ()) -> &'a str {
        unsafe { &(*p.cast::<Named>()).name }
    }
    #[inline(never)]
    fn name_of_void<'a>(p: *const core::ffi::c_void) -> &'a str {
        unsafe { &(*p.cast::<Named>()).name }
    }
    #[inline(never)]
    fn erased_id(p: *const ()) -> u32 {
        unsafe { *p.cast::<u32>() }
    }
    fn first_named() {
        let mut h = Holder {
            named: Named {
                name: "ada".into(),
                id: 3,
            },
            next: None,
        };
        {
            let p = &raw mut h;
            print_str(name_of(p.cast::<()>()));
            print_str(name_of_void(p.cast()));
            print_str(name_of((&raw const h.named).cast()));
            unsafe {
                (*p.cast::<()>().cast::<Named>()).name.push('!');
                (*p.cast::<()>().cast::<Named>()).id += 1;
            }
        }
        print_str(&h.named.name);
        print_u32(h.named.id);
        let heads = [
            Sub {
                head: Head {
                    id: 5,
                    size: 0,
                    hash: 0,
                },
                extra: 1,
            },
            Sub {
                head: Head {
                    id: 6,
                    size: 0,
                    hash: 0,
                },
                extra: 2,
            },
        ];
        for s in &heads {
            print_u32(erased_id((s as *const Sub).cast()));
        }
        unsafe {
            print_u32((*heads.as_ptr().add(1).cast::<()>().cast::<Head>()).id);
            print_u32((*heads.as_ptr().cast::<()>().cast::<Sub>().add(1)).extra);
        }
    }

    trait Shape {
        fn sum(&self) -> u32;
    }
    impl<const N: usize> Shape for [u32; N] {
        fn sum(&self) -> u32 {
            self.iter().sum()
        }
    }
    impl Shape for u32 {
        fn sum(&self) -> u32 {
            *self
        }
    }
    impl Shape for Sub {
        fn sum(&self) -> u32 {
            self.extra
        }
    }
    #[inline(never)]
    fn data(shape: &dyn Shape) -> *const () {
        (shape as *const dyn Shape).cast()
    }
    fn from_dyn() {
        let row = [0x0101u32, 2, 3];
        let sub = Sub {
            head: Head {
                id: 5,
                size: 0,
                hash: 0,
            },
            extra: 6,
        };
        let one = 0x0203u32;
        print_u32(Shape::sum(&row));
        unsafe {
            let p = data(&row);
            print_u32((*p.cast::<[u32; 3]>())[0]);
            print_u32(*p.cast::<u32>());
            let p = data(&one);
            print_u32(*p.cast::<u32>());
            let p = data(&sub);
            print_u32((*p.cast::<Sub>()).extra);
            print_u32((*p.cast::<Head>()).id);
            print_u32(*p.cast::<u32>());
            let b: Box<dyn Shape> = Box::new([7u32, 8]);
            let p = data(&*b);
            print_u32((*p.cast::<[u32; 2]>())[1]);
            let raw = Box::into_raw(b).cast::<()>();
            let back = Box::from_raw(raw.cast::<[u32; 2]>());
            print_u32(back.sum());
        }
    }

    pub(super) const CASES: &[Case] = &[
        ("first_field_case", first_field_case),
        ("first_named", first_named),
        ("from_dyn", from_dyn),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(fields::CASES);
}
