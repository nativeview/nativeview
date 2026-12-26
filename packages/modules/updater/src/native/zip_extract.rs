//! Zero-dependency hardened ZIP extractor supporting Stored (method 0) and RFC 1951 Deflate
//! (method 8) entries with CRC-32 verification, path traversal/symlink rejection, and strict
//! per-file, total-byte, and entry-count bounds.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use crate::error::UpdaterError;
use crate::native::materialize::{
    MAX_EXTRACTED_FILES, MAX_EXTRACTED_TOTAL_BYTES, MAX_SINGLE_FILE_BYTES, validate_archive_rel_path,
};

const EOCD_SIG: u32 = 0x0605_4b50;
const CD_SIG: u32 = 0x0201_4b50;
const LFH_SIG: u32 = 0x0403_4b50;

/// Extracts a ZIP archive into `dest_root` enforcing strict security and size limits.
pub(crate) fn extract_zip_secure(zip_path: &Path, dest_root: &Path) -> Result<(), UpdaterError> {
    let raw = fs::read(zip_path)?;
    if raw.len() as u64 > MAX_EXTRACTED_TOTAL_BYTES {
        return Err(UpdaterError::PayloadTooLarge {
            actual: raw.len() as u64,
            max: MAX_EXTRACTED_TOTAL_BYTES,
        });
    }
    let eocd_off = find_eocd(&raw).ok_or_else(|| {
        UpdaterError::InvalidArg("invalid ZIP archive: End of Central Directory not found".into())
    })?;
    let total_entries = read_u16(&raw, eocd_off + 10)? as usize;
    let cd_size = read_u32(&raw, eocd_off + 12)? as usize;
    let cd_offset = read_u32(&raw, eocd_off + 16)? as usize;

    if total_entries > MAX_EXTRACTED_FILES {
        return Err(UpdaterError::PayloadTooLarge {
            actual: total_entries as u64,
            max: MAX_EXTRACTED_FILES as u64,
        });
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&end| end <= raw.len())
        .ok_or_else(|| UpdaterError::InvalidArg("ZIP central directory out of bounds".into()))?;

    fs::create_dir_all(dest_root)?;
    let mut cursor = cd_offset;
    let mut total_written = 0u64;

    for _ in 0..total_entries {
        if cursor + 46 > cd_end || read_u32(&raw, cursor)? != CD_SIG {
            return Err(UpdaterError::InvalidArg(
                "corrupt ZIP central directory entry".into(),
            ));
        }
        let version_made_by = read_u16(&raw, cursor + 4)?;
        let flags = read_u16(&raw, cursor + 8)?;
        let method = read_u16(&raw, cursor + 10)?;
        let expected_crc = read_u32(&raw, cursor + 16)?;
        let comp_size = read_u32(&raw, cursor + 20)? as usize;
        let uncomp_size = read_u32(&raw, cursor + 24)? as u64;
        let name_len = read_u16(&raw, cursor + 28)? as usize;
        let extra_len = read_u16(&raw, cursor + 30)? as usize;
        let comment_len = read_u16(&raw, cursor + 32)? as usize;
        let ext_attrs = read_u32(&raw, cursor + 38)?;
        let lfh_offset = read_u32(&raw, cursor + 42)? as usize;

        if flags & 0x0001 != 0 {
            return Err(UpdaterError::InvalidArg(
                "encrypted ZIP entries are not supported".into(),
            ));
        }
        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        let next_cursor = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .filter(|&v| v <= cd_end)
            .ok_or_else(|| UpdaterError::InvalidArg("ZIP entry metadata out of bounds".into()))?;

        let name = core::str::from_utf8(&raw[name_start..name_end])
            .map_err(|_| UpdaterError::InvalidArg("ZIP entry name is not valid UTF-8".into()))?;
        cursor = next_cursor;

        // Reject Unix symlinks (`S_IFLNK` = 0o120000 in upper 16 bits of external attributes).
        let unix_mode = (ext_attrs >> 16) as u16;
        if (version_made_by >> 8) == 3 && (unix_mode & 0o170_000) == 0o120_000 {
            return Err(UpdaterError::InvalidArg(format!(
                "ZIP symlink entry `{name}` rejected"
            )));
        }

        let is_dir = name.ends_with('/');
        let rel = validate_archive_rel_path(name.trim_end_matches('/'))?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target_path = dest_root.join(&rel);
        if is_dir {
            fs::create_dir_all(&target_path)?;
            continue;
        }

        if uncomp_size > MAX_SINGLE_FILE_BYTES {
            return Err(UpdaterError::PayloadTooLarge {
                actual: uncomp_size,
                max: MAX_SINGLE_FILE_BYTES,
            });
        }
        total_written = total_written
            .checked_add(uncomp_size)
            .ok_or(UpdaterError::PayloadTooLarge {
                actual: u64::MAX,
                max: MAX_EXTRACTED_TOTAL_BYTES,
            })?;
        if total_written > MAX_EXTRACTED_TOTAL_BYTES {
            return Err(UpdaterError::PayloadTooLarge {
                actual: total_written,
                max: MAX_EXTRACTED_TOTAL_BYTES,
            });
        }

        if lfh_offset + 30 > raw.len() || read_u32(&raw, lfh_offset)? != LFH_SIG {
            return Err(UpdaterError::InvalidArg("corrupt ZIP local file header".into()));
        }
        let lfh_name_len = read_u16(&raw, lfh_offset + 26)? as usize;
        let lfh_extra_len = read_u16(&raw, lfh_offset + 28)? as usize;
        let data_start = lfh_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(lfh_name_len))
            .and_then(|v| v.checked_add(lfh_extra_len))
            .ok_or_else(|| UpdaterError::InvalidArg("ZIP data offset overflow".into()))?;
        let data_end = data_start
            .checked_add(comp_size)
            .filter(|&v| v <= raw.len())
            .ok_or_else(|| UpdaterError::InvalidArg("ZIP entry data out of bounds".into()))?;
        let compressed = &raw[data_start..data_end];

        let content = match method {
            0 => {
                if compressed.len() as u64 != uncomp_size {
                    return Err(UpdaterError::InvalidArg(format!(
                        "ZIP stored entry `{name}` size mismatch"
                    )));
                }
                compressed.to_vec()
            }
            8 => inflate_raw(compressed, uncomp_size as usize)?,
            other => {
                return Err(UpdaterError::Unsupported(format!(
                    "unsupported ZIP compression method {other} for `{name}`"
                )));
            }
        };

        if content.len() as u64 != uncomp_size {
            return Err(UpdaterError::InvalidArg(format!(
                "ZIP entry `{name}` decompressed size mismatch: expected {uncomp_size}, got {}",
                content.len()
            )));
        }
        let actual_crc = crc32_ieee(&content);
        if actual_crc != expected_crc {
            return Err(UpdaterError::InvalidArg(format!(
                "ZIP entry `{name}` CRC-32 mismatch: expected {expected_crc:#010x}, got {actual_crc:#010x}"
            )));
        }

        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut f = File::create(&target_path)?;
        f.write_all(&content)?;
        f.sync_all()?;

        #[cfg(unix)]
        if (version_made_by >> 8) == 3 && (unix_mode & 0o111) != 0 {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&target_path, fs::Permissions::from_mode(0o755));
        }
    }
    Ok(())
}

