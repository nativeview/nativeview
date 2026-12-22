//! `{:?}` (`core::fmt::Debug`) formatting: `#[derive(Debug)]` structs and enums, `Option`,
//! `Result`, `Vec`, `String`, `str`, `char`, and slices.

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Debug)]
struct Point {
    x: i32,
    y: i32,
}

#[derive(Debug)]
enum Shape {
    Empty,
    Circle(i32),
    Rect { w: i32, h: i32 },
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    let p = Point { x: 3, y: -4 };
    print_str(&format!("{p:?}"));

    let shapes = vec![Shape::Empty, Shape::Circle(5), Shape::Rect { w: 2, h: 8 }];
    print_str(&format!("{shapes:?}"));

    let ok: Result<i32, &str> = Ok(42);
    let err: Result<i32, &str> = Err("boom");
    print_str(&format!("{ok:?} {err:?}"));

    let opt: Option<String> = Some(String::from("hi\n\"there\""));
    let none: Option<String> = None;
    print_str(&format!("{opt:?} {none:?}"));

    let chars = ['a', '\n', '\t', 'λ'];
    print_str(&format!("{chars:?}"));

    let nums: Vec<i32> = vec![1, 2, 3];
    print_str(&format!("{nums:?}"));
}
