//! Shared test fixtures and Rust `SceneReader::open()` validator mirroring
//! `nv::host::SceneReader::open()` for `nativeview-widgets-view`.

#![allow(dead_code)]

use minicbor::{Decode, Encode};
use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{
    Key64, NvLayoutRect, NvNodeRow, NvSceneView, SceneFact, SceneFactElem, SceneFactShape,
    NV_NODE_ROW_FLAG_LIVE, NV_RUNTIME_SCHEMA_HASH, NV_SCENE_FACT_MAX,
};
use nativeview_codec::{NvCodec, NvEncode};
use nativeview_rpc::{Action, Procedure};
use nativeview_store::{NodeId, NvTable};
use nativeview_tables::tables::{DebugId, TextContent, Visual};
use nativeview_toggle::Toggle;
use nativeview_view::{table_effect, Node, Text, View};
use nativeview_widgets::{
    widget_action, widget_rpc, ImageAccentMode, RpcWidgetIntent, WidgetConfigOption, WidgetDomain,
    WidgetReloadPolicy, WidgetTimelineEntry, WidgetTimelineMeta,
};
use nativeview_widgets_view::{
    use_widget_entry, widget_style, ViewWidgetProducer, WidgetActionCallExt,
};

pub struct RustSceneReader<'a> {
    pub view: &'a NvSceneView,
    pub rows: &'a [NvNodeRow],
    pub text_slab: &'a str,
    pub tables: &'a [NvTableView],
}

impl<'a> RustSceneReader<'a> {
    pub fn open(view: &'a NvSceneView) -> Result<Self, String> {
        if view.schema_hash != NV_RUNTIME_SCHEMA_HASH {
            return Err("schema_hash mismatch".into());
        }
        if view.scene_epoch == 0 {
            return Err("scene_epoch must be >= 1".into());
        }
        if view.paragraph_count != 0 || !view.node_to_paragraph.is_null() {
            return Err(
                "widget scenes must have paragraph_count == 0 and null node_to_paragraph".into(),
            );
        }

        let cap = view.node_capacity as usize;
        let rows = if cap == 0 {
            &[][..]
        } else {
            if view.rows.is_null() || view.rects.is_null() {
                return Err("null rows or rects slab".into());
            }
            if !(view.rows as usize).is_multiple_of(align_of::<NvNodeRow>())
                || !(view.rects as usize).is_multiple_of(align_of::<NvLayoutRect>())
            {
                return Err("misaligned rows or rects slab".into());
            }
            // SAFETY: validated non-null aligned `rows` slice for `cap` items.
            unsafe { core::slice::from_raw_parts(view.rows, cap) }
        };

        let text_slab = if view.text_slab_len == 0 {
            ""
        } else {
            if view.text_slab.is_null() {
                return Err("null text_slab".into());
            }
            // SAFETY: validated non-null `text_slab` slice for `text_slab_len` bytes.
            let bytes =
                unsafe { core::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
            core::str::from_utf8(bytes).map_err(|e| format!("invalid UTF-8 text_slab: {e}"))?
        };

        if view.children_slab_len > 0 && view.children_slab.is_null() {
            return Err("null children_slab".into());
        }

        let tables = if view.table_count == 0 {
            &[][..]
        } else {
            if view.tables.is_null() {
                return Err("null tables slab".into());
            }
            // SAFETY: validated non-null `tables` slice for `table_count` entries.
            unsafe { core::slice::from_raw_parts(view.tables, view.table_count as usize) }
        };
        for t in tables {
            if t.slot >= 128 {
                return Err(format!("invalid table slot {}", t.slot));
            }
            if t.row_count > 0 && t.words > 0 && t.rows.is_null() {
                return Err(format!("null rows slab on table slot {}", t.slot));
            }
            if t.row_index_dir_len > 0 && t.row_index_dir.is_null() {
                return Err(format!("null row_index_dir on table slot {}", t.slot));
            }
            if t.row_index_page_count > 0 && t.row_index_pages.is_null() {
                return Err(format!("null row_index_pages on table slot {}", t.slot));
            }
        }

        if view.fact_count > NV_SCENE_FACT_MAX || (view.fact_count > 0 && view.facts.is_null()) {
            return Err("invalid facts table header".into());
        }
        // SAFETY: validated non-null `facts` slice for `fact_count` entries.
        let facts = unsafe { core::slice::from_raw_parts(view.facts, view.fact_count as usize) };
        let mut seen = 0u32;
        for f in facts {
            let fact = SceneFact::ALL
                .into_iter()
                .find(|cand| cand.id() == f.fact_id.0)
                .ok_or_else(|| format!("unknown SceneFact 0x{:016x}", f.fact_id.0))?;
            let bit = 1u32 << (fact as usize);
            if seen & bit != 0 {
                return Err(format!("duplicate SceneFact {fact:?}"));
            }
            seen |= bit;
            let expected_count = match fact.shape() {
                SceneFactShape::PerNode => view.node_capacity,
                SceneFactShape::Scalar => 1,
            };
            if f.stride != fact.elem().stride() || f.count != expected_count {
                return Err(format!("bad shape for {fact:?}"));
            }
            if f.count > 0 && f.data.is_null() {
                return Err(format!("null data for {fact:?}"));
            }
            if f.count > 0 {
                let len = (f.count as usize) * (f.stride as usize);
                // SAFETY: validated non-null fact data slice.
                let bytes = unsafe { core::slice::from_raw_parts(f.data, len) };
                if let SceneFactElem::U8 { max } = fact.elem()
                    && bytes.iter().any(|&b| b > max)
                {
                    return Err(format!("out-of-range u8 in {fact:?}"));
                }
            }
        }
        let all_mask = u32::MAX >> (32 - SceneFact::ALL.len());
        if seen != all_mask {
            return Err("missing SceneFact entry".into());
        }

        Ok(Self {
            view,
            rows,
            text_slab,
            tables,
        })
    }

    pub fn find_table(&self, key: Key64) -> Option<&'a NvTableView> {
        let lo = key.0 as u32;
        let hi = (key.0 >> 32) as u32;
        self.tables.iter().find(|t| t.key_lo == lo && t.key_hi == hi)
    }

