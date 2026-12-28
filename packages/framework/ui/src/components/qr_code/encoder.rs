//! Pure-Rust ISO/IEC 18004 QR Code matrix encoder (versions 1..=40, Numeric/Alphanumeric/UTF-8
//! Byte modes, EC levels L/M/Q/H, optimal mask selection, quiet zone, and crisp SVG path output).

use core::fmt;

#[cfg(feature = "svg")]
use nativeview_abi::ColorRgba;
#[cfg(feature = "svg")]
use nativeview_svg::{Paint, SvgPicture, VectorPathCmd, VectorShape};

use crate::components::qr_code::matrix::{
    GridBuilder, apply_mask, compute_penalty_score, draw_format_bits,
};
use crate::components::qr_code::tables::{
    ECC_CODEWORDS_PER_BLOCK, MAX_QR_VERSION, MIN_QR_VERSION, NUM_ERROR_CORRECTION_BLOCKS,
    QrErrorCorrection, alphanumeric_index, char_count_bits, data_codewords, raw_data_modules,
    rs_compute_divisor, rs_compute_remainder, version_size,
};

/// Default ISO/IEC 18004 quiet zone width in modules around the symbol.
pub const DEFAULT_QR_QUIET_ZONE: usize = 4;
/// Maximum quiet zone width in modules accepted by rendering/path helpers.
pub const MAX_QR_QUIET_ZONE: usize = 32;
/// ISO/IEC 18004 ECI mode indicator (`0111`) and UTF-8 assignment number (`26`).
const ECI_MODE_BITS: u32 = 0b0111;
const ECI_UTF8_ASSIGNMENT: u32 = 26;
const ECI_UTF8_HEADER_BITS: usize = 12;

/// Encoding mode selected for a QR payload.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QrMode {
    /// Decimal digits `0..=9` (10 bits per 3 digits).
    Numeric = 0b0001,
    /// ISO/IEC 18004 45-character alphanumeric alphabet (11 bits per 2 characters).
    Alphanumeric = 0b0010,
    /// Arbitrary UTF-8 / raw 8-bit bytes.
    Byte = 0b0100,
}

impl QrMode {
    #[inline]
    const fn mode_bits(self) -> u8 {
        self as u8
    }
}

/// Errors produced by [`QrMatrix`] encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrEncodeError {
    /// Payload exceeds the maximum capacity of QR version 40 at the requested EC level.
    PayloadTooLong {
        /// Maximum payload bits supported at the selected EC level.
        max_bits: usize,
        /// Required payload bits (including mode and length header).
        required_bits: usize,
    },
    /// Input character is outside the QR Alphanumeric character set.
    InvalidAlphanumericChar(char),
}

impl fmt::Display for QrEncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PayloadTooLong {
                max_bits,
                required_bits,
            } => write!(
                f,
                "QR payload requires {required_bits} bits, exceeding max capacity {max_bits} bits"
            ),
            Self::InvalidAlphanumericChar(ch) => {
                write!(f, "character {ch:?} is not valid in QR alphanumeric mode")
            }
        }
    }
}

impl std::error::Error for QrEncodeError {}

/// Immutable encoded QR Code symbol matrix (`size × size` modules, row-major).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    version: u8,
    ecc: QrErrorCorrection,
    mode: QrMode,
    utf8_eci: bool,
    mask: u8,
    size: usize,
    dark: Vec<bool>,
}

