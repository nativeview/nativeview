//! `DispatchResult` ↔ `KeyOutcome` bit encoding (`NV_DISPATCH_RESULT_*`).

use nativeview_abi::{
    DispatchResult, KeyOutcome, NV_DISPATCH_RESULT_CLOSE_REQUEST, NV_DISPATCH_RESULT_DIRTY,
    NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED, NV_DISPATCH_RESULT_UNCONSUMED_KEY,
};

const OUTCOMES: [KeyOutcome; 3] = [KeyOutcome::Consumed, KeyOutcome::Unconsumed, KeyOutcome::DefaultPrevented];

#[test]
fn from_parts_round_trips_every_key_outcome_with_dirty_and_close_request() {
    for key in OUTCOMES {
        for dirty in [false, true] {
            for close in [false, true] {
                let r = DispatchResult::from_parts(dirty, close, key);
                assert_eq!(r.key_outcome(), key, "{key:?} dirty={dirty} close={close}");
                assert_eq!(r.is_dirty(), dirty);
                assert_eq!(r.is_close_request(), close);
                assert_eq!(DispatchResult::from_bits_retain(r.bits()), r);
            }
        }
    }
}

#[test]
fn key_outcome_bits_are_exclusive_and_match_the_c_constants() {
    assert_eq!(DispatchResult::from_parts(false, false, KeyOutcome::Consumed).bits(), 0);
    assert_eq!(
        DispatchResult::from_parts(false, false, KeyOutcome::Unconsumed).bits(),
        NV_DISPATCH_RESULT_UNCONSUMED_KEY
    );
    assert_eq!(
        DispatchResult::from_parts(false, false, KeyOutcome::DefaultPrevented).bits(),
        NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED
    );
    assert_eq!(
        DispatchResult::from_parts(true, true, KeyOutcome::DefaultPrevented).bits(),
        NV_DISPATCH_RESULT_DIRTY | NV_DISPATCH_RESULT_CLOSE_REQUEST | NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED
    );
    // `new` reports a consumed key (no key bits).
    assert_eq!(DispatchResult::new(true, false).key_outcome(), KeyOutcome::Consumed);
    // A foreign host setting both key bits decodes as `DefaultPrevented` (prevention wins).
    let both = DispatchResult::from_bits_retain(NV_DISPATCH_RESULT_UNCONSUMED_KEY | NV_DISPATCH_RESULT_KEY_DEFAULT_PREVENTED);
    assert_eq!(both.key_outcome(), KeyOutcome::DefaultPrevented);
}

#[test]
fn unclaimed_never_after_prevent_default() {
    for dirty in [false, true] {
        assert!(!KeyOutcome::DefaultPrevented.unclaimed(dirty));
        assert!(KeyOutcome::Unconsumed.unclaimed(dirty));
    }
    assert!(KeyOutcome::Consumed.unclaimed(false));
    assert!(!KeyOutcome::Consumed.unclaimed(true));
}
