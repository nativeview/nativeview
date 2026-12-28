//! ISO/IEC 18004 QR Code capacity, Reed-Solomon GF(256), and alignment-pattern tables
//! (versions 1..=40, error-correction levels L/M/Q/H).

/// QR Code error-correction level (ISO/IEC 18004).
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum QrErrorCorrection {
    /// ~7% codeword recovery capacity.
    Low = 0,
    /// ~15% codeword recovery capacity (default).
    #[default]
    Medium = 1,
    /// ~25% codeword recovery capacity.
    Quartile = 2,
    /// ~30% codeword recovery capacity.
    High = 3,
}

impl QrErrorCorrection {
    /// Table row index (`0 = Low, 1 = Medium, 2 = Quartile, 3 = High`).
    #[inline]
    pub const fn table_index(self) -> usize {
        self as usize
    }

    /// Two-bit format indicator per ISO/IEC 18004 Table 12.
    #[inline]
    pub const fn format_bits(self) -> u32 {
        const FORMAT_BITS: [u32; 4] = [1, 0, 3, 2];
        FORMAT_BITS[self as usize]
    }
}

/// Minimum supported QR version (`1`, 21×21 modules).
pub const MIN_QR_VERSION: u8 = 1;
/// Maximum supported QR version (`40`, 177×177 modules).
pub const MAX_QR_VERSION: u8 = 40;

/// Error-correction codewords per block for `[ecc_index][version]` (versions 1..=40).
pub const ECC_CODEWORDS_PER_BLOCK: [[u8; 41]; 4] = [
    // Low
    [
        0, 7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28,
        30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
    // Medium
    [
        0, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28,
        28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
    ],
    // Quartile
    [
        0, 13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30,
        30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
    // High
    [
        0, 17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24,
        30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
];

/// Number of error-correction blocks for `[ecc_index][version]` (versions 1..=40).
pub const NUM_ERROR_CORRECTION_BLOCKS: [[u8; 41]; 4] = [
    // Low
    [
        0, 1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13,
        14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25,
    ],
    // Medium
    [
        0, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21,
        23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49,
    ],
    // Quartile
    [
        0, 1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29,
        34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68,
    ],
    // High
    [
        0, 1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32,
        35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81,
    ],
];

/// Module side length (`17 + 4 * version`) for QR `version` (`1..=40`).
#[inline]
pub const fn version_size(version: u8) -> usize {
    (version as usize) * 4 + 17
}

/// Total raw data + ECC module bits available for `version` (`1..=40`).
pub const fn raw_data_modules(version: u8) -> usize {
    let ver = version as usize;
    let mut result = (16 * ver + 128) * ver + 64;
    if ver >= 2 {
        let num_align = ver / 7 + 2;
        result -= (25 * num_align - 10) * num_align - 55;
        if ver >= 7 {
            result -= 36;
        }
    }
    result
}

/// Number of data codewords (bytes) available for `version` and `ecc`.
#[inline]
pub const fn data_codewords(version: u8, ecc: QrErrorCorrection) -> usize {
    let v = version as usize;
    let ei = ecc.table_index();
    let total_cw = raw_data_modules(version) / 8;
    let ecc_cw =
        (ECC_CODEWORDS_PER_BLOCK[ei][v] as usize) * (NUM_ERROR_CORRECTION_BLOCKS[ei][v] as usize);
    total_cw - ecc_cw
}

/// Alignment pattern center coordinates along each axis for `version` (`1..=40`).
pub fn alignment_pattern_positions(version: u8) -> Vec<usize> {
    if version <= 1 {
        return Vec::new();
    }
    let num_align = (version as usize) / 7 + 2;
    let step = if version == 32 {
        26
    } else {
        ((version as usize) * 4 + num_align * 2 + 1) / (num_align * 2 - 2) * 2
    };
    let mut result = vec![6usize];
    let mut pos = version_size(version) - 7;
    let mut tail = Vec::with_capacity(num_align - 1);
    for _ in 0..(num_align - 1) {
        tail.push(pos);
        pos = pos.saturating_sub(step);
    }
    tail.reverse();
    result.extend(tail);
    result
}

/// Character count indicator bit length for Numeric, Alphanumeric, and Byte modes.
#[inline]
pub const fn char_count_bits(version: u8, mode_bits: u8) -> u8 {
    let tier = if version <= 9 {
        0
    } else if version <= 26 {
        1
    } else {
        2
    };
    match mode_bits {
        // Numeric
        0b0001 => [10, 12, 14][tier],
        // Alphanumeric
        0b0010 => [9, 11, 13][tier],
        // Byte
        _ => [8, 16, 16][tier],
    }
}

/// GF(2^8) multiplication modulo `x^8 + x^4 + x^3 + x^2 + 1` (`0x11D`).
#[inline]
pub const fn gf_mul(x: u8, y: u8) -> u8 {
    let mut z: u8 = 0;
    let mut i: i32 = 7;
    while i >= 0 {
        let hi = z >> 7;
        z = (z << 1) ^ (hi.wrapping_mul(0x1D));
        z ^= ((y >> (i as u32)) & 1).wrapping_mul(x);
        i -= 1;
    }
    z
}

/// Computes the Reed-Solomon generator polynomial coefficients of `degree` (excluding leading `1`).
pub fn rs_compute_divisor(degree: usize) -> Vec<u8> {
    let mut result = vec![0u8; degree];
    if degree == 0 {
        return result;
    }
    result[degree - 1] = 1;
    let mut root: u8 = 1;
    for _ in 0..degree {
        for j in 0..degree {
            result[j] = gf_mul(result[j], root);
            if j + 1 < degree {
                result[j] ^= result[j + 1];
            }
        }
        root = gf_mul(root, 0x02);
    }
    result
}

/// Computes the Reed-Solomon remainder of `data` divided by `divisor`.
pub fn rs_compute_remainder(data: &[u8], divisor: &[u8]) -> Vec<u8> {
    let degree = divisor.len();
    let mut result = vec![0u8; degree];
    for &b in data {
        let factor = b ^ result[0];
        result.rotate_left(1);
        result[degree - 1] = 0;
        for (dst, &coef) in result.iter_mut().zip(divisor.iter()) {
            *dst ^= gf_mul(coef, factor);
        }
    }
    result
}

/// Looks up the 0..44 index of an ISO/IEC 18004 QR Alphanumeric character.
#[inline]
pub const fn alphanumeric_index(b: u8) -> Option<u32> {
    match b {
        b'0'..=b'9' => Some((b - b'0') as u32),
        b'A'..=b'Z' => Some((b - b'A') as u32 + 10),
        b' ' => Some(36),
        b'$' => Some(37),
        b'%' => Some(38),
        b'*' => Some(39),
        b'+' => Some(40),
        b'-' => Some(41),
        b'.' => Some(42),
        b'/' => Some(43),
        b':' => Some(44),
        _ => None,
    }
}
