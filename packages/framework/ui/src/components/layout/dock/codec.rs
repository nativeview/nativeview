//! Zero-serde binary persistence for [`super::state::DockTreeState`] via `nativeview-codec`.

use nativeview_abi::hash::HashSet;
use nativeview_codec::{ByteReader, ByteWriter, CodecError};

use crate::focus::Orientation;

use super::ops::find_group_in;
use super::state::{
    clamp_ratio, DockGroupId, DockNode, DockPanel, DockSplitId, DockTreeState, MAX_DOCK_DEPTH,
};

const MAX_DECODE_PANELS: usize = 4_096;
const MAX_DECODE_STRING_BYTES: usize = 4_096;
const MIN_PANEL_ENCODED_BYTES: usize = 9; // u32 id len + u32 title len + u8 closable
const DOCK_MAGIC: [u8; 4] = *b"NVDK";
const DOCK_FORMAT_VERSION: u8 = 1;

const TAG_EMPTY: u8 = 0;
const TAG_GROUP: u8 = 1;
const TAG_SPLIT: u8 = 2;

impl<K: AsRef<str> + Clone + Eq + 'static> DockTreeState<K> {
    /// Encodes this dock layout into a deterministic, zero-serde binary snapshot via
    /// `nativeview-codec`.
    pub fn encode_binary(&self) -> Result<Vec<u8>, CodecError> {
        let mut w = ByteWriter::new();
        w.write_raw(&DOCK_MAGIC);
        w.write_u8(DOCK_FORMAT_VERSION);
        w.write_u32(self.maximized_group().map_or(0, |g| g.0));
        match self.root() {
            None => w.write_u8(TAG_EMPTY),
            Some(node) => encode_node(&mut w, node, 0)?,
        }
        Ok(w.into_bytes())
    }
}

impl DockTreeState<String> {
    /// Decodes a binary layout snapshot produced by [`Self::encode_binary`], enforcing version,
    /// depth, panel count, unique IDs, and ratio invariants.
    pub fn decode_binary(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        r.expect_magic(&DOCK_MAGIC)?;
        let version = r.read_u8()?;
        if version != DOCK_FORMAT_VERSION {
            return Err(CodecError::BadVersion(u32::from(version)));
        }
        let max_raw = r.read_u32()?;
        let mut seen = DecodeSeen::default();
        let root = decode_node(&mut r, 0, &mut seen)?;
        r.finish()?;
        let maximized_group = if max_raw == 0 || max_raw == u32::MAX {
            None
        } else {
            let gid = DockGroupId(max_raw);
            if root.as_ref().and_then(|n| find_group_in(n, gid)).is_some() {
                Some(gid)
            } else {
                None
            }
        };
        let next_g = if seen.max_g >= u32::MAX - 1 {
            1
        } else {
            seen.max_g.saturating_add(1).max(1)
        };
        let next_s = if seen.max_s >= u32::MAX - 1 {
            1
        } else {
            seen.max_s.saturating_add(1).max(1)
        };
        Ok(Self::from_decoded(root, next_g, next_s, maximized_group))
    }
}

fn encode_node<K: AsRef<str>>(
    w: &mut ByteWriter,
    node: &DockNode<K>,
    depth: usize,
) -> Result<(), CodecError> {
    if depth > MAX_DOCK_DEPTH {
        return Err(CodecError::DepthExceeded {
            max: MAX_DOCK_DEPTH,
        });
    }
    match node {
        DockNode::Group { id, panels, active } => {
            w.write_u8(TAG_GROUP);
            w.write_u32(id.0);
            w.write_u32(*active as u32);
            w.write_u32(panels.len() as u32);
            for p in panels {
                w.write_str(p.id.as_ref())?;
                w.write_str(&p.title)?;
                w.write_bool(p.closable);
            }
        }
        DockNode::Split {
            id,
            orientation,
            ratio,
            first,
            second,
        } => {
            w.write_u8(TAG_SPLIT);
            w.write_u32(id.0);
            w.write_u8(match orientation {
                Orientation::Horizontal => 0,
                Orientation::Vertical => 1,
            });
            w.write_f32(clamp_ratio(*ratio));
            encode_node(w, first, depth + 1)?;
            encode_node(w, second, depth + 1)?;
        }
    }
    Ok(())
}