fn find_eocd(raw: &[u8]) -> Option<usize> {
    if raw.len() < 22 {
        return None;
    }
    let min_off = raw.len().saturating_sub(22 + 65_535);
    let mut i = raw.len() - 22;
    loop {
        if read_u32(raw, i).ok() == Some(EOCD_SIG) {
            let comment_len = read_u16(raw, i + 20).ok()? as usize;
            if i + 22 + comment_len == raw.len() {
                return Some(i);
            }
        }
        if i == min_off {
            break;
        }
        i -= 1;
    }
    None
}

fn read_u16(buf: &[u8], off: usize) -> Result<u16, UpdaterError> {
    let b: [u8; 2] = buf
        .get(off..off + 2)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| UpdaterError::InvalidArg("unexpected EOF in ZIP header".into()))?;
    Ok(u16::from_le_bytes(b))
}

fn read_u32(buf: &[u8], off: usize) -> Result<u32, UpdaterError> {
    let b: [u8; 4] = buf
        .get(off..off + 4)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| UpdaterError::InvalidArg("unexpected EOF in ZIP header".into()))?;
    Ok(u32::from_le_bytes(b))
}

/// Standard IEEE 802.3 CRC-32 used by ZIP archives.
pub(crate) fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

// --- Pure-Rust RFC 1951 raw Deflate decoder (Stored + Fixed + Dynamic Huffman) ---

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u64,
    bit_cnt: u32,
}

