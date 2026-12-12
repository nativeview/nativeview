//! Router node metadata tracking and route parameter / snapshot inspection (`devtools` feature).

use std::cell::RefCell;

use nativeview_abi::NodeId;
use nativeview_store::NodeStore;
use nativeview_tables::tables::{Accessibility, DebugId};

use crate::query::QueryParams;
use crate::route::{__private::match_route_pattern, Routable};
use crate::stack::RouteEntry;

use super::events::RouterHistoryEvent;

/// Role of a `NodeStore` node annotated or tracked by the router.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RouterNodeKind {
    /// Active route outlet root node rendered by [`crate::Outlet`].
    Outlet,
    /// Pressable navigation link rendered by [`crate::Link`].
    Link,
    /// Modal overlay dialog container rendered by [`crate::ModalHost`].
    Modal,
}

impl RouterNodeKind {
    /// Returns a human-readable label for inspector panels.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Outlet => "Outlet",
            Self::Link => "Link",
            Self::Modal => "Modal",
        }
    }
}

/// Metadata associated with a tracked or `test_id`-annotated router node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouterNodeMeta {
    /// Router component role (`Outlet`, `Link`, or `Modal`).
    pub kind: RouterNodeKind,
    /// Optional target or matched path attached to this node (e.g. a `Link` destination).
    pub target_path: Option<String>,
    /// Optional `DebugId::test_id` observed on the node.
    pub test_id: Option<String>,
}

thread_local! {
    static ROUTER_NODE_REGISTRY: RefCell<Vec<(NodeId, RouterNodeMeta)>> = const { RefCell::new(Vec::new()) };
}

/// Registers a mounted router [`NodeId`] (`Outlet`, `Link`, or `ModalHost`) on the current UI
/// thread so DevTools `Elements` displays router metadata when the node is selected.
pub fn track_router_node(node_id: NodeId, kind: RouterNodeKind, target_path: Option<String>) {
    if node_id.is_null() {
        return;
    }
    ROUTER_NODE_REGISTRY.with(|cell| {
        let mut reg = cell.borrow_mut();
        if let Some((_, existing)) = reg.iter_mut().find(|(id, _)| *id == node_id) {
            existing.kind = kind;
            existing.target_path = target_path;
        } else {
            reg.push((
                node_id,
                RouterNodeMeta {
                    kind,
                    target_path,
                    test_id: None,
                },
            ));
        }
    });
}

/// Removes a previously tracked router [`NodeId`] from the current UI thread's registry.
pub fn untrack_router_node(node_id: NodeId) {
    ROUTER_NODE_REGISTRY.with(|cell| {
        cell.borrow_mut().retain(|(id, _)| *id != node_id);
    });
}

pub(crate) fn inspect_router_node(
    node_id: NodeId,
    store: &NodeStore,
    local_tracked: &[(NodeId, RouterNodeMeta)],
) -> Option<RouterNodeMeta> {
    let tid = store
        .try_row::<DebugId>(node_id)
        .map(|d| d.test_id().to_owned())
        .filter(|s| !s.is_empty());

    if let Some((_, meta)) = local_tracked.iter().find(|(id, _)| *id == node_id) {
        let mut out = meta.clone();
        if out.test_id.is_none() {
            out.test_id = tid;
        }
        return Some(out);
    }

    let from_global = ROUTER_NODE_REGISTRY.with(|cell| {
        cell.borrow()
            .iter()
            .find(|(id, _)| *id == node_id)
            .map(|(_, m)| m.clone())
    });
    if let Some(mut meta) = from_global {
        if meta.test_id.is_none() {
            meta.test_id = tid;
        }
        return Some(meta);
    }

    let test_id = tid?;
    classify_router_test_id(&test_id, store, node_id)
}

