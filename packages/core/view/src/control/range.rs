//! Contiguous `Range<usize>` keyed list reconciler ([`ForKeyedRange`]) backing
//! `ForKeyed::range(...)` for sliding `VirtualList` windows.

use core::marker::PhantomData;
use core::ops::Range;
use core::panic::Location;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use nativeview_reactive::{
    ErrorContext, create_child_scope_at, create_effect_with_payload_in_scope,
    create_keyed_child_scope, current_scope_id, in_scope, try_use_context, untrack,
};

use crate::context::{ChildTarget, MountCx, with_mount_cx};
use crate::prop::Prop;
use crate::region::{RegionChild, RegionId};
use crate::view::View;

use super::rows::{Row, row_faulted_or_boundary_tripped};

type KeyedRow<K> = Row<K>;

fn sync_range_region(
    cx: &mut MountCx<'_>,
    list_region: RegionId,
    cur_range: &mut Range<usize>,
    rows: &VecDeque<KeyedRow<usize>>,
    next_children: &mut Vec<RegionChild>,
) {
    *cur_range = match (rows.front(), rows.back()) {
        (Some(f), Some(b)) => f.key..(b.key + 1),
        _ => 0..0,
    };
    next_children.clear();
    for row in rows {
        next_children.push(RegionChild::Group(row.region));
    }
    cx.regions
        .replace_group_children(list_region, next_children);
}

/// Zero-`Vec`, zero-per-row-signal contiguous `Range<usize>` reconciler returned by
/// [`super::ForKeyed::range`], ideal for `VirtualList` sliding windows.
pub struct ForKeyedRange<VF, V> {
    pub(crate) range: Prop<Range<usize>>,
    pub(crate) render_row: VF,
    pub(crate) place: &'static Location<'static>,
    pub(crate) _marker: PhantomData<fn() -> V>,
}

impl<VF, V> View for ForKeyedRange<VF, V>
where
    VF: Fn(usize) -> V + 'static,
    V: View + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let palette = target.token_palette();
        let list_region = target.push_group(cx);
        let parent_scope = current_scope_id();
        let Some(list_scope) = create_child_scope_at(parent_scope, self.place) else {
            return;
        };
        let range_prop = self.range;
        let render_row = self.render_row;

        let enclosing_error = try_use_context::<ErrorContext>();
        let mut cur_range: Range<usize> = 0..0;
        let mut rows: VecDeque<KeyedRow<usize>> = VecDeque::new();
        let mut next_children: Vec<RegionChild> = Vec::new();

        let reconcile_range =
            move |cx: &mut MountCx<'_>,
                  next: Range<usize>,
                  cur_range: &mut Range<usize>,
                  rows: &mut VecDeque<KeyedRow<usize>>,
                  next_children: &mut Vec<RegionChild>| {
                let next = if next.start <= next.end {
                    next
                } else {
                    next.start..next.start
                };
                if *cur_range == next {
                    return;
                }

                // Dispose rows before `next.start` or past `next.end`.
                while let Some(front) = rows.front() {
                    if front.key < next.start || front.key >= next.end {
                        if let Some(removed) = rows.pop_front() {
                            cx.dispose_scope(removed.scope);
                            cx.regions.free_region_subtree(removed.region);
                        }
                    } else {
                        break;
                    }
                }
                while let Some(back) = rows.back() {
                    if back.key >= next.end || back.key < next.start {
                        if let Some(removed) = rows.pop_back() {
                            cx.dispose_scope(removed.scope);
                            cx.regions.free_region_subtree(removed.region);
                        }
                    } else {
                        break;
                    }
                }

                let mount_row = |cx: &mut MountCx<'_>,
                                 idx: usize,
                                 cur_range: &mut Range<usize>,
                                 rows: &mut VecDeque<KeyedRow<usize>>,
                                 next_children: &mut Vec<RegionChild>,
                                 push_front: bool|
                 -> bool {
                    let Some(child_scope) = create_keyed_child_scope(list_scope, idx as u64) else {
                        return false;
                    };
                    let row_region = cx.regions.create_detached_group(list_region);
                    let outcome = catch_unwind(AssertUnwindSafe(|| {
                        in_scope(child_scope, || {
                            let mut sub = ChildTarget::region(row_region, palette);
                            (render_row)(idx).mount(cx, &mut sub);
                        });
                    }));
                    if let Err(panic_payload) = outcome {
                        cx.dispose_scope(child_scope);
                        cx.regions.free_region_subtree(row_region);
                        sync_range_region(cx, list_region, cur_range, rows, next_children);
                        resume_unwind(panic_payload);
                    }
                    let row = KeyedRow {
                        key: idx,
                        scope: child_scope,
                        region: row_region,
                        extra: (),
                    };
                    if push_front {
                        rows.push_front(row);
                    } else {
                        rows.push_back(row);
                    }
                    !row_faulted_or_boundary_tripped(child_scope, &enclosing_error)
                };

                if rows.is_empty() {
                    for idx in next.start..next.end {
                        if !mount_row(cx, idx, cur_range, rows, next_children, false) {
                            sync_range_region(cx, list_region, cur_range, rows, next_children);
                            return;
                        }
                    }
                } else {
                    let existing_start = rows.front().map_or(next.end, |r| r.key);
                    let existing_end = rows.back().map_or(next.start, |r| r.key + 1);

                    // Prepend missing prefix in reverse so front stays ascending.
                    for idx in (next.start..existing_start.min(next.end)).rev() {
                        if !mount_row(cx, idx, cur_range, rows, next_children, true) {
                            sync_range_region(cx, list_region, cur_range, rows, next_children);
                            return;
                        }
                    }

                    // Append missing suffix.
                    for idx in existing_end.max(next.start)..next.end {
                        if !mount_row(cx, idx, cur_range, rows, next_children, false) {
                            sync_range_region(cx, list_region, cur_range, rows, next_children);
                            return;
                        }
                    }
                }

                sync_range_region(cx, list_region, cur_range, rows, next_children);
            };

        match range_prop {
            Prop::Static(r) => {
                reconcile_range(cx, r, &mut cur_range, &mut rows, &mut next_children);
            }
            reactive_range => {
                create_effect_with_payload_in_scope(list_scope, move |payload| {
                    let next = reactive_range.get();
                    untrack(|| {
                        let _ = with_mount_cx(payload, |cx| {
                            reconcile_range(
                                cx,
                                next,
                                &mut cur_range,
                                &mut rows,
                                &mut next_children,
                            );
                        });
                    });
                });
            }
        }
    }
}