impl<'a> BitReader<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn fill(&mut self, need: u32) -> Result<(), UpdaterError> {
        while self.bit_cnt < need {
            let Some(&b) = self.data.get(self.pos) else {
                return Err(UpdaterError::InvalidArg(
                    "truncated deflate stream in ZIP entry".into(),
                ));
            };
            self.pos += 1;
            self.bit_buf |= u64::from(b) << self.bit_cnt;
            self.bit_cnt += 8;
        }
        Ok(())
    }

    fn read_bits(&mut self, n: u32) -> Result<u32, UpdaterError> {
        if n == 0 {
            return Ok(0);
        }
        self.fill(n)?;
        let val = (self.bit_buf & ((1u64 << n) - 1)) as u32;
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop_bits = self.bit_cnt & 7;
        self.bit_buf >>= drop_bits;
        self.bit_cnt -= drop_bits;
    }

    fn read_aligned_u16(&mut self) -> Result<u16, UpdaterError> {
        self.align_byte();
        Ok(self.read_bits(16)? as u16)
    }

    fn read_aligned_bytes(&mut self, len: usize, out: &mut Vec<u8>, max_out: usize) -> Result<(), UpdaterError> {
        self.align_byte();
        if out.len().saturating_add(len) > max_out {
            return Err(UpdaterError::PayloadTooLarge {
                actual: (out.len() + len) as u64,
                max: max_out as u64,
            });
        }
        let mut remaining = len;
        while remaining > 0 && self.bit_cnt >= 8 {
            out.push((self.bit_buf & 0xFF) as u8);
            self.bit_buf >>= 8;
            self.bit_cnt -= 8;
            remaining -= 1;
        }
        let end = self
            .pos
            .checked_add(remaining)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| UpdaterError::InvalidArg("truncated stored deflate block".into()))?;
        out.extend_from_slice(&self.data[self.pos..end]);
        self.pos = end;
        Ok(())
    }
}

struct HuffTree {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTree {
    fn from_lengths(lengths: &[u8]) -> Result<Self, UpdaterError> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l as usize >= counts.len() {
                return Err(UpdaterError::InvalidArg("invalid Huffman code length".into()));
            }
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..16 {
            offsets[bits] = total;
            total = total.saturating_add(counts[bits]);
        }
        let mut symbols = vec![0u16; total as usize];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                let idx = offsets[l as usize] as usize;
                offsets[l as usize] += 1;
                symbols[idx] = sym as u16;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, br: &mut BitReader<'_>) -> Result<u16, UpdaterError> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0usize;
        for len in 1..16 {
            code |= br.read_bits(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                return self
                    .symbols
                    .get(index + (code - first) as usize)
                    .copied()
                    .ok_or_else(|| UpdaterError::InvalidArg("corrupt Huffman symbol".into()));
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(UpdaterError::InvalidArg("invalid Huffman code in deflate stream".into()))
    }
}

fn inflate_raw(input: &[u8], max_out: usize) -> Result<Vec<u8>, UpdaterError> {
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
    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];

