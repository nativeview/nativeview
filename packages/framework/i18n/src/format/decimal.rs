//! Stack-first zero-allocation decimal and scientific digit rounding helpers for
//! [`super::number`].

use std::fmt::Write as _;

use crate::format::number::{
    NumberSymbols, RoundingMode, write_grouped_digits_into, write_u64_ascii,
};
use crate::format::number_types::push_digits_mapped;

/// Fixed-capacity stack ASCII `fmt::Write` buffer (zero heap allocation on the common path).
pub(super) struct StackAsciiBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackAsciiBuf<N> {
    #[inline]
    pub(super) const fn new() -> Self {
        Self {
            buf: [0u8; N],
            len: 0,
        }
    }

    #[inline]
    pub(super) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> std::fmt::Write for StackAsciiBuf<N> {
    #[inline]
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let bytes = s.as_bytes();
        if self.len + bytes.len() > N {
            return Err(std::fmt::Error);
        }
        self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        Ok(())
    }
}

/// Stack-first ASCII digit buffer with 1 reserved leading slot for carry propagation without shifts.
pub(super) enum DigitBuf {
    Stack {
        buf: [u8; 96],
        start: usize,
        end: usize,
    },
    Heap {
        buf: Vec<u8>,
        start: usize,
    },
}

impl DigitBuf {
    #[inline]
    fn new(len: usize) -> Self {
        let total = len + 1;
        if total <= 96 {
            Self::Stack {
                buf: [b'0'; 96],
                start: 1,
                end: total,
            }
        } else {
            Self::Heap {
                buf: vec![b'0'; total],
                start: 1,
            }
        }
    }

    #[inline]
    fn digits_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Stack { buf, start, end } => &mut buf[*start..*end],
            Self::Heap { buf, start } => &mut buf[*start..],
        }
    }

    #[inline]
    pub(super) fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Stack { buf, start, end } => &buf[*start..*end],
            Self::Heap { buf, start } => &buf[*start..],
        }
    }

    #[inline]
    fn push_front_carry(&mut self, carry: u8) {
        match self {
            Self::Stack { buf, start, .. } => {
                *start = 0;
                buf[0] = b'0' + carry;
            }
            Self::Heap { buf, start } => {
                *start = 0;
                buf[0] = b'0' + carry;
            }
        }
    }
}