impl QrMatrix {
    /// Encodes UTF-8 `text`, automatically choosing Numeric, Alphanumeric, or Byte mode for the
    /// smallest valid QR version at `ecc`. Non-ASCII UTF-8 strings automatically prepend the
    /// ISO/IEC 18004 ECI UTF-8 designator (assignment 26) so every scanner decodes Unicode
    /// reliably instead of defaulting to ISO-8859-1.
    pub fn encode_text(text: &str, ecc: QrErrorCorrection) -> Result<Self, QrEncodeError> {
        if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
            Self::encode_with_mode(text.as_bytes(), QrMode::Numeric, false, ecc)
        } else if !text.is_empty() && text.bytes().all(|b| alphanumeric_index(b).is_some()) {
            Self::encode_with_mode(text.as_bytes(), QrMode::Alphanumeric, false, ecc)
        } else {
            let needs_utf8_eci = !text.is_ascii();
            Self::encode_with_mode(text.as_bytes(), QrMode::Byte, needs_utf8_eci, ecc)
        }
    }

    /// Encodes arbitrary raw bytes in 8-bit Byte mode at `ecc` (no ECI header).
    pub fn encode_bytes(bytes: &[u8], ecc: QrErrorCorrection) -> Result<Self, QrEncodeError> {
        Self::encode_with_mode(bytes, QrMode::Byte, false, ecc)
    }

    /// Encodes `text` strictly in ISO/IEC 18004 Alphanumeric mode at `ecc`.
    pub fn encode_alphanumeric(text: &str, ecc: QrErrorCorrection) -> Result<Self, QrEncodeError> {
        for ch in text.chars() {
            if !ch.is_ascii() || alphanumeric_index(ch as u8).is_none() {
                return Err(QrEncodeError::InvalidAlphanumericChar(ch));
            }
        }
        Self::encode_with_mode(text.as_bytes(), QrMode::Alphanumeric, false, ecc)
    }

    /// Returns `true` when this symbol carries an ISO/IEC 18004 UTF-8 ECI (assignment 26) header.
    #[inline]
    #[must_use]
    pub const fn uses_utf8_eci(&self) -> bool {
        self.utf8_eci
    }

    /// Selected QR version (`1..=40`).
    #[inline]
    #[must_use]
    pub const fn version(&self) -> u8 {
        self.version
    }

    /// Error-correction level used for this symbol.
    #[inline]
    #[must_use]
    pub const fn ecc(&self) -> QrErrorCorrection {
        self.ecc
    }

    /// Encoding mode selected for the payload.
    #[inline]
    #[must_use]
    pub const fn mode(&self) -> QrMode {
        self.mode
    }

    /// Winning mask pattern index (`0..=7`).
    #[inline]
    #[must_use]
    pub const fn mask(&self) -> u8 {
        self.mask
    }

    /// Modules per side (excluding quiet zone), equal to `17 + 4 * version`.
    #[inline]
    #[must_use]
    pub const fn size(&self) -> usize {
        self.size
    }

    /// Total view-box width/height in module units including `quiet_zone` (clamped to
    /// [`MAX_QR_QUIET_ZONE`]) on all four sides.
    #[inline]
    #[must_use]
    pub const fn view_size(&self, quiet_zone: usize) -> usize {
        let qz = clamp_quiet_zone(quiet_zone);
        self.size.saturating_add(qz.saturating_mul(2))
    }

    /// Returns `true` when module `(x, y)` is dark; out-of-range coordinates return `false`.
    #[inline]
    #[must_use]
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.dark[y * self.size + x]
    }

    /// Snaps a desired logical pixel side length to an exact positive integer multiple of
    /// [`Self::view_size`] so every QR module aligns to exact pixels at `dpr = 1.0`.
    #[must_use]
    pub fn snapped_px(&self, target_px: f32, quiet_zone: usize) -> f32 {
        self.snapped_px_for_dpr(target_px, quiet_zone, 1.0)
    }

    /// Snaps a desired logical pixel side length so each module occupies an exact integer number
    /// of physical pixels at `dpr` (`devicePixelRatio`).
    #[must_use]
    pub fn snapped_px_for_dpr(&self, target_px: f32, quiet_zone: usize, dpr: f32) -> f32 {
        let view = self.view_size(quiet_zone).max(1) as f32;
        let safe_dpr = if dpr.is_finite() && dpr > 0.0 {
            dpr.clamp(0.5, 8.0)
        } else {
            1.0
        };
        if !target_px.is_finite() || target_px <= 0.0 {
            return view / safe_dpr;
        }
        let phys_per_mod = ((target_px * safe_dpr) / view).floor().max(1.0);
        (phys_per_mod * view) / safe_dpr
    }

    /// Emits a single deterministic SVG path `d` covering every dark module with horizontal-run
    /// coalescing (`M x y h w v 1 h -w z`) inside a `0 0 view_size view_size` integer space.
    #[must_use]
    pub fn svg_path(&self, quiet_zone: usize) -> String {
        use core::fmt::Write;
        let qz = clamp_quiet_zone(quiet_zone);
        let mut d = String::with_capacity(self.size * self.size * 2);
        for y in 0..self.size {
            let mut x = 0;
            while x < self.size {
                if !self.is_dark(x, y) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < self.size && self.is_dark(x, y) {
                    x += 1;
                }
                let run = x - start;
                let _ = write!(d, "M{} {}h{}v1h-{}z", start + qz, y + qz, run, run);
            }
        }
        d
    }

    /// Builds a crisp vector [`SvgPicture`] (`nv.res.svg_picture`) using `currentColor` for dark
    /// modules and integer module alignment.
    #[cfg(feature = "svg")]
    #[must_use]
    pub fn to_svg_picture(&self, quiet_zone: usize) -> SvgPicture {
        let side = self.view_size(quiet_zone) as f32;
        let cmds = self.to_vector_path_cmds(quiet_zone);
        SvgPicture::new(
            (0.0, 0.0, side, side),
            vec![VectorShape::filled(cmds, Paint::CURRENT_COLOR)],
        )
    }

    /// Builds a self-contained [`SvgPicture`] with an explicit light plate background and dark
    /// module fill color so the symbol remains scannable in every theme.
    #[cfg(feature = "svg")]
    #[must_use]
    pub fn to_svg_picture_with_colors(
        &self,
        quiet_zone: usize,
        dark_color: ColorRgba,
        light_color: ColorRgba,
    ) -> SvgPicture {
        let side = self.view_size(quiet_zone) as f32;
        let plate_cmds = vec![
            VectorPathCmd::MoveTo(0.0, 0.0),
            VectorPathCmd::LineTo(side, 0.0),
            VectorPathCmd::LineTo(side, side),
            VectorPathCmd::LineTo(0.0, side),
            VectorPathCmd::Close,
        ];
        let dark_cmds = self.to_vector_path_cmds(quiet_zone);
        SvgPicture::new(
            (0.0, 0.0, side, side),
            vec![
                VectorShape::filled(plate_cmds, Paint::Color(light_color)),
                VectorShape::filled(dark_cmds, Paint::Color(dark_color)),
            ],
        )
    }

    #[cfg(feature = "svg")]
    fn to_vector_path_cmds(&self, quiet_zone: usize) -> Vec<VectorPathCmd> {
        let qz = clamp_quiet_zone(quiet_zone);
        let mut cmds = Vec::with_capacity(self.size * self.size);
        for y in 0..self.size {
            let mut x = 0;
            while x < self.size {
                if !self.is_dark(x, y) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < self.size && self.is_dark(x, y) {
                    x += 1;
                }
                let x0 = (start + qz) as f32;
                let y0 = (y + qz) as f32;
                let x1 = (x + qz) as f32;
                let y1 = y0 + 1.0;
                cmds.push(VectorPathCmd::MoveTo(x0, y0));
                cmds.push(VectorPathCmd::LineTo(x1, y0));
                cmds.push(VectorPathCmd::LineTo(x1, y1));
                cmds.push(VectorPathCmd::LineTo(x0, y1));
                cmds.push(VectorPathCmd::Close);
            }
        }
        cmds
    }

    fn encode_with_mode(
        data: &[u8],
        mode: QrMode,
        utf8_eci: bool,
        ecc: QrErrorCorrection,
    ) -> Result<Self, QrEncodeError> {
        let max_bits = data_codewords(MAX_QR_VERSION, ecc) * 8;
        let eci_bits = if utf8_eci { ECI_UTF8_HEADER_BITS } else { 0 };
        let Some(payload_bits) = payload_bit_len(data.len(), mode) else {
            return Err(QrEncodeError::PayloadTooLong {
                max_bits,
                required_bits: usize::MAX,
            });
        };
        let mut chosen_version = None;
        for ver in MIN_QR_VERSION..=MAX_QR_VERSION {
            let header_bits = eci_bits + 4 + usize::from(char_count_bits(ver, mode.mode_bits()));
            let capacity_bits = data_codewords(ver, ecc) * 8;
            if header_bits
                .checked_add(payload_bits)
                .is_some_and(|req| req <= capacity_bits)
            {
                chosen_version = Some(ver);
                break;
            }
        }
        let version = match chosen_version {
            Some(v) => v,
            None => {
                let header_bits =
                    eci_bits + 4 + usize::from(char_count_bits(MAX_QR_VERSION, mode.mode_bits()));
                return Err(QrEncodeError::PayloadTooLong {
                    max_bits,
                    required_bits: header_bits.saturating_add(payload_bits),
                });
            }
        };

        let mut bits = BitBuffer::with_capacity(data_codewords(version, ecc) * 8);
        if utf8_eci {
            bits.push_bits(ECI_MODE_BITS, 4);
            bits.push_bits(ECI_UTF8_ASSIGNMENT, 8);
        }
        bits.push_bits(u32::from(mode.mode_bits()), 4);
        bits.push_bits(
            data.len() as u32,
            char_count_bits(version, mode.mode_bits()),
        );
        encode_payload_bits(data, mode, &mut bits);

        let capacity_bits = data_codewords(version, ecc) * 8;
        let terminator = (capacity_bits - bits.bit_len()).min(4);
        bits.push_bits(0, terminator as u8);
        let pad_to_byte = (8 - (bits.bit_len() % 8)) % 8;
        bits.push_bits(0, pad_to_byte as u8);

        let mut pad_byte = 0xECu32;
        while bits.bit_len() < capacity_bits {
            bits.push_bits(pad_byte, 8);
            pad_byte ^= 0xEC ^ 0x11;
        }

        let all_codewords = interleave_with_ecc(&bits.bytes, version, ecc);
        let size = version_size(version);
        let mut grid = GridBuilder::new(version, size);
        grid.draw_function_patterns(ecc);
        grid.draw_codewords(&all_codewords);

        let mut best_mask = 0u8;
        let mut best_penalty = u32::MAX;
        let mut best_modules = Vec::new();
        for mask in 0u8..8 {
            let mut candidate = grid.modules.clone();
            apply_mask(&mut candidate, &grid.is_function, size, mask);
            draw_format_bits(&mut candidate, size, ecc, mask);
            let penalty = compute_penalty_score(&candidate, size);
            if penalty < best_penalty {
                best_penalty = penalty;
                best_mask = mask;
                best_modules = candidate;
            }
        }

        Ok(Self {
            version,
            ecc,
            mode,
            utf8_eci,
            mask: best_mask,
            size,
            dark: best_modules,
        })
    }
}

