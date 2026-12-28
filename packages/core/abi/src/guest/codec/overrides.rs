//! Compact binary codec for `nv_guest_collect_overrides` carrying [`NvPublishOverride`],
//! settled masks, resource overrides, and [`NvParamOverride`] records.

use nativeview_codec::{ByteReader, ByteWriter, CodecError};

use crate::id::NodeId;
use crate::runtime::{
    NvParamOverride, NvPublishOverride, ResourceOverrideRecord, NV_OVERRIDE_ALL_MASK,
    NV_OVERRIDE_BACKGROUND, NV_OVERRIDE_BORDER_COLOR, NV_OVERRIDE_BORDER_RADIUS,
    NV_OVERRIDE_CLIP_RECT, NV_OVERRIDE_MIX_BLEND_MODE, NV_OVERRIDE_MIX_BLEND_MODE_MASK,
    NV_OVERRIDE_MIX_BLEND_MODE_MAX, NV_OVERRIDE_MIX_BLEND_MODE_SHIFT, NV_OVERRIDE_OPACITY,
    NV_OVERRIDE_PERSPECTIVE, NV_OVERRIDE_RECT, NV_OVERRIDE_RES_FIELDS, NV_OVERRIDE_RES_MAX_WORDS,
    NV_OVERRIDE_ROTATE_DEG, NV_OVERRIDE_ROTATE_X, NV_OVERRIDE_ROTATE_Y, NV_OVERRIDE_SCALE_X,
    NV_OVERRIDE_SCALE_Y, NV_OVERRIDE_SKEW_X, NV_OVERRIDE_SKEW_Y, NV_OVERRIDE_TEXT_COLOR,
    NV_OVERRIDE_TRANSFORM, NV_OVERRIDE_TRANSLATE_X, NV_OVERRIDE_TRANSLATE_Y,
    NV_OVERRIDE_TRANSLATE_Z, NV_PARAM_OVERRIDE_F32, NV_PARAM_OVERRIDE_I32,
    NV_PARAM_OVERRIDE_KIND_MAX, NV_PARAM_OVERRIDE_SIZE, NV_PARAM_OVERRIDE_VEC2,
    NV_PARAM_OVERRIDE_VEC3,
};

use super::super::{MAX_HOST_RPC_PAYLOAD_BYTES, NV_SETTLED_ALL_MASK};

/// Minimum encoded byte size of one `NvPublishOverride` record (`node_id: u32` + `mask: u32`).
const MIN_OVERRIDE_RECORD_BYTES: usize = 8;

/// Exact encoded byte size of one settled-mask record (`node_id: u32` + `settled_mask: u32`).
const SETTLED_RECORD_BYTES: usize = 8;

/// Header byte size: four `u32` counts (`overrides`, `settled`, `resources`, `params`).
const HEADER_BYTES: usize = 16;

/// Decoded batch of active [`NvPublishOverride`], `(NodeId, settled_mask)`, resource override,
/// and [`NvParamOverride`] entries emitted by `nv_guest_collect_overrides`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct GuestPublishOverridesBatch {
    /// Active per-node publish-time visual/transform/rect/clip overrides.
    pub overrides: Vec<NvPublishOverride>,
    /// Newly settled `(NodeId, NV_SETTLED_*)` notifications restoring authored store values.
    pub settled: Vec<(NodeId, u32)>,
    /// Resource override records indexing [`Self::resource_words`].
    pub resources: Vec<ResourceOverrideRecord>,
    /// Payload words of [`Self::resources`].
    pub resource_words: Vec<u32>,
    /// Active per-node typed parameter overrides.
    pub params: Vec<NvParamOverride>,
}

/// Borrowed resource override records and the word arena they index.
#[derive(Debug, Clone, Copy, Default)]
pub struct ResourceOverrideSlice<'a> {
    /// Records (`start..start + len` into [`Self::words`]).
    pub records: &'a [ResourceOverrideRecord],
    /// Payload words.
    pub words: &'a [u32],
}

impl<'a> ResourceOverrideSlice<'a> {
    /// The payload words of `rec` (`None` when out of range).
    #[inline]
    pub fn words(&self, rec: &ResourceOverrideRecord) -> Option<&'a [u32]> {
        let start = rec.start as usize;
        self.words.get(start..start.checked_add(rec.len as usize)?)
    }
}

