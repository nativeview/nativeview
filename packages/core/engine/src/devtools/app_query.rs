//! What a DevTools host asks an app that lives in a library of its own (`NvInspectApi::inspect`).
//!
//! The host answers most requests from its own copy of the scene. Only the app knows where a node
//! was written and how its signals are connected.

use nativeview_abi::NodeId;
use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES, NvDecode, NvEncode};

use super::codec::diagnostics::{read_reactivity_graph, write_reactivity_graph};
use super::codec::{
    DevToolsDecodeError, MAX_LIST, MIN_PLACE_BYTES, read_components, read_place, write_components,
    write_place,
};
use super::{
    ComponentPageRequest, ComponentPageStatus, FieldPlaces, NodeOrigin, ReactiveGraphWire,
};

const ORIGINS: u8 = 1;
const ORIGINS_WITH_FIELDS: u8 = 2;
const REACTIVITY: u8 = 3;
const COMPONENT_PAGE: u8 = 4;

/// Least size of an encoded [`NodeOrigin`]: no place, no components, no fields.
const MIN_ORIGIN_BYTES: usize = 1 + 4 + 4;

/// Least size of an encoded [`FieldPlaces`]: table, name length, one place.
const MIN_FIELD_BYTES: usize = 8 + 4 + 4 + MIN_PLACE_BYTES;

/// Asks through `ask` where `nodes` come from, one origin for each. An app without DevTools replies
/// with nothing, which gives the default.
pub fn ask_origins(
    nodes: &[NodeId],
    fields: bool,
    ask: impl FnOnce(&[u8]) -> Vec<u8>,
) -> Vec<NodeOrigin> {
    let mut query = ByteWriter::with_capacity(1 + 4 * nodes.len());
    query.write_u8(if fields { ORIGINS_WITH_FIELDS } else { ORIGINS });
    for node in nodes {
        query.write_u32(node.raw());
    }
    read_origins(&ask(&query.into_bytes()))
        .ok()
        .filter(|origins| origins.len() == nodes.len())
        .unwrap_or_else(|| vec![NodeOrigin::default(); nodes.len()])
}

/// Asks through `ask` for the reactivity graph of the app.
pub fn ask_reactivity_graph(ask: impl FnOnce(&[u8]) -> Vec<u8>) -> ReactiveGraphWire {
    read_graph(&ask(&[REACTIVITY])).unwrap_or_default()
}

/// Sends a [`ComponentPageRequest`] through `ask` (`NvInspectApi::inspect`) to open, update,
/// query, or close the in-app Component Page overlay.
pub fn ask_component_page(
    req: &ComponentPageRequest,
    ask: impl FnOnce(&[u8]) -> Vec<u8>,
) -> Result<ComponentPageStatus, String> {
    let mut query = ByteWriter::with_capacity(64);
    query.write_u8(COMPONENT_PAGE);
    req.encode(&mut query).map_err(|e| e.to_string())?;
    let reply = ask(&query.into_bytes());
    if reply.is_empty() {
        return Err(
            "the running app was built without `origins` (Component Page unavailable)".to_owned(),
        );
    }
    let mut r = ByteReader::new(&reply);
    let ok = r.read_bool().map_err(|e| e.to_string())?;
    let res = if ok {
        Ok(ComponentPageStatus::decode(&mut r).map_err(|e| e.to_string())?)
    } else {
        Err(r
            .read_string(DEFAULT_MAX_BYTES)
            .map_err(|e| e.to_string())?)
    };
    r.finish().map_err(|e| e.to_string())?;
    res
}

/// Answers a query in the app. A query it does not know gets an empty reply.
pub fn answer_app_query(
    query: &[u8],
    origins_of: impl FnOnce(&[NodeId], bool) -> Vec<NodeOrigin>,
    reactivity_graph: impl FnOnce() -> ReactiveGraphWire,
    component_page: impl FnOnce(&ComponentPageRequest) -> Result<ComponentPageStatus, String>,
) -> Vec<u8> {
    let mut reply = ByteWriter::with_capacity(256);
    let written = match query {
        [tag @ (ORIGINS | ORIGINS_WITH_FIELDS), nodes @ ..] if nodes.len().is_multiple_of(4) => {
            let nodes: Vec<NodeId> = nodes
                .as_chunks()
                .0
                .iter()
                .map(|raw| NodeId::from_raw_or_null(u32::from_le_bytes(*raw)))
                .collect();
            write_origins(&mut reply, &origins_of(&nodes, *tag == ORIGINS_WITH_FIELDS))
        }
        [REACTIVITY] => write_reactivity_graph(&mut reply, &reactivity_graph()),
        [COMPONENT_PAGE, payload @ ..] => {
            let Ok(req) = ComponentPageRequest::decode_exact(payload) else {
                return Vec::new();
            };
            match component_page(&req) {
                Ok(status) => {
                    reply.write_bool(true);
                    status.encode(&mut reply)
                }
                Err(msg) => {
                    reply.write_bool(false);
                    reply.write_str_max(&msg, DEFAULT_MAX_BYTES)
                }
            }
        }
        _ => return Vec::new(),
    };
    written.map_or_else(|_| Vec::new(), |()| reply.into_bytes())
}

fn write_origins(w: &mut ByteWriter, origins: &[NodeOrigin]) -> Result<(), CodecError> {
    w.write_len_max(origins.len(), MAX_LIST)?;
    origins
        .iter()
        .try_for_each(|origin| write_origin(w, origin))
}

