//! Zero-flicker top-down positional (structural) SSR hydration over `NodeStore`.
//!
//! One pairing algorithm (`pair_ssr_dom`) walks the client's first committed `NodeStore` tree and
//! an SSR element tree in lockstep — the live browser DOM after atomic Declarative Shadow DOM
//! promotion (`hydrate_wasm`) or a parsed native HTML simulation (`hydrate_native`). Matching tags
//! adopt the SSR element under the client's (possibly shifted) `NodeId`; diverging subtrees are
//! reported as structured [`HydrationMismatch`]es and rebuilt. Adopted form controls go through 3-way
//! `PreferLocal` reconciliation, and pre-hydration events are remapped from SSR to client IDs.

#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))] pub(crate) mod native;
#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))] pub(crate) mod native_parse;
#[cfg(all(test, feature = "hydrate", feature = "ssr", not(target_arch = "wasm32")))] mod tests;
#[cfg(target_arch = "wasm32")] pub(crate) mod wasm;

#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
use std::rc::Rc;

#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
use nativeview_abi::hash::HashMap;
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
use nativeview_abi::{InteractionEvent, TimestampUs};
use nativeview_abi::NodeId;
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
use nativeview_tables::tables::Interaction;
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
use nativeview_store::NodeStore;

use crate::event_replay::CapturedPreHydrationEvent;
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
use crate::event_replay::{drain_valid_pre_hydration_events, push_pre_hydration_event};
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
use crate::events::WebEventState;
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
use crate::table_system::WebTableRegistry;
use crate::WebBackend;

/// `classList.add` appends tokens to the server's normalized list. Only a complete, matching
/// token prefix is a trustworthy baseline for the first diff. Hash each byte once even if a
/// component replaced the list or the marker is stale.
#[cfg(any(target_arch = "wasm32", test))]
fn server_class_prefix(classes: &str, hash: u64) -> Option<&str> {
    let mut hasher = nativeview_abi::Xxh64Hasher::new(0);
    let mut start = 0;
    let boundaries = classes.match_indices(|c: char| c.is_ascii_whitespace()).map(|(i, _)| i);
    for end in boundaries.chain([classes.len()]) {
        hasher.update(&classes.as_bytes()[start..end]);
        if hasher.digest() == hash {
            return Some(&classes[..end]);
        }
        start = end;
    }
    None
}

/// Structured divergence between an SSR element and the client's committed tree. A missing SSR
/// element reports `actual_tag == "<missing>"`; an excess SSR element reports `expected_tag == ""`
/// under its parent's `node_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HydrationMismatch {
    /// Client [`NodeId`] where the structural mismatch was detected.
    pub node_id: NodeId,
    /// Expected HTML tag resolved from the client `NodeStore`.
    pub expected_tag: String,
    /// Actual tag found in the SSR DOM (`"<missing>"` when absent).
    pub actual_tag: String,
}

/// Telemetry report emitted during SSR hydration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HydrationReport {
    /// `true` once a hydration pass has run on this backend.
    pub hydrated: bool,
    /// Count of SSR DOM elements adopted in place without replacement.
    pub adopted_nodes: u32,
    /// Count of mismatched or missing nodes replaced during hydration.
    pub replaced_nodes: u32,
    /// Count of pre-existing SSR CSS rules reused without re-insertion.
    pub reused_css_rules: u32,
    /// Count of pre-hydration user events replayed after hydration.
    pub replayed_events: u32,
    /// Count of dirty form controls reconciled via 3-way `PreferLocal` merge.
    pub reconciled_dirty_controls: u32,
    /// Expected XXH64 structural root hash read from `data-nv-ssr-hash`, if present.
    pub expected_root_hash: Option<u64>,
    /// Detailed list of any structural mismatches encountered.
    pub mismatches: Vec<HydrationMismatch>,
}