/// One decoded resource override: `node`'s `Visual` resource field `field` replaced by a `kind`
/// payload, borrowed as little-endian bytes from the frame.
#[derive(Debug, Clone, Copy)]
pub struct GuestResourceOverride<'a> {
    /// Target node.
    pub node: NodeId,
    /// `NV_OVERRIDE_RES_*` field.
    pub field: u32,
    /// Resource kind of the payload.
    pub kind: u64,
    bytes: &'a [u8],
}

impl GuestResourceOverride<'_> {
    /// Payload word count.
    #[inline]
    pub fn len(&self) -> u32 {
        (self.bytes.len() / 4) as u32
    }

    /// Whether the payload is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The payload words, decoded from little-endian bytes.
    #[inline]
    pub fn words(&self) -> impl Iterator<Item = u32> + '_ {
        self.bytes.as_chunks::<4>().0.iter().copied().map(u32::from_le_bytes)
    }
}

#[inline]
fn check_resource_record(field: u32, len: usize) -> Result<(), CodecError> {
    if field >= NV_OVERRIDE_RES_FIELDS {
        return Err(CodecError::BadEnum { ty: "NV_OVERRIDE_RES", raw: i64::from(field) });
    }
    if len == 0 || len > NV_OVERRIDE_RES_MAX_WORDS as usize {
        return Err(CodecError::LenOverflow { len, max: NV_OVERRIDE_RES_MAX_WORDS as usize });
    }
    Ok(())
}

#[inline]
fn decode_one_resource<'a>(r: &mut ByteReader<'a>) -> Result<GuestResourceOverride<'a>, CodecError> {
    let node = NodeId::from_raw_or_null(r.read_u32()?);
    let field = r.read_u32()?;
    let kind = r.read_u64()?;
    let len = r.read_u32()? as usize;
    check_resource_record(field, len)?;
    let bytes = r.read_exact(len * 4)?;
    Ok(GuestResourceOverride { node, field, kind, bytes })
}

#[inline]
fn decode_one_param(r: &mut ByteReader<'_>) -> Result<NvParamOverride, CodecError> {
    let node_id = NodeId::from_raw_or_null(r.read_u32()?);
    let kind = r.read_u32()?;
    if kind > NV_PARAM_OVERRIDE_KIND_MAX {
        return Err(CodecError::BadEnum {
            ty: "NvParamOverrideKind",
            raw: i64::from(kind),
        });
    }
    let key = r.read_u64()?;
    let values = [
        f32::from_bits(r.read_u32()?),
        f32::from_bits(r.read_u32()?),
        f32::from_bits(r.read_u32()?),
        f32::from_bits(r.read_u32()?),
    ];
    if kind != NV_PARAM_OVERRIDE_I32 {
        let active = match kind {
            NV_PARAM_OVERRIDE_F32 => 1,
            NV_PARAM_OVERRIDE_VEC2 => 2,
            NV_PARAM_OVERRIDE_VEC3 => 3,
            _ => 4,
        };
        for &lane in &values[..active] {
            if !lane.is_finite() {
                return Err(CodecError::BadEnum {
                    ty: "f32",
                    raw: i64::from(lane.to_bits()),
                });
            }
        }
    }
    Ok(NvParamOverride { node_id, kind, key, values }.sanitized())
}

