//! Differential equivalence tests for double-ended [`FenwickSizeTree`] and [`SplitBitset`].

use crate::px::{Px16, Px16Sum};

use super::bitset::{SplitBitset, bitset_insert_zeros, bitset_remove, get_bit, set_bit, words_for_bits};
use super::FenwickSizeTree;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 16
    }

    fn range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next() as usize) % upper
        }
    }
}

#[derive(Clone)]
struct Oracle {
    items: Vec<(Px16, bool)>,
}

impl Oracle {
    fn new(len: usize) -> Self {
        Self {
            items: vec![(Px16::ZERO, false); len],
        }
    }

    fn eff(&self, i: usize, est: Px16) -> u64 {
        let (stored, measured) = self.items[i];
        if !measured && stored.0 == 0 {
            u64::from(est.0)
        } else {
            u64::from(stored.0)
        }
    }

    fn measured_count(&self) -> usize {
        self.items.iter().filter(|(_, m)| *m).count()
    }

    fn prefix_sum(&self, count: usize, est: Px16) -> u64 {
        (0..count.min(self.items.len())).map(|i| self.eff(i, est)).sum()
    }

    fn lower_bound_with_gap(&self, target: u64, est: Px16, gap: Px16) -> (usize, u64) {
        let len = self.items.len();
        if len == 0 || target == 0 {
            return (0, 0);
        }
        let g = u64::from(gap.0);
        let total = self.prefix_sum(len, est) + (len.saturating_sub(1) as u64) * g;
        if target >= total {
            return (len, total);
        }
        let mut best_idx = 0usize;
        let mut best_off = 0u64;
        let mut running = 0u64;
        for i in 0..len {
            let start = running + (i as u64) * g;
            if start <= target {
                best_idx = i;
                best_off = start;
            } else {
                break;
            }
            running += self.eff(i, est);
        }
        (best_idx, best_off)
    }
}

fn assert_tree_matches_oracle(tree: &FenwickSizeTree, oracle: &Oracle) {
    assert_eq!(tree.len(), oracle.items.len());
    assert_eq!(tree.is_empty(), oracle.items.is_empty());
    assert_eq!(tree.measured_count(), oracle.measured_count());
    assert_eq!(tree.unmeasured_count(), oracle.items.len() - oracle.measured_count());

    for est in [Px16::from_px_u32(42), Px16::from_px_u32(97)] {
        assert_eq!(tree.total_extent(est).raw(), oracle.prefix_sum(oracle.items.len(), est));
        for i in 0..oracle.items.len() {
            assert_eq!(tree.is_measured(i), oracle.items[i].1, "is_measured({i})");
            assert_eq!(
                u64::from(tree.size_of(i, est).raw()),
                oracle.eff(i, est),
                "size_of({i})"
            );
            assert_eq!(tree.prefix_sum(i, est).raw(), oracle.prefix_sum(i, est), "prefix_sum({i})");
        }
        assert_eq!(
            tree.prefix_sum(oracle.items.len(), est).raw(),
            oracle.prefix_sum(oracle.items.len(), est)
        );
        assert_eq!(
            tree.prefix_sum(oracle.items.len() + 7, est).raw(),
            oracle.prefix_sum(oracle.items.len(), est)
        );

        for gap in [Px16::ZERO, Px16::from_px_u32(8)] {
            let len = oracle.items.len();
            let g = u64::from(gap.0);
            let total = oracle.prefix_sum(len, est) + (len.saturating_sub(1) as u64) * g;
            for target in [0u64, 1, total.saturating_sub(1), total, total + 100] {
                let (got_i, got_o) = tree.lower_bound_with_gap(Px16Sum::from_raw(target), est, gap);
                let (exp_i, exp_o) = oracle.lower_bound_with_gap(target, est, gap);
                assert_eq!((got_i, got_o.raw()), (exp_i, exp_o), "lb target={target} gap={g}");
            }
            let mut running = 0u64;
            for i in 0..len {
                let start = running + (i as u64) * g;
                for delta in [-1i64, 0, 1] {
                    let t = start.saturating_add_signed(delta);
                    let (got_i, got_o) = tree.lower_bound_with_gap(Px16Sum::from_raw(t), est, gap);
                    let (exp_i, exp_o) = oracle.lower_bound_with_gap(t, est, gap);
                    assert_eq!((got_i, got_o.raw()), (exp_i, exp_o), "lb i={i} t={t} gap={g}");
                }
                running += oracle.eff(i, est);
            }
        }
    }
}