    pub fn table_row_words(&self, table: &'a NvTableView, node_idx: usize) -> Option<&'a [u32]> {
        if node_idx == 0 || node_idx >= self.rows.len() {
            return None;
        }
        if self.rows[node_idx].flags & NV_NODE_ROW_FLAG_LIVE == 0 {
            return None;
        }
        let row_idx = if table.row_index_dir.is_null() {
            node_idx
        } else {
            let dir_idx = node_idx >> NV_ROW_INDEX_PAGE_BITS;
            if dir_idx >= table.row_index_dir_len as usize {
                return None;
            }
            // SAFETY: `row_index_dir` has `row_index_dir_len` entries.
            let dir = unsafe {
                core::slice::from_raw_parts(table.row_index_dir, table.row_index_dir_len as usize)
            };
            let page = dir[dir_idx];
            if page == NV_ROW_INDEX_NO_PAGE || page >= table.row_index_page_count {
                return None;
            }
            let page_len = NV_ROW_INDEX_PAGE_LEN as usize;
            let total_entries = (table.row_index_page_count as usize) * page_len;
            // SAFETY: `row_index_pages` has `row_index_page_count * NV_ROW_INDEX_PAGE_LEN` entries.
            let pages = unsafe { core::slice::from_raw_parts(table.row_index_pages, total_entries) };
            let entry = pages[(page as usize) * page_len + (node_idx & (page_len - 1))];
            if entry == 0 {
                return None;
            }
            (entry - 1) as usize
        };
        if row_idx >= table.row_count as usize || table.words == 0 || table.rows.is_null() {
            return None;
        }
        let wpr = table.words as usize;
        // SAFETY: `table.rows` has `row_count * words` entries.
        let words =
            unsafe { core::slice::from_raw_parts(table.rows, table.row_count as usize * wpr) };
        Some(&words[row_idx * wpr..(row_idx + 1) * wpr])
    }

    pub fn all_texts(&self) -> Vec<&'a str> {
        let Some(tbl) = self.find_table(TextContent::DESC.key) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for idx in 1..self.rows.len() {
            if let Some(words) = self.table_row_words(tbl, idx) {
                let off = words[0] as usize;
                let len = words[1] as usize;
                if len > 0 && off + len <= self.text_slab.len() {
                    out.push(&self.text_slab[off..off + len]);
                }
            }
        }
        out
    }

