//! Compact binary framing (`NV_DEVTOOLS`) over [`nativeview_codec`] for [`super`].

pub(super) mod diagnostics;
mod plugin;
mod response;
#[cfg(test)]
mod tests;

use core::fmt;

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES, NvDecode, NvEncode};

use super::origin::{ComponentUse, SourcePlace};
use super::types::{DevToolsRequest, WireFieldSnapshot, WireTableSnapshot, WireValue};
use crate::LayoutRect;

/// 16-byte wire magic identifying a binary `NV_DEVTOOLS` frame.
pub const DEVTOOLS_WIRE_MAGIC: [u8; 16] = *b"NV_DEVTOOLS\0\0\0\0\0";

/// Binary protocol version immediately following [`DEVTOOLS_WIRE_MAGIC`].
pub const DEVTOOLS_WIRE_VERSION: u8 = 8;

pub(super) const MAX_LIST: usize = 65_536;
/// Least size of an encoded [`SourcePlace`].
pub(super) const MIN_PLACE_BYTES: usize = SourcePlace::MIN_ENCODED_BYTES;
/// Least size of an encoded [`ComponentUse`]: name length, two missing places, no inputs.
const MIN_COMPONENT_BYTES: usize = 10;
const KIND_REQUEST: u8 = 1;
pub(super) const KIND_RESPONSE: u8 = 2;

/// Error returned when decoding a binary `NV_DEVTOOLS` frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevToolsDecodeError {
    /// Underlying `nativeview_codec` failure.
    Codec(CodecError),
    /// Unsupported protocol version.
    UnsupportedVersion(u8),
    /// Envelope kind mismatch (expected request vs response).
    WrongEnvelope(u8),
    /// Unknown variant discriminant tag.
    UnknownVariant(u8),
}

impl From<CodecError> for DevToolsDecodeError {
    #[inline]
    fn from(err: CodecError) -> Self {
        Self::Codec(err)
    }
}

impl fmt::Display for DevToolsDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codec(e) => write!(f, "devtools codec error: {e}"),
            Self::UnsupportedVersion(v) => write!(
                f,
                "unsupported devtools wire version {v} (expected {DEVTOOLS_WIRE_VERSION})"
            ),
            Self::WrongEnvelope(k) => write!(f, "unexpected devtools envelope kind {k}"),
            Self::UnknownVariant(v) => write!(f, "unknown devtools variant tag {v}"),
        }
    }
}

impl std::error::Error for DevToolsDecodeError {}

pub(super) fn write_rect(w: &mut ByteWriter, r: LayoutRect) {
    w.write_f32(r.x);
    w.write_f32(r.y);
    w.write_f32(r.width);
    w.write_f32(r.height);
}

pub(super) fn read_rect(r: &mut ByteReader<'_>) -> Result<LayoutRect, DevToolsDecodeError> {
    Ok(LayoutRect {
        x: r.read_f32()?,
        y: r.read_f32()?,
        width: r.read_f32()?,
        height: r.read_f32()?,
    })
}

pub(super) fn write_place(w: &mut ByteWriter, p: &SourcePlace) -> Result<(), CodecError> {
    p.encode(w)
}

pub(super) fn read_place(r: &mut ByteReader<'_>) -> Result<SourcePlace, CodecError> {
    SourcePlace::decode(r)
}

pub(super) fn write_components(
    w: &mut ByteWriter,
    list: &[ComponentUse],
) -> Result<(), CodecError> {
    w.write_len_max(list.len(), MAX_LIST)?;
    for c in list {
        w.write_str_max(&c.name, DEFAULT_MAX_BYTES)?;
        w.write_opt(c.defined.as_ref(), write_place)?;
        w.write_opt(c.used.as_ref(), write_place)?;
        w.write_len_max(c.inputs.len(), MAX_LIST)?;
        for (name, place) in &c.inputs {
            w.write_str_max(name, DEFAULT_MAX_BYTES)?;
            write_place(w, place)?;
        }
    }
    Ok(())
}

