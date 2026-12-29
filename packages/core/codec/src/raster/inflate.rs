//! Hardened pure-Rust RFC 1950/1951 zlib/deflate inflater & fixed-Huffman LZ77 deflater (zero deps).
//!
//! Enforces `CINFO <= 7`, Kraft over-subscription rejection, exact dynamic repeat bounds,
//! 4-byte Adler-32 checksum verification, and strict `max_out` / RFC 1951 maximum ratio (`1032×`)
//! ceilings so legitimate solid/transparent PNGs (`128×128`, `256×256`, `512×512`, etc.) decode
//! cleanly while decompression bombs are rejected before allocation.

/// RFC 1951 theoretical maximum deflate compression ratio is ~1032:1; solid/transparent RGBA PNGs
/// legitimately compress at 200–900×, while callers enforce exact `max_out` (`expected_raw`) from
/// validated image dimensions.
const MAX_INFLATE_RATIO: usize = 1032;
const MIN_INFLATE_FLOOR: usize = 64 * 1024;

/// Computes the RFC 1950 Adler-32 checksum of `data`.
#[must_use]
pub fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, acc: 0, bits: 0 }
    }

    fn ensure(&mut self, n: u32) -> Result<(), String> {
        while self.bits < n {
            let b = *self
                .data
                .get(self.pos)
                .ok_or_else(|| "truncated deflate stream".to_owned())?;
            self.pos += 1;
            self.acc |= u64::from(b) << self.bits;
            self.bits += 8;
        }
        Ok(())
    }

    fn read_bits(&mut self, n: u32) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        self.ensure(n)?;
        let v = (self.acc & ((1u64 << n) - 1)) as u32;
        self.acc >>= n;
        self.bits -= n;
        Ok(v)
    }

    fn align_byte(&mut self) {
        let drop = self.bits & 7;
        self.acc >>= drop;
        self.bits -= drop;
    }

    fn read_u8_aligned(&mut self) -> Result<u8, String> {
        self.align_byte();
        Ok(self.read_bits(8)? as u8)
    }

    fn read_u16_le(&mut self) -> Result<u16, String> {
        self.align_byte();
        let lo = self.read_bits(8)? as u8;
        let hi = self.read_bits(8)? as u8;
        Ok(u16::from_le_bytes([lo, hi]))
    }

    fn read_u32_be_aligned(&mut self) -> Result<u32, String> {
        let b0 = self.read_u8_aligned()?;
        let b1 = self.read_u8_aligned()?;
        let b2 = self.read_u8_aligned()?;
        let b3 = self.read_u8_aligned()?;
        Ok(u32::from_be_bytes([b0, b1, b2, b3]))
    }
}

struct HuffTree {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTree {
    fn build(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l > 15 {
                return Err("invalid deflate code length > 15".to_owned());
            }
            if l > 0 {
                counts[usize::from(l)] = counts[usize::from(l)]
                    .checked_add(1)
                    .ok_or_else(|| "huffman symbol overflow".to_owned())?;
            }
        }
        let mut left = 1i32;
        for &c in &counts[1..16] {
            left = (left << 1) - i32::from(c);
            if left < 0 {
                return Err("over-subscribed deflate huffman tree".to_owned());
            }
        }
        let mut offsets = [0usize; 16];
        let mut total = 0usize;
        for bits in 1..16 {
            offsets[bits] = total;
            total += usize::from(counts[bits]);
        }
        let mut symbols = vec![0u16; total];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                let idx = offsets[usize::from(l)];
                offsets[usize::from(l)] += 1;
                if let Some(slot) = symbols.get_mut(idx) {
                    *slot = sym as u16;
                }
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, br: &mut BitReader<'_>) -> Result<u16, String> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0usize;
        for len in 1..=15 {
            code |= br.read_bits(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                let sym_idx = index + (code - first) as usize;
                return self
                    .symbols
                    .get(sym_idx)
                    .copied()
                    .ok_or_else(|| "huffman symbol index out of range".to_owned());
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("invalid deflate huffman code".to_owned())
    }
}

fn fixed_trees() -> Result<(HuffTree, HuffTree), String> {
    let mut lit = [0u8; 288];
    lit[..144].fill(8);
    lit[144..256].fill(9);
    lit[256..280].fill(7);
    lit[280..288].fill(8);
    let dist = [5u8; 32];
    Ok((HuffTree::build(&lit)?, HuffTree::build(&dist)?))
}

fn dynamic_trees(br: &mut BitReader<'_>) -> Result<(HuffTree, HuffTree), String> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = br.read_bits(5)? as usize + 257;
    let hdist = br.read_bits(5)? as usize + 1;
    let hclen = br.read_bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err("invalid dynamic huffman header".to_owned());
    }
    let mut cl_lens = [0u8; 19];
    for &idx in &ORDER[..hclen] {
        cl_lens[idx] = br.read_bits(3)? as u8;
    }
    let cl_tree = HuffTree::build(&cl_lens)?;
    let total = hlit + hdist;
    let mut all = Vec::with_capacity(total);
    while all.len() < total {
        let sym = cl_tree.decode(br)?;
        match sym {
            0..=15 => all.push(sym as u8),
            16 => {
                let prev = *all
                    .last()
                    .ok_or_else(|| "repeat code with no previous length".to_owned())?;
                let rep = br.read_bits(2)? as usize + 3;
                if all.len() + rep > total {
                    return Err("dynamic huffman repeat exceeds table length".to_owned());
                }
                all.resize(all.len() + rep, prev);
            }
            17 => {
                let rep = br.read_bits(3)? as usize + 3;
                if all.len() + rep > total {
                    return Err("dynamic huffman zero-repeat exceeds table length".to_owned());
                }
                all.resize(all.len() + rep, 0);
            }
            18 => {
                let rep = br.read_bits(7)? as usize + 11;
                if all.len() + rep > total {
                    return Err("dynamic huffman long zero-repeat exceeds table length".to_owned());
                }
                all.resize(all.len() + rep, 0);
            }
            _ => return Err("invalid code length symbol".to_owned()),
        }
    }
    Ok((
        HuffTree::build(&all[..hlit])?,
        HuffTree::build(&all[hlit..total])?,
    ))
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258,
];
const LEN_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
    13, 13,
];

