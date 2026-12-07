//! Deterministic velocity-Verlet force-directed layout of weighted circles with Barnes–Hut
//! repulsion, rim compaction for unlinked components, and exact sweep-and-prune non-overlap
//! separation.

use nativeview_hash::const_id;

use crate::geom::{Pt, Rng, enclosing};
use crate::quadtree::QuadTree;

/// Deterministic default PRNG seed derived at compile time via `const fn xxh64`.
pub const DEFAULT_SEED: u64 = const_id("nv.graph_layout.force");

/// Tuning parameters for the circle force solver.
#[derive(Clone, Debug, PartialEq)]
pub struct ForceParams {
    /// Number of velocity-Verlet simulation iterations.
    pub iterations: u32,
    /// Barnes–Hut opening angle: approximate a cell when `side / distance < theta`.
    pub theta: f32,
    /// Repulsion factor of a circle of radius `r`: `charge * (1 + r^2)`.
    pub charge: f32,
    /// Preferred gap beyond touching between linked circles.
    pub link_gap: f32,
    /// Pull toward the origin keeping disconnected clusters nearby.
    pub gravity: f32,
    /// Fractional velocity damping per step in `[0, 1]`.
    pub velocity_decay: f32,
    /// Minimum clearance kept between circle perimeters.
    pub padding: f32,
    /// Seed for deterministic initial phyllotaxis jitter.
    pub seed: u64,
}

impl Default for ForceParams {
    fn default() -> Self {
        Self {
            iterations: 300,
            theta: 0.9,
            charge: 0.3,
            link_gap: 5.0,
            gravity: 0.1,
            velocity_decay: 0.4,
            padding: 1.0,
            seed: DEFAULT_SEED,
        }
    }
}

/// A weighted undirected spring link between circle indices `a` and `b`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    /// First local circle index.
    pub a: u32,
    /// Second local circle index.
    pub b: u32,
    /// Positive spring weight pulling `a` and `b` together.
    pub w: f32,
}

/// Computes non-overlapping centres for circles with `radius` connected by `links`.
pub fn layout(radius: &[f32], links: &[Link], params: &ForceParams) -> Vec<Pt> {
    let n = radius.len();
    let radius: Vec<f32> = radius
        .iter()
        .map(|&r| if r.is_finite() && r > 0.0 { r } else { 0.0 })
        .collect();
    let mut pos = initial(&radius, params.seed);
    if n <= 1 {
        return pos;
    }
    let links: Vec<Link> = links
        .iter()
        .copied()
        .filter(|l| {
            (l.a as usize) < n && (l.b as usize) < n && l.a != l.b && l.w.is_finite() && l.w > 0.0
        })
        .collect();
    let padding = if params.padding.is_finite() && params.padding >= 0.0 {
        params.padding
    } else {
        0.0
    };
    let link_gap = if params.link_gap.is_finite() && params.link_gap >= 0.0 {
        params.link_gap
    } else {
        0.0
    };
    let theta = if params.theta.is_finite() && params.theta > 0.0 {
        params.theta
    } else {
        0.9
    };
    let charge_k = if params.charge.is_finite() && params.charge >= 0.0 {
        params.charge
    } else {
        0.0
    };
    let gravity = if params.gravity.is_finite() && params.gravity >= 0.0 {
        params.gravity
    } else {
        0.0
    };
    let decay_v = if params.velocity_decay.is_finite() {
        params.velocity_decay.clamp(0.0, 1.0)
    } else {
        0.4
    };

    let mut vel = vec![Pt::ZERO; n];
    let mut weight_sum = vec![0.0_f32; n];
    for l in &links {
        weight_sum[l.a as usize] += l.w;
        weight_sum[l.b as usize] += l.w;
    }
    let charge: Vec<f32> = radius.iter().map(|r| charge_k * (1.0 + r * r)).collect();
    let alpha_min = 0.001_f32;
    let decay = 1.0 - alpha_min.powf(1.0 / params.iterations.max(1) as f32);
    let mut alpha = 1.0_f32;
    for _ in 0..params.iterations {
        alpha += (0.0 - alpha) * decay;
        links_step(&pos, &mut vel, &radius, &links, &weight_sum, link_gap, alpha);
        repel_step(&pos, &mut vel, &charge, theta, alpha);
        for (v, x) in vel.iter_mut().zip(&pos) {
            *v += *x * (-gravity * alpha);
        }
        for (x, v) in pos.iter_mut().zip(vel.iter_mut()) {
            *v = *v * (1.0 - decay_v);
            *x += *v;
        }
        collide(&mut pos, &radius, padding, 0.7);
    }

    // Pull unlinked circles near the rim of the linked mass before final overlap separation so
    // isolated clusters do not drift far away under large neighbours' quadratic repulsion.
    if !links.is_empty() {
        let (linked_centre, linked_r) = enclosing(
            pos.iter()
                .zip(&radius)
                .zip(&weight_sum)
                .filter(|&(_, &w)| w > 0.0)
                .map(|((&p, &r), _)| (p, r)),
        );
        if linked_r > 0.0 {
            let unlinked_arc: f32 = radius
                .iter()
                .zip(&weight_sum)
                .filter(|&(_, &w)| w == 0.0)
                .map(|(&r, _)| 2.0 * r + padding)
                .sum();
            let rim = linked_r.max(unlinked_arc / core::f32::consts::TAU);
            for (i, &w) in weight_sum.iter().enumerate() {
                if w == 0.0 {
                    let v = pos[i] - linked_centre;
                    let d = v.len();
                    let target = rim + radius[i] + padding * 2.0;
                    if d > target && d > 1e-6 {
                        pos[i] = linked_centre + v * (target / d);
                    }
                }
            }
        }
    }

    for _ in 0..500 {
        if !collide(&mut pos, &radius, padding, 1.0) {
            break;
        }
    }
    pos
}