#[test]
fn word_level_bitset_insert_and_remove_match_vec_bool_across_word_boundaries() {
    let mut rng = Lcg(0xA11C_E551);
    for old_len in [0usize, 1, 5, 63, 64, 65, 127, 128, 129, 193] {
        let mut model = Vec::with_capacity(old_len);
        let mut bits = vec![0u64; words_for_bits(old_len)];
        for i in 0..old_len {
            let v = (rng.next() & 1) != 0;
            model.push(v);
            set_bit(&mut bits, i, v);
        }

        for count in [0usize, 1, 7, 63, 64, 65, 130] {
            for pos in [0usize, old_len / 2, old_len.saturating_sub(1), old_len] {
                let mut m = model.clone();
                let mut b = bits.clone();
                m.splice(pos..pos, core::iter::repeat_n(false, count));
                bitset_insert_zeros(&mut b, old_len, pos, count);
                for (i, &expected) in m.iter().enumerate() {
                    assert_eq!(get_bit(&b, i), expected, "insert old={old_len} pos={pos} cnt={count} i={i}");
                }
            }
            if old_len > 0 {
                for pos in [0usize, old_len / 2, old_len - 1] {
                    let mut m = model.clone();
                    let mut b = bits.clone();
                    let actual = count.min(old_len - pos);
                    m.drain(pos..pos + actual);
                    bitset_remove(&mut b, old_len, pos, count);
                    for (i, &expected) in m.iter().enumerate() {
                        assert_eq!(get_bit(&b, i), expected, "remove old={old_len} pos={pos} cnt={count} i={i}");
                    }
                    assert!(!get_bit(&b, m.len()));
                }
            }
        }
    }
}

#[test]
fn split_bitset_randomized_sequence_matches_vec_bool() {
    let mut rng = Lcg(0x5B17_5E77);
    let mut sb = SplitBitset::new(25);
    let mut model = vec![false; 25];

    for _ in 0..600 {
        let op = rng.range(8);
        match op {
            0 => {
                let n = rng.range(70);
                sb.prepend(n);
                model.splice(0..0, core::iter::repeat_n(false, n));
            }
            1 => {
                let n = rng.range(70);
                sb.append(n);
                model.extend(core::iter::repeat_n(false, n));
            }
            2 if !model.is_empty() => {
                let i = rng.range(model.len());
                let v = (rng.next() & 1) != 0;
                sb.set(i, v);
                model[i] = v;
            }
            3 => {
                let pos = rng.range(model.len() + 1);
                let n = rng.range(20);
                sb.insert_at(pos, n);
                model.splice(pos..pos, core::iter::repeat_n(false, n));
            }
            4 if !model.is_empty() => {
                let pos = rng.range(model.len());
                let n = rng.range(30);
                let actual = n.min(model.len() - pos);
                sb.remove_at(pos, n);
                model.drain(pos..pos + actual);
            }
            5 => {
                let new_len = rng.range(model.len() + 1);
                sb.truncate(new_len);
                model.truncate(new_len);
            }
            6 => {
                let n = rng.range(40);
                sb.reset(n);
                model = vec![false; n];
            }
            _ => {
                sb.clear();
                model.clear();
            }
        }
        assert_eq!(sb.len(), model.len());
        for (i, &expected) in model.iter().enumerate() {
            assert_eq!(sb.get(i), expected, "SplitBitset mismatch at i={i}");
        }
        assert!(!sb.get(model.len()));
    }
}

#[test]
fn zero_height_items_across_front_back_boundary_match_oracle() {
    let patterns: &[&[u32]] = &[
        &[10, 0, 10],
        &[0, 0, 10],
        &[10, 0, 0],
        &[0, 10, 0, 0, 10],
        &[0, 0, 0],
    ];
    for pattern in patterns {
        let len = pattern.len();
        for front_count in 0..=len {
            let back_count = len - front_count;
            let mut tree = FenwickSizeTree::new(back_count);
            tree.prepend(front_count);
            let mut oracle = Oracle::new(len);
            for (i, &h) in pattern.iter().enumerate() {
                let px = Px16::from_px_u32(h);
                tree.set_measured(i, px);
                oracle.items[i] = (px, true);
            }
            assert_tree_matches_oracle(&tree, &oracle);
        }
    }
}