impl HydrationReport {
    /// Returns `true` when hydration adopted every node cleanly with zero mismatches or replacements.
    #[inline]
    pub fn is_clean(&self) -> bool {
        self.replaced_nodes == 0 && self.mismatches.is_empty()
    }

    /// Starts a hydration report from seeded SSR CSS hashes and the SSR root's
    /// `data-nv-ssr-hash` (16 hex digits).
    #[cfg(any(target_arch = "wasm32", feature = "ssr"))]
    pub(crate) fn begin(seeded_rules: usize, root_hash_hex: Option<&str>) -> Self {
        Self {
            hydrated: true,
            reused_css_rules: u32::try_from(seeded_rules).unwrap_or(u32::MAX),
            expected_root_hash: root_hash_hex.and_then(|h| u64::from_str_radix(h, 16).ok()),
            ..Self::default()
        }
    }
}

/// SSR baseline (`base`) and pre-hydration DOM value (`local`) of an adopted form control.
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HydratedControlState {
    pub(crate) base: String,
    pub(crate) local: String,
}

/// One `<option>` in a `<select>`'s list of options (a direct child, or a child of a direct
/// `<optgroup>` child), as authored in SSR markup.
#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SsrOptionElement {
    /// `[selected]` (`defaultSelected`).
    pub(crate) selected: bool,
    /// `[disabled]` on the option or on its parent `<optgroup>`.
    pub(crate) disabled: bool,
    /// `value` attribute, else the option's text content.
    pub(crate) value: Option<String>,
    pub(crate) text: String,
}

/// HTML "rules for parsing non-negative integers" as browsers apply them to `<select size>`:
/// leading ASCII whitespace and one `+` / `-` sign are skipped, leading digits are read and
/// trailing garbage (`3px`, `3 x`, `1.9`) is ignored. No digits, a negative value, or `u32`
/// overflow is a parse error (Chrome: `size="4294967296"` renders a drop-down).
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
fn parse_non_negative_u32(s: &str) -> Option<u32> {
    let s = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, rest) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 {
        return None;
    }
    let mut n: u32 = 0;
    for b in rest[..digits].bytes() {
        n = n.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
    }
    (!negative || n == 0).then_some(n)
}

/// Whether `<select size>` implies display size 1 (`size` absent, invalid, `0`, or `1`).
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
#[inline]
pub(crate) fn listbox_display_size_is_one(size: Option<&str>) -> bool {
    size.and_then(parse_non_negative_u32).is_none_or(|n| n <= 1)
}

