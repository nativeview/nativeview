//! Deep unit & integration tests for `VirtualList` Layer-2 prepend scroll anchoring:
//! - `FenwickHeightTree::prepend` O(N) rebuild + exact prefix sums / lower bounds
//! - `RowHeights::prepend` (uniform 0-alloc fast path vs heterogeneous promotion)
//! - `RowHeights::set_height_anchored` signed delta computation
//! - `VirtualListState::adjust_for_prepend`
//! - `VirtualList` atomic `prepend_anchor` commit (`scroll_offset` + `requested_scroll_y` +
//!   `requested_scroll_seq`) and `OverflowAnchor::None` single-authority emission.

use crate::common;

use common::UiHarness;
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, Signal};
use nativeview_tables::tables::{OverflowAnchor, Scroll};
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, AnyView, Text, View};

#[test]
fn fenwick_and_row_heights_prepend_preserve_exact_prefix_sums_and_uniform_fast_path() {
    // 1. FenwickHeightTree::prepend exact prefix sums & clamp < 1 -> 1.
    let mut bit = FenwickHeightTree::from_heights(vec![40, 60, 50]);
    assert_eq!(bit.prepend(&[]), 0);
    let added = bit.prepend(&[0, 35, 85]);
    assert_eq!(added, 1 + 35 + 85);
    assert_eq!(bit.len(), 6);
    assert_eq!(bit.total_height(), 1 + 35 + 85 + 40 + 60 + 50);
    assert_eq!(bit.prefix_sum(3), added);
    assert_eq!(bit.prefix_sum(4), added + 40);
    assert_eq!(bit.lower_bound_with_offset(added), (3, added));
    assert_eq!(bit.lower_bound_with_offset(added + 39), (3, added));
    assert_eq!(bit.lower_bound_with_offset(added + 40), (4, added + 40));

    // 2. RowHeights::prepend keeps Uniform mode when all prepended rows match uniform height.
    let mut uniform = RowHeights::uniform(100, 44);
    let u_added = uniform.prepend(&[44, 44, 44]);
    assert_eq!(u_added, 132);
    assert!(!uniform.is_variable());
    assert_eq!(uniform.len(), 103);

    // Heterogeneous prepend promotes losslessly once and bumps revision.
    let rev_before = uniform.revision();
    let v_added = uniform.prepend(&[30, 70]);
    assert_eq!(v_added, 100);
    assert!(uniform.is_variable());
    assert_ne!(uniform.revision(), rev_before);
    assert_eq!(uniform.len(), 105);
    assert_eq!(uniform.offset_of(2), 100);

    // 3. set_height_anchored returns signed delta only for rows above `first_visible`.
    assert_eq!(uniform.set_height_anchored(0, 60, 5), 30);
    assert_eq!(uniform.set_height_anchored(1, 50, 5), -20);
    assert_eq!(uniform.set_height_anchored(5, 90, 5), 0);
    assert_eq!(uniform.set_height_anchored(999, 90, 5), 0);

    // 4. VirtualListState::adjust_for_prepend keeps top-pinned at 0 and shifts scrolled views.
    let mut st = VirtualListState::new(uniform, 300.0, 2);
    assert_eq!(st.adjust_for_prepend(120), 0.0);
    st.set_scroll_offset(500.0);
    assert_eq!(st.adjust_for_prepend(120), 620.0);
    assert_eq!(st.adjust_for_prepend(-20), 600.0);
}

#[component]
fn PrependVirtualListApp() -> impl View {
    let heights = LocalSignal::new(RowHeights::variable(vec![40; 30]));
    let prepend_token = Signal::new(0u64);
    let prepend_delta = Signal::new(0i64);

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col {
                Button(
                    test_id: "btn-prepend",
                    on_press: move |()| {
                        let added = heights.with_mut(|h| h.prepend(&[35, 55, 70]));
                        prepend_delta.set(added as i64);
                        prepend_token.update(|t| *t += 1);
                    },
                ) {
                    "Prepend"
                }
                VirtualList(
                    test_id: "vlist",
                    heights: heights,
                    viewport_height: 200.0,
                    overscan: 1,
                    initial_scroll_offset: 320.0,
                    prepend_anchor: move || {
                        let tok = prepend_token.get();
                        (tok != 0).then(|| (tok, prepend_delta.get()))
                    },
                    // Even if caller passes a custom style with OverflowAnchor::Auto,
                    // VirtualList must enforce OverflowAnchor::None as Layer-2 authority.
                    nv_style: TypedStyle::new().overflow_anchor(OverflowAnchor::Auto),
                    render_row: Callback::new(move |(idx, _sel): (usize, ReadSignal<bool>)| {
                        AnyView::new(Text(format!("row-{idx}")))
                    }),
                )
            }
        }
    }
}

#[test]
fn virtual_list_emits_overflow_anchor_none_and_atomically_compensates_prepend() {
    let mut h = UiHarness::new(|| PrependVirtualListApp::builder().build());
    let _ = h.backend.scene_mut().reconcile_scroll_offsets(h.surface.store());
    let list_id = h.find("vlist");
    let sc = h
        .surface
        .store()
        .try_row::<Scroll>(list_id)
        .expect("Scroll row");
    assert_eq!(
        sc.overflow_anchor(),
        OverflowAnchor::None,
        "VirtualList must emit OverflowAnchor::None to prevent Layer-1/Layer-2 double compensation"
    );
    assert_eq!(sc.requested_scroll_y(), Some(320.0));
    let seq0 = sc.requested_scroll_seq();
    assert!(seq0 > 0);
    assert!((h.backend.scene().scroll_offset(list_id).1 - 320.0).abs() < 0.5);

    // Prepend 3 rows (35 + 55 + 70 = 160 px): in the VERY SAME render commit, requested_scroll_y
    // jumps atomically to 320 + 160 = 480 with incremented requested_scroll_seq!
    h.press("btn-prepend");
    let _ = h.backend.scene_mut().reconcile_scroll_offsets(h.surface.store());
    let sc_after = h
        .surface
        .store()
        .try_row::<Scroll>(list_id)
        .expect("Scroll row");
    assert_eq!(sc_after.requested_scroll_y(), Some(480.0));
    assert_ne!(sc_after.requested_scroll_seq(), seq0);
    assert!((h.backend.scene().scroll_offset(list_id).1 - 480.0).abs() < 0.5);

    // Shifted anchor row (old row 8 -> row 11, top = 160 + 8*40 = 480) is mounted in the exact same commit.
    assert!(
        h.maybe_find("vlist-row-11").is_some(),
        "shifted anchor row 11 must be mounted in the exact same commit"
    );
}