#[inline]
const fn clamp_quiet_zone(quiet_zone: usize) -> usize {
    if quiet_zone > MAX_QR_QUIET_ZONE {
        MAX_QR_QUIET_ZONE
    } else {
        quiet_zone
    }
}

#[inline]
const fn payload_bit_len(len: usize, mode: QrMode) -> Option<usize> {
    match mode {
        QrMode::Numeric => {
            let Some(triples) = (len / 3).checked_mul(10) else {
                return None;
            };
            let rem = match len % 3 {
                0 => 0,
                1 => 4,
                _ => 7,
            };
            triples.checked_add(rem)
        }
        QrMode::Alphanumeric => {
            let Some(pairs) = (len / 2).checked_mul(11) else {
                return None;
            };
            pairs.checked_add((len % 2) * 6)
        }
        QrMode::Byte => len.checked_mul(8),
    }
}

struct BitBuffer {
    bytes: Vec<u8>,
    bit_len: usize,
}

impl BitBuffer {
    fn with_capacity(bits: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(bits.div_ceil(8)),
            bit_len: 0,
        }
    }

    #[inline]
    fn bit_len(&self) -> usize {
        self.bit_len
    }

    fn push_bits(&mut self, val: u32, count: u8) {
        for shift in (0..count).rev() {
            let bit = ((val >> shift) & 1) as u8;
            if self.bit_len % 8 == 0 {
                self.bytes.push(0);
            }
            if let Some(last) = self.bytes.last_mut() {
                *last |= bit << (7 - (self.bit_len % 8));
            }
            self.bit_len += 1;
        }
    }
}