/// Phyllotaxis spiral initial placement scaled to mean radius, with deterministic seeded jitter.
fn initial(radius: &[f32], seed: u64) -> Vec<Pt> {
    let n = radius.len().max(1) as f32;
    let mean = radius.iter().sum::<f32>() / n;
    let step = 2.0 * mean.max(0.5) + 2.0;
    let golden = core::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    let mut rng = Rng(seed);
    (0..radius.len())
        .map(|i| {
            let r = step * (0.5 + i as f32).sqrt();
            let a = i as f32 * golden;
            Pt::new(
                r * a.cos() + rng.signed() * 1e-3,
                r * a.sin() + rng.signed() * 1e-3,
            )
        })
        .collect()
}

fn links_step(
    pos: &[Pt],
    vel: &mut [Pt],
    radius: &[f32],
    links: &[Link],
    weight_sum: &[f32],
    gap: f32,
    alpha: f32,
) {
    for l in links {
        let a = l.a as usize;
        let b = l.b as usize;
        let d = (pos[b] + vel[b]) - (pos[a] + vel[a]);
        let len = d.len().max(1e-6);
        let rest = radius[a] + radius[b] + gap;
        let strength = l.w / weight_sum[a].min(weight_sum[b]).max(l.w);
        let k = (len - rest) / len * alpha * strength;
        let bias = weight_sum[a] / (weight_sum[a] + weight_sum[b]);
        vel[b] += d * (-k * bias);
        vel[a] += d * (k * (1.0 - bias));
    }
}

fn repel_step(pos: &[Pt], vel: &mut [Pt], charge: &[f32], theta: f32, alpha: f32) {
    let tree = QuadTree::new(pos, charge);
    for (i, p) in pos.iter().enumerate() {
        let mut acc = Pt::ZERO;
        tree.visit(i as u32, *p, theta, pos, charge, &mut |d: Pt, m: f32| {
            let l2 = d.len_sq().max(1.0);
            acc += d * (-m * alpha / l2);
        });
        vel[i] += acc;
    }
}

/// Performs one sweep-and-prune non-overlap push-apart pass scaled by `strength`.
///
/// Returns `true` if any pair overlapped. Displacements accumulate in a separate buffer so the
/// x-sorted sweep order stays invariant; coincident circles split deterministically in 2D.
pub fn collide(pos: &mut [Pt], radius: &[f32], padding: f32, strength: f32) -> bool {
    let n = pos.len().min(radius.len());
    let padding = if padding.is_finite() && padding >= 0.0 {
        padding
    } else {
        0.0
    };
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_unstable_by(|&a, &b| {
        (pos[a].x - radius[a])
            .total_cmp(&(pos[b].x - radius[b]))
            .then(a.cmp(&b))
    });
    let mut delta = vec![Pt::ZERO; n];
    let mut any = false;
    for (k, &i) in order.iter().enumerate() {
        for &j in &order[k + 1..] {
            if pos[j].x - radius[j] > pos[i].x + radius[i] + padding {
                break;
            }
            let min = radius[i] + radius[j] + padding;
            let d = pos[j] - pos[i];
            let l2 = d.len_sq();
            if l2 >= min * min * (1.0 - 1e-5) {
                continue;
            }
            any = true;
            let (l, dir) = if l2 > 1e-12 {
                let l = l2.sqrt();
                (l, d * (1.0 / l))
            } else {
                let (lo, hi) = if i < j { (i, j) } else { (j, i) };
                let angle = ((lo as u64).wrapping_mul(2_654_435_761)
                    ^ (hi as u64).wrapping_mul(2_246_822_519)) as f32
                    * 1e-6;
                let dir = Pt::new(angle.cos(), angle.sin());
                (0.0, if i < j { dir } else { dir * -1.0 })
            };
            let push = (min - l) * strength;
            let (ri, rj) = (radius[i] * radius[i], radius[j] * radius[j]);
            let share = if ri + rj > 0.0 { rj / (ri + rj) } else { 0.5 };
            delta[i] += dir * (-push * share);
            delta[j] += dir * (push * (1.0 - share));
        }
    }
    if any {
        for (p, d) in pos.iter_mut().zip(delta) {
            *p += d;
        }
    }
    any
}

/// Returns the worst pairwise circle overlap beyond `padding` (`0.0` when completely separated).
pub fn max_overlap(pos: &[Pt], radius: &[f32], padding: f32) -> f32 {
    let n = pos.len().min(radius.len());
    let mut worst = 0.0_f32;
    for i in 0..n {
        for j in i + 1..n {
            worst = worst.max(radius[i] + radius[j] + padding - pos[i].dist(pos[j]));
        }
    }
    worst.max(0.0)
}
