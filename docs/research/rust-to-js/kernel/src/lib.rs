use std::collections::HashMap;
use std::fmt::Write;

/// i32-heavy: layout-like arithmetic over a Vec of rects.
#[no_mangle]
pub extern "C" fn k_i32(n: u32) -> u32 {
    let mut v: Vec<(i32, i32, i32, i32)> = (0..1000).map(|i| (i, i * 3, i % 17, i % 29)).collect();
    let mut acc = 0u32;
    for r in 0..n {
        for e in v.iter_mut() {
            e.0 = e.0.wrapping_add(e.2) ^ (r as i32);
            e.1 = e.1.wrapping_mul(3).wrapping_add(e.3);
            acc = acc.wrapping_add((e.0 & 0xff) as u32 + (e.1 >> 3) as u32);
        }
    }
    acc
}

/// i64/hash-heavy: HashMap<u64,u64> inserts + lookups (SipHash is u64 arithmetic).
#[no_mangle]
pub extern "C" fn k_i64(n: u32) -> u32 {
    let mut m: HashMap<u64, u64> = HashMap::new();
    let mut x: u64 = 0x9E3779B97F4A7C15;
    for i in 0..n as u64 {
        x ^= x << 13; x ^= x >> 7; x ^= x << 17;
        *m.entry(x % 4096).or_insert(0) += i;
    }
    m.values().fold(0u64, |a, b| a.wrapping_add(*b)) as u32
}

/// alloc + string formatting + sort (typical UI/text work).
#[no_mangle]
pub extern "C" fn k_str(n: u32) -> u32 {
    let mut words: Vec<String> = Vec::with_capacity(n as usize);
    for i in 0..n {
        let mut s = String::new();
        write!(s, "item-{}-{:.2}", i.wrapping_mul(2654435761), i as f64 / 7.0).unwrap();
        words.push(s);
    }
    words.sort();
    words.iter().map(|s| s.len() as u32).sum::<u32>() ^ words[0].len() as u32
}

/// f64 math.
#[no_mangle]
pub extern "C" fn k_f64(n: u32) -> u32 {
    let mut a = 0.0f64;
    for i in 0..n {
        let t = i as f64 * 0.001;
        a += (t.sin() * t.cos()).abs().sqrt() + t / (1.0 + t * t);
    }
    a as u32
}