fn classify_router_test_id(
    test_id: &str,
    store: &NodeStore,
    node_id: NodeId,
) -> Option<RouterNodeMeta> {
    let (kind, rest) = if let Some(r) = test_id
        .strip_prefix("nv-router-outlet")
        .or_else(|| test_id.strip_prefix("nv.router.outlet"))
        .or_else(|| test_id.strip_prefix("router-outlet"))
    {
        (RouterNodeKind::Outlet, r)
    } else if let Some(r) = test_id
        .strip_prefix("nv-router-link")
        .or_else(|| test_id.strip_prefix("nv.router.link"))
        .or_else(|| test_id.strip_prefix("router-link"))
    {
        (RouterNodeKind::Link, r)
    } else if let Some(r) = test_id
        .strip_prefix("nv-router-modal")
        .or_else(|| test_id.strip_prefix("nv.router.modal"))
        .or_else(|| test_id.strip_prefix("router-modal"))
    {
        (RouterNodeKind::Modal, r)
    } else {
        let r = test_id
            .strip_prefix("nv-router-")
            .or_else(|| test_id.strip_prefix("nv.router."))
            .or_else(|| test_id.strip_prefix("router:"))?;
        let kind = if r.contains("link") {
            RouterNodeKind::Link
        } else if r.contains("modal") {
            RouterNodeKind::Modal
        } else {
            RouterNodeKind::Outlet
        };
        (kind, r)
    };

    let target_from_tid = rest
        .strip_prefix(':')
        .or_else(|| rest.strip_prefix('='))
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let target_path = target_from_tid.or_else(|| {
        if kind == RouterNodeKind::Link {
            store
                .try_row::<Accessibility>(node_id)
                .map(|a| a.hint())
                .filter(|h| h.starts_with('/'))
                .map(str::to_owned)
        } else {
            None
        }
    });

    Some(RouterNodeMeta {
        kind,
        target_path,
        test_id: Some(test_id.to_owned()),
    })
}

/// Parsed details for the active route shown in the Current Route card and headless snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteDetails {
    /// Canonical route URI returned by `Routable::to_path`.
    pub full_path: String,
    /// Path component before `?query` and `#fragment`.
    pub clean_path: String,
    /// Optional static route title from `Routable::title`.
    pub title: Option<String>,
    /// Route enum variant name parsed from `Debug`.
    pub variant: String,
    /// Optional static route pattern from `Routable::route_pattern`.
    pub pattern: Option<String>,
    /// Named dynamic path parameters (`:param` / `*wildcard`).
    pub path_params: Vec<(String, String)>,
    /// Decoded query parameters (`?k=v`).
    pub query_params: Vec<(String, String)>,
    /// Optional decoded `#fragment`.
    pub fragment: Option<String>,
}

/// One entry in the router's history stack snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntrySnapshot {
    /// Zero-based index inside `RouterState::entries()`.
    pub index: usize,
    /// Unique monotonic route entry identifier.
    pub entry_id: u64,
    /// Canonical URI path.
    pub path: String,
    /// Optional static title.
    pub title: Option<String>,
    /// Enum variant name.
    pub variant: String,
    /// `true` for the active cursor entry.
    pub active: bool,
}

/// One entry in the router's modal overlay stack snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModalEntrySnapshot {
    /// Zero-based index inside `modals()` (`0` = bottom, `len - 1` = top-most).
    pub index: usize,
    /// Unique monotonic route entry identifier.
    pub entry_id: u64,
    /// Canonical URI path.
    pub path: String,
    /// Optional static title.
    pub title: Option<String>,
    /// Enum variant name.
    pub variant: String,
}

/// Optional active tab metadata when backed by [`crate::TabRouterState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabInfoSnapshot {
    /// Zero-based active tab index.
    pub active_index: usize,
    /// Wire tab identifier string.
    pub active_id: String,
    /// Total registered tab count.
    pub tab_count: usize,
}

/// Immutable UI/headless snapshot of live router state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouterSnapshotData {
    /// Inspected active main-stack route details.
    pub route: RouteDetails,
    /// Active cursor index in `history`.
    pub cursor: usize,
    /// Active stack depth (`cursor + 1`).
    pub depth: usize,
    /// Whether back navigation is currently possible.
    pub can_go_back: bool,
    /// Whether forward navigation is currently possible.
    pub can_go_forward: bool,
    /// Full history stack including back, active, and forward entries.
    pub history: Vec<HistoryEntrySnapshot>,
    /// Active modal overlay stack (bottom to top).
    pub modals: Vec<ModalEntrySnapshot>,
    /// Bounded navigation & guard event log (oldest to newest).
    pub events: Vec<RouterHistoryEvent>,
    /// Optional multi-tab metadata when backed by [`crate::TabRouterState`].
    pub tab_info: Option<TabInfoSnapshot>,
}

