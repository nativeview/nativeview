//! Ranges of numbers, all of the same size.

/// `start + n * size` for every integer `n`, worked out in decimals.
///
/// 35 times 0.01 is a little more than 0.35 in binary, which would put 0.35 in the range before its own. People write
/// starts and sizes as decimals, so they are kept as integers over a power of ten: 35 / 100 is 0.35.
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
        let fits = |scale: f64| {
            let is_integer = |number: f64| (number * scale).round() / scale == number;
            is_integer(start) && is_integer(size)
        };
        let scale = (0..=15).map(|digits| 10f64.powi(digits)).find(|scale| fits(*scale));
        Some(match scale {
            Some(scale) => Self {
                start: (start * scale).round(),
                size: (size * scale).round(),
                scale,
            },
            None => Self { start, size, scale: 1.0 },
        })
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
        // Beyond, there is no next integer, and ranges are smaller than what numbers can tell apart.
        const MAX_INTEGER: f64 = 9_007_199_254_740_992.0;
        let guess = ((number * self.scale - self.start) / self.size).floor();
        if guess.is_nan() || guess.abs() >= MAX_INTEGER {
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