#[inline]
pub(super) fn ascii_str(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap_or("")
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_decimal_parts_into(
    int_bytes: &[u8],
    raw_frac: &[u8],
    min_f: usize,
    negative: bool,
    use_grouping: bool,
    syms: NumberSymbols,
    digits_map: Option<[char; 10]>,
    out: &mut String,
) {
    let mut kept = raw_frac.len();
    while kept > min_f && raw_frac[kept - 1] == b'0' {
        kept -= 1;
    }
    let frac = &raw_frac[..kept];
    let pad_zeros = min_f.saturating_sub(kept);
    let is_zero = int_bytes.iter().all(|&b| b == b'0') && frac.iter().all(|&b| b == b'0');

    if negative && !is_zero {
        out.push('-');
    }
    if use_grouping {
        write_grouped_digits_into(ascii_str(int_bytes), syms, digits_map, out);
    } else {
        push_digits_mapped(ascii_str(int_bytes), digits_map, out);
    }
    if !frac.is_empty() || pad_zeros > 0 {
        out.push_str(syms.decimal_sep);
        if !frac.is_empty() {
            push_digits_mapped(ascii_str(frac), digits_map, out);
        }
        if pad_zeros > 0 {
            let zero_ch = digits_map.map_or('0', |m| m[0]);
            for _ in 0..pad_zeros {
                out.push(zero_ch);
            }
        }
    }
}

/// Rounds a non-negative ASCII decimal (`int_str`, `frac_str`) to `prec` fractional
/// digits using `mode` with exact decimal carry propagation (e.g. `999.995` -> `1000.00`).
pub(super) fn round_decimal_digits(
    int_str: &str,
    frac_str: &str,
    negative: bool,
    prec: usize,
    mode: RoundingMode,
) -> DigitBuf {
    let mut digits = DigitBuf::new(int_str.len() + prec);
    let slice = digits.digits_mut();
    let int_bytes = int_str.as_bytes();
    slice[..int_bytes.len()].copy_from_slice(int_bytes);
    let keep_frac = frac_str.len().min(prec);
    slice[int_bytes.len()..int_bytes.len() + keep_frac]
        .copy_from_slice(&frac_str.as_bytes()[..keep_frac]);

    let rem = frac_str.as_bytes().get(prec..).unwrap_or(&[]);
    let first_rem = rem.first().copied().unwrap_or(b'0');
    let any_rem_nonzero = rem.iter().any(|&b| b != b'0');
    let tail_after_first = rem.get(1..).is_some_and(|s| s.iter().any(|&b| b != b'0'));
    let last_kept_odd = slice.last().is_some_and(|&d| (d - b'0') % 2 == 1);

    let round_up = match mode {
        RoundingMode::HalfAwayFromZero => first_rem >= b'5',
        RoundingMode::HalfEven => {
            first_rem > b'5' || (first_rem == b'5' && (tail_after_first || last_kept_odd))
        }
        RoundingMode::Floor => negative && any_rem_nonzero,
        RoundingMode::Ceiling => !negative && any_rem_nonzero,
        RoundingMode::Truncate => false,
    };

    if round_up {
        let mut carry = 1u8;
        for d in slice.iter_mut().rev() {
            let sum = (*d - b'0') + carry;
            if sum >= 10 {
                *d = b'0' + (sum - 10);
                carry = 1;
            } else {
                *d = b'0' + sum;
                carry = 0;
                break;
            }
        }
        if carry > 0 {
            digits.push_front_carry(carry);
        }
    }
    digits
}

pub(super) fn format_scientific_into(
    normalized: f64,
    syms: NumberSymbols,
    digits_map: Option<[char; 10]>,
    min_f: usize,
    eff_max: Option<usize>,
    rounding_mode: RoundingMode,
    out: &mut String,
) {
    let negative = normalized.is_sign_negative();
    let abs = normalized.abs();

    // Rust's shortest round-trip `{abs:e}` formatting handles subnormals down to `5e-324`
    // and huge floats up to `f64::MAX` in <= 24 ASCII bytes (zero heap allocation).
    let mut sci = StackAsciiBuf::<64>::new();
    let _ = write!(&mut sci, "{abs:e}");
    let sci_str = sci.as_str();
    let (mant_str, exp_str) = sci_str.split_once('e').unwrap_or((sci_str, "0"));
    let mut exp: i32 = exp_str.parse().unwrap_or(0);
    let (int_raw, frac_raw) = mant_str.split_once('.').unwrap_or((mant_str, ""));

    match eff_max {
        Some(prec) => {
            let digits = round_decimal_digits(int_raw, frac_raw, negative, prec, rounding_mode);
            let mut bytes = digits.as_bytes();
            let mut split_at = bytes.len().saturating_sub(prec);
            // Decade carry: rounding `9.999` at 2 fraction digits produces `10.00`; shift decimal
            // point left to a single leading digit (`1.00`) and increment the exponent (`E1`).
            if split_at > 1 {
                exp = exp.saturating_add((split_at - 1) as i32);
                split_at = 1;
                bytes = &bytes[..(1 + prec).min(bytes.len())];
            }
            write_decimal_parts_into(
                &bytes[..split_at],
                &bytes[split_at..],
                min_f,
                negative,
                false,
                syms,
                digits_map,
                out,
            );
        }
        None => {
            write_decimal_parts_into(
                int_raw.as_bytes(),
                frac_raw.as_bytes(),
                min_f,
                negative,
                false,
                syms,
                digits_map,
                out,
            );
        }
    }

    out.push('E');
    if exp < 0 {
        out.push('-');
    }
    let mut buf = [0u8; 20];
    let exp_digits = write_u64_ascii(exp.unsigned_abs() as u64, &mut buf);
    push_digits_mapped(exp_digits, digits_map, out);
}
