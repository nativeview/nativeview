//! JS-native safe-Rust `BTreeMap` and `BTreeSet` edge cases (>100 keys, chunk splits/merges,
//! `entry`, `range`/`range_mut`, `split_off`, `append`, `retain`, `BTreeMap<String, Vec<u32>>`,
//! and `BTreeSet` set operations) with zero `BTreeMap` `ByteSeed`s.

#![no_main]

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

unsafe extern "C" {
    fn js_log_i32(x: i32);
    fn js_log_str(s: &str);
}

fn print_i32(x: i32) {
    unsafe { js_log_i32(x) }
}

fn print_str(s: &str) {
    unsafe { js_log_str(s) }
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    // 1. Insert 150 keys in pseudo-random order to trigger multiple chunk splits (> 64).
    let mut map: BTreeMap<i32, i32> = BTreeMap::new();
    for i in 0..150i32 {
        let k = (i * 37 + 13) % 150;
        assert!(map.insert(k, k * 10).is_none());
    }
    print_i32(map.len() as i32);
    assert_eq!(map.first_key_value(), Some((&0, &0)));
    assert_eq!(map.last_key_value(), Some((&149, &1490)));

    // Verify strict ascending order forward and reverse.
    let mut prev = -1;
    let mut count = 0;
    for (&k, &v) in &map {
        assert!(k > prev);
        assert_eq!(v, k * 10);
        prev = k;
        count += 1;
    }
    assert_eq!(count, 150);
    let rev_first = map.iter().rev().next().map(|(&k, &v)| (k, v));
    assert_eq!(rev_first, Some((149, 1490)));

    // 2. Range & range_mut across chunk boundaries.
    let range_sum: i32 = map.range(30..=100).map(|(&k, _)| k).sum();
    print_i32(range_sum);
    for (_, v) in map.range_mut(10..20) {
        *v += 1;
    }
    assert_eq!(map.get(&15), Some(&151));
    assert_eq!(map.get(&20), Some(&200));
    let excl: Vec<i32> =
        map.range((Bound::Excluded(5), Bound::Excluded(10))).map(|(&k, _)| k).collect();
    assert_eq!(excl, vec![6, 7, 8, 9]);

    // 3. Entry API (Vacant, Occupied, and_modify, or_insert, remove_entry).
    map.entry(200).and_modify(|v| *v += 99).or_insert(2000);
    map.entry(200).and_modify(|v| *v += 5).or_insert(0);
    assert_eq!(map.get(&200), Some(&2005));
    match map.entry(200) {
        Entry::Occupied(o) => {
            assert_eq!(o.remove_entry(), (200, 2005));
        }
        Entry::Vacant(_) => panic!("expected occupied"),
    }
    assert!(!map.contains_key(&200));

    // 4. Delete whole middle chunks + pop_first / pop_last.
    for k in 30..100 {
        assert_eq!(map.remove(&k), Some(k * 10));
    }
    assert_eq!(map.len(), 80);
    assert_eq!(map.pop_first(), Some((0, 0)));
    assert_eq!(map.pop_last(), Some((149, 1490)));
    print_i32(map.len() as i32);

    // 5. split_off + append + retain.
    let mut right = map.split_off(&100);
    assert_eq!(map.len(), 29);
    assert_eq!(right.len(), 49);
    map.append(&mut right);
    assert!(right.is_empty());
    assert_eq!(map.len(), 78);
    map.retain(|&k, _| k % 2 == 0);
    print_i32(map.len() as i32);

    // 6. Heap-owned keys & values: BTreeMap<String, Vec<u32>>.
    let mut nested: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for i in 0..80u32 {
        let key = format!("item-{i:03}");
        nested.entry(key).or_default().push(i);
    }
    nested.get_mut("item-042").unwrap().push(999);
    let cloned = nested.clone();
    assert_eq!(nested, cloned);
    print_i32(nested.len() as i32);
    print_i32(nested["item-042"].len() as i32);
    print_str(nested.first_key_value().unwrap().0);
    print_str(nested.last_key_value().unwrap().0);

    // 7. BTreeSet with > 100 items and set operations.
    let a: BTreeSet<i32> = (0..110).collect();
    let b: BTreeSet<i32> = (50..160).collect();
    print_i32(a.union(&b).count() as i32);
    print_i32(a.intersection(&b).count() as i32);
    print_i32(a.difference(&b).count() as i32);
    print_i32(a.symmetric_difference(&b).count() as i32);
}