/// Encodes active [`NvPublishOverride`], settled `(NodeId, NV_SETTLED_*)`, resource override, and
/// [`NvParamOverride`] records into `out` using a mask-driven compact binary layout (clears `out`
/// first). When all inputs are empty, leaves `out` empty so `nv_guest_collect_overrides` returns `0`.
pub fn encode_publish_overrides(
    overrides: &[NvPublishOverride],
    settled: &[(NodeId, u32)],
    resources: ResourceOverrideSlice<'_>,
    params: &[NvParamOverride],
    out: &mut Vec<u8>,
) -> Result<(), CodecError> {
    out.clear();
    if overrides.is_empty()
        && settled.is_empty()
        && resources.records.is_empty()
        && params.is_empty()
    {
        return Ok(());
    }
    let ov_count = u32::try_from(overrides.len()).map_err(|_| CodecError::LenOverflow {
        len: overrides.len(),
        max: u32::MAX as usize,
    })?;
    let st_count = u32::try_from(settled.len()).map_err(|_| CodecError::LenOverflow {
        len: settled.len(),
        max: u32::MAX as usize,
    })?;
    let res_count = u32::try_from(resources.records.len()).map_err(|_| CodecError::LenOverflow {
        len: resources.records.len(),
        max: u32::MAX as usize,
    })?;
    let param_count = u32::try_from(params.len()).map_err(|_| CodecError::LenOverflow {
        len: params.len(),
        max: u32::MAX as usize,
    })?;
    let min_bytes = HEADER_BYTES
        .saturating_add(overrides.len().saturating_mul(MIN_OVERRIDE_RECORD_BYTES))
        .saturating_add(settled.len().saturating_mul(SETTLED_RECORD_BYTES))
        .saturating_add(params.len().saturating_mul(NV_PARAM_OVERRIDE_SIZE));
    if min_bytes > MAX_HOST_RPC_PAYLOAD_BYTES {
        return Err(CodecError::LenOverflow {
            len: min_bytes,
            max: MAX_HOST_RPC_PAYLOAD_BYTES,
        });
    }
    let est = HEADER_BYTES
        .saturating_add(overrides.len().saturating_mul(24))
        .saturating_add(settled.len().saturating_mul(SETTLED_RECORD_BYTES))
        .saturating_add(params.len().saturating_mul(NV_PARAM_OVERRIDE_SIZE))
        .min(MAX_HOST_RPC_PAYLOAD_BYTES);
    out.reserve(est);
    let mut w = ByteWriter::from_vec(core::mem::take(out));
    let res = (|| {
        w.write_u32(ov_count);
        w.write_u32(st_count);
        w.write_u32(res_count);
        w.write_u32(param_count);
        for ov in overrides {
            let unknown_bits = ov.mask & !NV_OVERRIDE_ALL_MASK;
            if unknown_bits != 0 {
                return Err(CodecError::NonZeroReserved(u64::from(unknown_bits)));
            }
            w.write_u32(ov.node_id.raw());
            w.write_u32(ov.mask);
            let m = ov.mask;
            if (m & NV_OVERRIDE_BACKGROUND) != 0 {
                w.write_u32(ov.background);
            }
            if (m & NV_OVERRIDE_BORDER_COLOR) != 0 {
                w.write_u32(ov.border_color);
            }
            if (m & NV_OVERRIDE_BORDER_RADIUS) != 0 {
                w.write_f32(ov.border_radius);
            }
            if (m & NV_OVERRIDE_OPACITY) != 0 {
                w.write_f32(ov.opacity);
            }
            if (m & NV_OVERRIDE_TEXT_COLOR) != 0 {
                w.write_u32(ov.text_color);
            }
            if (m & NV_OVERRIDE_TRANSFORM) != 0 {
                w.write_f32(ov.translate_x);
                w.write_f32(ov.translate_y);
                w.write_f32(ov.scale_x);
                w.write_f32(ov.scale_y);
                w.write_f32(ov.rotate_deg);
                w.write_f32(ov.origin_x);
                w.write_f32(ov.origin_y);
                w.write_f32(ov.rotate_x);
                w.write_f32(ov.rotate_y);
                w.write_f32(ov.translate_z);
                w.write_f32(ov.perspective);
                w.write_f32(ov.perspective_origin_x);
                w.write_f32(ov.perspective_origin_y);
                w.write_u32(ov.transform_flags & !NV_OVERRIDE_MIX_BLEND_MODE_MASK);
                w.write_f32(ov.skew_x);
                w.write_f32(ov.skew_y);
            } else {
                if (m & NV_OVERRIDE_TRANSLATE_X) != 0 { w.write_f32(ov.translate_x); }
                if (m & NV_OVERRIDE_TRANSLATE_Y) != 0 { w.write_f32(ov.translate_y); }
                if (m & NV_OVERRIDE_SCALE_X) != 0 { w.write_f32(ov.scale_x); }
                if (m & NV_OVERRIDE_SCALE_Y) != 0 { w.write_f32(ov.scale_y); }
                if (m & NV_OVERRIDE_ROTATE_DEG) != 0 { w.write_f32(ov.rotate_deg); }
                if (m & NV_OVERRIDE_ROTATE_X) != 0 { w.write_f32(ov.rotate_x); }
                if (m & NV_OVERRIDE_ROTATE_Y) != 0 { w.write_f32(ov.rotate_y); }
                if (m & NV_OVERRIDE_TRANSLATE_Z) != 0 { w.write_f32(ov.translate_z); }
                if (m & NV_OVERRIDE_PERSPECTIVE) != 0 { w.write_f32(ov.perspective); }
                if (m & NV_OVERRIDE_SKEW_X) != 0 { w.write_f32(ov.skew_x); }
                if (m & NV_OVERRIDE_SKEW_Y) != 0 { w.write_f32(ov.skew_y); }
            }
            if (m & NV_OVERRIDE_RECT) != 0 {
                w.write_f32(ov.rect_x);
                w.write_f32(ov.rect_y);
                w.write_f32(ov.rect_width);
                w.write_f32(ov.rect_height);
            }
            if (m & NV_OVERRIDE_CLIP_RECT) != 0 {
                w.write_f32(ov.clip_x);
                w.write_f32(ov.clip_y);
                w.write_f32(ov.clip_width);
                w.write_f32(ov.clip_height);
                w.write_f32(ov.clip_radius);
            }
            if (m & NV_OVERRIDE_MIX_BLEND_MODE) != 0 {
                let mode = (ov.transform_flags & NV_OVERRIDE_MIX_BLEND_MODE_MASK)
                    >> NV_OVERRIDE_MIX_BLEND_MODE_SHIFT;
                if mode > NV_OVERRIDE_MIX_BLEND_MODE_MAX {
                    return Err(CodecError::BadEnum {
                        ty: "BlendMode",
                        raw: i64::from(mode),
                    });
                }
                w.write_u32(mode);
            }
        }
        for &(node_id, mask) in settled {
            let unknown_bits = mask & !NV_SETTLED_ALL_MASK;
            if unknown_bits != 0 {
                return Err(CodecError::NonZeroReserved(u64::from(unknown_bits)));
            }
            w.write_u32(node_id.raw());
            w.write_u32(mask);
        }
        for rec in resources.records {
            let words = resources.words(rec).ok_or(CodecError::LenOverflow {
                len: rec.len as usize,
                max: resources.words.len(),
            })?;
            check_resource_record(rec.field, words.len())?;
            w.write_u32(rec.node.raw());
            w.write_u32(rec.field);
            w.write_u64(rec.kind);
            w.write_u32(rec.len);
            for &word in words {
                w.write_u32(word);
            }
        }
        for &ov in params {
            if ov.kind > NV_PARAM_OVERRIDE_KIND_MAX {
                return Err(CodecError::BadEnum {
                    ty: "NvParamOverrideKind",
                    raw: i64::from(ov.kind),
                });
            }
            let c = ov.sanitized();
            w.write_u32(c.node_id.raw());
            w.write_u32(c.kind);
            w.write_u64(c.key);
            for lane in c.values {
                w.write_u32(lane.to_bits());
            }
        }
        if w.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
            return Err(CodecError::LenOverflow {
                len: w.len(),
                max: MAX_HOST_RPC_PAYLOAD_BYTES,
            });
        }
        Ok(())
    })();
    *out = w.into_bytes();
    if res.is_err() {
        out.clear();
    }
    res
}

