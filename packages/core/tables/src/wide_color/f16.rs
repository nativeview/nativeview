//! Exact IEEE 754 binary16 (`f16` / `RGBA16F`) conversions (`f32_to_f16`, `f16_to_f32`) with
//! round-to-nearest-even across normals, subnormals, overflow-to-`Inf`, `-0.0`, and NaN payloads.

/// Converts an IEEE 754 `f32` into IEEE 754 binary16 (`f16`) bits using round-to-nearest-even.
#[inline]
pub const fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let frac = bits & 0x007F_FFFF;

    if exp == 0xFF {
        // Inf or NaN.
        if frac == 0 {
            return sign | 0x7C00;
        }
        let payload = (frac >> 13) as u16;
        return sign | 0x7E00 | if payload == 0 { 1 } else { payload };
    }

    let unbiased = exp - 127;
    if unbiased > 15 {
        return sign | 0x7C00; // Overflow -> ±Inf.
    }
    // Smallest binary16 subnormal is 2^-24 (0x0001); round-to-nearest-even midpoint is 2^-25
    // (`unbiased == -25, frac == 0`), so any value strictly above 2^-25 rounds up to 0x0001.
    if unbiased < -25 {
        return sign; // Underflow -> ±0.
    }
    if unbiased < -14 {
        // Subnormal binary16 (`shift` in `1..=11`, so `shift + 13` in `14..=24 < 32`).
        let shift = (-14 - unbiased) as u32;
        let full = 0x0080_0000 | frac;
        let mant = full >> (shift + 13);
        let rem_mask = (1u32 << (shift + 13)) - 1;
        let rem = full & rem_mask;
        let half = 1u32 << (shift + 12);
        let rounded = if rem > half || (rem == half && (mant & 1) != 0) {
            mant + 1
        } else {
            mant
        };
        return sign | (rounded as u16);
    }

    let h_exp = ((unbiased + 15) as u16) << 10;
    let mant = (frac >> 13) as u16;
    let rem = frac & 0x1FFF;
    let rounded = if rem > 0x1000 || (rem == 0x1000 && (mant & 1) != 0) {
        (h_exp | mant) + 1
    } else {
        h_exp | mant
    };
    sign | rounded
}

/// Converts IEEE 754 binary16 (`f16`) bits back into an exact `f32`.
#[inline]
pub const fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits & 0x8000) as u32) << 16;
    let exp = ((bits >> 10) & 0x1F) as u32;
    let frac = (bits & 0x03FF) as u32;

    if exp == 0 {
        if frac == 0 {
            return f32::from_bits(sign);
        }
        // Normalize subnormal.
        let mut f = frac;
        let mut e: i32 = -14;
        while (f & 0x0400) == 0 {
            f <<= 1;
            e -= 1;
        }
        f &= 0x03FF;
        let f32_exp = ((e + 127) as u32) << 23;
        return f32::from_bits(sign | f32_exp | (f << 13));
    }
    if exp == 0x1F {
        if frac == 0 {
            return f32::from_bits(sign | 0x7F80_0000);
        }
        return f32::from_bits(sign | 0x7FC0_0000 | (frac << 13));
    }
    let f32_exp = (exp + (127 - 15)) << 23;
    f32::from_bits(sign | f32_exp | (frac << 13))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f32_to_f16_exact_ieee754_rounding_boundaries() {
        // Exact -0.0 preserves sign bit.
        assert_eq!(f32_to_f16(0.0), 0x0000);
        assert_eq!(f32_to_f16(-0.0), 0x8000);
        assert!(f16_to_f32(0x8000).is_sign_negative() && f16_to_f32(0x8000) == 0.0);

        // Subnormal midpoint 2^-25 ties-to-even -> 0x0000; strictly above 2^-25 -> 0x0001!
        let two_neg_25 = 2.0_f32.powi(-25);
        assert_eq!(f32_to_f16(two_neg_25), 0x0000, "exact 2^-25 ties to even (0)");
        assert_eq!(f32_to_f16(-two_neg_25), 0x8000, "exact -2^-25 ties to even (-0)");
        let just_above = f32::from_bits(two_neg_25.to_bits() + 1);
        assert_eq!(f32_to_f16(just_above), 0x0001, "nextafter(2^-25) must round up to 0x0001");
        assert_eq!(f32_to_f16(1.5 * two_neg_25), 0x0001, "1.5 * 2^-25 must round up to 0x0001");
        assert_eq!(f32_to_f16(-1.5 * two_neg_25), 0x8001, "-1.5 * 2^-25 must round to 0x8001");

        // Subnormal-to-normal carry: midpoint between 0x03FF and 0x0400 ties to even (0x0400).
        let sub_max = f16_to_f32(0x03FF);
        let norm_min = f16_to_f32(0x0400);
        let mid_carry = 0.5 * (sub_max + norm_min);
        assert_eq!(f32_to_f16(mid_carry), 0x0400, "0x03FF..0x0400 midpoint carries to 0x0400");

        // Overflow boundary: 65504.0 is max finite f16 (0x7BFF); 65520.0 overflows to +Inf (0x7C00).
        assert_eq!(f32_to_f16(65504.0), 0x7BFF);
        assert_eq!(f32_to_f16(65519.0), 0x7BFF);
        assert_eq!(f32_to_f16(65520.0), 0x7C00);
        assert_eq!(f32_to_f16(-65520.0), 0xFC00);
        assert!(f16_to_f32(f32_to_f16(f32::INFINITY)).is_infinite());
        assert!(f16_to_f32(f32_to_f16(f32::NAN)).is_nan());

        // Representative roundtrips.
        for v in [0.0_f32, -0.0, 1.0, -1.0, 0.5, 2.5, 16.0, 65504.0, 6.1035156e-5, 5.9604645e-8] {
            let h = f32_to_f16(v);
            let back = f16_to_f32(h);
            assert!((back - v).abs() <= v.abs() * 1e-3 + 1e-7, "v={v} h=0x{h:04x} back={back}");
        }
    }
}
