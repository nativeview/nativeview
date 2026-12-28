//! Binary `NV_DEVTOOLS` codec helpers for runtime plugin metadata, structured values,
//! `NV02` plugin UI frames, and forwarded UI input events.

use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES};

use super::{DevToolsDecodeError, MAX_LIST};
use crate::devtools::plugin::{
    DevToolsPluginMeta, PluginActionDesc, PluginParamDesc, PluginSurfaceFrame, PluginUiEvent,
    PluginUiEventKind, PluginValue,
};

const MAX_PLUGIN_VALUE_DEPTH: usize = 32;
const MAX_NV02_FRAME_BYTES: usize = 16 * 1024 * 1024;

pub(super) fn write_plugin_value(
    w: &mut ByteWriter,
    v: &PluginValue,
    depth: usize,
) -> Result<(), CodecError> {
    if depth > MAX_PLUGIN_VALUE_DEPTH {
        return Err(CodecError::LenOverflow {
            len: depth,
            max: MAX_PLUGIN_VALUE_DEPTH,
        });
    }
    match v {
        PluginValue::Null => w.write_u8(0),
        PluginValue::Bool(b) => {
            w.write_u8(1);
            w.write_bool(*b);
        }
        PluginValue::Int(i) => {
            w.write_u8(2);
            w.write_i64(*i);
        }
        PluginValue::Float(f) => {
            w.write_u8(3);
            w.write_f64(*f);
        }
        PluginValue::Str(s) => {
            w.write_u8(4);
            w.write_str_max(s, DEFAULT_MAX_BYTES)?;
        }
        PluginValue::List(items) => {
            w.write_u8(5);
            w.write_len_max(items.len(), MAX_LIST)?;
            for item in items {
                write_plugin_value(w, item, depth + 1)?;
            }
        }
        PluginValue::Map(entries) => {
            w.write_u8(6);
            w.write_len_max(entries.len(), MAX_LIST)?;
            for (k, val) in entries {
                w.write_str_max(k, DEFAULT_MAX_BYTES)?;
                write_plugin_value(w, val, depth + 1)?;
            }
        }
    }
    Ok(())
}

pub(super) fn read_plugin_value(
    r: &mut ByteReader<'_>,
    depth: usize,
) -> Result<PluginValue, DevToolsDecodeError> {
    if depth > MAX_PLUGIN_VALUE_DEPTH {
        return Err(CodecError::LenOverflow {
            len: depth,
            max: MAX_PLUGIN_VALUE_DEPTH,
        }
        .into());
    }
    Ok(match r.read_u8()? {
        0 => PluginValue::Null,
        1 => PluginValue::Bool(r.read_bool()?),
        2 => PluginValue::Int(r.read_i64()?),
        3 => PluginValue::Float(r.read_f64()?),
        4 => PluginValue::Str(r.read_string(DEFAULT_MAX_BYTES)?),
        5 => {
            let len = r.read_u32()? as usize;
            if len > MAX_LIST {
                return Err(CodecError::LenOverflow { len, max: MAX_LIST }.into());
            }
            let mut items = Vec::with_capacity(len.min(64));
            for _ in 0..len {
                items.push(read_plugin_value(r, depth + 1)?);
            }
            PluginValue::List(items)
        }
        6 => {
            let len = r.read_u32()? as usize;
            if len > MAX_LIST {
                return Err(CodecError::LenOverflow { len, max: MAX_LIST }.into());
            }
            let mut entries = Vec::with_capacity(len.min(64));
            for _ in 0..len {
                let k = r.read_string(DEFAULT_MAX_BYTES)?;
                let v = read_plugin_value(r, depth + 1)?;
                entries.push((k, v));
            }
            PluginValue::Map(entries)
        }
        other => return Err(DevToolsDecodeError::UnknownVariant(other)),
    })
}

pub(super) fn write_plugin_args(
    w: &mut ByteWriter,
    args: &[(String, PluginValue)],
) -> Result<(), CodecError> {
    w.write_len_max(args.len(), MAX_LIST)?;
    for (k, v) in args {
        w.write_str_max(k, DEFAULT_MAX_BYTES)?;
        write_plugin_value(w, v, 0)?;
    }
    Ok(())
}

pub(super) fn read_plugin_args(
    r: &mut ByteReader<'_>,
) -> Result<Vec<(String, PluginValue)>, DevToolsDecodeError> {
    let len = r.read_u32()? as usize;
    if len > MAX_LIST {
        return Err(CodecError::LenOverflow { len, max: MAX_LIST }.into());
    }
    let mut out = Vec::with_capacity(len.min(32));
    for _ in 0..len {
        let k = r.read_string(DEFAULT_MAX_BYTES)?;
        let v = read_plugin_value(r, 0)?;
        out.push((k, v));
    }
    Ok(out)
}