/// Strips leading/trailing ASCII whitespace and collapses internal runs to a single space
/// (`HTMLOptionElement.value` text fallback) without intermediate `Vec` allocations.
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
pub(crate) fn collapse_ascii_whitespace(s: &str) -> String {
    let trimmed = s.trim_matches(|c: char| c.is_ascii_whitespace());
    if trimmed.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(trimmed.len());
    for word in trimmed.split_ascii_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// `select.value` implied by SSR markup alone (the HTML selectedness setting algorithm): the
/// first `[selected]` option for `multiple`; otherwise the last `[selected]` one, else the first
/// enabled option when the display size is 1 (`size` absent, invalid, `0`, or `1`).
#[cfg(all(not(target_arch = "wasm32"), feature = "ssr"))]
pub(crate) fn ssr_listbox_base_value(
    options: &[SsrOptionElement],
    multiple: bool,
    size: Option<&str>,
) -> String {
    let display_size_one = listbox_display_size_is_one(size);
    let chosen = if multiple {
        options.iter().find(|o| o.selected)
    } else {
        options.iter().rev().find(|o| o.selected).or_else(|| {
            display_size_one
                .then(|| options.iter().find(|o| !o.disabled))
                .flatten()
        })
    };
    chosen.map_or_else(String::new, |o| match &o.value {
        Some(v) => v.clone(),
        // `option.value` falls back to the text with ASCII whitespace stripped and collapsed.
        None => collapse_ascii_whitespace(&o.text),
    })
}

/// Read-only view of an SSR-rendered element tree (live browser DOM or parsed native HTML).
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
pub(crate) trait SsrDomTree {
    type El: Clone;
    /// Tag name for mismatch reports.
    fn tag(&self, el: &Self::El) -> String;
    /// The headless HTML parser normalizes names. The live DOM also knows the namespace.
    fn matches_tag(&self, el: &Self::El, expected: &str, _ns: Option<&str>) -> bool {
        self.tag(el).eq_ignore_ascii_case(expected)
    }
    /// Parsed `data-nv-id` assigned by the server.
    fn ssr_id(&self, el: &Self::El) -> Option<NodeId>;
    /// Ordered UI element children (excluding `<style>`, `<script>`, `<template>`, DSD hosts).
    /// `None` means the server supplied opaque plugin markup instead of UI children.
    fn ui_children(&self, el: &Self::El) -> Option<Vec<Self::El>>;
    /// SSR baseline + current value of a form control element.
    fn control_state(&self, el: &Self::El, tag: &str) -> HydratedControlState;
}

/// Result of pairing one SSR element tree against the first hydrated commit.
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
pub(crate) struct HydrationPairing<El> {
    /// `(client node, SSR element)` pairs adopted in place.
    pub(crate) adopted: Vec<(NodeId, El)>,
    /// Stale SSR elements (excess siblings and tag-mismatched subtrees) to discard.
    pub(crate) stale: Vec<El>,
    /// Adopted elements whose server-only markup must be cleared before live sync.
    pub(crate) released: Vec<El>,
    pub(crate) pass: HydrationPass,
}

/// Per-commit hydration outcome consumed by [`WebBackend::finish_hydration`].
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
#[derive(Default)]
pub(crate) struct HydrationPass {
    /// SSR `data-nv-id` -> client `NodeId`.
    pub(crate) remap: HashMap<NodeId, NodeId>,
    pub(crate) controls: Vec<(NodeId, HydratedControlState)>,
}

/// Top-down positional pairing of `root` against `store` starting at `NodeId::ROOT`.
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
pub(crate) fn pair_ssr_dom<T: SsrDomTree>(
    tree: &T,
    root: T::El,
    store: &NodeStore,
    registry: &WebTableRegistry,
    id_scope: Option<&str>,
    report: &mut HydrationReport,
) -> HydrationPairing<T::El> {
    let mut out = HydrationPairing { adopted: Vec::new(), stale: Vec::new(), released: Vec::new(), pass: HydrationPass::default() };
    let mut stack = vec![(NodeId::ROOT, root)];
    let mut inner_probe = String::new();
    while let Some((node, el)) = stack.pop() {
        if !store.is_live(node) {
            continue;
        }
        let (expected, ns) = registry.resolve_tag(store, node);
        if !tree.matches_tag(&el, expected, ns) {
            let actual = tree.tag(&el);
            report.replaced_nodes += 1;
            report.mismatches.push(HydrationMismatch { node_id: node, expected_tag: expected.to_owned(), actual_tag: actual });
            out.stale.push(el);
            continue;
        }
        report.adopted_nodes += 1;
        if let Some(ssr_id) = tree.ssr_id(&el) {
            out.pass.remap.insert(ssr_id, node);
        }
        if registry.has_value_control_on(store, node) {
            out.pass.controls.push((node, tree.control_state(&el, expected)));
        }
        let void_tag = crate::html::is_void_html_tag(expected);
        let inner_mask = registry.active_mask(store, node) & registry.ssr_inner_mask();
        let owns_inner = !void_tag && inner_mask != 0 && registry.find_map_in_mask(inner_mask, |sys| {
            inner_probe.clear();
            sys.write_ssr_inner(store, node, id_scope, &mut inner_probe).then_some(())
        }).is_some();
        if void_tag || registry.owns_children(store, node) || owns_inner {
            out.adopted.push((node, el));
            continue;
        }
        let kids = store.children(node);
        // A leaf's element children without `data-nv-id` are plugin-owned inner content.
        let dom_kids: Vec<T::El> = tree
            .ui_children(&el)
            .unwrap_or_else(|| {
                out.released.push(el.clone());
                Vec::new()
            })
            .into_iter()
            .filter(|c| !kids.is_empty() || tree.ssr_id(c).is_some())
            .collect();
        let paired = kids.len().min(dom_kids.len());
        for &missing in &kids[paired..] {
            report.replaced_nodes += 1;
            report.mismatches.push(HydrationMismatch {
                node_id: missing, expected_tag: registry.resolve_tag(store, missing).0.to_owned(), actual_tag: "<missing>".to_owned(),
            });
        }
        let mut dom_kids = dom_kids.into_iter();
        let pairs: Vec<(NodeId, T::El)> = kids.iter().copied().zip(dom_kids.by_ref()).collect();
        for extra in dom_kids {
            report.mismatches.push(HydrationMismatch { node_id: node, expected_tag: String::new(), actual_tag: tree.tag(&extra) });
            out.stale.push(extra);
        }
        stack.extend(pairs.into_iter().rev());
        out.adopted.push((node, el));
    }
    out
}

/// 3-way `PreferLocal` merge between SSR `base`, pre-hydration DOM `local`, and client `incoming`.
///
/// Preserves `local` whenever the user edited the control before hydration (`local != base`),
/// emitting an upstream change when `local != incoming`; otherwise adopts `incoming` with zero
/// upstream event.
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
#[inline]
pub(crate) fn reconcile_control_value<'a>(
    base: &str,
    local: &'a str,
    incoming: &'a str,
) -> (&'a str, bool) {
    if local != base {
        (local, local != incoming)
    } else {
        (incoming, false)
    }
}

