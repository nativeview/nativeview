//! Zero-dependency Apple binary property list (`bplist00`) encoder and decoder.
//!
//! Used for `.chrono-timeline` manifest (`dataAttachment`) and modifier attachment chunks.

use std::collections::HashMap;

use crate::error::ChronoError;

const BPLIST_HEADER: &[u8; 8] = b"bplist00";
const BPLIST_TRAILER_LEN: usize = 32;

/// Value node in an Apple `bplist00` binary property list.
#[derive(Debug, Clone, PartialEq)]
pub enum PlistValue {
    Bool(bool),
    Int(i64),
    UInt(u64),
    Real(f64),
    /// Seconds since Apple reference date (`2001-01-01T00:00:00Z`).
    Date(f64),
    /// `NSKeyedArchiver` object-table UID (`CF$UID`, marker `0x80..0x8F`).
    Uid(u64),
    Data(Vec<u8>),
    String(String),
    Array(Vec<PlistValue>),
    Dict(Vec<(String, PlistValue)>),
}

impl PlistValue {
    /// Looks up a dictionary entry by key.
    pub fn get(&self, key: &str) -> Option<&PlistValue> {
        match self {
            Self::Dict(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Returns this value as a string slice if it is `PlistValue::String`.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns this value as `i64` if it is `Int` or fits from `UInt`.
    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Int(v) => Some(v),
            Self::UInt(v) => i64::try_from(v).ok(),
            _ => None,
        }
    }
}

/// Encodes `root` into an Apple `bplist00` binary property list.
pub fn encode_bplist(root: &PlistValue) -> Result<Vec<u8>, ChronoError> {
    let mut table = FlattenTable::default();
    let root_id = table.intern(root);
    let num_objects = table.nodes.len();
    let ref_size: u8 = if num_objects <= 0xFF {
        1
    } else if num_objects <= 0xFFFF {
        2
    } else {
        4
    };

    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(BPLIST_HEADER);

    let mut offsets = Vec::with_capacity(num_objects);
    for node in &table.nodes {
        offsets.push(out.len() as u64);
        write_flat_node(&mut out, node, ref_size);
    }

    let offset_table_offset = out.len() as u64;
    let offset_size: u8 = if offset_table_offset <= 0xFF {
        1
    } else if offset_table_offset <= 0xFFFF {
        2
    } else if offset_table_offset <= 0xFFFF_FFFF {
        4
    } else {
        8
    };

    for off in &offsets {
        write_be_uint(&mut out, *off, offset_size);
    }

    // 32-byte trailer: 6 unused bytes, offset_int_size, object_ref_size, num_objects, top_object, offset_table_offset.
    out.extend_from_slice(&[0u8; 6]);
    out.push(offset_size);
    out.push(ref_size);
    out.extend_from_slice(&(num_objects as u64).to_be_bytes());
    out.extend_from_slice(&(root_id as u64).to_be_bytes());
    out.extend_from_slice(&offset_table_offset.to_be_bytes());
    Ok(out)
}

/// Decodes an Apple `bplist00` buffer into a [`PlistValue`].
pub fn decode_bplist(data: &[u8]) -> Result<PlistValue, ChronoError> {
    if data.len() < BPLIST_HEADER.len() + BPLIST_TRAILER_LEN {
        return Err(ChronoError::InvalidBplist("buffer too short"));
    }
    if &data[..8] != BPLIST_HEADER {
        return Err(ChronoError::InvalidBplist("missing bplist00 header"));
    }
    let trailer = &data[data.len() - BPLIST_TRAILER_LEN..];
    let offset_size = trailer[6];
    let ref_size = trailer[7];
    if !matches!(offset_size, 1 | 2 | 4 | 8) || !matches!(ref_size, 1 | 2 | 4) {
        return Err(ChronoError::InvalidBplist("unsupported offset or ref width"));
    }
    let num_objects = read_be_u64(&trailer[8..16]);
    let top_object = read_be_u64(&trailer[16..24]);
    let offset_table_offset = read_be_u64(&trailer[24..32]);

    let num_objects_usize =
        usize::try_from(num_objects).map_err(|_| ChronoError::InvalidBplist("object count overflow"))?;
    let top_usize =
        usize::try_from(top_object).map_err(|_| ChronoError::InvalidBplist("top object overflow"))?;
    let off_table_start = usize::try_from(offset_table_offset)
        .map_err(|_| ChronoError::InvalidBplist("offset table overflow"))?;
    let off_table_bytes = num_objects_usize
        .checked_mul(usize::from(offset_size))
        .ok_or(ChronoError::InvalidBplist("offset table size overflow"))?;
    let body_end = data.len() - BPLIST_TRAILER_LEN;
    if off_table_start.checked_add(off_table_bytes).is_none_or(|end| end > body_end) {
        return Err(ChronoError::InvalidBplist("offset table out of bounds"));
    }

    let mut offsets = Vec::with_capacity(num_objects_usize);
    for i in 0..num_objects_usize {
        let p = off_table_start + i * usize::from(offset_size);
        let off = read_be_uint(&data[p..p + usize::from(offset_size)]);
        let off_usize = usize::try_from(off).map_err(|_| ChronoError::InvalidBplist("object offset overflow"))?;
        if off_usize < BPLIST_HEADER.len() || off_usize >= off_table_start {
            return Err(ChronoError::InvalidBplist("object offset out of bounds"));
        }
        offsets.push(off_usize);
    }

    let decoder = BplistDecoder { data, offsets: &offsets, ref_size };
    decoder.decode_object(top_usize, 0)
}

#[derive(Debug)]
enum FlatNode {
    Bool(bool),
    Int(i64),
    UInt(u64),
    Real(f64),
    Date(f64),
    Uid(u64),
    Data(Vec<u8>),
    String(String),
    Array(Vec<u32>),
    Dict(Vec<(u32, u32)>),
}

#[derive(Default)]
struct FlattenTable {
    nodes: Vec<FlatNode>,
    strings: HashMap<String, u32>,
    bool_false: Option<u32>,
    bool_true: Option<u32>,
}

impl FlattenTable {
    fn push(&mut self, node: FlatNode) -> u32 {
        let id = self.nodes.len() as u32;
        self.nodes.push(node);
        id
    }