pub(super) fn write_plugin_ui_event(
    w: &mut ByteWriter,
    ev: &PluginUiEvent,
) -> Result<(), CodecError> {
    w.write_u32(ev.node_id.raw());
    match &ev.kind {
        PluginUiEventKind::Press => w.write_u8(1),
        PluginUiEventKind::PointerDown { x, y, button } => {
            w.write_u8(2);
            w.write_f32(*x);
            w.write_f32(*y);
            w.write_u8(*button);
        }
        PluginUiEventKind::PointerUp { x, y, button } => {
            w.write_u8(3);
            w.write_f32(*x);
            w.write_f32(*y);
            w.write_u8(*button);
        }
        PluginUiEventKind::PointerMove { x, y } => {
            w.write_u8(4);
            w.write_f32(*x);
            w.write_f32(*y);
        }
        PluginUiEventKind::TextChange { text } => {
            w.write_u8(5);
            w.write_str_max(text, DEFAULT_MAX_BYTES)?;
        }
        PluginUiEventKind::KeyDown { key, modifiers } => {
            w.write_u8(6);
            w.write_str_max(key, DEFAULT_MAX_BYTES)?;
            w.write_u8(*modifiers);
        }
        PluginUiEventKind::Scroll { dx, dy } => {
            w.write_u8(7);
            w.write_f32(*dx);
            w.write_f32(*dy);
        }
    }
    Ok(())
}

pub(super) fn read_plugin_ui_event(
    r: &mut ByteReader<'_>,
) -> Result<PluginUiEvent, DevToolsDecodeError> {
    let node_id = nativeview_abi::NodeId::from_raw_or_null(r.read_u32()?);
    let kind = match r.read_u8()? {
        1 => PluginUiEventKind::Press,
        2 => PluginUiEventKind::PointerDown {
            x: r.read_f32()?,
            y: r.read_f32()?,
            button: r.read_u8()?,
        },
        3 => PluginUiEventKind::PointerUp {
            x: r.read_f32()?,
            y: r.read_f32()?,
            button: r.read_u8()?,
        },
        4 => PluginUiEventKind::PointerMove {
            x: r.read_f32()?,
            y: r.read_f32()?,
        },
        5 => PluginUiEventKind::TextChange {
            text: r.read_string(DEFAULT_MAX_BYTES)?,
        },
        6 => PluginUiEventKind::KeyDown {
            key: r.read_string(DEFAULT_MAX_BYTES)?,
            modifiers: r.read_u8()?,
        },
        7 => PluginUiEventKind::Scroll {
            dx: r.read_f32()?,
            dy: r.read_f32()?,
        },
        other => return Err(DevToolsDecodeError::UnknownVariant(other)),
    };
    Ok(PluginUiEvent { node_id, kind })
}

pub(super) fn write_plugin_list(
    w: &mut ByteWriter,
    list: &[DevToolsPluginMeta],
) -> Result<(), CodecError> {
    w.write_len_max(list.len(), MAX_LIST)?;
    for p in list {
        w.write_str_max(&p.id, DEFAULT_MAX_BYTES)?;
        w.write_str_max(&p.title, DEFAULT_MAX_BYTES)?;
        w.write_str_max(&p.category, DEFAULT_MAX_BYTES)?;
        w.write_bool(p.has_ui);
        w.write_bool(p.has_node_inspector);
        w.write_len_max(p.actions.len(), MAX_LIST)?;
        for a in &p.actions {
            w.write_str_max(&a.name, DEFAULT_MAX_BYTES)?;
            w.write_str_max(&a.description, DEFAULT_MAX_BYTES)?;
            w.write_len_max(a.params.len(), MAX_LIST)?;
            for param in &a.params {
                w.write_str_max(&param.name, DEFAULT_MAX_BYTES)?;
                w.write_str_max(&param.kind, DEFAULT_MAX_BYTES)?;
                w.write_bool(param.required);
                w.write_str_max(&param.description, DEFAULT_MAX_BYTES)?;
            }
        }
    }
    Ok(())
}