#[test]
fn double_ended_fenwick_randomized_differential_oracle() {
    let mut rng = Lcg(0xF311_C0DE);
    let mut tree = FenwickSizeTree::new(16);
    let mut oracle = Oracle::new(16);

    for step in 0..450 {
        match rng.range(11) {
            0 => {
                // Single or small prepend
                let c = if (rng.next() & 1) == 0 { 1 } else { rng.range(80) };
                tree.prepend(c);
                oracle.items.splice(0..0, core::iter::repeat_n((Px16::ZERO, false), c));
            }
            1 => {
                let c = if (rng.next() & 1) == 0 { 1 } else { rng.range(80) };
                tree.append(c);
                oracle.items.extend(core::iter::repeat_n((Px16::ZERO, false), c));
            }
            2 => {
                let pos = rng.range(oracle.items.len() + 1);
                let c = rng.range(20);
                tree.insert_at(pos, c);
                oracle.items.splice(pos..pos, core::iter::repeat_n((Px16::ZERO, false), c));
            }
            3 if !oracle.items.is_empty() => {
                let pos = rng.range(oracle.items.len());
                let c = rng.range(25);
                let actual = c.min(oracle.items.len() - pos);
                tree.remove_at(pos, c);
                oracle.items.drain(pos..pos + actual);
            }
            4 => {
                let new_len = rng.range(oracle.items.len() + 1);
                tree.truncate(new_len);
                oracle.items.truncate(new_len);
            }
            5 if !oracle.items.is_empty() => {
                let i = rng.range(oracle.items.len());
                let h = if (rng.next() % 5) == 0 {
                    Px16::ZERO
                } else {
                    Px16::from_px_u32(1 + (rng.next() as u32 % 120))
                };
                let prev = tree.set_measured(i, h);
                assert_eq!(prev, Some(oracle.items[i].0));
                oracle.items[i] = (h, true);
            }
            6 if !oracle.items.is_empty() => {
                let i = rng.range(oracle.items.len());
                let h = if (rng.next() % 3) == 0 {
                    Px16::ZERO
                } else {
                    Px16::from_px_u32(1 + (rng.next() as u32 % 100))
                };
                let ok = tree.set_estimated(i, h);
                if oracle.items[i].1 {
                    assert!(!ok);
                } else {
                    assert!(ok);
                    oracle.items[i].0 = h;
                }
            }
            7 if !oracle.items.is_empty() => {
                let i = rng.range(oracle.items.len());
                assert!(tree.clear_measured(i));
                oracle.items[i] = (Px16::ZERO, false);
            }
            8 if step % 37 == 0 => {
                tree.clear_all_measurements();
                oracle.items.fill((Px16::ZERO, false));
            }
            9 if step % 53 == 0 => {
                let n = rng.range(30);
                tree.reset(n);
                oracle = Oracle::new(n);
            }
            _ if step % 71 == 0 => {
                tree.clear();
                oracle.items.clear();
            }
            _ => {
                // Keep sequence capped for full O(N) oracle checks on every step.
                if oracle.items.len() > 180 {
                    let new_len = 60;
                    tree.truncate(new_len);
                    oracle.items.truncate(new_len);
                }
            }
        }
        assert_tree_matches_oracle(&tree, &oracle);
    }
}

#[test]
fn fifty_single_prepends_match_batched_prepend_and_preserve_anchor() {
    use crate::{
        AnchorConfig, AnchorEngine, IndexCatalog, ItemKey, ItemLoadState, ItemType, LinearLayout,
        LinearLayoutConfig, PlacedItem, ReconcileTrigger, SizeModel, UserScrollState,
        ViewportGeometry, VirtualLayout,
    };

    let est = Px16::from_px_u32(42);
    let mut batched = SizeModel::new(1_000, est);
    let mut incremental = SizeModel::new(1_000, est);
    for j in (0..1_000).step_by(7) {
        let h = Px16::from_px_u32(40 + (j as u32 % 60));
        batched.record_measurement(j, ItemKey::from_u64(j as u64), ItemType::DEFAULT, h, ItemLoadState::Ready);
        incremental.record_measurement(j, ItemKey::from_u64(j as u64), ItemType::DEFAULT, h, ItemLoadState::Ready);
        if j % 21 == 0 {
            batched.set_load_state(j, ItemLoadState::Loading);
            incremental.set_load_state(j, ItemLoadState::Loading);
        }
    }

    let layout = LinearLayout::new(LinearLayoutConfig {
        gap_px16: Px16::from_px_u32(8),
        ..LinearLayoutConfig::default()
    });
    let mut anchor_b = AnchorEngine::new(AnchorConfig::default(), Px16::from_px_u32(600));
    let mut anchor_i = AnchorEngine::new(AnchorConfig::default(), Px16::from_px_u32(600));
    let scroll_px = batched.offset_of(200).raw();
    let vp = ViewportGeometry::new(
        Px16Sum::from_raw(scroll_px),
        Px16::from_px_u32(600),
        Px16::from_px_u32(400),
        Px16::from_px_u32(100),
        Px16::from_px_u32(100),
    );
    let mut vis = Vec::<PlacedItem>::new();
    let cat0 = IndexCatalog::new(1_000);
    layout.compute_visible(&batched, &cat0, &vp, &mut vis);
    for a in [&mut anchor_b, &mut anchor_i] {
        a.on_user_scroll(UserScrollState::Idle, scroll_px as i64);
        a.capture_anchor(&vis);
    }

    batched.prepend(50);
    for _ in 0..50 {
        incremental.prepend(1);
    }

    assert_eq!(batched.len(), 1_050);
    assert_eq!(incremental.len(), 1_050);
    assert_eq!(batched.total_extent(), incremental.total_extent());
    assert_eq!(batched.measured_count(), incremental.measured_count());
    for i in 0..1_050 {
        assert_eq!(batched.size_of(i), incremental.size_of(i));
        assert_eq!(batched.offset_of(i), incremental.offset_of(i));
        assert_eq!(batched.is_measured(i), incremental.is_measured(i));
        assert_eq!(batched.load_state(i), incremental.load_state(i));
    }

    let act_b = anchor_b.reconcile(
        &layout,
        &batched,
        ReconcileTrigger::Prepend { count: 50 },
        16,
        |k, _| usize::try_from(k.raw()).ok().map(|idx| idx + 50),
    );
    let act_i = anchor_i.reconcile(
        &layout,
        &incremental,
        ReconcileTrigger::Prepend { count: 50 },
        16,
        |k, _| usize::try_from(k.raw()).ok().map(|idx| idx + 50),
    );
    assert_eq!(act_b, act_i);
}
