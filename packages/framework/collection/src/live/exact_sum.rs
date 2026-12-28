//! A sum of `f64` that can take values back.

/// Bits per digit.
const DIGIT: usize = 32;
/// Digits from the smallest `f64` (2^-1074) to the largest (below 2^1024), and two for carries.
const DIGITS: usize = (1074 + 1024) / DIGIT + 3;
/// So many values fit into the digits before carries have to move up.
const VALUES_BEFORE_CARRY: u32 = 1 << 30;

/// The exact sum of any number of finite `f64`, rounded only when it is read.
///
/// A plain `f64` total drifts when values are added and taken away again: `1e16 + 1 - 1e16` is `0`. It also depends
/// on the order of the additions, so two people looking at the same records could read different totals. This one is
/// a fixed-point number wide enough for every `f64`, which makes it independent of the order and of what was in it
/// before.
#[derive(Debug, Clone)]
pub(crate) struct ExactSum {
    digits: [i64; DIGITS],
    values_until_carry: u32,
}

impl ExactSum {
    pub(crate) const fn new() -> Self {
        Self {
            digits: [0; DIGITS],
            values_until_carry: VALUES_BEFORE_CARRY,
        }
    }

    /// Adds a finite value. Taking one away is adding its negative.
    pub(crate) fn add(&mut self, value: f64) {
        debug_assert!(value.is_finite());
        let bits = value.to_bits();
        let exponent = ((bits >> 52) & 0x7ff) as usize;
        let fraction = bits & ((1 << 52) - 1);
        // Subnormal numbers share the scale of the smallest exponent and have no leading one.
        let (mantissa, shift) = match exponent {
            0 => (fraction, 0),
            _ => (fraction | (1 << 52), exponent - 1),
        };
        let mut rest = u128::from(mantissa) << (shift % DIGIT);
        let mut at = shift / DIGIT;
        while rest != 0 {
            let digit = (rest & 0xffff_ffff) as i64;
            self.digits[at] += if value.is_sign_negative() { -digit } else { digit };
            rest >>= DIGIT;
            at += 1;
        }
        self.values_until_carry -= 1;
        if self.values_until_carry == 0 {
            carry(&mut self.digits);
            self.values_until_carry = VALUES_BEFORE_CARRY;
        }
    }

    /// The sum, rounded to the nearest `f64`, ties to even. Infinite if it is out of range.
    pub(crate) fn value(&self) -> f64 {
        self.halved(0)
    }

    /// The average of `count` values, which is never out of range.
    pub(crate) fn average(&self, count: u32) -> f64 {
        let sum = self.value();
        if sum.is_finite() {
            return sum / f64::from(count);
        }
        // There are fewer than 2^32 values, so the sum divided by that is within range.
        let average = self.halved(32) / f64::from(count) * f64::from(2.0f32.powi(32));
        average.clamp(-f64::MAX, f64::MAX)
    }

    /// The sum divided by two so many times. Only sums that would be out of range can be divided.
    fn halved(&self, times: u64) -> f64 {
        let mut digits = self.digits;
        carry(&mut digits);
        // After carrying, only the highest digit can be negative, and it gives the sign of the whole.
        let negative = digits[DIGITS - 1] < 0;
        if negative {
            digits.iter_mut().for_each(|digit| *digit = -*digit);
            carry(&mut digits);
        }
        let Some(top) = digits.iter().rposition(|digit| *digit != 0) else {
            return 0.0;
        };
        let highest = top * DIGIT + (63 - digits[top].leading_zeros() as usize);
        let magnitude = if highest <= 52 {
            // All bits fit, and an integer below 2^53 is the bit pattern of that multiple of 2^-1074.
            f64::from_bits(bits_from(&digits, 0))
        } else {
            let shift = highest - 52;
            let mantissa = bits_from(&digits, shift);
            let half = bit(&digits, shift - 1);
            let above_half = half && (0..shift - 1).any(|at| bit(&digits, at));
            let round_up = u64::from(half && (above_half || mantissa & 1 == 1));
            // Rounding up may reach 2^53. The carry then lands in the exponent, which is right.
            let bits = ((shift as u64 - times) << 52) + mantissa + round_up;
            if bits >= f64::INFINITY.to_bits() {
                f64::INFINITY
            } else {
                f64::from_bits(bits)
            }
        };
        if negative { -magnitude } else { magnitude }
    }
}

