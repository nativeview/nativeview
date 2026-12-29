//! Unit and `CountingAlloc` zero-allocation tests for `nativeview_resources::word_pack`.

use nativeview_abi::Key64;
use nativeview_resources::word_pack::{
    edit_distance_bounded, iter_pack_names_typed, owned_pack_meta, pack_key, pack_key_parts,
    read_pack_words_into, read_raw_index_entry_bytes, read_raw_index_entry_words, split_pack_id,
    suggest_pack_names, PackNamesSpan, RawPackIndexEntry,
};
use nativeview_test_support::measure_allocs;

#[test]
fn suggest_pack_names_orders_deterministically_and_bounds_limit() {
    let names = [
        "arrow-right",
        "arrow-left",
        "arrow-up",
        "arrow-down",
        "arrow-in",
        "alert",
        "anchor",
    ];
    // "arow-up" -> "arrow-up" (d=1), "arrow-in" (d=3); others have d > 3.
    let got = suggest_pack_names(names.iter().copied(), "arow-up", 2);
    assert_eq!(got, vec!["arrow-up", "arrow-in"]);
    assert!(suggest_pack_names(names.iter().copied(), "arrow-up", 0).is_empty());
    assert!(suggest_pack_names(names.iter().copied(), "zzzzzzzzzz", 3).is_empty());

    // Ties at identical distance sort lexicographically by name and truncate to `limit`.
    let tied = ["car", "bar", "aar", "dar"];
    assert_eq!(
        suggest_pack_names(tied.iter().copied(), "zar", 2),
        vec!["aar", "bar"]
    );
}

#[test]
fn word_pack_lookup_and_decode_hot_paths_are_zero_alloc() {
    let entry_words: [u32; 6] = [0x1122_3344, 0x5566_7788, 0, 4, 0b101, 12];
    let mut entry_bytes = [0u8; 24];
    for (i, w) in entry_words.iter().enumerate() {
        entry_bytes[i * 4..(i + 1) * 4].copy_from_slice(&w.to_le_bytes());
    }
    let mut blob_bytes = [0u8; 16];
    for i in 0..4u32 {
        blob_bytes[i as usize * 4..(i as usize + 1) * 4]
            .copy_from_slice(&(i * 10 + 1).to_le_bytes());
    }
    let mut scratch = Vec::with_capacity(8);

    let (expected_entry, stats) = measure_allocs(|| {
        let mut last = RawPackIndexEntry::new(Key64(0), 0, 0, 0, 0);
        for _ in 0..50 {
            let (prefix, name) = split_pack_id("lucide:arrow-left").expect("valid id");
            assert_eq!(pack_key_parts(prefix, name), pack_key("lucide:arrow-left"));
            assert_eq!(edit_distance_bounded(b"arrow-left", b"arow-left", 3), Some(1));
            let a = read_raw_index_entry_bytes(&entry_bytes, 0).expect("entry bytes");
            let b = read_raw_index_entry_words(&entry_words, 0).expect("entry words");
            assert_eq!(a, b);
            assert!(read_pack_words_into(&blob_bytes, 0, 0, 4, &mut scratch));
            assert_eq!(scratch.as_slice(), &[1, 11, 21, 31]);
            last = a;
        }
        last
    });

    assert_eq!(expected_entry.flags, 0b101);
    assert_eq!(
        stats.allocs, 0,
        "word_pack key/id/edit-distance/index/blob hot paths must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn word_pack_checked_offsets_reject_overflow_and_oob_without_panicking() {
    let bytes = [0u8; 32];
    let words = [0u32; 8];
    let mut out = Vec::new();

    assert!(read_raw_index_entry_bytes(&bytes, usize::MAX).is_none());
    assert!(read_raw_index_entry_words(&words, usize::MAX).is_none());
    assert!(!read_pack_words_into(&bytes, u32::MAX, u32::MAX, 4, &mut out));
    assert!(!read_pack_words_into(&bytes, 0, 0, u32::MAX, &mut out));

    let meta = owned_pack_meta(&bytes, u32::MAX, usize::MAX, 1, true, "fallback");
    assert_eq!(meta.prefix, "fallback");

    let bad_span = PackNamesSpan::new(u32::MAX, 4, true, u32::MAX, usize::MAX);
    assert_eq!(
        iter_pack_names_typed::<RawPackIndexEntry>(&bytes, bad_span).count(),
        0
    );
}
