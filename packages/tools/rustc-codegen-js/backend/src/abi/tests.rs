use super::*;

#[test]
fn record_keys_are_upstreams_numerals() {
    // The first three of `getNumberedId`'s alphabet, which is what a two or three write group
    // spells and what `__dom_fixtures__/attributeExpressions` shows.
    assert_eq!(record_key(0), "e");
    assert_eq!(record_key(1), "t");
    assert_eq!(record_key(2), "a");
    // The last single character, then the wrap into two.
    assert_eq!(record_key(53), "$");
    assert_eq!(record_key(54), "te");
    assert_eq!(record_key(55), "tt");
}

#[test]
fn record_keys_are_distinct() {
    let keys: std::collections::BTreeSet<String> = (0..200).map(record_key).collect();
    assert_eq!(keys.len(), 200, "a key is what tells one write of a group from another");
}

#[test]
fn only_the_arguments_a_marker_reads_are_consumed() {
    // The payload of `template`, the `&root` and index of every hole marker, and the `&list` a
    // row is pushed onto. A signal's ordinal is dropped; its initializer is not. `content` and
    // `cond` lower every argument they have.
    assert_eq!(consumed_arguments("template"), [0]);
    assert_eq!(consumed_arguments("hole"), [0, 1]);
    assert_eq!(consumed_arguments("handler"), [0, 1]);
    assert_eq!(consumed_arguments("effect"), [0, 1]);
    assert_eq!(consumed_arguments("signal"), [0]);
    assert_eq!(consumed_arguments("push"), [0]);
    assert!(consumed_arguments("content").is_empty());
    assert!(consumed_arguments("cond").is_empty());
    assert!(consumed_arguments("list").is_empty());
    assert!(consumed_arguments("sget").is_empty());
    assert!(consumed_arguments("sset").is_empty());
}