fn read_origins(reply: &[u8]) -> Result<Vec<NodeOrigin>, CodecError> {
    let mut r = ByteReader::new(reply);
    let origins = r.read_vec(MAX_LIST, MIN_ORIGIN_BYTES, read_origin)?;
    r.finish()?;
    Ok(origins)
}

fn write_origin(w: &mut ByteWriter, origin: &NodeOrigin) -> Result<(), CodecError> {
    w.write_opt(origin.place.as_ref(), write_place)?;
    write_components(w, &origin.components)?;
    w.write_len_max(origin.fields.len(), MAX_LIST)?;
    for field in &origin.fields {
        w.write_u64(field.table);
        w.write_str_max(&field.field, DEFAULT_MAX_BYTES)?;
        w.write_len_max(field.places.len(), MAX_LIST)?;
        for place in &field.places {
            write_place(w, place)?;
        }
    }
    Ok(())
}

fn read_origin(r: &mut ByteReader<'_>) -> Result<NodeOrigin, CodecError> {
    Ok(NodeOrigin {
        place: r.read_opt(read_place)?,
        components: read_components(r)?,
        fields: r.read_vec(MAX_LIST, MIN_FIELD_BYTES, |r| {
            Ok(FieldPlaces {
                table: r.read_u64()?,
                field: r.read_string(DEFAULT_MAX_BYTES)?,
                places: r.read_vec(MAX_LIST, MIN_PLACE_BYTES, read_place)?,
            })
        })?,
    })
}

fn read_graph(reply: &[u8]) -> Result<ReactiveGraphWire, DevToolsDecodeError> {
    let mut r = ByteReader::new(reply);
    let graph = read_reactivity_graph(&mut r)?;
    r.finish()?;
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devtools::{ComponentUse, SourcePlace};

    fn place(line: u32) -> SourcePlace {
        SourcePlace {
            file: "src/app.rs".into(),
            line,
            col: 5,
            ..SourcePlace::default()
        }
    }

    fn origins(nodes: &[NodeId], fields: bool) -> Vec<NodeOrigin> {
        let field = |node: NodeId| FieldPlaces {
            table: 7,
            field: "width".into(),
            places: vec![place(node.raw()), place(2)],
        };
        let origin = |&node: &NodeId| NodeOrigin {
            place: Some(place(node.raw())),
            components: vec![ComponentUse {
                name: "Card".into(),
                ..ComponentUse::default()
            }],
            fields: if fields {
                vec![field(node)]
            } else {
                Vec::new()
            },
        };
        nodes.iter().map(origin).collect()
    }

    fn graph() -> ReactiveGraphWire {
        ReactiveGraphWire {
            total_flushes: 3,
            ..ReactiveGraphWire::default()
        }
    }

    fn app(query: &[u8]) -> Vec<u8> {
        answer_app_query(query, origins, graph, |_| {
            Ok(ComponentPageStatus {
                open: true,
                component: Some("Card".into()),
                ..ComponentPageStatus::default()
            })
        })
    }

    fn nodes(count: u32) -> Vec<NodeId> {
        (1..=count).map(NodeId::from_raw_or_null).collect()
    }

    #[test]
    fn the_app_answers_what_the_host_asks() {
        for count in [0, 1, 3, 300] {
            let nodes = nodes(count);
            assert_eq!(ask_origins(&nodes, true, app), origins(&nodes, true));
            assert_eq!(ask_origins(&nodes, false, app), origins(&nodes, false));
        }
        assert_eq!(ask_reactivity_graph(app), graph());
        let status = ask_component_page(&ComponentPageRequest::Status, app).unwrap();
        assert!(status.open);
        assert_eq!(status.component.as_deref(), Some("Card"));
    }

    #[test]
    fn an_app_without_devtools_gives_the_default() {
        let silent = |_: &[u8]| Vec::new();
        assert_eq!(
            ask_origins(&nodes(2), true, silent),
            vec![NodeOrigin::default(); 2]
        );
        assert_eq!(ask_reactivity_graph(silent), ReactiveGraphWire::default());
    }

    #[test]
    fn a_malformed_reply_gives_the_default() {
        let full = ask_and_keep(&nodes(2));
        let none = vec![NodeOrigin::default(); 2];
        for len in 0..full.len() {
            let cut = ask_origins(&nodes(2), true, |_| full[..len].to_vec());
            assert_eq!(cut, none, "cut at {len}");
        }
        let longer = [full.as_slice(), &[0]].concat();
        assert_eq!(ask_origins(&nodes(2), true, |_| longer), none);
        for other in [0, 1, 3] {
            let reply = ask_and_keep(&nodes(other));
            assert_eq!(
                ask_origins(&nodes(2), true, |_| reply),
                none,
                "{other} origins for 2 nodes"
            );
        }
    }

    fn ask_and_keep(nodes: &[NodeId]) -> Vec<u8> {
        let mut kept = Vec::new();
        ask_origins(nodes, true, |query| {
            kept = app(query);
            kept.clone()
        });
        kept
    }

    #[test]
    fn unknown_queries_get_no_reply() {
        for query in [
            &[][..],
            &[0],
            &[99],
            &[ORIGINS, 1],
            &[ORIGINS, 1, 2, 3],
            &[REACTIVITY, 0],
        ] {
            assert!(app(query).is_empty(), "{query:?}");
        }
    }
}