#[derive(Default)]
struct DecodeSeen {
    panels: HashSet<String>,
    groups: HashSet<u32>,
    splits: HashSet<u32>,
    max_g: u32,
    max_s: u32,
}

fn decode_node(
    r: &mut ByteReader<'_>,
    depth: usize,
    seen: &mut DecodeSeen,
) -> Result<Option<DockNode<String>>, CodecError> {
    if depth > MAX_DOCK_DEPTH {
        return Err(CodecError::DepthExceeded {
            max: MAX_DOCK_DEPTH,
        });
    }
    let tag = r.read_u8()?;
    match tag {
        TAG_EMPTY if depth == 0 => Ok(None),
        TAG_GROUP => {
            let raw_id = r.read_u32()?;
            if raw_id == 0 || raw_id == u32::MAX || !seen.groups.insert(raw_id) {
                return Err(CodecError::BadEnum {
                    ty: "DockGroupId",
                    raw: i64::from(raw_id),
                });
            }
            seen.max_g = seen.max_g.max(raw_id);
            let active = r.read_u32()? as usize;
            let remaining_budget = MAX_DECODE_PANELS.saturating_sub(seen.panels.len());
            let count = r.read_len(remaining_budget, MIN_PANEL_ENCODED_BYTES)?;
            if count == 0 {
                return Err(CodecError::BadEnum {
                    ty: "DockGroupPanelCount",
                    raw: 0,
                });
            }
            let mut panels = Vec::with_capacity(count);
            for _ in 0..count {
                let id = r.read_str(MAX_DECODE_STRING_BYTES)?.to_owned();
                let title = r.read_str(MAX_DECODE_STRING_BYTES)?.to_owned();
                let closable = r.read_bool()?;
                if !seen.panels.insert(id.clone()) {
                    return Err(CodecError::BadEnum {
                        ty: "DockPanelDuplicateId",
                        raw: panels.len() as i64,
                    });
                }
                panels.push(DockPanel {
                    id,
                    title,
                    closable,
                });
            }
            Ok(Some(DockNode::Group {
                id: DockGroupId(raw_id),
                active: active.min(panels.len() - 1),
                panels,
            }))
        }
        TAG_SPLIT => {
            let raw_id = r.read_u32()?;
            if raw_id == 0 || raw_id == u32::MAX || !seen.splits.insert(raw_id) {
                return Err(CodecError::BadEnum {
                    ty: "DockSplitId",
                    raw: i64::from(raw_id),
                });
            }
            seen.max_s = seen.max_s.max(raw_id);
            let raw_orient = r.read_u8()?;
            let orientation = match raw_orient {
                0 => Orientation::Horizontal,
                1 => Orientation::Vertical,
                _ => {
                    return Err(CodecError::BadEnum {
                        ty: "Orientation",
                        raw: i64::from(raw_orient),
                    });
                }
            };
            let ratio = clamp_ratio(r.read_f32()?);
            let first = decode_node(r, depth + 1, seen)?.ok_or(CodecError::BadEnum {
                ty: "DockSplitChild",
                raw: 0,
            })?;
            let second = decode_node(r, depth + 1, seen)?.ok_or(CodecError::BadEnum {
                ty: "DockSplitChild",
                raw: 0,
            })?;
            Ok(Some(DockNode::Split {
                id: DockSplitId(raw_id),
                orientation,
                ratio,
                first: Box::new(first),
                second: Box::new(second),
            }))
        }
        _ => Err(CodecError::BadEnum {
            ty: "DockNodeTag",
            raw: i64::from(tag),
        }),
    }
}