fn encode_payload_bits(data: &[u8], mode: QrMode, out: &mut BitBuffer) {
    match mode {
        QrMode::Numeric => {
            let mut i = 0;
            while i + 3 <= data.len() {
                let v = u32::from(data[i] - b'0') * 100
                    + u32::from(data[i + 1] - b'0') * 10
                    + u32::from(data[i + 2] - b'0');
                out.push_bits(v, 10);
                i += 3;
            }
            if data.len() - i == 2 {
                let v = u32::from(data[i] - b'0') * 10 + u32::from(data[i + 1] - b'0');
                out.push_bits(v, 7);
            } else if data.len() - i == 1 {
                out.push_bits(u32::from(data[i] - b'0'), 4);
            }
        }
        QrMode::Alphanumeric => {
            let mut i = 0;
            while i + 2 <= data.len() {
                let a = alphanumeric_index(data[i]).unwrap_or(0);
                let b = alphanumeric_index(data[i + 1]).unwrap_or(0);
                out.push_bits(a * 45 + b, 11);
                i += 2;
            }
            if i < data.len() {
                out.push_bits(alphanumeric_index(data[i]).unwrap_or(0), 6);
            }
        }
        QrMode::Byte => {
            for &b in data {
                out.push_bits(u32::from(b), 8);
            }
        }
    }
}

