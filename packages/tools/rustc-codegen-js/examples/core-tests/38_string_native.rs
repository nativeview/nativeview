//! Slice 2D: JS-native dual-state `String` verification.
//!
//! Tests:
//! 1. Multi-byte UTF-8 `len()`, `as_str()`, `as_bytes()`, `push_str()`, `push(char)`
//! 2. `String::from` / `to_owned` / `clone` / `clone_from` / `PartialEq` / `Ord` on JS fast path
//! 3. `as_mut_vec()` lazy demotion, in-place byte mutation visibility, and post-demotion `as_str`/`push_str`
//! 4. `as_mut_str()` mutation visibility (`make_ascii_uppercase`)
//! 5. `from_utf8` (Ok + Err) and `format!`
//! 6. `into_raw_parts` / `from_raw_parts`, `clear`, `capacity`, `shrink_to_fit`, `truncate`, `pop`, `remove`, `insert`, `retain`, `split_off`, `into_boxed_str`

#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::vec;

#[inline(never)]
fn test_fast_path_utf8() {
    let mut s = String::new();
    assert!(s.is_empty());
    assert_eq!(s.len(), 0);
    assert_eq!(s.as_str(), "");
    assert_eq!(s.as_bytes(), b"");

    s.push_str("héllo");
    assert_eq!(s.len(), 6); // 'é' is 2 bytes in UTF-8
    s.push(' ');
    s.push('🦀'); // 4-byte UTF-8 / UTF-16 surrogate pair in JS
    s.push_str("!");
    assert_eq!(s.len(), 6 + 1 + 4 + 1);
    assert_eq!(s.as_str(), "héllo 🦀!");
    assert_eq!(s.as_bytes(), "héllo 🦀!".as_bytes());
    assert_eq!(s.chars().count(), 8);

    // Clone and ordering on JS fast path.
    let mut c = s.clone();
    assert_eq!(c, s);
    let owned = "héllo 🦀!".to_owned();
    assert_eq!(owned, s);
    assert!(String::from("alpha") < String::from("beta"));

    c.clear();
    assert!(c.is_empty());
    assert!(c.capacity() >= 12);
    c.clone_from(&owned);
    assert_eq!(c, "héllo 🦀!");

    print_usize(s.len());
    print_str(s.as_str());
}

#[inline(never)]
fn test_demote_as_mut_vec_and_str() {
    let mut s = String::with_capacity(16);
    assert!(s.capacity() >= 16);
    s.push_str("abc");
    assert_eq!(s.len(), 3);
    assert!(s.capacity() >= 16);

    // Demote via `as_mut_vec`, mutate bytes in place, verify visibility.
    unsafe {
        let v = s.as_mut_vec();
        assert_eq!(v.as_slice(), b"abc");
        assert!(v.capacity() >= 16);
        v.reverse();
        v.push(b'!');
    }
    assert_eq!(s.as_str(), "cba!");
    assert_eq!(s.len(), 4);

    // Subsequent `push_str` and `push` work seamlessly in Vec state.
    s.push_str("-é");
    s.push('🚀');
    assert_eq!(s.as_str(), "cba!-é🚀");
    assert_eq!(s.len(), 4 + 3 + 4);

    // `as_mut_str` mutation visibility from a fresh JS-native string.
    let mut upper = String::from("hello world");
    upper.as_mut_str().make_ascii_uppercase();
    assert_eq!(upper.as_str(), "HELLO WORLD");

    print_str(s.as_str());
    print_str(upper.as_str());
}

#[inline(never)]
fn test_from_utf8_and_format() {
    let ok = String::from_utf8(vec![0x68, 0x69, 0x20, 0xF0, 0x9F, 0x92, 0x96]).unwrap();
    assert_eq!(ok.as_str(), "hi 💖");
    assert_eq!(ok.len(), 7);

    let err = String::from_utf8(vec![0, 159]).unwrap_err();
    assert_eq!(err.into_bytes().as_slice(), &[0, 159]);

    let formatted = format!("{} + {} = {} ({})", 20, 22, 42, ok);
    assert_eq!(formatted.as_str(), "20 + 22 = 42 (hi 💖)");
    print_str(formatted.as_str());
}

#[inline(never)]
fn test_mutations_and_raw_parts() {
    let mut s = String::from("a_b_č_d");
    s.retain(|c| c != '_');
    assert_eq!(s.as_str(), "abčd");
    assert_eq!(s.pop(), Some('d'));
    assert_eq!(s.pop(), Some('č'));
    assert_eq!(s.as_str(), "ab");

    s.insert(1, 'X');
    s.insert_str(3, "YZ");
    assert_eq!(s.as_str(), "aXbYZ");
    assert_eq!(s.remove(1), 'X');
    assert_eq!(s.as_str(), "abYZ");

    let tail = s.split_off(2);
    assert_eq!(s.as_str(), "ab");
    assert_eq!(tail.as_str(), "YZ");

    let mut raw_src = String::from("raw-🦀-ok");
    raw_src.reserve(10);
    raw_src.shrink_to_fit();
    assert_eq!(raw_src.capacity(), raw_src.len());
    let (ptr, len, cap) = raw_src.into_raw_parts();
    let rebuilt = unsafe { String::from_raw_parts(ptr, len, cap) };
    assert_eq!(rebuilt.as_str(), "raw-🦀-ok");

    let boxed = rebuilt.into_boxed_str();
    assert_eq!(&*boxed, "raw-🦀-ok");
    let back = String::from(boxed);
    assert_eq!(back.as_str(), "raw-🦀-ok");

    let mut trunc = String::from("héllo");
    trunc.truncate(3); // 'h' (1) + 'é' (2) = 3
    assert_eq!(trunc.as_str(), "hé");

    print_str(back.as_str());
    print_str(trunc.as_str());
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    test_fast_path_utf8();
    test_demote_as_mut_vec_and_str();
    test_from_utf8_and_format();
    test_mutations_and_raw_parts();
    print_str("string_native ok");
}
