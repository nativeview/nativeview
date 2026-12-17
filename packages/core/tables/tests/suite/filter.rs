//! `CountingAlloc` guard: filter list interpolation, lowering and resource encoding are
//! allocation-free (they run per animation frame).

use nativeview_tables::filter::{Filter, FilterList, FilterListRes};
use nativeview_test_support::count_allocs;

#[test]
fn lowering_and_interpolation_do_not_allocate() {
    let a = FilterList::from([Filter::Blur(2.0), Filter::Sepia(0.2), Filter::HueRotate(10.0), Filter::Opacity(0.9)]);
    let b = FilterList::from([Filter::Blur(9.0), Filter::Sepia(1.0), Filter::HueRotate(300.0)]);
    let mut words = Vec::with_capacity(FilterListRes::MAX_WORDS);
    let allocs = count_allocs(|| {
        for i in 0..100 {
            let t = i as f32 / 100.0;
            let m = a.interpolate(&b, t).unwrap();
            let s = m.lower();
            core::hint::black_box(s);
            words.clear();
            FilterListRes::encode(&m, &mut words);
        }
    }).1;
    assert_eq!(allocs, 0);
}