    let mut br = BitReader::new(input);
    let mut out = Vec::with_capacity(max_out.min(64 * 1024));

    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                let len = br.read_aligned_u16()?;
                let nlen = br.read_aligned_u16()?;
                if len != !nlen {
                    return Err(UpdaterError::InvalidArg("invalid stored deflate block len".into()));
                }
                br.read_aligned_bytes(len as usize, &mut out, max_out)?;
            }
            1 | 2 => {
                let (lit_tree, dist_tree) = if btype == 1 {
                    let mut lit_lens = [0u8; 288];
                    lit_lens[..144].fill(8);
                    lit_lens[144..256].fill(9);
                    lit_lens[256..280].fill(7);
                    lit_lens[280..288].fill(8);
                    let dist_lens = [5u8; 32];
                    (
                        HuffTree::from_lengths(&lit_lens)?,
                        HuffTree::from_lengths(&dist_lens)?,
                    )
                } else {
                    let hlit = br.read_bits(5)? as usize + 257;
                    let hdist = br.read_bits(5)? as usize + 1;
                    let hclen = br.read_bits(4)? as usize + 4;
                    if hlit > 286 || hdist > 30 {
                        return Err(UpdaterError::InvalidArg("invalid dynamic Huffman header".into()));
                    }
                    let mut cl_lens = [0u8; 19];
                    for &idx in CL_ORDER.iter().take(hclen) {
                        cl_lens[idx] = br.read_bits(3)? as u8;
                    }
                    let cl_tree = HuffTree::from_lengths(&cl_lens)?;
                    let total = hlit + hdist;
                    let mut lens = Vec::with_capacity(total);
                    while lens.len() < total {
                        let sym = cl_tree.decode(&mut br)?;
                        match sym {
                            0..=15 => lens.push(sym as u8),
                            16 => {
                                let prev = *lens.last().ok_or_else(|| {
                                    UpdaterError::InvalidArg("deflate repeat with no prior length".into())
                                })?;
                                let rep = br.read_bits(2)? as usize + 3;
                                for _ in 0..rep {
                                    lens.push(prev);
                                }
                            }
                            17 => {
                                let rep = br.read_bits(3)? as usize + 3;
                                lens.resize(lens.len() + rep, 0);
                            }
                            18 => {
                                let rep = br.read_bits(7)? as usize + 11;
                                lens.resize(lens.len() + rep, 0);
                            }
                            _ => return Err(UpdaterError::InvalidArg("invalid deflate code-length sym".into())),
                        }
                        if lens.len() > total {
                            return Err(UpdaterError::InvalidArg("deflate code-length overflow".into()));
                        }
                    }
                    (
                        HuffTree::from_lengths(&lens[..hlit])?,
                        HuffTree::from_lengths(&lens[hlit..])?,
                    )
                };

                loop {
                    let sym = lit_tree.decode(&mut br)?;
                    match sym {
                        0..=255 => {
                            if out.len() >= max_out {
                                return Err(UpdaterError::PayloadTooLarge {
                                    actual: (out.len() + 1) as u64,
                                    max: max_out as u64,
                                });
                            }
                            out.push(sym as u8);
                        }
                        256 => break,
                        257..=285 => {
                            let li = (sym - 257) as usize;
                            let length =
                                LEN_BASE[li] as usize + br.read_bits(LEN_EXTRA[li])? as usize;
                            let di = dist_tree.decode(&mut br)? as usize;
                            if di >= DIST_BASE.len() {
                                return Err(UpdaterError::InvalidArg("invalid deflate distance".into()));
                            }
                            let dist =
                                DIST_BASE[di] as usize + br.read_bits(DIST_EXTRA[di])? as usize;
                            if dist == 0 || dist > out.len() {
                                return Err(UpdaterError::InvalidArg("deflate back-reference out of range".into()));
                            }
                            if out.len().saturating_add(length) > max_out {
                                return Err(UpdaterError::PayloadTooLarge {
                                    actual: (out.len() + length) as u64,
                                    max: max_out as u64,
                                });
                            }
                            for _ in 0..length {
                                let b = out[out.len() - dist];
                                out.push(b);
                            }
                        }
                        _ => return Err(UpdaterError::InvalidArg("invalid deflate literal/length sym".into())),
                    }
                }
            }
            _ => return Err(UpdaterError::InvalidArg("reserved deflate block type 3".into())),
        }
        if bfinal != 0 {
            break;
        }
    }

    Ok(out)
}
