//! Strictly bounds-checked Baseline SOF0 JPEG decoder (1-comp Gray / 3-comp YCbCr 4:4:4, 4:2:2,
//! 4:2:0) honoring ITU-T T.81 §A.2.2 1×1 grayscale MCUs, SOS component order, strict marker /
//! restart-interval verification, and EXIF APP1 Orientation (`1..=8`) auto-rotation.

use super::jpeg::{ZIGZAG, dct_cos_table};
use super::{ImageDecodeLimits, RgbaFrame, check_dimensions};

#[derive(Clone, Default)]
struct DecHuffTable {
    max_code: [i32; 17],
    min_code: [i32; 17],
    val_ptr: [usize; 17],
    vals: Vec<u8>,
    defined: bool,
}

impl DecHuffTable {
    fn from_dht(bits: &[u8; 16], vals: &[u8]) -> Result<Self, String> {
        let mut t = Self {
            max_code: [-1; 17],
            min_code: [0; 17],
            val_ptr: [0; 17],
            vals: vals.to_vec(),
            defined: true,
        };
        let mut code = 0i32;
        let mut idx = 0usize;
        for len in 1..=16 {
            let count = usize::from(bits[len - 1]);
            if count > 0 {
                t.val_ptr[len] = idx;
                t.min_code[len] = code;
                code += count as i32;
                if code > (1i32 << len) {
                    return Err("over-subscribed JPEG Huffman table".to_owned());
                }
                t.max_code[len] = code - 1;
                idx += count;
            }
            code <<= 1;
        }
        Ok(t)
    }
}

struct JpegBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u32,
    bits: u8,
}

impl<'a> JpegBitReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos, acc: 0, bits: 0 }
    }

    fn next_bit(&mut self) -> Result<u32, String> {
        if self.bits == 0 {
            let b = self.next_byte()?;
            self.acc = u32::from(b);
            self.bits = 8;
        }
        self.bits -= 1;
        Ok((self.acc >> self.bits) & 1)
    }

    fn next_byte(&mut self) -> Result<u8, String> {
        if self.pos >= self.data.len() {
            return Err("unexpected EOF in JPEG entropy stream".to_owned());
        }
        let b = self.data[self.pos];
        self.pos += 1;
        if b == 0xFF {
            if self.pos >= self.data.len() {
                return Err("truncated JPEG marker in entropy stream".to_owned());
            }
            let next = self.data[self.pos];
            if next == 0x00 {
                self.pos += 1;
                return Ok(0xFF);
            }
            return Err(format!("unexpected JPEG marker 0xFF{next:02X} inside scan data"));
        }
        Ok(b)
    }

    fn read_bits(&mut self, n: u8) -> Result<i32, String> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.next_bit()?;
        }
        Ok(v as i32)
    }

    fn decode_huff(&mut self, tbl: &DecHuffTable) -> Result<u8, String> {
        if !tbl.defined {
            return Err("missing JPEG Huffman table".to_owned());
        }
        let mut code = 0i32;
        for len in 1..=16 {
            code = (code << 1) | (self.next_bit()? as i32);
            if code <= tbl.max_code[len] {
                let idx = tbl.val_ptr[len] + (code - tbl.min_code[len]) as usize;
                return tbl
                    .vals
                    .get(idx)
                    .copied()
                    .ok_or_else(|| "JPEG Huffman symbol out of range".to_owned());
            }
        }
        Err("invalid JPEG Huffman code".to_owned())
    }

    fn consume_rst_marker(&mut self, expected_mod: u8) -> Result<(), String> {
        self.bits = 0;
        self.acc = 0;
        if self.pos >= self.data.len() || self.data[self.pos] != 0xFF {
            return Err(format!("missing expected JPEG RST{expected_mod} restart marker"));
        }
        while self.pos < self.data.len() && self.data[self.pos] == 0xFF {
            self.pos += 1;
        }
        let expected = 0xD0 + (expected_mod & 7);
        let found = *self
            .data
            .get(self.pos)
            .ok_or_else(|| "truncated JPEG restart marker".to_owned())?;
        if found != expected {
            return Err(format!(
                "expected JPEG RST{expected_mod} (0x{expected:02X}), found 0x{found:02X}"
            ));
        }
        self.pos += 1;
        Ok(())
    }
}