    pub fn facts_count(&self) -> u32 {
        self.view.fact_count
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, NvCodec)]
pub struct TodoState {
    pub hour: u8,
    pub done: bool,
    pub completed_clicks: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub enum TodoOp {
    SetDone { id: u64, done: bool },
    Complete { id: u64 },
}

impl WidgetDomain for TodoState {
    type Op = TodoOp;

    fn apply(&mut self, op: &Self::Op) {
        match *op {
            TodoOp::SetDone { done, .. } => self.done = done,
            TodoOp::Complete { .. } => {
                self.done = true;
                self.completed_clicks += 1;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct CompleteTaskArgs {
    #[n(0)]
    pub id: u64,
    #[n(1)]
    pub done: bool,
}

pub struct CompleteTask;

impl Procedure for CompleteTask {
    const NAME: &'static str = "todos.v1.complete_task";
    type Effect = Action;
    type Args = CompleteTaskArgs;
    type Output = bool;
    type Error = String;
}

#[widget_action(name = "todos.v1.set_done", reload = "todos")]
pub fn set_todo_done(todo_id: u64, #[toggle_value] done: bool) -> TodoOp {
    TodoOp::SetDone { id: todo_id, done }
}

#[widget_action(name = "todos.v1.quick_complete", reload = "todos")]
pub fn quick_complete(todo_id: u64) -> TodoOp {
    TodoOp::Complete { id: todo_id }
}

#[widget_rpc(procedure = CompleteTask, reload = "todos")]
pub fn complete_task_rpc(id: u64) -> RpcWidgetIntent<CompleteTask, TodoOp> {
    RpcWidgetIntent::new(CompleteTaskArgs { id, done: true }).optimistic(TodoOp::Complete { id })
}

pub fn todo_widget_root() -> impl View {
    let entry = use_widget_entry();
    Node::new()
        .with(
            widget_style()
                .accentable()
                .privacy_sensitive()
                .container_relative_shape()
                .image_accent_mode(ImageAccentMode::Accented),
        )
        .with(nativeview_view::table_fn(|tx, n| {
            tx.edit::<Visual>(n).opacity(1.0);
        }))
        .child(Text(move || {
            let state: TodoState = entry.with(|s| s.decode_state().unwrap_or_default());
            format!("Hour {:02}:00", state.hour)
        }))
        .child(
            Node::new()
                .with(table_effect(
                    move || {
                        let state: TodoState = entry.with(|s| s.decode_state().unwrap_or_default());
                        state.done
                    },
                    |tx, n, checked| {
                        tx.edit::<Toggle>(n).checked(*checked);
                    },
                ))
                .with(set_todo_done(42).into_modifier())
                .child(Text("Ship widgets")),
        )
        .child(
            Node::new()
                .with(complete_task_rpc(43).into_modifier())
                .child(Text("Complete")),
        )
}

pub fn make_todo_producer() -> ViewWidgetProducer {
    ViewWidgetProducer::builder()
        .widget("todos", todo_widget_root, |_family, _cfg| {
            let entries = (0..24u8)
                .map(|hour| WidgetTimelineEntry {
                    effective_epoch_s: 1_700_000_000 + i64::from(hour) * 3600,
                    relevance_score: if hour == 9 { 1.0 } else { 0.5 },
                    state_bytes: TodoState {
                        hour,
                        done: hour % 2 == 1,
                        completed_clicks: 0,
                    }
                    .encode_to_vec()
                    .expect("encode state"),
                })
                .collect();
            Ok(WidgetTimelineMeta {
                entries,
                reload_policy: WidgetReloadPolicy::AtEnd,
            })
        })
        .with_config_options("todos", |query| {
            let mut opts = vec![
                WidgetConfigOption {
                    id: "inbox".into(),
                    title: "Inbox".into(),
                    subtitle: Some("All tasks".into()),
                },
                WidgetConfigOption {
                    id: "today".into(),
                    title: "Today".into(),
                    subtitle: None,
                },
            ];
            if !query.is_empty() {
                let q = query.as_bytes();
                opts.retain(|o| {
                    o.title
                        .as_bytes()
                        .windows(q.len())
                        .any(|w| w.eq_ignore_ascii_case(q))
                });
            }
            Ok(opts)
        })
        .build()
}

pub fn find_node_by_test_id(store: &nativeview_store::NodeStore, target: &str) -> Option<NodeId> {
    for (idx, row) in store.node_rows().iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let id = NodeId::new(idx as u32, row.generation);
        if store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == target)
        {
            return Some(id);
        }
    }
    None
}