    fn intern_string(&mut self, s: &str) -> u32 {
        if let Some(&id) = self.strings.get(s) {
            return id;
        }
        let id = self.push(FlatNode::String(s.to_owned()));
        self.strings.insert(s.to_owned(), id);
        id
    }

    fn intern(&mut self, value: &PlistValue) -> u32 {
        match value {
            PlistValue::Bool(false) => {
                if let Some(id) = self.bool_false {
                    id
                } else {
                    let id = self.push(FlatNode::Bool(false));
                    self.bool_false = Some(id);
                    id
                }
            }
            PlistValue::Bool(true) => {
                if let Some(id) = self.bool_true {
                    id
                } else {
                    let id = self.push(FlatNode::Bool(true));
                    self.bool_true = Some(id);
                    id
                }
            }
            PlistValue::Int(v) => self.push(FlatNode::Int(*v)),
            PlistValue::UInt(v) => self.push(FlatNode::UInt(*v)),
            PlistValue::Real(v) => self.push(FlatNode::Real(*v)),
            PlistValue::Date(v) => self.push(FlatNode::Date(*v)),
            PlistValue::Uid(v) => self.push(FlatNode::Uid(*v)),
            PlistValue::Data(b) => self.push(FlatNode::Data(b.clone())),
            PlistValue::String(s) => self.intern_string(s),
            PlistValue::Array(items) => {
                let placeholder = self.push(FlatNode::Array(Vec::new()));
                let mut refs = Vec::with_capacity(items.len());
                for item in items {
                    refs.push(self.intern(item));
                }
                self.nodes[placeholder as usize] = FlatNode::Array(refs);
                placeholder
            }
            PlistValue::Dict(entries) => {
                let placeholder = self.push(FlatNode::Dict(Vec::new()));
                let mut refs = Vec::with_capacity(entries.len());
                for (k, v) in entries {
                    let kid = self.intern_string(k);
                    let vid = self.intern(v);
                    refs.push((kid, vid));
                }
                self.nodes[placeholder as usize] = FlatNode::Dict(refs);
                placeholder
            }
        }
    }
}

fn write_flat_node(out: &mut Vec<u8>, node: &FlatNode, ref_size: u8) {
    match node {
        FlatNode::Bool(false) => out.push(0x08),
        FlatNode::Bool(true) => out.push(0x09),
        FlatNode::Int(v) => write_int(out, *v),
        FlatNode::UInt(v) => write_uint(out, *v),
        FlatNode::Real(v) => {
            out.push(0x23);
            out.extend_from_slice(&v.to_bits().to_be_bytes());
        }
        FlatNode::Date(v) => {
            out.push(0x33);
            out.extend_from_slice(&v.to_bits().to_be_bytes());
        }
        FlatNode::Uid(v) => {
            let v = *v;
            if v <= 0xFF {
                out.push(0x80);
                out.push(v as u8);
            } else if v <= 0xFFFF {
                out.push(0x81);
                out.extend_from_slice(&(v as u16).to_be_bytes());
            } else if v <= 0xFFFF_FFFF {
                out.push(0x83);
                out.extend_from_slice(&(v as u32).to_be_bytes());
            } else {
                out.push(0x87);
                out.extend_from_slice(&v.to_be_bytes());
            }
        }
        FlatNode::Data(bytes) => {
            write_marker_and_len(out, 0x40, bytes.len());
            out.extend_from_slice(bytes);
        }
        FlatNode::String(s) => {
            if s.is_ascii() {
                write_marker_and_len(out, 0x50, s.len());
                out.extend_from_slice(s.as_bytes());
            } else {
                let utf16: Vec<u16> = s.encode_utf16().collect();
                write_marker_and_len(out, 0x60, utf16.len());
                for unit in utf16 {
                    out.extend_from_slice(&unit.to_be_bytes());
                }
            }
        }
        FlatNode::Array(refs) => {
            write_marker_and_len(out, 0xA0, refs.len());
            for &r in refs {
                write_be_uint(out, u64::from(r), ref_size);
            }
        }
        FlatNode::Dict(pairs) => {
            write_marker_and_len(out, 0xD0, pairs.len());
            for &(k, _) in pairs {
                write_be_uint(out, u64::from(k), ref_size);
            }
            for &(_, v) in pairs {
                write_be_uint(out, u64::from(v), ref_size);
            }
        }
    }
}

fn write_int(out: &mut Vec<u8>, v: i64) {
    if v < 0 {
        out.push(0x13);
        out.extend_from_slice(&(v as u64).to_be_bytes());
    } else {
        write_uint(out, v as u64);
    }
}

fn write_uint(out: &mut Vec<u8>, v: u64) {
    if v <= 0xFF {
        out.push(0x10);
        out.push(v as u8);
    } else if v <= 0xFFFF {
        out.push(0x11);
        out.extend_from_slice(&(v as u16).to_be_bytes());
    } else if v <= 0xFFFF_FFFF {
        out.push(0x12);
        out.extend_from_slice(&(v as u32).to_be_bytes());
    } else if v <= i64::MAX as u64 {
        out.push(0x13);
        out.extend_from_slice(&v.to_be_bytes());
    } else {
        // CFBinaryPList encodes unsigned values > i64::MAX as 16-byte big-endian integers (0x14).
        out.push(0x14);
        out.extend_from_slice(&[0u8; 8]);
        out.extend_from_slice(&v.to_be_bytes());
    }
}

fn write_marker_and_len(out: &mut Vec<u8>, high_nibble: u8, len: usize) {
    if len < 15 {
        out.push(high_nibble | (len as u8));
    } else {
        out.push(high_nibble | 0x0F);
        write_uint(out, len as u64);
    }
}

fn write_be_uint(out: &mut Vec<u8>, value: u64, width: u8) {
    let bytes = value.to_be_bytes();
    out.extend_from_slice(&bytes[8 - usize::from(width)..]);
}

fn read_be_u64(slice: &[u8]) -> u64 {
    let mut arr = [0u8; 8];
    arr.copy_from_slice(slice);
    u64::from_be_bytes(arr)
}

fn read_be_uint(slice: &[u8]) -> u64 {
    let mut v = 0u64;
    for &b in slice {
        v = (v << 8) | u64::from(b);
    }
    v
}

struct BplistDecoder<'a> {
    data: &'a [u8],
    offsets: &'a [usize],
    ref_size: u8,
}

