//! `stagger` / `StaggerSpec`: every origin, small and empty groups, out-of-range indices, and
//! saturation.

use nativeview_motion::{stagger, StaggerFrom, StaggerSpec};

fn delays(delay: u32, count: usize, from: StaggerFrom) -> Vec<u32> {
    (0..count).map(|i| stagger(delay, i, count, from)).collect()
}

#[test]
fn every_origin_grows_with_the_distance_from_it() {
    assert_eq!(delays(50, 5, StaggerFrom::First), [0, 50, 100, 150, 200]);
    assert_eq!(delays(50, 5, StaggerFrom::Last), [200, 150, 100, 50, 0]);
    assert_eq!(delays(50, 5, StaggerFrom::Center), [100, 50, 0, 50, 100]);
    assert_eq!(delays(50, 4, StaggerFrom::Center), [75, 25, 25, 75], "even counts share the middle");
    assert_eq!(delays(50, 5, StaggerFrom::Index(1)), [50, 0, 50, 100, 150]);
    assert_eq!(delays(33, 3, StaggerFrom::Center), [33, 0, 33]);
    assert_eq!(delays(5, 2, StaggerFrom::Center), [3, 3], "half steps round to whole ms");
}

#[test]
fn degenerate_groups_and_indices_never_panic() {
    for from in [StaggerFrom::First, StaggerFrom::Last, StaggerFrom::Center, StaggerFrom::Index(7)] {
        assert_eq!(stagger(100, 0, 0, from), 0, "{from:?}: empty group");
        assert_eq!(stagger(100, 3, 0, from), 0, "{from:?}: empty group, any index");
        assert_eq!(stagger(100, 0, 1, from), 0, "{from:?}: a single item starts at once");
    }
    assert_eq!(stagger(10, 99, 4, StaggerFrom::First), 30, "an index past the group is its last item");
    assert_eq!(stagger(10, 2, 4, StaggerFrom::Index(usize::MAX)), 10, "the origin clamps too");
    assert_eq!(stagger(0, 3, 10, StaggerFrom::First), 0);
}

#[test]
fn huge_groups_and_delays_saturate() {
    assert_eq!(stagger(u32::MAX, usize::MAX, usize::MAX, StaggerFrom::First), u32::MAX);
    assert_eq!(stagger(u32::MAX, 2, 3, StaggerFrom::First), u32::MAX);
    assert_eq!(stagger(1_000_000, 10_000, 10_001, StaggerFrom::Last), 0);
    let spec = StaggerSpec::new(u32::MAX).start_delay_ms(u32::MAX).from(StaggerFrom::Last);
    assert_eq!(spec.delay_for(0, 2), u32::MAX);
    assert_eq!(spec.delay_for(1, 2), u32::MAX);
}

#[test]
fn stagger_spec_adds_its_leading_delay() {
    let spec = StaggerSpec::new(40).start_delay_ms(100).from(StaggerFrom::Center);
    let got: Vec<u32> = (0..5).map(|i| spec.delay_for(i, 5)).collect();
    assert_eq!(got, [180, 140, 100, 140, 180]);
    assert_eq!(StaggerSpec::default(), StaggerSpec::new(0));
}