#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
fn remap_pre_hydration_event(
    ev: CapturedPreHydrationEvent,
    remap: &HashMap<NodeId, NodeId>,
) -> Option<CapturedPreHydrationEvent> {
    let old = ev.node_id();
    let new_id = match remap.get(&old) {
        Some(&mapped) => mapped,
        None if old == NodeId::ROOT => old,
        None => return None,
    };
    Some(ev.with_node_id(new_id))
}

impl WebBackend {
    /// Returns the telemetry [`HydrationReport`] recorded by the most recent hydration pass.
    #[inline]
    pub fn hydration_report(&self) -> &HydrationReport {
        &self.hydration_report
    }

    /// Queues captured pre-hydration events, remapped from SSR to client IDs and replayed after
    /// the next commit (on `wasm32`, `hydrate_into` drains `window.__nvReplayDrain()` itself).
    pub fn queue_pre_hydration_events(&mut self, events: Vec<CapturedPreHydrationEvent>) {
        self.pre_hydration_events.extend(events);
    }

    /// Completes a commit: 3-way `PreferLocal` reconciliation of adopted form controls (their
    /// `TextChange` events are enqueued BEFORE replayed actions so typed input reaches app state
    /// first), then ID-remapped pre-hydration event replay.
    #[cfg(any(target_arch = "wasm32", feature = "ssr"))]
    pub(crate) fn finish_hydration(&mut self, store: &NodeStore, pass: Option<HydrationPass>) {
        let pending = Rc::clone(&self.pending_events);
        let mut events = pending.borrow_mut();
        let surface_id = self.surface_id.get();
        let remap = pass.as_ref().map(|p| &p.remap);
        for (node, ctrl) in pass.as_ref().map_or(&[][..], |p| &p.controls[..]) {
            let Some(incoming) = self.table_registry().control_value(store, *node) else {
                continue;
            };
            let (resolved, emit_upstream) =
                reconcile_control_value(&ctrl.base, &ctrl.local, incoming);
            self.write_hydrated_control(*node, resolved);
            self.table_registry().on_hydrated_control(
                store,
                *node,
                resolved,
                emit_upstream,
                surface_id,
                &mut events,
            );
            if emit_upstream {
                self.hydration_report.reconciled_dirty_controls += 1;
            }
        }

        if !self.pre_hydration_events.is_empty() {
            let drained = std::mem::take(&mut self.pre_hydration_events);
            // Captured events carry SSR `data-nv-id`s: without this commit's pairing remap
            // (no SSR root, or hydration already completed) they would hit unrelated client
            // nodes, so they are discarded instead of replayed raw.
            let remapped: Vec<CapturedPreHydrationEvent> = remap.map_or_else(Vec::new, |map| {
                drained
                    .into_iter()
                    .filter_map(|ev| remap_pre_hydration_event(ev, map))
                    .collect()
            });
            let valid = drain_valid_pre_hydration_events(remapped, |id| store.is_live(id));
            let state = self.event_state.borrow();
            for captured in &valid {
                let Some(target_id) = resolve_replay_target(store, &state, self.table_registry(), captured) else { continue; };
                push_pre_hydration_event(captured, store, &state, self.table_registry(), surface_id, TimestampUs(0), target_id, &mut events);
                self.hydration_report.replayed_events += 1;
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.renderer.deferred_controls.clear();
            if pass.is_some() {
                self.renderer.dom_shadow.clear_ssr_attrs();
            }
        }
        #[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))]
        if pass.is_some() {
            self.renderer.hydrating_nodes.clear();
        }
    }

    /// Seeds additional SSR structural class hashes (comma-separated, e.g. from a late mid-stream
    /// `<style data-nv-ssr-chunk data-nv-hashes="...">` moved into `document.head`) so subsequent
    /// client renders never duplicate already-present CSS rules. Returns the newly seeded count.
    pub fn seed_ssr_hashes(&mut self, hashes_csv: &str) -> usize {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let before = self.stylesheet.rule_count();
            self.stylesheet.seed_ssr_hashes(hashes_csv.split(','));
            self.stylesheet.rule_count().saturating_sub(before)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let Some(sheet) = crate::wasm::hooks::ensure_stylesheet(
                &mut self.stylesheet,
                self.id_scope.as_deref(),
                self.class_naming,
                self.naming_explicit,
            ) else {
                return 0;
            };
            let before = sheet.rule_count();
            sheet.seed_ssr_hashes_csv(hashes_csv);
            sheet.rule_count().saturating_sub(before)
        }
    }
}