pub(super) fn read_plugin_list(
    r: &mut ByteReader<'_>,
) -> Result<Vec<DevToolsPluginMeta>, DevToolsDecodeError> {
    let len = r.read_u32()? as usize;
    if len > MAX_LIST {
        return Err(CodecError::LenOverflow { len, max: MAX_LIST }.into());
    }
    let mut list = Vec::with_capacity(len.min(32));
    for _ in 0..len {
        let id = r.read_string(DEFAULT_MAX_BYTES)?;
        let title = r.read_string(DEFAULT_MAX_BYTES)?;
        let category = r.read_string(DEFAULT_MAX_BYTES)?;
        let has_ui = r.read_bool()?;
        let has_node_inspector = r.read_bool()?;
        let a_len = r.read_u32()? as usize;
        if a_len > MAX_LIST {
            return Err(CodecError::LenOverflow {
                len: a_len,
                max: MAX_LIST,
            }
            .into());
        }
        let mut actions = Vec::with_capacity(a_len.min(16));
        for _ in 0..a_len {
            let name = r.read_string(DEFAULT_MAX_BYTES)?;
            let description = r.read_string(DEFAULT_MAX_BYTES)?;
            let p_len = r.read_u32()? as usize;
            if p_len > MAX_LIST {
                return Err(CodecError::LenOverflow {
                    len: p_len,
                    max: MAX_LIST,
                }
                .into());
            }
            let mut params = Vec::with_capacity(p_len.min(8));
            for _ in 0..p_len {
                params.push(PluginParamDesc {
                    name: r.read_string(DEFAULT_MAX_BYTES)?,
                    kind: r.read_string(DEFAULT_MAX_BYTES)?,
                    required: r.read_bool()?,
                    description: r.read_string(DEFAULT_MAX_BYTES)?,
                });
            }
            actions.push(PluginActionDesc {
                name,
                description,
                params,
            });
        }
        list.push(DevToolsPluginMeta {
            id,
            title,
            category,
            has_ui,
            has_node_inspector,
            actions,
        });
    }
    Ok(list)
}

pub(super) fn write_plugin_frame(
    w: &mut ByteWriter,
    frame: &PluginSurfaceFrame,
) -> Result<(), CodecError> {
    w.write_str_max(&frame.plugin_id, DEFAULT_MAX_BYTES)?;
    w.write_bool(frame.reset);
    w.write_u64(frame.revision);
    w.write_bytes_max(&frame.nv02_bytes, MAX_NV02_FRAME_BYTES)
}

pub(super) fn read_plugin_frame(
    r: &mut ByteReader<'_>,
) -> Result<PluginSurfaceFrame, DevToolsDecodeError> {
    let plugin_id = r.read_string(DEFAULT_MAX_BYTES)?;
    let reset = r.read_bool()?;
    let revision = r.read_u64()?;
    let nv02_bytes = r.read_bytes(MAX_NV02_FRAME_BYTES)?.to_vec();
    Ok(PluginSurfaceFrame {
        plugin_id,
        reset,
        revision,
        nv02_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devtools::{DevToolsRequest, DevToolsResponse};

    #[test]
    fn plugin_protocol_messages_roundtrip_over_binary_codec() {
        let reqs = vec![
            DevToolsRequest::ListPlugins,
            DevToolsRequest::GetPluginSnapshot {
                plugin_id: "nv.router".into(),
            },
            DevToolsRequest::InvokePluginAction {
                plugin_id: "nv.router".into(),
                action: "navigate".into(),
                args: vec![
                    ("path".into(), PluginValue::str("/settings")),
                    ("replace".into(), PluginValue::Bool(true)),
                ],
            },
            DevToolsRequest::MountPluginUi {
                plugin_id: "nv.router".into(),
                dark_mode: true,
            },
            DevToolsRequest::PollPluginUi {
                plugin_id: "nv.router".into(),
                dark_mode: false,
                selected_node: Some(42),
            },
            DevToolsRequest::DispatchPluginUiEvent {
                plugin_id: "nv.router".into(),
                event: PluginUiEvent {
                    node_id: nativeview_abi::NodeId::from_raw_or_null(9),
                    kind: PluginUiEventKind::TextChange {
                        text: "/home".into(),
                    },
                },
                dark_mode: true,
            },
            DevToolsRequest::RenderPluginNodeSection {
                plugin_id: "nv.router".into(),
                node_id: 7,
                dark_mode: true,
            },
        ];
        for req in reqs {
            let bytes = req.to_bytes().expect("encode req");
            assert_eq!(
                DevToolsRequest::from_bytes(&bytes).expect("decode req"),
                req
            );
        }

        let resps = vec![
            DevToolsResponse::PluginList(vec![DevToolsPluginMeta {
                id: "nv.router".into(),
                title: "Router".into(),
                category: "navigation".into(),
                has_ui: true,
                has_node_inspector: true,
                actions: vec![PluginActionDesc {
                    name: "navigate".into(),
                    description: "Push a route".into(),
                    params: vec![PluginParamDesc {
                        name: "path".into(),
                        kind: "string".into(),
                        required: true,
                        description: "Target path".into(),
                    }],
                }],
            }]),
            DevToolsResponse::PluginData {
                plugin_id: "nv.router".into(),
                value: PluginValue::map([
                    ("current", PluginValue::str("/home")),
                    (
                        "history",
                        PluginValue::list([PluginValue::str("/"), PluginValue::str("/home")]),
                    ),
                ]),
            },
            DevToolsResponse::PluginFrame(PluginSurfaceFrame {
                plugin_id: "nv.router".into(),
                reset: true,
                revision: 3,
                nv02_bytes: vec![1, 2, 3, 4],
            }),
        ];
        for resp in resps {
            let bytes = resp.to_bytes().expect("encode resp");
            assert_eq!(
                DevToolsResponse::from_bytes(&bytes).expect("decode resp"),
                resp
            );
        }
    }
}
