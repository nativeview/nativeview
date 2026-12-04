//! The conformance cases are well-formed and cover every outcome and the scenarios the host ports
//! must agree on ([INV:top-layer-policy-conformance]).

use std::collections::BTreeSet;

use super::{press_cases, CLOSE_KEY_PROBES};
use crate::scene::PressOutcome;

#[test]
fn cases_are_well_formed_and_cover_every_outcome() {
    let cases = press_cases();
    let names: BTreeSet<_> = cases.iter().map(|c| c.name).collect();
    assert_eq!(names.len(), cases.len(), "case names are unique");
    let mut outcomes = BTreeSet::new();
    let (mut barrier_dismiss, mut multi) = (false, false);
    for c in &cases {
        let tree: BTreeSet<_> = c.tree.iter().map(|&(n, _)| n).collect();
        assert_eq!(tree.len(), c.tree.len(), "{}: tree nodes are unique", c.name);
        let open: BTreeSet<_> = c.overlays.iter().map(|ro| ro.node).collect();
        assert_eq!(open.len(), c.overlays.len(), "{}: overlay ids are unique", c.name);
        assert!(open.iter().all(|o| tree.contains(o)), "{}: overlays are scene nodes", c.name);
        let v = c.evaluate();
        let mut seen = BTreeSet::new();
        assert!(v.dismissed.iter().all(|d| seen.insert(*d)), "{}: dismissed is duplicate-free", c.name);
        let order: Vec<_> = v
            .dismissed
            .iter()
            .map(|d| c.overlays.iter().position(|ro| ro.node == *d).unwrap())
            .collect();
        assert!(order.windows(2).all(|w| w[0] > w[1]), "{}: dismissed front to back", c.name);
        assert_eq!(v.dismissed.last().copied(), (v.press.outcome == PressOutcome::LightDismiss).then_some(v.until));
        outcomes.insert(format!("{:?}", v.press.outcome));
        barrier_dismiss |= v.press.outcome == PressOutcome::LightDismiss && v.press.modal_barrier;
        multi |= v.dismissed.len() >= 3;
    }
    assert_eq!(outcomes.len(), 4, "every PressOutcome is exercised: {outcomes:?}");
    assert!(barrier_dismiss && multi, "a dismiss behind a modal barrier and a three-level batch");
}

/// The vectors catch a port that derives the topmost modal from the MODAL flags instead of
/// reading the `topmost_modal` fact: several cases decide differently under the derived modal.
#[test]
fn fact_cases_tell_the_fact_from_the_flags() {
    let cases = press_cases();
    let diverging: Vec<_> = cases
        .iter()
        .filter(|c| {
            let derived = super::PressCase { topmost_modal: c.published_topmost_modal(), ..(*c).clone() };
            derived.evaluate() != c.evaluate()
        })
        .map(|c| c.name)
        .collect();
    assert!(diverging.len() >= 4, "fact-vs-flags cases: {diverging:?}");
    assert!(diverging.iter().all(|n| n.starts_with("fact ")), "only the `fact …` cases set the fact apart: {diverging:?}");
}

#[test]
fn close_key_probes_include_both_keys_and_near_misses() {
    let hits: Vec<_> = CLOSE_KEY_PROBES.iter().filter(|k| nativeview_abi::is_close_request_key(k)).collect();
    assert_eq!(hits, [&"Escape", &"GoBack"]);
    assert!(CLOSE_KEY_PROBES.len() > 6);
}
