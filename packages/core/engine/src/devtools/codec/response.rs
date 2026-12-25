//! [`DevToolsResponse`] binary framing (`NV_DEVTOOLS`) and protocol roundtrip tests.

use nativeview_codec::{ByteReader, ByteWriter, CodecError, NvDecode, NvEncode, DEFAULT_MAX_BYTES};

use super::diagnostics::{
    read_a11y_audit, read_reactivity_graph, read_timeline, write_a11y_audit,
    write_reactivity_graph, write_timeline,
};
use super::plugin::{
    read_plugin_frame, read_plugin_list, read_plugin_value, write_plugin_frame, write_plugin_list,
    write_plugin_value,
};
use super::{
    read_components, read_place, read_rect, read_table, write_components, write_place, write_rect,
    write_table,
    DevToolsDecodeError, DEVTOOLS_WIRE_MAGIC, DEVTOOLS_WIRE_VERSION, KIND_RESPONSE, MAX_LIST,
};
use crate::devtools::types::{
    BoxEdgesWire, DevToolsResponse, HitTestResult, NodeDetailInfo, TreeNodeInfo, TreeSnapshot,
    WarningEntry,
};

impl DevToolsResponse {
    /// Encodes this response into compact `NV_DEVTOOLS` binary bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, CodecError> {
        let mut w = ByteWriter::with_capacity(256);
        w.write_raw(&DEVTOOLS_WIRE_MAGIC);
        w.write_u8(DEVTOOLS_WIRE_VERSION);
        w.write_u8(KIND_RESPONSE);
        match self {
            Self::Tree(tree) => {
                w.write_u8(1);
                w.write_f32(tree.viewport_w);
                w.write_f32(tree.viewport_h);
                w.write_f32(tree.scale_factor);
                w.write_u32(tree.total_live_nodes);
                w.write_u8(tree.overlay_flags);
                w.write_opt(tree.selected_node, |w, id| {
                    w.write_u32(id);
                    Ok(())
                })?;
                w.write_opt(tree.hovered_node, |w, id| {
                    w.write_u32(id);
                    Ok(())
                })?;
                w.write_len_max(tree.nodes.len(), MAX_LIST)?;
                for n in &tree.nodes {
                    w.write_u32(n.node_id);
                    w.write_u32(n.parent_id);
                    w.write_u16(n.depth);
                    w.write_u32(n.child_count);
                    w.write_str_max(&n.primary_table, DEFAULT_MAX_BYTES)?;
                    w.write_opt(n.component.as_deref(), |w, s| {
                        w.write_str_max(s, DEFAULT_MAX_BYTES)
                    })?;
                    w.write_opt(n.test_id.as_deref(), |w, s| {
                        w.write_str_max(s, DEFAULT_MAX_BYTES)
                    })?;
                    w.write_opt(n.text_preview.as_deref(), |w, s| {
                        w.write_str_max(s, DEFAULT_MAX_BYTES)
                    })?;
                    w.write_opt(n.place.as_ref(), write_place)?;
                    w.write_opt(n.rect, |w, r| {
                        write_rect(w, r);
                        Ok(())
                    })?;
                    w.write_u8(n.warnings);
                    w.write_u32(n.dirty_commits);
                    w.write_bool(n.has_overrides);
                }
            }
            Self::NodeDetail(d) => {
                w.write_u8(2);
                w.write_u32(d.node_id);
                w.write_u32(d.parent_id);
                w.write_len_max(d.children.len(), MAX_LIST)?;
                for &c in &d.children {
                    w.write_u32(c);
                }
                w.write_str_max(&d.primary_table, DEFAULT_MAX_BYTES)?;
                w.write_opt(d.test_id.as_deref(), |w, s| {
                    w.write_str_max(s, DEFAULT_MAX_BYTES)
                })?;
                write_components(&mut w, &d.components)?;
                w.write_opt(d.place.as_ref(), write_place)?;
                w.write_opt(d.rect, |w, r| {
                    write_rect(w, r);
                    Ok(())
                })?;
                w.write_opt(d.box_edges, |w, b| {
                    for v in b.margin { w.write_f32(v); }
                    for v in b.border { w.write_f32(v); }
                    for v in b.padding { w.write_f32(v); }
                    w.write_f32(b.content_w);
                    w.write_f32(b.content_h);
                    Ok(())
                })?;
                w.write_u8(d.warnings);
                w.write_u8(d.stacking_reasons);
                w.write_opt(d.z_index, |w, z| {
                    w.write_i32(z);
                    Ok(())
                })?;
                w.write_u32(d.dirty_commits);
                w.write_u32(d.paint_reemits);
                w.write_u32(d.layout_commits);
                w.write_u8(d.forced_pseudo);
                w.write_len_max(d.overridden_fields.len(), MAX_LIST)?;
                for (tk, fname) in &d.overridden_fields {
                    w.write_u64(*tk);
                    w.write_str_max(fname, DEFAULT_MAX_BYTES)?;
                }
                w.write_len_max(d.tables.len(), MAX_LIST)?;
                for t in &d.tables {
                    write_table(&mut w, t)?;
                }
            }
            Self::HitTest(h) => {
                w.write_u8(3);
                w.write_opt(h.hit_node, |w, id| {
                    w.write_u32(id);
                    Ok(())
                })?;
                w.write_len_max(h.ancestors.len(), MAX_LIST)?;
                for &a in &h.ancestors {
                    w.write_u32(a);
                }
                write_components(&mut w, &h.components)?;
                w.write_opt(h.place.as_ref(), write_place)?;
                w.write_opt(h.rect, |w, r| {
                    write_rect(w, r);
                    Ok(())
                })?;
            }
            Self::Warnings(list) => {
                w.write_u8(4);
                w.write_len_max(list.len(), MAX_LIST)?;
                for item in list {
                    w.write_u32(item.node_id);
                    w.write_str_max(&item.primary_table, DEFAULT_MAX_BYTES)?;
                    w.write_opt(item.component.as_deref(), |w, s| {
                        w.write_str_max(s, DEFAULT_MAX_BYTES)
                    })?;
                    w.write_opt(item.test_id.as_deref(), |w, s| {
                        w.write_str_max(s, DEFAULT_MAX_BYTES)
                    })?;
                    w.write_opt(item.place.as_ref(), write_place)?;
                    w.write_u8(item.warnings);
                    w.write_opt(item.rect, |w, r| {
                        write_rect(w, r);
                        Ok(())
                    })?;
                }
            }
            Self::Source(answer) => {
                w.write_u8(13);
                answer.encode(&mut w)?;
            }
            Self::Ack { ok, message } => {
                w.write_u8(5);
                w.write_bool(*ok);
                w.write_str_max(message, DEFAULT_MAX_BYTES)?;
            }
            Self::Error { code, message } => {
                w.write_u8(6);
                w.write_u16(*code);
                w.write_str_max(message, DEFAULT_MAX_BYTES)?;
            }
            Self::ReactivityGraph(g) => {
                w.write_u8(7);
                write_reactivity_graph(&mut w, g)?;
            }
            Self::A11yAudit(a) => {
                w.write_u8(8);
                write_a11y_audit(&mut w, a)?;
            }
            Self::Timeline(t) => {
                w.write_u8(9);
                write_timeline(&mut w, t)?;
            }
            Self::PluginList(list) => {
                w.write_u8(10);
                write_plugin_list(&mut w, list)?;
            }
            Self::PluginData { plugin_id, value } => {
                w.write_u8(11);
                w.write_str_max(plugin_id, DEFAULT_MAX_BYTES)?;
                write_plugin_value(&mut w, value, 0)?;
            }
            Self::PluginFrame(frame) => {
                w.write_u8(12);
                write_plugin_frame(&mut w, frame)?;
            }
        }
        Ok(w.into_bytes())
    }

    /// Decodes a `NV_DEVTOOLS` binary response frame.
    pub fn from_bytes(raw: &[u8]) -> Result<Self, DevToolsDecodeError> {
        let mut r = ByteReader::new(raw);
        r.expect_magic(&DEVTOOLS_WIRE_MAGIC)?;
        let ver = r.read_u8()?;
        if ver != DEVTOOLS_WIRE_VERSION {
            return Err(DevToolsDecodeError::UnsupportedVersion(ver));
        }
        let kind = r.read_u8()?;
        if kind != KIND_RESPONSE {
            return Err(DevToolsDecodeError::WrongEnvelope(kind));
        }
        let tag = r.read_u8()?;
        let msg = match tag {
            1 => {
                let viewport_w = r.read_f32()?;
                let viewport_h = r.read_f32()?;
                let scale_factor = r.read_f32()?;
                let total_live_nodes = r.read_u32()?;
                let overlay_flags = r.read_u8()?;
                let selected_node = r.read_opt(ByteReader::read_u32)?;
                let hovered_node = r.read_opt(ByteReader::read_u32)?;
                let len = r.read_u32()? as usize;
                if len > MAX_LIST {
                    return Err(CodecError::LenOverflow { len, max: MAX_LIST }.into());
                }
                let mut nodes = Vec::with_capacity(len.min(256));
                for _ in 0..len {
                    let node_id = r.read_u32()?;
                    let parent_id = r.read_u32()?;
                    let depth = r.read_u16()?;
                    let child_count = r.read_u32()?;
                    let primary_table = r.read_string(DEFAULT_MAX_BYTES)?;
                    let component = r.read_opt(|r| r.read_string(DEFAULT_MAX_BYTES))?;
                    let test_id = r.read_opt(|r| r.read_string(DEFAULT_MAX_BYTES))?;
                    let text_preview = r.read_opt(|r| r.read_string(DEFAULT_MAX_BYTES))?;
                    let place = r.read_opt(read_place)?;
                    let rect = if r.read_bool()? { Some(read_rect(&mut r)?) } else { None };
                    let warnings = r.read_u8()?;
                    let dirty_commits = r.read_u32()?;
                    let has_overrides = r.read_bool()?;
                    nodes.push(TreeNodeInfo {
                        node_id,
                        parent_id,
                        depth,
                        child_count,
                        primary_table,
                        component,
                        test_id,
                        text_preview,
                        place,
                        rect,
                        warnings,
                        dirty_commits,
                        has_overrides,
                    });
                }
                Self::Tree(TreeSnapshot {
                    viewport_w,
                    viewport_h,
                    scale_factor,
                    total_live_nodes,
                    overlay_flags,
                    selected_node,
                    hovered_node,
                    nodes,
                })
            }
            2 => {
                let node_id = r.read_u32()?;
                let parent_id = r.read_u32()?;
                let children = r.read_vec(MAX_LIST, 4, ByteReader::read_u32)?;
                let primary_table = r.read_string(DEFAULT_MAX_BYTES)?;
                let test_id = r.read_opt(|r| r.read_string(DEFAULT_MAX_BYTES))?;
                let components = read_components(&mut r)?;
                let place = r.read_opt(read_place)?;
                let rect = if r.read_bool()? { Some(read_rect(&mut r)?) } else { None };
                let box_edges = if r.read_bool()? {
                    let margin = [r.read_f32()?, r.read_f32()?, r.read_f32()?, r.read_f32()?];
                    let border = [r.read_f32()?, r.read_f32()?, r.read_f32()?, r.read_f32()?];
                    let padding = [r.read_f32()?, r.read_f32()?, r.read_f32()?, r.read_f32()?];
                    let content_w = r.read_f32()?;
                    let content_h = r.read_f32()?;
                    Some(BoxEdgesWire {
                        margin,
                        border,
                        padding,
                        content_w,
                        content_h,
                    })
                } else {
                    None
                };
                let warnings = r.read_u8()?;
                let stacking_reasons = r.read_u8()?;
                let z_index = r.read_opt(ByteReader::read_i32)?;
                let dirty_commits = r.read_u32()?;
                let paint_reemits = r.read_u32()?;
                let layout_commits = r.read_u32()?;
                let forced_pseudo = r.read_u8()?;
                let overridden_fields = r.read_vec(MAX_LIST, 12, |r| {
                    let tk = r.read_u64()?;
                    let fname = r.read_string(DEFAULT_MAX_BYTES)?;
                    Ok((tk, fname))
                })?;
                let tlen = r.read_u32()? as usize;
                if tlen > MAX_LIST {
                    return Err(CodecError::LenOverflow { len: tlen, max: MAX_LIST }.into());
                }
                let mut tables = Vec::with_capacity(tlen.min(32));
                for _ in 0..tlen {
                    tables.push(read_table(&mut r)?);
                }
                Self::NodeDetail(NodeDetailInfo {
                    node_id,
                    parent_id,
                    children,
                    primary_table,
                    test_id,
                    components,
                    place,
                    rect,
                    box_edges,
                    warnings,
                    stacking_reasons,
                    z_index,
                    dirty_commits,
                    paint_reemits,
                    layout_commits,
                    forced_pseudo,
                    overridden_fields,
                    tables,
                })
            }
            3 => {
                let hit_node = r.read_opt(ByteReader::read_u32)?;
                let ancestors = r.read_vec(MAX_LIST, 4, ByteReader::read_u32)?;
                let components = read_components(&mut r)?;
                let place = r.read_opt(read_place)?;
                let rect = if r.read_bool()? { Some(read_rect(&mut r)?) } else { None };
                Self::HitTest(HitTestResult {
                    hit_node,
                    ancestors,
                    components,
                    place,
                    rect,
                })
            }
            4 => {
                let len = r.read_u32()? as usize;
                if len > MAX_LIST {
                    return Err(CodecError::LenOverflow { len, max: MAX_LIST }.into());
                }
                let mut list = Vec::with_capacity(len.min(64));
                for _ in 0..len {
                    let node_id = r.read_u32()?;
                    let primary_table = r.read_string(DEFAULT_MAX_BYTES)?;
                    let component = r.read_opt(|r| r.read_string(DEFAULT_MAX_BYTES))?;
                    let test_id = r.read_opt(|r| r.read_string(DEFAULT_MAX_BYTES))?;
                    let place = r.read_opt(read_place)?;
                    let warnings = r.read_u8()?;
                    let rect = if r.read_bool()? { Some(read_rect(&mut r)?) } else { None };
                    list.push(WarningEntry {
                        node_id,
                        primary_table,
                        component,
                        test_id,
                        place,
                        warnings,
                        rect,
                    });
                }
                Self::Warnings(list)
            }
            5 => Self::Ack {
                ok: r.read_bool()?,
                message: r.read_string(DEFAULT_MAX_BYTES)?,
            },
            6 => Self::Error {
                code: r.read_u16()?,
                message: r.read_string(DEFAULT_MAX_BYTES)?,
            },
            7 => Self::ReactivityGraph(read_reactivity_graph(&mut r)?),
            8 => Self::A11yAudit(read_a11y_audit(&mut r)?),
            9 => Self::Timeline(read_timeline(&mut r)?),
            10 => Self::PluginList(read_plugin_list(&mut r)?),
            11 => Self::PluginData {
                plugin_id: r.read_string(DEFAULT_MAX_BYTES)?,
                value: read_plugin_value(&mut r, 0)?,
            },
            12 => Self::PluginFrame(read_plugin_frame(&mut r)?),
            13 => Self::Source(NvDecode::decode(&mut r)?),
            other => return Err(DevToolsDecodeError::UnknownVariant(other)),
        };
        r.finish()?;
        Ok(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devtools::types::{
        DevToolsRequest, WireFieldSnapshot, WireTableSnapshot, WireValue,
    };
    use crate::devtools::{
        ComponentUse, SourceAnswer, SourceChange, SourceEdit, SourcePlace, SourceQuestion, SourceRequest, SourceValue,
    };
    use crate::LayoutRect;

    fn place(line: u32, code: Option<&str>) -> SourcePlace {
        SourcePlace {
            file: "src/app.rs".into(),
            line,
            col: 9,
            code: code.map(str::to_owned),
            now: code.map(|_| (line + 2, 11)),
            value: code.map(|code| SourceValue {
                name: "class".into(),
                text: code.to_owned(),
                variant: (line == 3).then(|| "Compact".into()),
            }),
        }
    }

    #[test]
    fn devtools_protocol_roundtrips_requests_and_responses() {
        let reqs = vec![
            DevToolsRequest::GetTree { root: Some(12), max_depth: 8 },
            DevToolsRequest::GetNodeDetail { node_id: 5, include_defaults: true },
            DevToolsRequest::HitTest { x: 120.5, y: 84.25, select: true },
            DevToolsRequest::GetWarnings,
            DevToolsRequest::SetOverlay {
                flags: Some(0x1F),
                selected: Some(Some(9)),
                hovered: Some(None),
            },
            DevToolsRequest::SetFieldOverride {
                node_id: 7,
                table: "nv.visual".into(),
                field: "background".into(),
                value: WireValue::Color(0xFF55_00FF),
                raw_text: Some("#ff0055".into()),
            },
            DevToolsRequest::ResetOverrides { node_id: None },
            DevToolsRequest::Source(SourceRequest::Preview(SourceEdit {
                place: place(3, None),
                change: SourceChange::Classes { remove: vec!["p-4".into()], add: vec!["p-6".into(), "gap-1".into()] },
                component: Some(place(1, Some("fn card()"))),
            })),
            DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
                place: place(3, None),
                change: SourceChange::Argument { index: 0, value: "8.0".into() },
                component: None,
            })),
            DevToolsRequest::Source(SourceRequest::Read(vec![
                SourceQuestion { place: place(3, None), input: None, component: None },
                SourceQuestion {
                    place: place(4, None),
                    input: Some("title".into()),
                    component: Some(place(1, None)),
                },
            ])),
            DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
                place: place(3, None),
                change: SourceChange::Type { input: Some("title".into()), text: "Prices".into() },
                component: None,
            })),
            DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
                place: place(9, None),
                change: SourceChange::AddVariant { name: "Compact".into() },
                component: Some(place(1, None)),
            })),
            DevToolsRequest::Source(SourceRequest::Undo),
            DevToolsRequest::Source(SourceRequest::Open(place(8, None))),
            DevToolsRequest::SetForcedPseudo { node_id: 4, pseudo_mask: 0x05 },
        ];
        for req in &reqs {
            let bytes = req.to_bytes().unwrap();
            assert_eq!(DevToolsRequest::from_bytes(&bytes).unwrap(), *req);
            assert!(DevToolsResponse::from_bytes(&bytes).is_err());
        }

        let resps = vec![
            DevToolsResponse::Tree(TreeSnapshot {
                viewport_w: 1280.0,
                viewport_h: 720.0,
                scale_factor: 2.0,
                total_live_nodes: 3,
                overlay_flags: 0x09,
                selected_node: Some(2),
                hovered_node: None,
                nodes: vec![TreeNodeInfo {
                    node_id: 2,
                    parent_id: 1,
                    depth: 1,
                    child_count: 0,
                    primary_table: "nv.text".into(),
                    component: Some("Header".into()),
                    test_id: Some("title".into()),
                    text_preview: Some("Hello".into()),
                    place: Some(place(42, Some("Text(title)"))),
                    rect: Some(LayoutRect { x: 10.0, y: 20.0, width: 100.0, height: 24.0 }),
                    warnings: 0x02,
                    dirty_commits: 4,
                    has_overrides: true,
                }],
            }),
            DevToolsResponse::NodeDetail(NodeDetailInfo {
                node_id: 2,
                parent_id: 1,
                children: vec![3, 4],
                primary_table: "container".into(),
                test_id: Some("card".into()),
                components: vec![
                    ComponentUse { name: "App".into(), ..ComponentUse::default() },
                    ComponentUse {
                        name: "Card".into(),
                        defined: Some(place(3, None)),
                        used: Some(place(9, Some("Card(title: \"Hi\")"))),
                        inputs: vec![("title".into(), place(9, None)), ("on_press".into(), place(10, None))],
                    },
                ],
                place: Some(place(5, None)),
                rect: Some(LayoutRect { x: 0.0, y: 0.0, width: 320.0, height: 180.0 }),
                box_edges: Some(BoxEdgesWire {
                    margin: [4.0, 8.0, 4.0, 8.0],
                    border: [1.0, 1.0, 1.0, 1.0],
                    padding: [12.0, 16.0, 12.0, 16.0],
                    content_w: 286.0,
                    content_h: 154.0,
                }),
                warnings: 0,
                stacking_reasons: 1,
                z_index: Some(10),
                dirty_commits: 2,
                paint_reemits: 1,
                layout_commits: 1,
                forced_pseudo: 1,
                overridden_fields: vec![(0x1234, "background".into())],
                tables: vec![WireTableSnapshot {
                    key: 0x1234,
                    name: "nv.visual".into(),
                    inherited: false,
                    events: vec!["Click".into()],
                    fields: vec![WireFieldSnapshot {
                        name: "opacity".into(),
                        kind: 2,
                        optional: false,
                        effects: 8,
                        is_default: false,
                        is_explicit: false,
                        value: WireValue::F32(0.75),
                        is_flags: false,
                        variants: vec![],
                        places: vec![place(6, Some("\"p-4 opacity-75\"")), place(5, None)],
                    }],
                }],
            }),
            DevToolsResponse::HitTest(HitTestResult {
                hit_node: Some(2),
                ancestors: vec![1, 2],
                components: vec![ComponentUse { name: "App".into(), ..ComponentUse::default() }],
                place: Some(place(5, None)),
                rect: None,
            }),
            DevToolsResponse::Warnings(vec![WarningEntry {
                node_id: 2,
                primary_table: "container".into(),
                component: None,
                test_id: None,
                place: None,
                warnings: 1,
                rect: None,
            }]),
            DevToolsResponse::Source(SourceAnswer {
                places: vec![place(3, Some("\"p-4\"")), place(9, None)],
                saved: vec!["src/app.rs".into(), "src/card.rs".into()],
                needs_build: Some("a style was added".into()),
                can_undo: true,
                can_redo: false,
                shared: vec![place(12, Some("TypedStyle::new().gap(4.0)"))],
            }),
            DevToolsResponse::Ack { ok: true, message: "applied".into() },
            DevToolsResponse::Error { code: 404, message: "missing".into() },
        ];
        for resp in &resps {
            let bytes = resp.to_bytes().unwrap();
            assert_eq!(DevToolsResponse::from_bytes(&bytes).unwrap(), *resp);
            assert!(DevToolsRequest::from_bytes(&bytes).is_err());
        }
    }
}