pub(crate) fn inspect_route<R: Routable>(route: &R) -> RouteDetails {
    let full_path = route.to_path();
    let (clean_path, query) = QueryParams::from_uri(&full_path)
        .map(|(p, q)| (p.to_owned(), q))
        .unwrap_or_else(|_| (full_path.clone(), QueryParams::new()));
    let title = route.title().map(str::to_owned);
    let pattern = route.route_pattern().map(str::to_owned);
    let debug_repr = format!("{route:?}");
    let variant = extract_variant_name(&debug_repr);
    let query_params: Vec<(String, String)> = query
        .iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let fragment = query.fragment().map(str::to_owned);

    let path_params = if let Some(pat) = route.route_pattern() {
        match_route_pattern(pat, &clean_path)
            .map(|m| {
                m.params()
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.clone()))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        extract_debug_struct_params(&debug_repr, &query_params, fragment.as_deref())
    };

    RouteDetails {
        full_path,
        clean_path,
        title,
        variant,
        pattern,
        path_params,
        query_params,
        fragment,
    }
}

pub(crate) fn build_snapshot<R: Routable>(
    entries: &[RouteEntry<R>],
    cursor: usize,
    modals: &[RouteEntry<R>],
    events: Vec<RouterHistoryEvent>,
    tab_info: Option<TabInfoSnapshot>,
) -> RouterSnapshotData {
    let active_entry = &entries[cursor];
    let route = inspect_route(&active_entry.route);
    let history = entries
        .iter()
        .enumerate()
        .map(|(index, e)| HistoryEntrySnapshot {
            index,
            entry_id: e.entry_id,
            path: e.route.to_path(),
            title: e.route.title().map(str::to_owned),
            variant: extract_variant_name(&format!("{:?}", e.route)),
            active: index == cursor,
        })
        .collect();
    let modal_snaps = modals
        .iter()
        .enumerate()
        .map(|(index, e)| ModalEntrySnapshot {
            index,
            entry_id: e.entry_id,
            path: e.route.to_path(),
            title: e.route.title().map(str::to_owned),
            variant: extract_variant_name(&format!("{:?}", e.route)),
        })
        .collect();
    RouterSnapshotData {
        route,
        cursor,
        depth: cursor + 1,
        can_go_back: cursor > 0,
        can_go_forward: cursor + 1 < entries.len(),
        history,
        modals: modal_snaps,
        events,
        tab_info,
    }
}

fn extract_variant_name(debug_repr: &str) -> String {
    let end = debug_repr
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(debug_repr.len());
    let name = &debug_repr[..end];
    if name.is_empty() {
        debug_repr.to_owned()
    } else {
        name.to_owned()
    }
}

fn extract_debug_struct_params(
    debug_repr: &str,
    query_params: &[(String, String)],
    fragment: Option<&str>,
) -> Vec<(String, String)> {
    let Some(start) = debug_repr.find('{') else {
        return Vec::new();
    };
    let Some(end) = debug_repr.rfind('}') else {
        return Vec::new();
    };
    if end <= start + 1 {
        return Vec::new();
    }
    let body = debug_repr[start + 1..end].trim();
    if body.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for part in split_top_level_commas(body) {
        let Some((k, raw_v)) = part.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = raw_v.trim();
        if val == "None" || query_params.iter().any(|(qk, _)| qk == key) {
            continue;
        }
        let cleaned = strip_debug_quotes(val);
        if fragment.is_some_and(|f| f == cleaned) {
            continue;
        }
        out.push((key.to_owned(), cleaned.to_owned()));
    }
    out
}

fn split_top_level_commas(input: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut in_quotes = false;
    let mut escape = false;
    let mut start = 0usize;
    for (idx, ch) in input.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escape = true,
            '"' => in_quotes = !in_quotes,
            '(' | '[' | '{' if !in_quotes => depth += 1,
            ')' | ']' | '}' if !in_quotes => depth = depth.saturating_sub(1),
            ',' if !in_quotes && depth == 0 => {
                parts.push(&input[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    if start < input.len() {
        parts.push(&input[start..]);
    }
    parts
}

fn strip_debug_quotes(s: &str) -> &str {
    let s = s
        .strip_prefix("Some(")
        .and_then(|inner| inner.strip_suffix(')'))
        .unwrap_or(s);
    s.strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(s)
}
