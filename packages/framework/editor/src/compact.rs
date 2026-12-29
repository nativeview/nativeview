//! Compaction and late-joiner missing-text queries for [`Editor`].

use std::collections::{BTreeMap, HashMap, HashSet};

use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{OpId, VersionVector};
use nativeview_sync::{DocCompactionStats, StateKey, SyncDoc};

use crate::editor::Editor;
use crate::log::{self, Change, SegmentId};
use crate::replace::joined;

/// Space reclaimed by [`Editor::compact`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditorCompactionStats {
    /// Underlying text and RGA tombstone compaction stats from [`SyncDoc::compact`].
    pub doc: DocCompactionStats,
    /// Superseded or permanently disabled structure log entries pruned from the log.
    pub pruned_log_entries: usize,
}

impl Editor {
    /// Character spans in currently open passages whose deleted text is missing locally (for
    /// example on a late joiner). Pass each `(key, spans)` directly to
    /// [`nativeview_sync::SyncClient::request_text`].
    pub fn missing_text(&self, doc: &SyncDoc) -> Vec<(StateKey, Vec<IdSpan>)> {
        self.with_structure(doc, |structure| {
            let mut by_key: BTreeMap<StateKey, Vec<IdSpan>> = BTreeMap::new();
            for block in &structure.blocks {
                for open in &block.open {
                    for version in &open.versions {
                        for (text_key, spans) in version.chars() {
                            if let Some(seq) = doc.read_text(text_key) {
                                let missing = seq.missing_text_in(spans);
                                if !missing.is_empty() {
                                    by_key.entry(text_key).or_default().extend(missing);
                                }
                            }
                        }
                    }
                }
            }
            by_key
                .into_iter()
                .map(|(k, mut spans)| {
                    spans.sort_unstable_by_key(|s| (s.id.peer.0, s.id.seq));
                    (k, joined(spans))
                })
                .filter(|(_, spans)| !spans.is_empty())
                .collect()
        })
    }

    /// Compacts causally stable superseded structure log entries together with all underlying
    /// text and RGA tombstones once every known peer has observed `stable` and the local undo
    /// barrier has cleared.
    pub fn compact(
        &mut self,
        doc: &mut SyncDoc,
        stable: &VersionVector,
    ) -> EditorCompactionStats {
        if self.has_history() {
            return EditorCompactionStats::default();
        }
        let key = self.key();
        let (logged, _) = log::read(doc, key);
        let mut latest_kind: HashMap<SegmentId, OpId> = HashMap::new();
        let mut latest_attr: HashMap<(SegmentId, u16), OpId> = HashMap::new();
        let mut latest_join_part: HashMap<SegmentId, OpId> = HashMap::new();
        let mut latest_hide: HashMap<SegmentId, OpId> = HashMap::new();
        let mut referenced: HashSet<OpId> = HashSet::new();

        for item in &logged {
            if let Some(g) = item.entry.group {
                referenced.insert(g.into());
            }
            match &item.entry.change {
                Change::Choose { place, version, .. } => {
                    referenced.insert((*place).into());
                    if let Some(v) = version {
                        referenced.insert((*v).into());
                    }
                }
                Change::Beside { entry, .. } => {
                    referenced.insert((*entry).into());
                }
                _ => {}
            }
        }

        let mut prune: Vec<OpId> = Vec::new();
        for item in &logged {
            let op_id: OpId = item.order.1.into();
            if item.proposed || referenced.contains(&op_id) {
                continue;
            }
            if !item.is_on() {
                let standing = doc.standing_says(key, op_id);
                if !matches!(
                    item.entry.change,
                    Change::New { .. }
                        | Change::Put { .. }
                        | Change::Replace { .. }
                        | Change::Choose { .. }
                        | Change::Beside { .. }
                ) && stable.contains(op_id)
                    && !standing.is_empty()
                    && standing.iter().all(|&s| stable.contains(s))
                {
                    prune.push(op_id);
                }
                continue;
            }
            if !stable.contains(op_id) {
                continue;
            }
            match &item.entry.change {
                Change::Kind { segment, .. } => {
                    if let Some(prev) = latest_kind.insert(*segment, op_id) {
                        prune.push(prev);
                    }
                }
                Change::Attribute { segment, name, .. } => {
                    if let Some(prev) = latest_attr.insert((*segment, *name), op_id) {
                        prune.push(prev);
                    }
                }
                Change::Join { segment, .. } | Change::Part { segment } => {
                    if let Some(prev) = latest_join_part.insert(*segment, op_id) {
                        prune.push(prev);
                    }
                }
                Change::Hide { segment, .. } => {
                    if let Some(prev) = latest_hide.insert(*segment, op_id) {
                        prune.push(prev);
                    }
                }
                _ => {}
            }
        }

        let pruned_log_entries = if prune.is_empty() {
            0
        } else {
            doc.compact_rga_entries(key, &prune, stable)
        };
        let doc_stats = doc.compact(stable);
        if pruned_log_entries > 0 {
            self.clear_cache();
        }
        EditorCompactionStats {
            doc: doc_stats,
            pruned_log_entries,
        }
    }
}