fn interleave_with_ecc(data: &[u8], version: u8, ecc: QrErrorCorrection) -> Vec<u8> {
    let ei = ecc.table_index();
    let v = version as usize;
    let num_blocks = usize::from(NUM_ERROR_CORRECTION_BLOCKS[ei][v]);
    let block_ecc_len = usize::from(ECC_CODEWORDS_PER_BLOCK[ei][v]);
    let raw_codewords = raw_data_modules(version) / 8;
    let num_short_blocks = num_blocks - (raw_codewords % num_blocks);
    let short_block_len = raw_codewords / num_blocks;

    let divisor = rs_compute_divisor(block_ecc_len);
    let mut blocks: Vec<(Vec<u8>, Vec<u8>)> = Vec::with_capacity(num_blocks);
    let mut offset = 0usize;
    for i in 0..num_blocks {
        let data_len = short_block_len - block_ecc_len + usize::from(i >= num_short_blocks);
        let slice = &data[offset..offset + data_len];
        let rem = rs_compute_remainder(slice, &divisor);
        blocks.push((slice.to_vec(), rem));
        offset += data_len;
    }

    let mut out = Vec::with_capacity(raw_codewords);
    let max_data_len = short_block_len - block_ecc_len + 1;
    for col in 0..max_data_len {
        for (dat, _) in &blocks {
            if let Some(&b) = dat.get(col) {
                out.push(b);
            }
        }
    }
    for col in 0..block_ecc_len {
        for (_, rem) in &blocks {
            if let Some(&b) = rem.get(col) {
                out.push(b);
            }
        }
    }
    out
}
