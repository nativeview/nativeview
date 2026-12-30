//! Values that are moved out of a struct, into one or from one place to another through a pointer to a
//! struct whose fields have other names, and vectors and boxes that are taken over as ones of those. None of
//! it takes linear memory. The same in there is `79_struct_moves_in_memory`.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

pub(crate) mod moves {
    use super::*;
    use core::hint::black_box as bb;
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
    #[inline(never)]
    fn moved() {
        unsafe {
            let mut sizes = bb(vec![
                Size {
                    width: 1.0,
                    height: 2.0,
                },
                Size {
                    width: 3.0,
                    height: 4.0,
                },
                Size {
                    width: 5.0,
                    height: 6.0,
                },
            ]);
            let v: *mut Vector = sizes.as_mut_ptr().cast();
            let all: &mut [Vector] = core::slice::from_raw_parts_mut(v, 3);
            let kept = all.to_vec();
            all.reverse();
            print_f64(sizes[0].width as f64);
            print_f64(kept[0].x as f64);
            let all: &mut [Vector] = core::slice::from_raw_parts_mut(v, 3);
            all.swap(0, 1);
            all.copy_within(0..2, 1);
            all.sort_by(|a, b| b.y.total_cmp(&a.y));
            for s in &sizes {
                print_f64((s.width * 10.0 + s.height) as f64)
            }
            let old = v.add(1).replace(Vector { x: 70.0, y: 80.0 });
            print_f64((old.x + sizes[1].height) as f64);
            v.swap(v.add(2));
            print_f64(sizes[0].width as f64);
            let mut out = [Vector { x: 0.0, y: 0.0 }; 3];
            ptr::copy_nonoverlapping(v, out.as_mut_ptr(), 3);
            sizes[2].height = -1.0;
            print_f64(out[2].y as f64);
            let taken = mem::replace(&mut *v, Vector { x: 0.5, y: 0.25 });
            print_f64((taken.x + sizes[0].width + sizes[0].height) as f64);
            let vectors: Vec<Vector> = {
                let mut s = mem::ManuallyDrop::new(sizes);
                Vec::from_raw_parts(s.as_mut_ptr().cast(), s.len(), s.capacity())
            };
            let mut vectors = vectors;
            vectors.push(Vector { x: 9.0, y: 9.5 });
            print_f64(vectors.iter().map(|v| (v.x + v.y) as f64).sum());
            print_usize(vectors.len());
            let last = vectors.pop().unwrap();
            print_f64(last.y as f64);
        }
    }

    #[repr(C)]
    #[derive(PartialEq, Debug, Default)]
    pub(crate) struct Person {
        name: String,
        size: Size,
        n: u32,
    }
    #[repr(C)]
    #[derive(PartialEq, Debug)]
    struct Entry {
        key: String,
        at: Vector,
        val: u32,
    }
    fn entry(key: &str, x: f32, val: u32) -> Entry {
        Entry {
            key: key.to_owned(),
            at: Vector { x, y: x + 0.5 },
            val,
        }
    }
    fn person(name: &str, width: f32, n: u32) -> Person {
        Person {
            name: name.to_owned(),
            size: Size {
                width,
                height: width * 2.0,
            },
            n,
        }
    }
    #[inline(never)]
    fn owned() {
        unsafe {
            let mut pairs = bb(vec![
                person("a", 1.0, 1),
                person("b", 2.0, 2),
                person("c", 3.0, 3),
            ]);
            let v: *mut Entry = pairs.as_mut_ptr().cast();
            let old = mem::replace(&mut *v, entry("d", 4.0, 4));
            print_str(&format!("{old:?} {:?}", pairs[0]));
            let v: *mut Entry = pairs.as_mut_ptr().cast();
            let old = v.add(1).replace(entry("e", 5.0, 5));
            print_str(&format!("{old:?} {:?}", pairs[1]));
            let v: *mut Entry = pairs.as_mut_ptr().cast();
            mem::swap(&mut *v, &mut *v.add(2));
            print_str(&format!("{pairs:?}"));
            let v: *mut Entry = pairs.as_mut_ptr().cast();
            v.swap(v.add(1));
            print_str(&format!("{pairs:?}"));
            let v: *mut Entry = pairs.as_mut_ptr().cast();
            let read = v.read();
            v.write(entry("f", 6.0, 6));
            print_str(&format!("{read:?} {:?}", pairs[0]));
            let v: *mut Entry = pairs.as_mut_ptr().cast();
            let read = v.add(1).read();
            (&raw mut (*v.add(1)).key).write("g".to_owned());
            (*v.add(1)).at.x = 7.0;
            (*v.add(1)).val = 7;
            print_str(&format!("{read:?} {:?}", pairs[1]));
            let all = core::slice::from_raw_parts_mut(pairs.as_mut_ptr().cast::<Entry>(), 3);
            all.swap(0, 2);
            all.sort_by(|a, b| b.key.cmp(&a.key));
            print_str(&format!("{pairs:?}"));
            let mut entries: Vec<Entry> = {
                let mut s = mem::ManuallyDrop::new(pairs);
                Vec::from_raw_parts(s.as_mut_ptr().cast(), s.len(), s.capacity())
            };
            let gone = entries.remove(1);
            entries.push(entry("h", 8.0, 8));
            entries.push(entry("i", 9.0, 9));
            entries.insert(0, gone);
            print_str(&format!("{entries:?}"));
            let mut fresh: Vec<Person> = Vec::with_capacity(4);
            let v: *mut Entry = fresh.as_mut_ptr().cast();
            v.write(entry("j", 10.0, 10));
            v.add(1).write(entry("k", 11.0, 11));
            fresh.set_len(2);
            print_str(&format!("{fresh:?}"));
            fresh.push(person("l", 12.0, 12));
            print_str(&fresh.iter().map(|p| p.name.as_str()).collect::<String>());
            let (rest, len) = (v.read(), fresh.len());
            ptr::copy(v.add(1), v, len - 1);
            fresh.set_len(len - 1);
            print_str(&format!("{rest:?} {fresh:?}"));
            let mut spare: Vec<Person> = Vec::with_capacity(3);
            let s = mem::ManuallyDrop::new(mem::take(&mut fresh));
            ptr::copy_nonoverlapping(
                s.as_ptr().cast::<Entry>(),
                spare.as_mut_ptr().cast::<Entry>(),
                2,
            );
            spare.set_len(2);
            let empty: Vec<Entry> = {
                let mut s = s;
                Vec::from_raw_parts(s.as_mut_ptr().cast(), 0, s.capacity())
            };
            print_usize(empty.len());
            drop(empty);
            print_str(&format!("{spare:?}"));
            let mut slot = mem::MaybeUninit::<Person>::uninit();
            slot.as_mut_ptr()
                .cast::<Entry>()
                .write(entry("m", 13.0, 13));
            let made = slot.assume_init();
            print_str(&format!("{made:?}"));
            let turned: Entry = ptr::read((&raw const made).cast());
            mem::forget(made);
            print_str(&format!("{turned:?}"));
            let boxed = Box::new(person("n", 14.0, 14));
            let boxed: Box<Entry> = Box::from_raw(Box::into_raw(boxed).cast());
            let inner = *boxed;
            print_str(&format!("{inner:?}"));
        }
    }
    pub(super) const CASES: &[Case] = &[("moved", moved), ("owned", owned)];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(moves::CASES);
}