impl<'a> BplistDecoder<'a> {
    fn decode_object(&self, idx: usize, depth: usize) -> Result<PlistValue, ChronoError> {
        if depth > 64 {
            return Err(ChronoError::InvalidBplist("nesting depth exceeded"));
        }
        let &off = self
            .offsets
            .get(idx)
            .ok_or(ChronoError::InvalidBplist("object ref out of range"))?;
        let marker = *self
            .data
            .get(off)
            .ok_or(ChronoError::InvalidBplist("marker out of range"))?;
        let kind = marker & 0xF0;
        let info = marker & 0x0F;
        match kind {
            0x00 => match info {
                0x08 => Ok(PlistValue::Bool(false)),
                0x09 => Ok(PlistValue::Bool(true)),
                _ => Err(ChronoError::InvalidBplist("unsupported null/fill singleton")),
            },
            0x10 => {
                if info > 4 {
                    return Err(ChronoError::InvalidBplist("unsupported integer width"));
                }
                let width = 1usize << usize::from(info);
                let slice = self.slice(off + 1, width)?;
                if width == 16 {
                    if slice[..8].iter().any(|&b| b != 0) {
                        return Err(ChronoError::InvalidBplist("128-bit integer exceeds u64"));
                    }
                    Ok(PlistValue::UInt(read_be_u64(&slice[8..16])))
                } else {
                    let raw = read_be_uint(slice);
                    if width == 8 {
                        Ok(PlistValue::Int(raw as i64))
                    } else {
                        Ok(PlistValue::UInt(raw))
                    }
                }
            }
            0x20 => {
                let width = 1usize << usize::from(info);
                let slice = self.slice(off + 1, width)?;
                if width == 4 {
                    let mut a = [0u8; 4];
                    a.copy_from_slice(slice);
                    Ok(PlistValue::Real(f64::from(f32::from_be_bytes(a))))
                } else if width == 8 {
                    Ok(PlistValue::Real(f64::from_bits(read_be_u64(slice))))
                } else {
                    Err(ChronoError::InvalidBplist("unsupported real width"))
                }
            }
            0x30 => {
                let slice = self.slice(off + 1, 8)?;
                Ok(PlistValue::Date(f64::from_bits(read_be_u64(slice))))
            }
            0x40 => {
                let (len, start) = self.read_len(off + 1, info)?;
                Ok(PlistValue::Data(self.slice(start, len)?.to_vec()))
            }
            0x50 => {
                let (len, start) = self.read_len(off + 1, info)?;
                let raw = self.slice(start, len)?;
                let s = core::str::from_utf8(raw)
                    .map_err(|_| ChronoError::InvalidBplist("invalid ascii string"))?;
                Ok(PlistValue::String(s.to_owned()))
            }
            0x60 => {
                let (len, start) = self.read_len(off + 1, info)?;
                let byte_len = len
                    .checked_mul(2)
                    .ok_or(ChronoError::InvalidBplist("utf16 len overflow"))?;
                let raw = self.slice(start, byte_len)?;
                let units: Vec<u16> = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes(*c))
                    .collect();
                let s = String::from_utf16(&units)
                    .map_err(|_| ChronoError::InvalidBplist("invalid utf16 string"))?;
                Ok(PlistValue::String(s))
            }
            0x80 => {
                let width = usize::from(info) + 1;
                if width > 8 {
                    return Err(ChronoError::InvalidBplist("uid width > 8"));
                }
                let raw = read_be_uint(self.slice(off + 1, width)?);
                Ok(PlistValue::Uid(raw))
            }
            0xA0 => {
                let (len, start) = self.read_len(off + 1, info)?;
                let rs = usize::from(self.ref_size);
                let total_bytes = len
                    .checked_mul(rs)
                    .ok_or(ChronoError::InvalidBplist("array byte length overflow"))?;
                let refs_slice = self.slice(start, total_bytes)?;
                let mut items = Vec::with_capacity(len);
                for i in 0..len {
                    let r = read_be_uint(&refs_slice[i * rs..(i + 1) * rs]) as usize;
                    items.push(self.decode_object(r, depth + 1)?);
                }
                Ok(PlistValue::Array(items))
            }
            0xD0 => {
                let (len, start) = self.read_len(off + 1, info)?;
                let rs = usize::from(self.ref_size);
                let keys_bytes = len
                    .checked_mul(rs)
                    .ok_or(ChronoError::InvalidBplist("dict size overflow"))?;
                let total_bytes = keys_bytes
                    .checked_mul(2)
                    .ok_or(ChronoError::InvalidBplist("dict total byte length overflow"))?;
                let refs_slice = self.slice(start, total_bytes)?;
                let mut pairs = Vec::with_capacity(len);
                for i in 0..len {
                    let kr = read_be_uint(&refs_slice[i * rs..(i + 1) * rs]) as usize;
                    let vr = read_be_uint(&refs_slice[keys_bytes + i * rs..keys_bytes + (i + 1) * rs]) as usize;
                    let key_val = self.decode_object(kr, depth + 1)?;
                    let PlistValue::String(k) = key_val else {
                        return Err(ChronoError::InvalidBplist("non-string dict key"));
                    };
                    let v = self.decode_object(vr, depth + 1)?;
                    pairs.push((k, v));
                }
                Ok(PlistValue::Dict(pairs))
            }
            _ => Err(ChronoError::InvalidBplist("unsupported marker")),
        }
    }

    fn read_len(&self, pos: usize, info: u8) -> Result<(usize, usize), ChronoError> {
        if info < 0x0F {
            return Ok((usize::from(info), pos));
        }
        let int_marker = *self
            .data
            .get(pos)
            .ok_or(ChronoError::InvalidBplist("truncated extended length"))?;
        if (int_marker & 0xF0) != 0x10 {
            return Err(ChronoError::InvalidBplist("non-int extended length"));
        }
        let int_info = int_marker & 0x0F;
        if int_info > 3 {
            return Err(ChronoError::InvalidBplist("extended length width > 8"));
        }
        let width = 1usize << usize::from(int_info);
        let len = read_be_uint(self.slice(pos + 1, width)?);
        let len_usize = usize::try_from(len).map_err(|_| ChronoError::InvalidBplist("len overflow"))?;
        Ok((len_usize, pos + 1 + width))
    }

    fn slice(&self, start: usize, len: usize) -> Result<&'a [u8], ChronoError> {
        let end = start
            .checked_add(len)
            .ok_or(ChronoError::InvalidBplist("slice overflow"))?;
        self.data
            .get(start..end)
            .ok_or(ChronoError::InvalidBplist("slice out of bounds"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_manifest_like_bplist() -> Result<(), ChronoError> {
        let root = PlistValue::Dict(vec![
            ("archiveVersion".into(), PlistValue::UInt(1)),
            (
                "environment".into(),
                PlistValue::Dict(vec![
                    (
                        "colorScheme".into(),
                        PlistValue::Array(vec![
                            PlistValue::String("light".into()),
                            PlistValue::String("dark".into()),
                        ]),
                    ),
                    ("accessibilityReduceMotion".into(), PlistValue::Array(vec![PlistValue::Bool(false)])),
                ]),
            ),
            ("scale".into(), PlistValue::Real(3.0)),
            ("date".into(), PlistValue::Date(819_136_339.167)),
            ("blob".into(), PlistValue::Data(vec![0xDE, 0xAD, 0xBE, 0xEF])),
            ("unicode".into(), PlistValue::String("Holo ★ 2027".into())),
        ]);
        let encoded = encode_bplist(&root)?;
        let decoded = decode_bplist(&encoded)?;
        assert_eq!(decoded, root);
        Ok(())
    }
}
