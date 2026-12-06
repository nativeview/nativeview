//! Arena-allocated Barnes–Hut quadtree over weighted 2D points (`O(n log n)` repulsion).

use crate::geom::Pt;

const LEAF: u32 = u32::MAX;
/// Below this half-side a cell stops splitting so coincident points share the leaf.
const MIN_SIDE: f32 = 1e-3;
/// Hard depth cap so extreme coordinate spans cannot loop or exhaust memory.
const MAX_DEPTH: u32 = 32;
/// Maximum root half-side to avoid `f32` overflow on extreme coordinates.
const MAX_HALF: f32 = f32::MAX * 0.25;

struct Cell {
    centre: Pt,
    half: f32,
    mass: f32,
    com: Pt,
    first: u32,
    points: Vec<u32>,
}

pub(crate) struct QuadTree {
    cells: Vec<Cell>,
}

impl QuadTree {
    pub(crate) fn new(pos: &[Pt], weight: &[f32]) -> Self {
        let mut lo = Pt::new(f32::INFINITY, f32::INFINITY);
        let mut hi = Pt::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut any = false;
        for &p in pos {
            if !p.is_finite() {
                continue;
            }
            any = true;
            lo = Pt::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Pt::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        if !any {
            let root = Cell {
                centre: Pt::ZERO,
                half: MIN_SIDE,
                mass: 0.0,
                com: Pt::ZERO,
                first: LEAF,
                points: Vec::new(),
            };
            return Self { cells: vec![root] };
        }
        let dx = hi.x - lo.x;
        let dy = hi.y - lo.y;
        let (centre, half) = if dx.is_finite() && dy.is_finite() {
            let span = (dx.max(dy) * 0.5).max(MIN_SIDE);
            let h = (span * 1.0001).min(MAX_HALF);
            (
                Pt::new(lo.x + dx * 0.5, lo.y + dy * 0.5),
                if h.is_finite() { h } else { MAX_HALF },
            )
        } else {
            (Pt::ZERO, MAX_HALF)
        };
        let root = Cell {
            centre,
            half,
            mass: 0.0,
            com: Pt::ZERO,
            first: LEAF,
            points: Vec::new(),
        };
        let mut tree = Self { cells: vec![root] };
        for (i, &p) in pos.iter().enumerate() {
            if p.is_finite() {
                tree.insert(0, i as u32, pos);
            }
        }
        tree.summarise(0, pos, weight);
        tree
    }

    fn insert(&mut self, mut c: usize, i: u32, pos: &[Pt]) {
        let mut depth = 0u32;
        loop {
            if self.cells[c].first == LEAF {
                let cell = &mut self.cells[c];
                if cell.points.is_empty() || cell.half < MIN_SIDE || depth >= MAX_DEPTH {
                    cell.points.push(i);
                    return;
                }
                let moved = core::mem::take(&mut cell.points);
                let (centre, q) = (cell.centre, cell.half * 0.5);
                let first = self.cells.len() as u32;
                self.cells[c].first = first;
                for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let child_centre = Pt::new(centre.x + dx * q, centre.y + dy * q);
                    self.cells.push(Cell {
                        centre: child_centre,
                        half: q,
                        mass: 0.0,
                        com: Pt::ZERO,
                        first: LEAF,
                        points: Vec::new(),
                    });
                }
                for m in moved {
                    let k = self.quadrant(c, pos[m as usize]);
                    self.cells[k].points.push(m);
                }
            }
            c = self.quadrant(c, pos[i as usize]);
            depth += 1;
        }
    }

    fn quadrant(&self, c: usize, p: Pt) -> usize {
        let cell = &self.cells[c];
        let k = usize::from(p.x >= cell.centre.x) + 2 * usize::from(p.y >= cell.centre.y);
        cell.first as usize + k
    }

    fn summarise(&mut self, c: usize, pos: &[Pt], weight: &[f32]) {
        let mut mass = 0.0_f32;
        let mut com = Pt::ZERO;
        if self.cells[c].first == LEAF {
            for &i in &self.cells[c].points {
                let w = weight.get(i as usize).copied().unwrap_or(0.0);
                if !w.is_finite() || w <= 0.0 {
                    continue;
                }
                mass += w;
                com += pos[i as usize] * w;
            }
        } else {
            let first = self.cells[c].first as usize;
            for k in first..first + 4 {
                self.summarise(k, pos, weight);
                mass += self.cells[k].mass;
                com += self.cells[k].com * self.cells[k].mass;
            }
        }
        let cell = &mut self.cells[c];
        cell.mass = if mass.is_finite() && mass > 0.0 {
            mass
        } else {
            0.0
        };
        cell.com = if cell.mass > 0.0 {
            let avg = com * (1.0 / cell.mass);
            if avg.is_finite() { avg } else { cell.centre }
        } else {
            cell.centre
        };
    }

    /// Visits every repulsive source acting on point `i` at `p`, invoking `f(source - p, mass)`.
    ///
    /// Never approximates a cell containing `p` itself.
    pub(crate) fn visit(
        &self,
        i: u32,
        p: Pt,
        theta: f32,
        pos: &[Pt],
        weight: &[f32],
        f: &mut impl FnMut(Pt, f32),
    ) {
        if !p.is_finite() {
            return;
        }
        let mut stack = vec![0usize];
        while let Some(c) = stack.pop() {
            let cell = &self.cells[c];
            if !cell.mass.is_finite() || cell.mass <= 0.0 {
                continue;
            }
            let d = cell.com - p;
            if cell.first == LEAF {
                for &j in &cell.points {
                    if j != i {
                        let w = weight.get(j as usize).copied().unwrap_or(0.0);
                        if w.is_finite() && w > 0.0 {
                            f(pos[j as usize] - p, w);
                        }
                    }
                }
                continue;
            }
            let contains_p = (p.x - cell.centre.x).abs() <= cell.half
                && (p.y - cell.centre.y).abs() <= cell.half;
            let side = 2.0 * cell.half;
            if !contains_p && side * side < theta * theta * d.len_sq() {
                f(d, cell.mass);
            } else {
                let first = cell.first as usize;
                stack.extend(first..first + 4);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visit_never_approximates_cell_containing_point_i() {
        let pos = [Pt::new(0.0, 0.0), Pt::new(10.0, 10.0)];
        let weight = [1.0, 4.0];
        let qt = QuadTree::new(&pos, &weight);
        let mut hits = Vec::new();
        qt.visit(0, pos[0], 0.9, &pos, &weight, &mut |d, m| hits.push((d, m)));
        assert_eq!(hits.len(), 1);
        assert!((hits[0].0.x - 10.0).abs() < 1e-4 && (hits[0].0.y - 10.0).abs() < 1e-4);
        assert!((hits[0].1 - 4.0).abs() < 1e-4);
    }

    #[test]
    fn empty_and_non_finite_positions_do_not_panic_or_loop() {
        let qt = QuadTree::new(&[], &[]);
        let mut count = 0;
        qt.visit(0, Pt::ZERO, 0.9, &[], &[], &mut |_, _| count += 1);
        assert_eq!(count, 0);

        let pos = [
            Pt::new(f32::NAN, 0.0),
            Pt::new(-2e38, -2e38),
            Pt::new(2e38, 2e38),
        ];
        let w = [1.0, 1.0, 1.0];
        let qt2 = QuadTree::new(&pos, &w);
        qt2.visit(1, pos[1], 0.9, &pos, &w, &mut |_, _| count += 1);
        assert!(count <= 2);
    }
}