pub(super) fn read_components(r: &mut ByteReader<'_>) -> Result<Vec<ComponentUse>, CodecError> {
    r.read_vec(MAX_LIST, MIN_COMPONENT_BYTES, |r| {
        Ok(ComponentUse {
            name: r.read_string(DEFAULT_MAX_BYTES)?,
            defined: r.read_opt(read_place)?,
            used: r.read_opt(read_place)?,
            inputs: r.read_vec(MAX_LIST, 4 + MIN_PLACE_BYTES, |r| {
                Ok((r.read_string(DEFAULT_MAX_BYTES)?, read_place(r)?))
            })?,
        })
    })
}

fn write_value(w: &mut ByteWriter, v: &WireValue) -> Result<(), CodecError> {
    match v {
        WireValue::None => w.write_u8(0),
        WireValue::Bool(b) => {
            w.write_u8(1);
            w.write_bool(*b);
        }
        WireValue::U32(x) => {
            w.write_u8(2);
            w.write_u32(*x);
        }
        WireValue::I32(x) => {
            w.write_u8(3);
            w.write_i32(*x);
        }
        WireValue::F32(x) => {
            w.write_u8(4);
            w.write_f32(*x);
        }
        WireValue::U64(x) => {
            w.write_u8(5);
            w.write_u64(*x);
        }
        WireValue::I64(x) => {
            w.write_u8(6);
            w.write_i64(*x);
        }
        WireValue::F64(x) => {
            w.write_u8(7);
            w.write_f64(*x);
        }
        WireValue::Color(bits) => {
            w.write_u8(8);
            w.write_u32(*bits);
        }
        WireValue::Length(bits) => {
            w.write_u8(9);
            w.write_u32(*bits);
        }
        WireValue::GridLine(bits) => {
            w.write_u8(10);
            w.write_u32(*bits);
        }
        WireValue::Enum {
            raw,
            variant,
            set_name,
        } => {
            w.write_u8(11);
            w.write_u32(*raw);
            w.write_opt(variant.as_deref(), |w, s| {
                w.write_str_max(s, DEFAULT_MAX_BYTES)
            })?;
            w.write_opt(set_name.as_deref(), |w, s| {
                w.write_str_max(s, DEFAULT_MAX_BYTES)
            })?;
        }
        WireValue::Flags {
            raw,
            set_name,
            active,
        } => {
            w.write_u8(12);
            w.write_u32(*raw);
            w.write_opt(set_name.as_deref(), |w, s| {
                w.write_str_max(s, DEFAULT_MAX_BYTES)
            })?;
            w.write_len_max(active.len(), MAX_LIST)?;
            for item in active {
                w.write_str_max(item, DEFAULT_MAX_BYTES)?;
            }
        }
        WireValue::Str(s) => {
            w.write_u8(13);
            w.write_str_max(s, DEFAULT_MAX_BYTES)?;
        }
        WireValue::Node(raw) => {
            w.write_u8(14);
            w.write_u32(*raw);
        }
        WireValue::Resource(raw) => {
            w.write_u8(15);
            w.write_u32(*raw);
        }
    }
    Ok(())
}

fn read_value(r: &mut ByteReader<'_>) -> Result<WireValue, DevToolsDecodeError> {
    let tag = r.read_u8()?;
    Ok(match tag {
        0 => WireValue::None,
        1 => WireValue::Bool(r.read_bool()?),
        2 => WireValue::U32(r.read_u32()?),
        3 => WireValue::I32(r.read_i32()?),
        4 => WireValue::F32(r.read_f32()?),
        5 => WireValue::U64(r.read_u64()?),
        6 => WireValue::I64(r.read_i64()?),
        7 => WireValue::F64(r.read_f64()?),
        8 => WireValue::Color(r.read_u32()?),
        9 => WireValue::Length(r.read_u32()?),
        10 => WireValue::GridLine(r.read_u32()?),
        11 => WireValue::Enum {
            raw: r.read_u32()?,
            variant: r.read_opt(|r| r.read_string(DEFAULT_MAX_BYTES))?,
            set_name: r.read_opt(|r| r.read_string(DEFAULT_MAX_BYTES))?,
        },
        12 => WireValue::Flags {
            raw: r.read_u32()?,
            set_name: r.read_opt(|r| r.read_string(DEFAULT_MAX_BYTES))?,
            active: r.read_vec(MAX_LIST, 4, |r| r.read_string(DEFAULT_MAX_BYTES))?,
        },
        13 => WireValue::Str(r.read_string(DEFAULT_MAX_BYTES)?),
        14 => WireValue::Node(r.read_u32()?),
        15 => WireValue::Resource(r.read_u32()?),
        other => return Err(DevToolsDecodeError::UnknownVariant(other)),
    })
}

