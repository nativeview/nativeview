//! Seeded randomized property & stress test suite verifying geometric conservation,
//! Fenwick-vs-naive offset equivalence, monotonicity, anchor safety, and recycling invariants
//! across 600 randomized operation sequences.

use nativeview_hash::xxh64;
use nativeview_virtual_list::{
    AnchorAction, AnchorConfig, AnchorEngine, Axis, CoordMapper, InlineDirection, ItemKey, ItemLoadState,
    ItemType, LayoutSignature, LinearLayout, LinearLayoutConfig, MvcpConfig, PlacedItem,
    PositioningMode, Px16, ReconcileTrigger, RecyclePoolConfig, RenderStack,
    SizeModel, SliceCatalog, StickyHeaderEngine, StickyHeaderPlacement, StickyMode, StickySpec,
    UserScrollState, ViewportGeometry, VirtualLayout, WebAnchorLockConfig,
};

struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    fn new(seed: u64) -> Self {
        Self {
            state: xxh64(&seed.to_le_bytes(), 1),
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = xxh64(&self.state.to_le_bytes(), 0x9E37_79B9);
        self.state
    }

    fn gen_range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next_u64() as usize) % upper
        }
    }
}

#[test]
fn property_600_randomized_sequences_preserve_all_invariants() {
    let mut rng = DeterministicRng::new(20_261_210);

    for seq in 0..600u64 {
        let initial_len = rng.gen_range(80);
        let init_est = Px16::from_px_u32(24 + (rng.gen_range(60) as u32));
        let mut sizes = SizeModel::new(initial_len, init_est);
        let mut items: Vec<(ItemKey, ItemType)> = (0..initial_len)
            .map(|i| {
                (
                    ItemKey::from_u64((seq << 16) + i as u64),
                    ItemType::new(rng.gen_range(4) as u16),
                )
            })
            .collect();
        let mut next_key = (seq << 16) + initial_len as u64 + 1;

        let gap = Px16::from_px_u32(rng.gen_range(16) as u32);
        let pad_s = Px16::from_px_u32(rng.gen_range(24) as u32);
        let pad_e = Px16::from_px_u32(rng.gen_range(24) as u32);
        let layout = LinearLayout::new(LinearLayoutConfig {
            axis: if seq % 2 == 0 { Axis::Vertical } else { Axis::Horizontal },
            direction: if seq % 3 == 0 { InlineDirection::Rtl } else { InlineDirection::Ltr },
            positioning: if seq % 2 == 0 {
                PositioningMode::FlowSpacers
            } else {
                PositioningMode::PositionedCanvas
            },
            gap_px16: gap,
            padding_start_px16: pad_s,
            padding_end_px16: pad_e,
        });

        let vp_main = Px16::from_px_u32(200 + rng.gen_range(400) as u32);
        let vp_cross = Px16::from_px_u32(320);
        let mut anchor = AnchorEngine::new(
            AnchorConfig {
                mvcp: MvcpConfig::default(),
                web_lock: if seq % 4 == 0 {
                    WebAnchorLockConfig::web_default()
                } else {
                    WebAnchorLockConfig::default()
                },
                ..AnchorConfig::default()
            },
            vp_main,
        );
        let mut stack = RenderStack::new(RecyclePoolConfig {
            // Every fifth sequence keeps no unused slot, so nothing is reused.
            max_pool_size: if seq % 5 == 0 { 0 } else { 24 },
            max_per_type: 12,
        });
        let sticky = StickyHeaderEngine::new(if seq % 2 == 0 {
            StickyMode::Push
        } else {
            StickyMode::Stack { max_depth: 3 }
        });
        let mut mapper = if seq % 2 == 0 {
            CoordMapper::web_default()
        } else {
            CoordMapper::native()
        };

        let mut visible: Vec<PlacedItem> = Vec::with_capacity(64);
        let mut sticky_out: Vec<StickyHeaderPlacement> = Vec::with_capacity(4);
        let mut now_ms = 0u64;

        for _step in 0..25 {
            now_ms += 16;
            let op = rng.gen_range(10);
            let mut trigger = ReconcileTrigger::Tick;

            match op {
                0..=2 if !items.is_empty() => {
                    // Measure random item (Ready or Loading).
                    let idx = rng.gen_range(items.len());
                    let (key, ty) = items[idx];
                    let h = Px16::from_f32_item(16.0 + (rng.gen_range(180) as f32) + 0.125);
                    let load = if rng.gen_range(5) == 0 {
                        ItemLoadState::Loading
                    } else {
                        ItemLoadState::Ready
                    };
                    sizes.record_measurement(idx, key, ty, h, load);
                    trigger = ReconcileTrigger::Measurement;
                }
                3 => {
                    // Prepend 1..=5 items.
                    let count = 1 + rng.gen_range(5);
                    sizes.prepend(count);
                    for _ in 0..count {
                        items.insert(
                            0,
                            (ItemKey::from_u64(next_key), ItemType::new(rng.gen_range(4) as u16)),
                        );
                        next_key += 1;
                    }
                    trigger = ReconcileTrigger::Prepend { count };
                }
                4 => {
                    // Append 1..=6 items.
                    let count = 1 + rng.gen_range(6);
                    sizes.append(count);
                    for _ in 0..count {
                        items.push((
                            ItemKey::from_u64(next_key),
                            ItemType::new(rng.gen_range(4) as u16),
                        ));
                        next_key += 1;
                    }
                    trigger = ReconcileTrigger::Append { count };
                }
                5 if !items.is_empty() => {
                    // Mid-list insert.
                    let pos = rng.gen_range(items.len() + 1);
                    let count = 1 + rng.gen_range(3);
                    sizes.insert_at(pos, count);
                    for offset in 0..count {
                        items.insert(
                            pos + offset,
                            (ItemKey::from_u64(next_key), ItemType::new(rng.gen_range(4) as u16)),
                        );
                        next_key += 1;
                    }
                    trigger = ReconcileTrigger::Mutation;
                }
                6 if !items.is_empty() => {
                    // Mid-list remove.
                    let pos = rng.gen_range(items.len());
                    let count = 1 + rng.gen_range((items.len() - pos).min(5));
                    sizes.remove_at(pos, count);
                    items.drain(pos..pos + count);
                    trigger = ReconcileTrigger::Mutation;
                }
                7 => {
                    // User scroll gesture change (Idle/Dragging/Flinging/Scrubbing or bounce).
                    let state = match rng.gen_range(4) {
                        0 => UserScrollState::Idle,
                        1 => UserScrollState::Dragging,
                        2 => UserScrollState::Flinging,
                        _ => UserScrollState::Scrubbing,
                    };
                    let total = layout.total_extent(&sizes);
                    let max_s = total.saturating_sub_px16(vp_main).raw();
                    let next_scroll = if rng.gen_range(10) == 0 {
                        -64i64
                    } else if max_s == 0 {
                        0i64
                    } else {
                        (rng.next_u64() % (max_s + 1)) as i64
                    };
                    anchor.on_user_scroll(state, next_scroll);
                }
                8 => {
                    // Cross-axis layout signature change.
                    let new_w = Px16::from_px_u32(280 + rng.gen_range(400) as u32);
                    let sig = LayoutSignature::compute(new_w, 100, 1, gap, layout.axis().as_u8());
                    sizes.set_layout_signature(sig);
                    trigger = ReconcileTrigger::CrossAxisResize;
                }
                _ => {
                    // Truncate tail.
                    if items.len() > 2 {
                        let new_len = rng.gen_range(items.len());
                        sizes.truncate(new_len);
                        items.truncate(new_len);
                        trigger = ReconcileTrigger::Mutation;
                    }
                }
            }

            // Reconcile anchor and verify UX active-gesture invariant.
            let pre_state = anchor.session().user_state;
            let action = anchor.reconcile(&layout, &sizes, trigger, now_ms, |k, hint| {
                if items.get(hint).is_some_and(|p| p.0 == k) {
                    Some(hint)
                } else {
                    items.iter().position(|p| p.0 == k)
                }
            });
            if pre_state != UserScrollState::Idle && matches!(trigger, ReconcileTrigger::Measurement)
            {
                assert!(
                    matches!(
                        action,
                        AnchorAction::SuppressedActiveGesture | AnchorAction::DeferredBounce
                    ),
                    "active gesture {pre_state:?} must never yank on measurement, got {action:?}"
                );
            }

            let catalog = SliceCatalog::new(&items);
            let total = layout.total_extent(&sizes);
            mapper.update_metrics(total, vp_main);
            let scroll = anchor.session().scroll_clamped();
            let vis_scroll = mapper.logical_to_visual(scroll);
            assert!(vis_scroll <= mapper.max_visual_scroll());

            let vp = ViewportGeometry::new(
                scroll,
                vp_main,
                vp_cross,
                Px16::from_px_u32(64),
                Px16::from_px_u32(64),
            );
            let win = layout.compute_visible(&sizes, &catalog, &vp, &mut visible);

            // 1. Exact u64 conservation invariant.
            assert!(
                win.is_conserved(),
                "conservation failed on seq={seq}: {win:?}"
            );
            assert_eq!(win.total_extent_px16, total);

            // 2. Monotonic offsets & exact match against naive O(N) sum.
            let mut prev_end = None;
            for item in &visible {
                if let Some(pe) = prev_end {
                    assert_eq!(
                        item.main_offset_px16.raw(),
                        pe + u64::from(gap.raw()),
                        "gap/offset continuity violated"
                    );
                }
                prev_end = Some(item.main_end_px16().raw());
            }

            // 3. Recycling invariants: exact length, unique SlotIds, type match.
            let assigned = stack.sync(&visible);
            assert_eq!(assigned.len(), visible.len());
            for (slot, placed) in assigned.iter().zip(visible.iter()) {
                assert_eq!(slot.key, placed.key);
                assert_eq!(slot.item_type, placed.item_type);
            }
            for i in 0..assigned.len() {
                for j in (i + 1)..assigned.len() {
                    assert_ne!(assigned[i].slot_id, assigned[j].slot_id);
                }
            }

            // 4. Sticky header sanity.
            let headers = (0..items.len()).step_by(7).enumerate();
            let headers: Vec<StickySpec> = headers.map(|(at, index)| StickySpec { index, level: (at % 3) as u16 }).collect();
            sticky.compute(&headers, &sizes, &catalog, gap, pad_s, scroll, &mut sticky_out);
            assert!(sticky_out.iter().all(|header| header.pushed_by_px16 <= header.main_size_px16));
            for w in sticky_out.windows(2) {
                assert!(w[0].index < w[1].index);
                assert_eq!(w[0].stack_depth + 1, w[1].stack_depth);
            }

            anchor.capture_anchor(&visible);
        }

        // Verify full Fenwick-vs-naive equivalence at sequence end.
        let mut naive_sum = 0u64;
        for i in 0..sizes.len() {
            assert_eq!(sizes.offset_of(i).raw(), naive_sum);
            naive_sum += u64::from(sizes.size_of(i).raw());
        }
        assert_eq!(sizes.total_extent().raw(), naive_sum);
    }
}