fn extend_sign(val: i32, bits: u8) -> i32 {
    if bits == 0 {
        return 0;
    }
    let thresh = 1i32 << (bits - 1);
    if val < thresh {
        val - ((1i32 << bits) - 1)
    } else {
        val
    }
}

fn idct_block(coeffs: &[f32; 64], cos: &[[f32; 8]; 8]) -> [f32; 64] {
    let mut tmp = [0.0f32; 64];
    for v in 0..8 {
        for x in 0..8 {
            let mut sum = 0.0f32;
            for u in 0..8 {
                sum += coeffs[v * 8 + u] * cos[u][x];
            }
            tmp[v * 8 + x] = sum * 0.5;
        }
    }
    let mut out = [0.0f32; 64];
    for y in 0..8 {
        for x in 0..8 {
            let mut sum = 0.0f32;
            for v in 0..8 {
                sum += tmp[v * 8 + x] * cos[v][y];
            }
            out[y * 8 + x] = sum * 0.5 + 128.0;
        }
    }
    out
}

fn parse_tiff_orientation(tiff: &[u8]) -> Option<u8> {
    if tiff.len() < 8 {
        return None;
    }
    let little = match &tiff[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let r16 = |off: usize| -> Option<u16> {
        let b = tiff.get(off..off.checked_add(2)?)?;
        Some(if little {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let r32 = |off: usize| -> Option<u32> {
        let b = tiff.get(off..off.checked_add(4)?)?;
        Some(if little {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        })
    };
    if r16(2)? != 42 {
        return None;
    }
    let ifd0 = usize::try_from(r32(4)?).ok()?;
    let count = usize::from(r16(ifd0)?);
    let mut entry = ifd0.checked_add(2)?;
    for _ in 0..count.min(256) {
        let end = entry.checked_add(12)?;
        if end > tiff.len() {
            break;
        }
        if r16(entry)? == 0x0112 && r16(entry + 2)? == 3 && r32(entry + 4)? == 1 {
            let val = r16(entry + 8)?;
            return (1..=8).contains(&val).then_some(val as u8);
        }
        entry = end;
    }
    None
}

fn apply_orientation(frame: RgbaFrame, orientation: u8) -> Result<RgbaFrame, String> {
    if !(2..=8).contains(&orientation) {
        return Ok(frame);
    }
    let (w, h) = (frame.width, frame.height);
    let swaps = matches!(orientation, 5..=8);
    let (dst_w, dst_h) = if swaps { (h, w) } else { (w, h) };
    let out_len = (dst_w as usize)
        .checked_mul(dst_h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "EXIF orientation buffer overflow".to_owned())?;
    let mut out = vec![0u8; out_len];
    let (wu, hu, dwu) = (w as usize, h as usize, dst_w as usize);
    for sy in 0..hu {
        for sx in 0..wu {
            let (dx, dy) = match orientation {
                2 => (wu - 1 - sx, sy),
                3 => (wu - 1 - sx, hu - 1 - sy),
                4 => (sx, hu - 1 - sy),
                5 => (sy, sx),
                6 => (hu - 1 - sy, sx),
                7 => (hu - 1 - sy, wu - 1 - sx),
                8 => (sy, wu - 1 - sx),
                _ => (sx, sy),
            };
            let s = (sy * wu + sx) * 4;
            let d = (dy * dwu + dx) * 4;
            out[d..d + 4].copy_from_slice(&frame.rgba[s..s + 4]);
        }
    }
    Ok(RgbaFrame { width: dst_w, height: dst_h, rgba: out })
}

#[derive(Clone, Copy, Default)]
struct ComponentInfo {
    id: u8,
    h_samp: u8,
    v_samp: u8,
    qt_id: usize,
    dc_id: usize,
    ac_id: usize,
}

/// Decodes a Baseline DCT (`SOF0`) JPEG into upright straight-alpha RGBA8888 (applying EXIF APP1
/// orientation `1..=8` automatically) while enforcing strict bounds.
pub fn decode_jpeg(bytes: &[u8], limits: ImageDecodeLimits) -> Result<RgbaFrame, String> {
    if bytes.len() > limits.max_source_bytes {
        return Err(format!(
            "JPEG source size {} exceeds limit {}",
            bytes.len(),
            limits.max_source_bytes
        ));
    }
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return Err("invalid JPEG SOI header".to_owned());
    }

    let mut pos = 2usize;
    let mut quants = [[0u16; 64]; 4];
    let mut quant_defined = [false; 4];
    let mut dc_tables: [DecHuffTable; 4] = Default::default();
    let mut ac_tables: [DecHuffTable; 4] = Default::default();
    let (mut width, mut height) = (0u32, 0u32);
    let mut comps = [ComponentInfo::default(); 3];
    let mut sos_order = [0usize; 3];
    let mut num_comps = 0usize;
    let mut restart_interval = 0u16;
    let mut exif_orientation = 1u8;
    let mut sos_data_pos = None;

    while pos + 1 < bytes.len() {
        if bytes[pos] != 0xFF {
            return Err("invalid JPEG marker alignment".to_owned());
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        if marker == 0xD9 {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if pos + 2 > bytes.len() {
            return Err("truncated JPEG segment length".to_owned());
        }
        let seg_len = usize::from(u16::from_be_bytes([bytes[pos], bytes[pos + 1]]));
        if seg_len < 2 || pos + seg_len > bytes.len() {
            return Err("invalid JPEG segment length".to_owned());
        }
        let seg = &bytes[pos + 2..pos + seg_len];
        pos += seg_len;

        match marker {
            0xE1 => {
                if exif_orientation == 1
                    && let Some(tiff) = seg.strip_prefix(b"Exif\0\0")
                    && let Some(ori) = parse_tiff_orientation(tiff)
                {
                    exif_orientation = ori;
                }
            }
            0xDB => {
                let mut i = 0usize;
                while i < seg.len() {
                    let pq_tq = seg[i];
                    i += 1;
                    let prec = pq_tq >> 4;
                    let tq = usize::from(pq_tq & 0x0F);
                    if tq >= 4 || (prec != 0 && prec != 1) {
                        return Err("invalid JPEG DQT header".to_owned());
                    }
                    let need = if prec == 0 { 64 } else { 128 };
                    if i + need > seg.len() {
                        return Err("truncated JPEG DQT table".to_owned());
                    }
                    for k in 0..64 {
                        quants[tq][ZIGZAG[k]] = if prec == 0 {
                            u16::from(seg[i + k])
                        } else {
                            u16::from_be_bytes([seg[i + k * 2], seg[i + k * 2 + 1]])
                        };
                    }
                    quant_defined[tq] = true;
                    i += need;
                }
            }
            0xC4 => {
                let mut i = 0usize;
                while i < seg.len() {
                    if i + 17 > seg.len() {
                        return Err("truncated JPEG DHT segment".to_owned());
                    }
                    let tc_th = seg[i];
                    let tc = tc_th >> 4;
                    let th = usize::from(tc_th & 0x0F);
                    if th >= 4 || tc > 1 {
                        return Err("invalid JPEG DHT table index".to_owned());
                    }
                    let mut bits = [0u8; 16];
                    bits.copy_from_slice(&seg[i + 1..i + 17]);
                    let count: usize = bits.iter().map(|&b| usize::from(b)).sum();
                    if count > 256 || i + 17 + count > seg.len() {
                        return Err("invalid JPEG DHT symbol count".to_owned());
                    }
                    let tbl = DecHuffTable::from_dht(&bits, &seg[i + 17..i + 17 + count])?;
                    if tc == 0 {
                        dc_tables[th] = tbl;
                    } else {
                        ac_tables[th] = tbl;
                    }
                    i += 17 + count;
                }
            }
            0xDD => {
                if seg.len() != 2 {
                    return Err("invalid JPEG DRI segment".to_owned());
                }
                restart_interval = u16::from_be_bytes([seg[0], seg[1]]);
            }
            0xC0 => {
                if seg.len() < 6 || seg[0] != 8 {
                    return Err("only 8-bit baseline JPEG (SOF0) is supported".to_owned());
                }
                height = u32::from(u16::from_be_bytes([seg[1], seg[2]]));
                width = u32::from(u16::from_be_bytes([seg[3], seg[4]]));
                check_dimensions(width, height, limits)?;
                num_comps = usize::from(seg[5]);
                if (num_comps != 1 && num_comps != 3) || seg.len() != 6 + num_comps * 3 {
                    return Err(format!("unsupported JPEG component count {num_comps}"));
                }
                for (c, slot) in comps.iter_mut().enumerate().take(num_comps) {
                    let base = 6 + c * 3;
                    let h = seg[base + 1] >> 4;
                    let v = seg[base + 1] & 0x0F;
                    let qt = usize::from(seg[base + 2]);
                    if !(1..=2).contains(&h) || !(1..=2).contains(&v) || qt >= 4 {
                        return Err("unsupported JPEG sampling factor or DQT id".to_owned());
                    }
                    *slot = ComponentInfo {
                        id: seg[base],
                        h_samp: h,
                        v_samp: v,
                        qt_id: qt,
                        dc_id: 0,
                        ac_id: 0,
                    };
                }
            }
            0xC2 => return Err("progressive JPEG (SOF2) requires baseline SOF0 input".to_owned()),
            0xDA => {
                if num_comps == 0 || seg.len() != 1 + num_comps * 2 + 3 {
                    return Err("invalid JPEG SOS segment".to_owned());
                }
                if usize::from(seg[0]) != num_comps {
                    return Err("multi-scan JPEG SOS is not supported".to_owned());
                }
                let mut seen = [false; 3];
                for (scan_i, order_slot) in sos_order.iter_mut().enumerate().take(num_comps) {
                    let cid = seg[1 + scan_i * 2];
                    let td_ta = seg[2 + scan_i * 2];
                    let dc = usize::from(td_ta >> 4);
                    let ac = usize::from(td_ta & 0x0F);
                    if dc >= 4 || ac >= 4 {
                        return Err("invalid JPEG SOS Huffman selector".to_owned());
                    }
                    let Some(comp_idx) = comps[..num_comps].iter().position(|ci| ci.id == cid) else {
                        return Err("unknown JPEG SOS component id".to_owned());
                    };
                    if seen[comp_idx] {
                        return Err("duplicate JPEG SOS component id".to_owned());
                    }
                    seen[comp_idx] = true;
                    comps[comp_idx].dc_id = dc;
                    comps[comp_idx].ac_id = ac;
                    *order_slot = comp_idx;
                }
                sos_data_pos = Some(pos);
                break;
            }
            _ => {}
        }
    }

    let start = sos_data_pos.ok_or_else(|| "JPEG missing SOS scan data".to_owned())?;
    for c in &comps[..num_comps] {
        if !quant_defined[c.qt_id] {
            return Err("JPEG missing quantization table".to_owned());
        }
    }

    if num_comps == 1 {
        comps[0].h_samp = 1;
        comps[0].v_samp = 1;
    }

    let max_h = comps[..num_comps].iter().map(|c| usize::from(c.h_samp)).max().unwrap_or(1);
    let max_v = comps[..num_comps].iter().map(|c| usize::from(c.v_samp)).max().unwrap_or(1);
    let (mcu_w, mcu_h) = (max_h * 8, max_v * 8);
    let (wu, hu) = (width as usize, height as usize);
    let (mcus_x, mcus_y) = (wu.div_ceil(mcu_w), hu.div_ceil(mcu_h));

    let out_len = check_dimensions(width, height, limits)?;
    let mut rgba = vec![255u8; out_len];
    let mut reader = JpegBitReader::new(bytes, start);
    let cos = dct_cos_table();
    let mut prev_dc = [0i32; 3];
    let mut mcu_index = 0usize;
    let mut rst_seq = 0u8;
    let mut comp_bufs = [[0.0f32; 256]; 3];

    for my in 0..mcus_y {
        for mx in 0..mcus_x {
            if restart_interval > 0
                && mcu_index > 0
                && mcu_index.is_multiple_of(usize::from(restart_interval))
            {
                reader.consume_rst_marker(rst_seq)?;
                rst_seq = (rst_seq + 1) & 7;
                prev_dc = [0; 3];
            }
            mcu_index += 1;

            for &c in &sos_order[..num_comps] {
                let ci = comps[c];
                let (hs, vs) = (usize::from(ci.h_samp), usize::from(ci.v_samp));
                for bv in 0..vs {
                    for bh in 0..hs {
                        let mut coeffs = [0.0f32; 64];
                        let dc_cat = reader.decode_huff(&dc_tables[ci.dc_id])?;
                        if dc_cat > 11 {
                            return Err("invalid JPEG DC category".to_owned());
                        }
                        let diff = extend_sign(reader.read_bits(dc_cat)?, dc_cat);
                        prev_dc[c] = prev_dc[c].saturating_add(diff);
                        coeffs[0] = (prev_dc[c] as f32) * f32::from(quants[ci.qt_id][0]);

                        let mut k = 1usize;
                        while k < 64 {
                            let rs = reader.decode_huff(&ac_tables[ci.ac_id])?;
                            if rs == 0x00 {
                                break;
                            }
                            if rs == 0xF0 {
                                k += 16;
                                continue;
                            }
                            let run = usize::from(rs >> 4);
                            let size = rs & 0x0F;
                            k += run;
                            if k >= 64 {
                                return Err("JPEG AC coefficient overflow".to_owned());
                            }
                            let val = extend_sign(reader.read_bits(size)?, size);
                            let z = ZIGZAG[k];
                            coeffs[z] = (val as f32) * f32::from(quants[ci.qt_id][z]);
                            k += 1;
                        }

                        let spatial = idct_block(&coeffs, &cos);
                        for py in 0..8 {
                            for px in 0..8 {
                                comp_bufs[c][(bv * 8 + py) * (hs * 8) + (bh * 8 + px)] =
                                    spatial[py * 8 + px];
                            }
                        }
                    }
                }
            }

            for py in 0..mcu_h {
                let img_y = my * mcu_h + py;
                if img_y >= hu {
                    break;
                }
                for px in 0..mcu_w {
                    let img_x = mx * mcu_w + px;
                    if img_x >= wu {
                        break;
                    }
                    let off = (img_y * wu + img_x) * 4;
                    if num_comps == 1 {
                        let yv = comp_bufs[0][py * 8 + px].round().clamp(0.0, 255.0) as u8;
                        rgba[off..off + 4].copy_from_slice(&[yv, yv, yv, 255]);
                    } else {
                        let sample = |c: usize| -> f32 {
                            let ci = comps[c];
                            let sx = (px * usize::from(ci.h_samp)) / max_h;
                            let sy = (py * usize::from(ci.v_samp)) / max_v;
                            comp_bufs[c][sy * (usize::from(ci.h_samp) * 8) + sx]
                        };
                        let yv = sample(0);
                        let cb = sample(1) - 128.0;
                        let cr = sample(2) - 128.0;
                        rgba[off] = (yv + 1.402 * cr).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 1] =
                            (yv - 0.344136 * cb - 0.714136 * cr).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 2] = (yv + 1.772 * cb).round().clamp(0.0, 255.0) as u8;
                        rgba[off + 3] = 255;
                    }
                }
            }
        }
    }

    apply_orientation(RgbaFrame { width, height, rgba }, exif_orientation)
}