pub(super) fn write_table(w: &mut ByteWriter, t: &WireTableSnapshot) -> Result<(), CodecError> {
    w.write_u64(t.key);
    w.write_str_max(&t.name, DEFAULT_MAX_BYTES)?;
    w.write_bool(t.inherited);
    w.write_len_max(t.events.len(), MAX_LIST)?;
    for ev in &t.events {
        w.write_str_max(ev, DEFAULT_MAX_BYTES)?;
    }
    w.write_len_max(t.fields.len(), MAX_LIST)?;
    for f in &t.fields {
        w.write_str_max(&f.name, DEFAULT_MAX_BYTES)?;
        w.write_u8(f.kind);
        w.write_bool(f.optional);
        w.write_u8(f.effects);
        w.write_bool(f.is_default);
        w.write_bool(f.is_explicit);
        write_value(w, &f.value)?;
        w.write_bool(f.is_flags);
        w.write_len_max(f.variants.len(), MAX_LIST)?;
        for (vname, vval) in &f.variants {
            w.write_str_max(vname, DEFAULT_MAX_BYTES)?;
            w.write_u32(*vval);
        }
        w.write_len_max(f.places.len(), MAX_LIST)?;
        for place in &f.places {
            write_place(w, place)?;
        }
    }
    Ok(())
}

pub(super) fn read_table(r: &mut ByteReader<'_>) -> Result<WireTableSnapshot, DevToolsDecodeError> {
    let key = r.read_u64()?;
    let name = r.read_string(DEFAULT_MAX_BYTES)?;
    let inherited = r.read_bool()?;
    let events = r.read_vec(MAX_LIST, 4, |r| r.read_string(DEFAULT_MAX_BYTES))?;
    let fields_len = r.read_u32()? as usize;
    if fields_len > MAX_LIST {
        return Err(CodecError::LenOverflow {
            len: fields_len,
            max: MAX_LIST,
        }
        .into());
    }
    let mut fields = Vec::with_capacity(fields_len.min(64));
    for _ in 0..fields_len {
        let fname = r.read_string(DEFAULT_MAX_BYTES)?;
        let kind = r.read_u8()?;
        let optional = r.read_bool()?;
        let effects = r.read_u8()?;
        let is_default = r.read_bool()?;
        let is_explicit = r.read_bool()?;
        let value = read_value(r)?;
        let is_flags = r.read_bool()?;
        let variants = r.read_vec(MAX_LIST, 8, |r| {
            let vn = r.read_string(DEFAULT_MAX_BYTES)?;
            let vv = r.read_u32()?;
            Ok((vn, vv))
        })?;
        let places = r.read_vec(MAX_LIST, MIN_PLACE_BYTES, read_place)?;
        fields.push(WireFieldSnapshot {
            name: fname,
            kind,
            optional,
            effects,
            is_default,
            is_explicit,
            value,
            is_flags,
            variants,
            places,
        });
    }
    Ok(WireTableSnapshot {
        key,
        name,
        inherited,
        events,
        fields,
    })
}