#[inline]
fn read_finite_f32(r: &mut ByteReader<'_>) -> Result<f32, CodecError> {
    let v = r.read_f32()?;
    if !v.is_finite() {
        return Err(CodecError::BadEnum {
            ty: "f32",
            raw: i64::from(v.to_bits()),
        });
    }
    Ok(v)
}

#[inline]
fn decode_one_override(r: &mut ByteReader<'_>) -> Result<NvPublishOverride, CodecError> {
    let node_id = NodeId::from_raw_or_null(r.read_u32()?);
    let mask = r.read_u32()?;
    let unknown_bits = mask & !NV_OVERRIDE_ALL_MASK;
    if unknown_bits != 0 {
        return Err(CodecError::NonZeroReserved(u64::from(unknown_bits)));
    }
    let mut ov = NvPublishOverride {
        node_id,
        mask,
        opacity: 1.0,
        scale_x: 1.0,
        scale_y: 1.0,
        origin_x: 0.5,
        origin_y: 0.5,
        perspective_origin_x: 0.5,
        perspective_origin_y: 0.5,
        ..NvPublishOverride::default()
    };
    if (mask & NV_OVERRIDE_BACKGROUND) != 0 { ov.background = r.read_u32()?; }
    if (mask & NV_OVERRIDE_BORDER_COLOR) != 0 { ov.border_color = r.read_u32()?; }
    if (mask & NV_OVERRIDE_BORDER_RADIUS) != 0 { ov.border_radius = read_finite_f32(r)?; }
    if (mask & NV_OVERRIDE_OPACITY) != 0 { ov.opacity = read_finite_f32(r)?; }
    if (mask & NV_OVERRIDE_TEXT_COLOR) != 0 { ov.text_color = r.read_u32()?; }
    if (mask & NV_OVERRIDE_TRANSFORM) != 0 {
        ov.translate_x = read_finite_f32(r)?;
        ov.translate_y = read_finite_f32(r)?;
        ov.scale_x = read_finite_f32(r)?;
        ov.scale_y = read_finite_f32(r)?;
        ov.rotate_deg = read_finite_f32(r)?;
        ov.origin_x = read_finite_f32(r)?;
        ov.origin_y = read_finite_f32(r)?;
        ov.rotate_x = read_finite_f32(r)?;
        ov.rotate_y = read_finite_f32(r)?;
        ov.translate_z = read_finite_f32(r)?;
        ov.perspective = read_finite_f32(r)?;
        ov.perspective_origin_x = read_finite_f32(r)?;
        ov.perspective_origin_y = read_finite_f32(r)?;
        ov.transform_flags = r.read_u32()? & !NV_OVERRIDE_MIX_BLEND_MODE_MASK;
        ov.skew_x = read_finite_f32(r)?;
        ov.skew_y = read_finite_f32(r)?;
    } else {
        if (mask & NV_OVERRIDE_TRANSLATE_X) != 0 { ov.translate_x = read_finite_f32(r)?; }
        if (mask & NV_OVERRIDE_TRANSLATE_Y) != 0 { ov.translate_y = read_finite_f32(r)?; }
        if (mask & NV_OVERRIDE_SCALE_X) != 0 { ov.scale_x = read_finite_f32(r)?; }
        if (mask & NV_OVERRIDE_SCALE_Y) != 0 { ov.scale_y = read_finite_f32(r)?; }
        if (mask & NV_OVERRIDE_ROTATE_DEG) != 0 { ov.rotate_deg = read_finite_f32(r)?; }
        if (mask & NV_OVERRIDE_ROTATE_X) != 0 { ov.rotate_x = read_finite_f32(r)?; }
        if (mask & NV_OVERRIDE_ROTATE_Y) != 0 { ov.rotate_y = read_finite_f32(r)?; }
        if (mask & NV_OVERRIDE_TRANSLATE_Z) != 0 { ov.translate_z = read_finite_f32(r)?; }
        if (mask & NV_OVERRIDE_PERSPECTIVE) != 0 { ov.perspective = read_finite_f32(r)?; }
        if (mask & NV_OVERRIDE_SKEW_X) != 0 { ov.skew_x = read_finite_f32(r)?; }
        if (mask & NV_OVERRIDE_SKEW_Y) != 0 { ov.skew_y = read_finite_f32(r)?; }
    }
    if (mask & NV_OVERRIDE_RECT) != 0 {
        ov.rect_x = read_finite_f32(r)?;
        ov.rect_y = read_finite_f32(r)?;
        ov.rect_width = read_finite_f32(r)?;
        ov.rect_height = read_finite_f32(r)?;
    }
    if (mask & NV_OVERRIDE_CLIP_RECT) != 0 {
        ov.clip_x = read_finite_f32(r)?;
        ov.clip_y = read_finite_f32(r)?;
        ov.clip_width = read_finite_f32(r)?;
        ov.clip_height = read_finite_f32(r)?;
        ov.clip_radius = read_finite_f32(r)?;
    }
    if (mask & NV_OVERRIDE_MIX_BLEND_MODE) != 0 {
        let mode = r.read_u32()?;
        if mode > NV_OVERRIDE_MIX_BLEND_MODE_MAX {
            return Err(CodecError::BadEnum {
                ty: "BlendMode",
                raw: i64::from(mode),
            });
        }
        ov.transform_flags = (ov.transform_flags & !NV_OVERRIDE_MIX_BLEND_MODE_MASK)
            | (mode << NV_OVERRIDE_MIX_BLEND_MODE_SHIFT);
    }
    Ok(ov)
}