/// Inflates a zlib stream (`RFC 1950` + `RFC 1951`), validating `CINFO <= 7`, Kraft bounds,
/// `max_out` (clamped against the RFC 1951 max ratio `1032×` with a 64 KiB floor), and the
/// 4-byte Adler-32 trailer.
pub fn inflate_zlib_bounded(data: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    if data.len() < 6 {
        return Err("truncated zlib stream".to_owned());
    }
    let cmf = data[0];
    let flg = data[1];
    let cinfo = cmf >> 4;
    if (cmf & 0x0F) != 8
        || cinfo > 7
        || !(u16::from(cmf) * 256 + u16::from(flg)).is_multiple_of(31)
        || (flg & 0x20) != 0
    {
        return Err("invalid zlib header".to_owned());
    }

    let ratio_cap = data
        .len()
        .saturating_mul(MAX_INFLATE_RATIO)
        .max(MIN_INFLATE_FLOOR);
    let effective_max = max_out.min(ratio_cap);
    let mut br = BitReader::new(&data[2..]);
    let mut out = Vec::with_capacity(effective_max.min(256 * 1024));

    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                let len = br.read_u16_le()? as usize;
                let nlen = br.read_u16_le()? as usize;
                if (len ^ 0xFFFF) != nlen {
                    return Err("corrupt stored deflate block".to_owned());
                }
                if out.len().saturating_add(len) > effective_max {
                    return Err("inflated data exceeds maximum bound".to_owned());
                }
                for _ in 0..len {
                    out.push(br.read_bits(8)? as u8);
                }
            }
            1 | 2 => {
                let (lit_tree, dist_tree) = if btype == 1 {
                    fixed_trees()?
                } else {
                    dynamic_trees(&mut br)?
                };
                loop {
                    let sym = lit_tree.decode(&mut br)?;
                    if sym < 256 {
                        if out.len() >= effective_max {
                            return Err("inflated data exceeds maximum bound".to_owned());
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let l_idx = usize::from(sym - 257);
                        let Some(&base_l) = LEN_BASE.get(l_idx) else {
                            return Err("invalid deflate length symbol".to_owned());
                        };
                        let length = usize::from(base_l) + br.read_bits(LEN_EXTRA[l_idx])? as usize;
                        let d_sym = usize::from(dist_tree.decode(&mut br)?);
                        let Some(&base_d) = DIST_BASE.get(d_sym) else {
                            return Err("invalid deflate distance symbol".to_owned());
                        };
                        let dist = usize::from(base_d) + br.read_bits(DIST_EXTRA[d_sym])? as usize;
                        if dist == 0 || dist > out.len() {
                            return Err("deflate back-reference out of bounds".to_owned());
                        }
                        if out.len().saturating_add(length) > effective_max {
                            return Err("inflated data exceeds maximum bound".to_owned());
                        }
                        for _ in 0..length {
                            let b = out[out.len() - dist];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err("invalid deflate block type".to_owned()),
        }
        if bfinal != 0 {
            break;
        }
    }

    let expected_adler = br.read_u32_be_aligned()?;
    if adler32(&out) != expected_adler {
        return Err("zlib Adler-32 checksum mismatch".to_owned());
    }
    Ok(out)
}

struct LsbBitWriter {
    out: Vec<u8>,
    acc: u64,
    bits: u32,
}

impl LsbBitWriter {
    fn new(cap: usize) -> Self {
        Self { out: Vec::with_capacity(cap), acc: 0, bits: 0 }
    }

    #[inline]
    fn write_lsb(&mut self, value: u32, count: u32) {
        self.acc |= u64::from(value) << self.bits;
        self.bits += count;
        while self.bits >= 8 {
            self.out.push((self.acc & 0xFF) as u8);
            self.acc >>= 8;
            self.bits -= 8;
        }
    }

    #[inline]
    fn write_huff_msb(&mut self, code: u16, len: u32) {
        let rev = (code.reverse_bits() >> (16 - len)) as u32;
        self.write_lsb(rev, len);
    }

    #[inline]
    fn write_fixed_lit(&mut self, sym: u16) {
        match sym {
            0..=143 => self.write_huff_msb(0x0030 + sym, 8),
            144..=255 => self.write_huff_msb(0x0190 + (sym - 144), 9),
            256..=279 => self.write_huff_msb(sym - 256, 7),
            280..=287 => self.write_huff_msb(0x00C0 + (sym - 280), 8),
            _ => {}
        }
    }

    fn finish_deflate(&mut self) {
        if self.bits > 0 {
            self.out.push((self.acc & 0xFF) as u8);
            self.acc = 0;
            self.bits = 0;
        }
    }
}

/// Compresses `raw` into a valid RFC 1950 zlib stream using a single fixed-Huffman LZ77 deflate
/// block (zero external dependencies; avoids raw stored-block PNG bloat).
#[must_use]
pub fn deflate_zlib_fixed_lz77(raw: &[u8]) -> Vec<u8> {
    let mut bw = LsbBitWriter::new((raw.len() / 2).max(64));
    bw.out.push(0x78);
    bw.out.push(0x01);
    bw.write_lsb(1, 1);
    bw.write_lsb(1, 2);

    const HASH_BITS: usize = 12;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    let lz77_hash = |i: usize| -> usize {
        let key = (u32::from(raw[i]) << 16) | (u32::from(raw[i + 1]) << 8) | u32::from(raw[i + 2]);
        (key.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
    };
    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut pos = 0usize;

    while pos < raw.len() {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;

        if pos + 3 <= raw.len() {
            let h = lz77_hash(pos);
            let prev = head[h];
            head[h] = pos as u32;

            if prev != u32::MAX {
                let p = prev as usize;
                let dist = pos - p;
                if dist > 0 && dist <= 32_768 {
                    let max_l = (raw.len() - pos).min(258);
                    let mut m = 0usize;
                    while m < max_l && raw[p + m] == raw[pos + m] {
                        m += 1;
                    }
                    if m >= 3 {
                        best_len = m;
                        best_dist = dist;
                    }
                }
            }
        }

        if best_len >= 3 {
            let l_idx = LEN_BASE
                .partition_point(|&base| usize::from(base) <= best_len)
                .saturating_sub(1);
            bw.write_fixed_lit(257 + l_idx as u16);
            if LEN_EXTRA[l_idx] > 0 {
                bw.write_lsb((best_len - usize::from(LEN_BASE[l_idx])) as u32, LEN_EXTRA[l_idx]);
            }

            let d_idx = DIST_BASE
                .partition_point(|&base| usize::from(base) <= best_dist)
                .saturating_sub(1);
            bw.write_huff_msb(d_idx as u16, 5);
            if DIST_EXTRA[d_idx] > 0 {
                bw.write_lsb((best_dist - usize::from(DIST_BASE[d_idx])) as u32, DIST_EXTRA[d_idx]);
            }

            let step_end = (pos + best_len).min(raw.len());
            let mut k = pos + 1;
            while k + 3 <= step_end && k < pos + 4 {
                head[lz77_hash(k)] = k as u32;
                k += 1;
            }
            pos += best_len;
        } else {
            bw.write_fixed_lit(u16::from(raw[pos]));
            pos += 1;
        }
    }

    bw.write_fixed_lit(256);
    bw.finish_deflate();
    bw.out.extend_from_slice(&adler32(raw).to_be_bytes());
    bw.out
}