/// Leaves every digit but the highest within `0..2^32`.
fn carry(digits: &mut [i64; DIGITS]) {
    let mut carry = 0;
    for digit in &mut digits[..DIGITS - 1] {
        let sum = *digit + carry;
        *digit = sum & 0xffff_ffff;
        carry = sum >> DIGIT;
    }
    digits[DIGITS - 1] += carry;
}

fn bit(digits: &[i64; DIGITS], at: usize) -> bool {
    digits[at / DIGIT] >> (at % DIGIT) & 1 == 1
}

/// The 53 bits from `at` upwards.
fn bits_from(digits: &[i64; DIGITS], at: usize) -> u64 {
    let digit = |index: usize| digits.get(index).map_or(0, |digit| *digit as u128);
    let index = at / DIGIT;
    let wide = digit(index) | digit(index + 1) << DIGIT | digit(index + 2) << (2 * DIGIT);
    (wide >> (at % DIGIT)) as u64 & ((1 << 53) - 1)
}

#[cfg(test)]
mod tests {
    use super::ExactSum;

    fn sum(values: &[f64]) -> f64 {
        let mut sum = ExactSum::new();
        values.iter().for_each(|value| sum.add(*value));
        sum.value()
    }

    #[test]
    fn what_was_added_can_be_taken_back() {
        assert_eq!(sum(&[1e16, 1.0, -1e16]), 1.0);
        assert_eq!(sum(&[0.1; 10]), 1.0);
        assert_eq!(sum(&[f64::MAX, f64::MAX, -f64::MAX]), f64::MAX);
        assert_eq!(sum(&[1e308, 1.0, 5e-324, -1e308, -1.0]), 5e-324);
        assert_eq!(sum(&[]).to_bits(), 0.0f64.to_bits());
        assert_eq!(sum(&[-3.5, 3.5]).to_bits(), 0.0f64.to_bits());
    }

    #[test]
    fn a_single_value_comes_back_as_it_was() {
        for value in [
            5e-324,
            f64::MIN_POSITIVE,
            f64::MIN_POSITIVE - 5e-324,
            f64::MIN_POSITIVE * 1.5,
            1.0,
            0.1,
            1.0 - f64::EPSILON / 2.0,
            9_007_199_254_740_993.0,
            f64::MAX,
        ] {
            assert_eq!(sum(&[value]), value);
            assert_eq!(sum(&[-value]), -value);
        }
    }

    #[test]
    fn halves_round_to_even() {
        let two_53 = 9_007_199_254_740_992.0;
        assert_eq!(sum(&[two_53, 1.0]), two_53);
        assert_eq!(sum(&[two_53, 1.0, 5e-324]), two_53 + 2.0);
        assert_eq!(sum(&[two_53, 3.0]), two_53 + 4.0);
        assert_eq!(sum(&[two_53 * 2.0 - 1.0, 0.5]), two_53 * 2.0);
        assert_eq!(sum(&[-two_53, -3.0]), -two_53 - 4.0);
    }

    #[test]
    fn beyond_the_range_it_is_infinite() {
        assert_eq!(sum(&[f64::MAX, f64::MAX]), f64::INFINITY);
        assert_eq!(sum(&[f64::MIN, f64::MIN]), f64::NEG_INFINITY);
    }

    /// Multiples of 2^-20 below 2^40 add up exactly in an `i128`, which `as f64` rounds to nearest even.
    #[test]
    fn it_agrees_with_integers_in_any_order() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..200 {
            let mut parts: Vec<i64> = (0..200).map(|_| next() as i64 >> 11).collect();
            let exact: i128 = parts.iter().map(|part| i128::from(*part)).sum();
            let scale = f64::from(1 << 20);
            let expected = exact as f64 / scale;
            let mut total = ExactSum::new();
            parts.iter().for_each(|part| total.add(*part as f64 / scale));
            assert_eq!(total.value().to_bits(), expected.to_bits());
            // Take them away again in another order.
            parts.sort_unstable();
            parts.iter().for_each(|part| total.add(-(*part as f64 / scale)));
            assert_eq!(total.value().to_bits(), 0);
        }
    }

    #[test]
    fn carries_move_up_before_a_digit_overflows() {
        let mut total = ExactSum::new();
        total.values_until_carry = 2;
        for _ in 0..5 {
            total.add(f64::from(u32::MAX));
        }
        assert_eq!(total.value(), f64::from(u32::MAX) * 5.0);
        assert!(total.values_until_carry > super::VALUES_BEFORE_CARRY - 5);
    }
}
