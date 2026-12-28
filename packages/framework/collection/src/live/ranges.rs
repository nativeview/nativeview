//! Ranges of numbers, all of the same size.

/// Beyond, not every integer is a number.
const MAX_INTEGER: f64 = 9_007_199_254_740_992.0;

/// `start + n * size` for every integer `n`, worked out in decimals.
///
/// 35 times 0.01 is a little more than 0.35 in binary, which would put 0.35 in the range before its own. People write
/// starts and sizes as decimals, so they are kept as integers over a power of ten: 35 / 100 is 0.35.
///
/// Others are kept as they are, or as a quarter: from a start near the largest number, a range on the other side of zero
/// is further away than there are numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ranges {
    start: f64,
    size: f64,
    scale: f64,
}

impl Ranges {
    /// `None` if there are no such ranges.
    pub(crate) fn new(start: f64, size: f64) -> Option<Self> {
        if !(start.is_finite() && size.is_finite() && size > 0.0) {
            return None;
        }
        let decimal = (0..=15).map(|digits| 10f64.powi(digits)).find_map(|scale| {
            let integer = |number: f64| {
                let integer = (number * scale).round();
                (integer.abs() <= MAX_INTEGER && integer / scale == number).then_some(integer)
            };
            Some(Self {
                start: integer(start)?,
                size: integer(size)?,
                scale,
            })
        });
        let scale = if start.abs().max(size) > 1.0 { 0.25 } else { 1.0 };
        Some(decimal.unwrap_or(Self {
            start: start * scale,
            size: size * scale,
            scale,
        }))
    }

    fn nth(self, at: f64) -> f64 {
        // `+ 0.0` leaves one zero. A range can start before the first number there is.
        ((self.start + at * self.size) / self.scale + 0.0).max(-f64::MAX)
    }

    /// The start of the range a number lies in: the largest one that is not above it.
    ///
    /// Dividing says which one that is, but rounds. Looking at the starts themselves puts every start in its own
    /// range, so that a group is found by its value.
    pub(crate) fn start_of(self, number: f64) -> f64 {
        let guess = ((number * self.scale - self.start) / self.size).floor();
        if guess.is_nan() || guess.abs() >= MAX_INTEGER {
            // Ranges are smaller than what numbers can tell apart here.
            return number;
        }
        let (mut low, mut high) = (guess, guess + 1.0);
        let mut step = 1.0;
        while self.nth(low) > number {
            (high, low, step) = (low, low - step, step * 2.0);
        }
        step = 1.0;
        while self.nth(high) <= number {
            (low, high, step) = (high, high + step, step * 2.0);
        }
        loop {
            let middle = ((low + high) / 2.0).floor();
            if middle <= low || middle >= high {
                return self.nth(low);
            }
            if self.nth(middle) <= number { low = middle } else { high = middle }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Ranges;

    /// Numbers that are integers times the same unit, where integers say what is right.
    #[test]
    fn numbers_are_in_the_range_that_integers_say() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut below = |bound: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) % bound
        };
        type Unit = fn(i64) -> f64;
        let binary: [Unit; 5] = [
            |number| number as f64 * f64::from_bits(1),
            |number| number as f64 * 2f64.powi(-600),
            |number| number as f64,
            |number| number as f64 * 2f64.powi(600),
            // Up to the largest number there is.
            |number| number as f64 * 2f64.powi(1000),
        ];
        let decimal: [Unit; 5] = [
            |number| number as f64 / 10.0,
            |number| number as f64 / 100.0,
            |number| number as f64 / 1e4,
            |number| number as f64 / 1e6,
            |number| number as f64 / 1e9,
        ];
        for unit in binary.into_iter().chain(decimal) {
            for round in 0..20_000 {
                // Few ranges and many, starts near and far.
                let largest = [40, 1 << 12, (1 << 24) - 1][round % 3];
                let mut any = || below(2 * largest + 1) as i64 - largest as i64;
                let (start, number) = (any(), any());
                let size = any().abs().max(1);
                let expected = start + (number - start).div_euclid(size) * size;
                let expected = unit(expected).max(-f64::MAX);
                let ranges = Ranges::new(unit(start), unit(size)).unwrap();
                let found = ranges.start_of(unit(number));
                assert_eq!(found, expected, "{:e} from {:e} by {:e}", unit(number), unit(start), unit(size));
                assert_eq!(ranges.start_of(found), found);
            }
        }
    }

    #[test]
    fn numbers_at_the_edges_are_in_order_and_in_one_range() {
        let edges = [
            0.0, 5e-324, 1e-300, 1e-10, 0.1, 0.5, 1.0, 3.7, 1e15, 9_007_199_254_740_993.0, 1e16, 1e290, 1e300, 1e305,
            2.505e307, 2.506e307, 5e307, 1e308, 1.2e308, 1.5e308, f64::MAX,
        ];
        let mut numbers: Vec<f64> = edges.iter().flat_map(|number| [-number, *number]).collect();
        numbers.sort_unstable_by(f64::total_cmp);
        for start in &numbers {
            for size in edges.iter().filter(|size| **size > 0.0) {
                let ranges = Ranges::new(*start, *size).unwrap();
                let mut last = f64::NEG_INFINITY;
                for number in &numbers {
                    let first = ranges.start_of(*number);
                    assert!(first.is_finite() && last <= first && first <= *number, "{number:e} from {start:e} by {size:e}: {first:e} after {last:e}");
                    assert_eq!(ranges.start_of(first), first, "{number:e} from {start:e} by {size:e}");
                    last = first;
                }
            }
        }
        let same = |start, size, a, b| {
            let ranges = Ranges::new(start, size).unwrap();
            assert_eq!(ranges.start_of(a), ranges.start_of(b));
        };
        same(-1e308, 1e308, 1.2e308, 1.5e308);
        same(0.5, 1e305, 2.505e307, 2.506e307);
        same(1.5e308, 1e308, -0.2e308, 0.4e308);
    }
}
