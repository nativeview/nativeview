//! QR Code symbol matrix layout, finder/alignment/timing/format/version bit placement,
//! all 8 ISO/IEC 18004 mask patterns, and N1..N4 penalty evaluation.

use crate::components::qr_code::tables::{QrErrorCorrection, alignment_pattern_positions};

pub(crate) struct GridBuilder {
    version: u8,
    size: usize,
    pub(crate) modules: Vec<bool>,
    pub(crate) is_function: Vec<bool>,
}

impl GridBuilder {
    pub(crate) fn new(version: u8, size: usize) -> Self {
        Self {
            version,
            size,
            modules: vec![false; size * size],
            is_function: vec![false; size * size],
        }
    }

    #[inline]
    fn set_function(&mut self, x: usize, y: usize, dark: bool) {
        if x < self.size && y < self.size {
            let idx = y * self.size + x;
            self.modules[idx] = dark;
            self.is_function[idx] = true;
        }
    }

    pub(crate) fn draw_function_patterns(&mut self, ecc: QrErrorCorrection) {
        let s = self.size;
        for i in 0..s {
            self.set_function(6, i, i % 2 == 0);
            self.set_function(i, 6, i % 2 == 0);
        }
        self.draw_finder_pattern(3, 3);
        self.draw_finder_pattern(s - 4, 3);
        self.draw_finder_pattern(3, s - 4);

        let align = alignment_pattern_positions(self.version);
        let n = align.len();
        for (i, &ay) in align.iter().enumerate() {
            for (j, &ax) in align.iter().enumerate() {
                if !((i == 0 && j == 0) || (i == 0 && j + 1 == n) || (i + 1 == n && j == 0)) {
                    self.draw_alignment_pattern(ax, ay);
                }
            }
        }

        for i in 0..=5 {
            self.set_function(8, i, false);
        }
        self.set_function(8, 7, false);
        self.set_function(8, 8, false);
        self.set_function(7, 8, false);
        for i in 0..6 {
            self.set_function(i, 8, false);
        }
        for i in 0..8 {
            self.set_function(s - 1 - i, 8, false);
        }
        for i in 0..7 {
            self.set_function(8, s - 1 - i, false);
        }
        self.set_function(8, s - 8, true);
        draw_format_bits(&mut self.modules, s, ecc, 0);

        if self.version >= 7 {
            self.draw_version_bits();
        }
    }

    fn draw_finder_pattern(&mut self, cx: usize, cy: usize) {
        for dy in -4i32..=4 {
            for dx in -4i32..=4 {
                let x = cx as i32 + dx;
                let y = cy as i32 + dy;
                if x >= 0 && y >= 0 && (x as usize) < self.size && (y as usize) < self.size {
                    let dist = dx.abs().max(dy.abs());
                    self.set_function(x as usize, y as usize, dist != 2 && dist != 4);
                }
            }
        }
    }

    fn draw_alignment_pattern(&mut self, cx: usize, cy: usize) {
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                let dist = dx.abs().max(dy.abs());
                self.set_function(
                    (cx as i32 + dx) as usize,
                    (cy as i32 + dy) as usize,
                    dist != 1,
                );
            }
        }
    }

    fn draw_version_bits(&mut self) {
        let mut rem = u32::from(self.version);
        for _ in 0..12 {
            rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
        }
        let bits = (u32::from(self.version) << 12) | rem;
        for i in 0..18 {
            let dark = ((bits >> i) & 1) != 0;
            let a = self.size - 11 + (i % 3);
            let b = i / 3;
            self.set_function(a, b, dark);
            self.set_function(b, a, dark);
        }
    }

    pub(crate) fn draw_codewords(&mut self, codewords: &[u8]) {
        let total_bits = codewords.len() * 8;
        let mut bit_idx = 0usize;
        let mut right = (self.size as i32) - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vert in 0..self.size {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let upward = ((right + 1) & 2) == 0;
                    let y = if upward { self.size - 1 - vert } else { vert };
                    let idx = y * self.size + x;
                    if !self.is_function[idx] && bit_idx < total_bits {
                        let byte = codewords[bit_idx >> 3];
                        self.modules[idx] = ((byte >> (7 - (bit_idx & 7))) & 1) != 0;
                        bit_idx += 1;
                    }
                }
            }
            right -= 2;
        }
    }
}

pub(crate) fn draw_format_bits(
    modules: &mut [bool],
    size: usize,
    ecc: QrErrorCorrection,
    mask: u8,
) {
    let data = (ecc.format_bits() << 3) | u32::from(mask);
    let mut rem = data;
    for _ in 0..10 {
        rem = (rem << 1) ^ ((rem >> 9) * 0x537);
    }
    let bits = ((data << 10) | rem) ^ 0x5412;

    for i in 0..=5 {
        modules[i * size + 8] = ((bits >> i) & 1) != 0;
    }
    modules[7 * size + 8] = ((bits >> 6) & 1) != 0;
    modules[8 * size + 8] = ((bits >> 7) & 1) != 0;
    modules[8 * size + 7] = ((bits >> 8) & 1) != 0;
    for i in 9..15 {
        modules[8 * size + (14 - i)] = ((bits >> i) & 1) != 0;
    }
    for i in 0..8 {
        modules[8 * size + (size - 1 - i)] = ((bits >> i) & 1) != 0;
    }
    for i in 8..15 {
        modules[(size - 15 + i) * size + 8] = ((bits >> i) & 1) != 0;
    }
    modules[(size - 8) * size + 8] = true;
}