/// Bubbles a replayed event from its (remapped) target to the nearest ancestor subscribed to its
/// event (`Press`, `KeyDown`, `Submit`/text input), falling back to the original target.
/// `Press`/`Submit` are dropped (`None`) when any node on that path is `Interaction::disabled`,
/// matching the browser, which never dispatches activation on disabled controls.
#[cfg(any(target_arch = "wasm32", feature = "ssr"))]
pub(crate) fn resolve_replay_target(
    store: &NodeStore,
    state: &WebEventState,
    registry: &WebTableRegistry,
    ev: &CapturedPreHydrationEvent,
) -> Option<NodeId> {
    let activation = matches!(
        ev,
        CapturedPreHydrationEvent::Press { .. } | CapturedPreHydrationEvent::Submit { .. }
    );
    let mut cur = Some(ev.node_id());
    while let Some(nid) = cur {
        if activation && store.try_row::<Interaction>(nid).is_some_and(|i| i.disabled()) {
            return None;
        }
        let matched = match ev {
            CapturedPreHydrationEvent::Press { .. } => {
                state.listens::<Interaction>(nid, InteractionEvent::Press)
            }
            CapturedPreHydrationEvent::KeyDown { .. } => {
                state.listens::<Interaction>(nid, InteractionEvent::KeyDown)
            }
            CapturedPreHydrationEvent::Submit { .. } => {
                registry.matches_submit_replay(store, state, nid)
            }
        };
        if matched {
            return Some(nid);
        }
        cur = store.parent(nid);
    }
    Some(ev.node_id())
}