impl DevToolsRequest {
    /// Encodes this request into compact `NV_DEVTOOLS` binary bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, CodecError> {
        let mut w = ByteWriter::with_capacity(64);
        w.write_raw(&DEVTOOLS_WIRE_MAGIC);
        w.write_u8(DEVTOOLS_WIRE_VERSION);
        w.write_u8(KIND_REQUEST);
        match self {
            Self::GetTree { root, max_depth } => {
                w.write_u8(1);
                w.write_opt(*root, |w, id| {
                    w.write_u32(id);
                    Ok(())
                })?;
                w.write_u16(*max_depth);
            }
            Self::GetNodeDetail {
                node_id,
                include_defaults,
            } => {
                w.write_u8(2);
                w.write_u32(*node_id);
                w.write_bool(*include_defaults);
            }
            Self::HitTest { x, y, select } => {
                w.write_u8(3);
                w.write_f32(*x);
                w.write_f32(*y);
                w.write_bool(*select);
            }
            Self::GetWarnings => {
                w.write_u8(4);
            }
            Self::SetOverlay {
                flags,
                selected,
                hovered,
            } => {
                w.write_u8(5);
                w.write_opt(*flags, |w, b| {
                    w.write_u8(b);
                    Ok(())
                })?;
                w.write_opt(*selected, |w, opt_id| {
                    w.write_opt(opt_id, |w, id| {
                        w.write_u32(id);
                        Ok(())
                    })
                })?;
                w.write_opt(*hovered, |w, opt_id| {
                    w.write_opt(opt_id, |w, id| {
                        w.write_u32(id);
                        Ok(())
                    })
                })?;
            }
            Self::SetFieldOverride {
                node_id,
                table,
                field,
                value,
                raw_text,
            } => {
                w.write_u8(6);
                w.write_u32(*node_id);
                w.write_str_max(table, DEFAULT_MAX_BYTES)?;
                w.write_str_max(field, DEFAULT_MAX_BYTES)?;
                write_value(&mut w, value)?;
                w.write_opt(raw_text.as_deref(), |w, s| {
                    w.write_str_max(s, DEFAULT_MAX_BYTES)
                })?;
            }
            Self::ResetOverrides { node_id } => {
                w.write_u8(7);
                w.write_opt(*node_id, |w, id| {
                    w.write_u32(id);
                    Ok(())
                })?;
            }
            Self::SetForcedPseudo {
                node_id,
                pseudo_mask,
            } => {
                w.write_u8(8);
                w.write_u32(*node_id);
                w.write_u8(*pseudo_mask);
            }
            Self::GetReactivityGraph => {
                w.write_u8(9);
            }
            Self::GetA11yAudit => {
                w.write_u8(10);
            }
            Self::GetTimeline => {
                w.write_u8(11);
            }
            Self::SetTimeControl {
                paused,
                time_scale,
                step_ms,
            } => {
                w.write_u8(12);
                w.write_opt(*paused, |w, b| {
                    w.write_bool(b);
                    Ok(())
                })?;
                w.write_opt(*time_scale, |w, s| {
                    w.write_f32(s);
                    Ok(())
                })?;
                w.write_opt(*step_ms, |w, ms| {
                    w.write_f32(ms);
                    Ok(())
                })?;
            }
            Self::ListPlugins => w.write_u8(13),
            Self::GetPluginSnapshot { plugin_id } => {
                w.write_u8(14);
                w.write_str_max(plugin_id, DEFAULT_MAX_BYTES)?;
            }
            Self::InvokePluginAction {
                plugin_id,
                action,
                args,
            } => {
                w.write_u8(15);
                w.write_str_max(plugin_id, DEFAULT_MAX_BYTES)?;
                w.write_str_max(action, DEFAULT_MAX_BYTES)?;
                plugin::write_plugin_args(&mut w, args)?;
            }
            Self::MountPluginUi {
                plugin_id,
                dark_mode,
            } => {
                w.write_u8(16);
                w.write_str_max(plugin_id, DEFAULT_MAX_BYTES)?;
                w.write_bool(*dark_mode);
            }
            Self::PollPluginUi {
                plugin_id,
                dark_mode,
                selected_node,
            } => {
                w.write_u8(17);
                w.write_str_max(plugin_id, DEFAULT_MAX_BYTES)?;
                w.write_bool(*dark_mode);
                w.write_opt(*selected_node, |w, id| {
                    w.write_u32(id);
                    Ok(())
                })?;
            }
            Self::DispatchPluginUiEvent {
                plugin_id,
                event,
                dark_mode,
            } => {
                w.write_u8(18);
                w.write_str_max(plugin_id, DEFAULT_MAX_BYTES)?;
                plugin::write_plugin_ui_event(&mut w, event)?;
                w.write_bool(*dark_mode);
            }
            Self::RenderPluginNodeSection {
                plugin_id,
                node_id,
                dark_mode,
            } => {
                w.write_u8(19);
                w.write_str_max(plugin_id, DEFAULT_MAX_BYTES)?;
                w.write_u32(*node_id);
                w.write_bool(*dark_mode);
            }
            Self::Source(request) => {
                w.write_u8(20);
                request.encode(&mut w)?;
            }
            Self::SetComponentPage(request) => {
                w.write_u8(21);
                request.encode(&mut w)?;
            }
        }
        Ok(w.into_bytes())
    }

    /// Decodes a `NV_DEVTOOLS` binary request frame.
    pub fn from_bytes(raw: &[u8]) -> Result<Self, DevToolsDecodeError> {
        let mut r = ByteReader::new(raw);
        r.expect_magic(&DEVTOOLS_WIRE_MAGIC)?;
        let ver = r.read_u8()?;
        if ver != DEVTOOLS_WIRE_VERSION {
            return Err(DevToolsDecodeError::UnsupportedVersion(ver));
        }
        let kind = r.read_u8()?;
        if kind != KIND_REQUEST {
            return Err(DevToolsDecodeError::WrongEnvelope(kind));
        }
        let tag = r.read_u8()?;
        let msg = match tag {
            1 => Self::GetTree {
                root: r.read_opt(ByteReader::read_u32)?,
                max_depth: r.read_u16()?,
            },
            2 => Self::GetNodeDetail {
                node_id: r.read_u32()?,
                include_defaults: r.read_bool()?,
            },
            3 => Self::HitTest {
                x: r.read_f32()?,
                y: r.read_f32()?,
                select: r.read_bool()?,
            },
            4 => Self::GetWarnings,
            5 => Self::SetOverlay {
                flags: r.read_opt(ByteReader::read_u8)?,
                selected: r.read_opt(|r| r.read_opt(ByteReader::read_u32))?,
                hovered: r.read_opt(|r| r.read_opt(ByteReader::read_u32))?,
            },
            6 => Self::SetFieldOverride {
                node_id: r.read_u32()?,
                table: r.read_string(DEFAULT_MAX_BYTES)?,
                field: r.read_string(DEFAULT_MAX_BYTES)?,
                value: read_value(&mut r)?,
                raw_text: r.read_opt(|r| r.read_string(DEFAULT_MAX_BYTES))?,
            },
            7 => Self::ResetOverrides {
                node_id: r.read_opt(ByteReader::read_u32)?,
            },
            8 => Self::SetForcedPseudo {
                node_id: r.read_u32()?,
                pseudo_mask: r.read_u8()?,
            },
            9 => Self::GetReactivityGraph,
            10 => Self::GetA11yAudit,
            11 => Self::GetTimeline,
            12 => Self::SetTimeControl {
                paused: r.read_opt(ByteReader::read_bool)?,
                time_scale: r.read_opt(ByteReader::read_f32)?,
                step_ms: r.read_opt(ByteReader::read_f32)?,
            },
            13 => Self::ListPlugins,
            14 => Self::GetPluginSnapshot {
                plugin_id: r.read_string(DEFAULT_MAX_BYTES)?,
            },
            15 => Self::InvokePluginAction {
                plugin_id: r.read_string(DEFAULT_MAX_BYTES)?,
                action: r.read_string(DEFAULT_MAX_BYTES)?,
                args: plugin::read_plugin_args(&mut r)?,
            },
            16 => Self::MountPluginUi {
                plugin_id: r.read_string(DEFAULT_MAX_BYTES)?,
                dark_mode: r.read_bool()?,
            },
            17 => Self::PollPluginUi {
                plugin_id: r.read_string(DEFAULT_MAX_BYTES)?,
                dark_mode: r.read_bool()?,
                selected_node: r.read_opt(ByteReader::read_u32)?,
            },
            18 => Self::DispatchPluginUiEvent {
                plugin_id: r.read_string(DEFAULT_MAX_BYTES)?,
                event: plugin::read_plugin_ui_event(&mut r)?,
                dark_mode: r.read_bool()?,
            },
            19 => Self::RenderPluginNodeSection {
                plugin_id: r.read_string(DEFAULT_MAX_BYTES)?,
                node_id: r.read_u32()?,
                dark_mode: r.read_bool()?,
            },
            20 => Self::Source(NvDecode::decode(&mut r)?),
            21 => Self::SetComponentPage(NvDecode::decode(&mut r)?),
            other => return Err(DevToolsDecodeError::UnknownVariant(other)),
        };
        r.finish()?;
        Ok(msg)
    }
}
