use super::spec::{ActiveTracker, ActiveTransition};

#[test]
fn active_tracker_rests_on_mount_and_asset_swap() {
    let mut tracker = ActiveTracker::default();
    assert_eq!(tracker.observe(11, false), (None, 0));
    assert_eq!(tracker.observe(11, false), (None, 0));
    assert_eq!(
        tracker.observe(11, true),
        (Some(ActiveTransition::ToActive), 1)
    );
    assert_eq!(
        tracker.observe(11, true),
        (Some(ActiveTransition::ToActive), 1)
    );
    assert_eq!(tracker.observe(22, true), (None, 1));
    assert_eq!(
        tracker.observe(22, false),
        (Some(ActiveTransition::ToRest), 2)
    );
    assert_eq!(
        tracker.observe(22, true),
        (Some(ActiveTransition::ToActive), 3)
    );
}