pub(crate) fn apply_mask(modules: &mut [bool], is_function: &[bool], size: usize, mask: u8) {
    for y in 0..size {
        for x in 0..size {
            let idx = y * size + x;
            if is_function[idx] {
                continue;
            }
            let invert = match mask {
                0 => (x + y) % 2 == 0,
                1 => y % 2 == 0,
                2 => x % 3 == 0,
                3 => (x + y) % 3 == 0,
                4 => (x / 3 + y / 2) % 2 == 0,
                5 => (x * y) % 2 + (x * y) % 3 == 0,
                6 => ((x * y) % 2 + (x * y) % 3) % 2 == 0,
                _ => ((x + y) % 2 + (x * y) % 3) % 2 == 0,
            };
            if invert {
                modules[idx] = !modules[idx];
            }
        }
    }
}

/// Adds a run length to the 7-entry run-history shift register (ISO/IEC 18004 N3).
#[inline]
fn finder_penalty_add_history(mut current_run_len: u32, run_history: &mut [u32; 7], size: usize) {
    if run_history[0] == 0 {
        current_run_len += size as u32;
    }
    run_history.copy_within(0..6, 1);
    run_history[0] = current_run_len;
}

/// Returns how many finder-like `1:1:3:1:1` patterns (with `>= 4` light modules on either side)
/// match `run_history` (`0`, `1`, or `2`).
#[inline]
fn finder_penalty_count_patterns(run_history: &[u32; 7]) -> u32 {
    let n = run_history[1];
    if n == 0 {
        return 0;
    }
    let core = run_history[2] == n
        && run_history[3] == n * 3
        && run_history[4] == n
        && run_history[5] == n;
    if !core {
        return 0;
    }
    u32::from(run_history[0] >= n * 4 && run_history[6] >= n)
        + u32::from(run_history[6] >= n * 4 && run_history[0] >= n)
}

#[inline]
fn finder_penalty_terminate_and_count(
    current_run_color: bool,
    mut current_run_len: u32,
    run_history: &mut [u32; 7],
    size: usize,
) -> u32 {
    if current_run_color {
        finder_penalty_add_history(current_run_len, run_history, size);
        current_run_len = 0;
    }
    current_run_len += size as u32;
    finder_penalty_add_history(current_run_len, run_history, size);
    finder_penalty_count_patterns(run_history)
}

pub(crate) fn compute_penalty_score(modules: &[bool], size: usize) -> u32 {
    let mut penalty = 0u32;

    // Horizontal runs (N1) + finder-like ratio history (N3).
    for y in 0..size {
        let mut run_color = false;
        let mut run_len = 0u32;
        let mut run_history = [0u32; 7];
        for x in 0..size {
            let c = modules[y * size + x];
            if c == run_color {
                run_len += 1;
                if run_len == 5 {
                    penalty += 3;
                } else if run_len > 5 {
                    penalty += 1;
                }
            } else {
                finder_penalty_add_history(run_len, &mut run_history, size);
                if !run_color {
                    penalty += finder_penalty_count_patterns(&run_history) * 40;
                }
                run_color = c;
                run_len = 1;
            }
        }
        penalty +=
            finder_penalty_terminate_and_count(run_color, run_len, &mut run_history, size) * 40;
    }

    // Vertical runs (N1) + finder-like ratio history (N3).
    for x in 0..size {
        let mut run_color = false;
        let mut run_len = 0u32;
        let mut run_history = [0u32; 7];
        for y in 0..size {
            let c = modules[y * size + x];
            if c == run_color {
                run_len += 1;
                if run_len == 5 {
                    penalty += 3;
                } else if run_len > 5 {
                    penalty += 1;
                }
            } else {
                finder_penalty_add_history(run_len, &mut run_history, size);
                if !run_color {
                    penalty += finder_penalty_count_patterns(&run_history) * 40;
                }
                run_color = c;
                run_len = 1;
            }
        }
        penalty +=
            finder_penalty_terminate_and_count(run_color, run_len, &mut run_history, size) * 40;
    }

    // 2x2 same-color blocks (N2).
    for y in 0..size.saturating_sub(1) {
        for x in 0..size.saturating_sub(1) {
            let c = modules[y * size + x];
            if c == modules[y * size + x + 1]
                && c == modules[(y + 1) * size + x]
                && c == modules[(y + 1) * size + x + 1]
            {
                penalty += 3;
            }
        }
    }

    // Dark-module balance (N4).
    let dark = modules.iter().filter(|&&b| b).count();
    let total = size * size;
    let k = (dark as isize * 20 - total as isize * 10).unsigned_abs() / total;
    penalty += (k as u32) * 10;
    penalty
}