/// Zero-allocation two-pass visitor decoding an `nv_guest_collect_overrides` byte slice.
///
/// Validates the entire payload (counts, masks, bounds, and zero trailing bytes) before invoking
/// any callback, so malformed frames never partially mutate host state.
pub fn decode_publish_overrides_with(
    bytes: &[u8],
    mut on_override: impl FnMut(NvPublishOverride),
    mut on_settled: impl FnMut(NodeId, u32),
    mut on_resource: impl FnMut(GuestResourceOverride<'_>),
    mut on_param: impl FnMut(NvParamOverride),
) -> Result<(), CodecError> {
    if bytes.is_empty() {
        return Ok(());
    }
    if bytes.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
        return Err(CodecError::LenOverflow {
            len: bytes.len(),
            max: MAX_HOST_RPC_PAYLOAD_BYTES,
        });
    }
    let mut r = ByteReader::new(bytes);
    let ov_count = r.read_u32()? as usize;
    let st_count = r.read_u32()? as usize;
    let res_count = r.read_u32()? as usize;
    let param_count = r.read_u32()? as usize;
    let min_ov_bytes = ov_count
        .checked_mul(MIN_OVERRIDE_RECORD_BYTES)
        .ok_or(CodecError::LenOverflow {
            len: ov_count,
            max: bytes.len() / MIN_OVERRIDE_RECORD_BYTES,
        })?;
    let st_bytes = st_count
        .checked_mul(SETTLED_RECORD_BYTES)
        .ok_or(CodecError::LenOverflow {
            len: st_count,
            max: bytes.len() / SETTLED_RECORD_BYTES,
        })?;
    let param_bytes = param_count
        .checked_mul(NV_PARAM_OVERRIDE_SIZE)
        .ok_or(CodecError::LenOverflow {
            len: param_count,
            max: bytes.len() / NV_PARAM_OVERRIDE_SIZE,
        })?;
    let min_total = min_ov_bytes
        .checked_add(st_bytes)
        .and_then(|v| v.checked_add(param_bytes))
        .ok_or(CodecError::LenOverflow {
            len: bytes.len(),
            max: MAX_HOST_RPC_PAYLOAD_BYTES,
        })?;
    if r.remaining() < min_total {
        return Err(CodecError::Truncated {
            needed: min_total,
            remaining: r.remaining(),
        });
    }

    // Pass 1: validate every record & trailing bytes before emitting anything.
    let body_start = r.pos();
    for _ in 0..ov_count { let _ = decode_one_override(&mut r)?; }
    for _ in 0..st_count {
        let (_node, mask) = (r.read_u32()?, r.read_u32()?);
        let unknown_bits = mask & !NV_SETTLED_ALL_MASK;
        if unknown_bits != 0 { return Err(CodecError::NonZeroReserved(u64::from(unknown_bits))); }
    }
    for _ in 0..res_count { let _ = decode_one_resource(&mut r)?; }
    for _ in 0..param_count { let _ = decode_one_param(&mut r)?; }
    r.finish()?;

    // Pass 2: emit validated records with zero allocation.
    let mut r2 = ByteReader::new(&bytes[body_start..]);
    for _ in 0..ov_count { on_override(decode_one_override(&mut r2)?); }
    for _ in 0..st_count {
        on_settled(NodeId::from_raw_or_null(r2.read_u32()?), r2.read_u32()?);
    }
    for _ in 0..res_count { on_resource(decode_one_resource(&mut r2)?); }
    for _ in 0..param_count { on_param(decode_one_param(&mut r2)?); }
    r2.finish()
}

/// Decodes an `nv_guest_collect_overrides` byte slice into an owned [`GuestPublishOverridesBatch`].
pub fn decode_publish_overrides(bytes: &[u8]) -> Result<GuestPublishOverridesBatch, CodecError> {
    let mut batch = GuestPublishOverridesBatch::default();
    decode_publish_overrides_with(
        bytes,
        |ov| batch.overrides.push(ov),
        |node, mask| batch.settled.push((node, mask)),
        |res| {
            let start = batch.resource_words.len() as u32;
            batch.resource_words.extend(res.words());
            batch.resources.push(ResourceOverrideRecord {
                node: res.node,
                field: res.field,
                kind: res.kind,
                start,
                len: res.len(),
            });
        },
        |param| batch.params.push(param),
    )?;
    Ok(batch)
}
