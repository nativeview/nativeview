//! Unified zero-JS native CSS rule compilation for [`StyleRulesView`] into the deterministic
//! Option-5 Hybrid `@layer` ladder (`nv-s`, `nv-m`, `nv-cq`, `nv-mcq`, `nv-st0..8 × {,-m,-cq,-mcq}`)
//! plus base [`CursorKind`] synchronization.
//!
//! Hover rules (including compound `md:hover:*`, `group-hover:*`, `peer-hover:*`) conjoin
//! `@media (hover:hover)` by default so touch taps never suffer sticky `:hover` states.

use core::fmt::Write as _;

use nativeview_store::NodeStore;
use nativeview_tables::container::AnchoredFallbackQuery;
use nativeview_tables::interaction::{CursorKind, InteractionState};
use nativeview_tables::rules::{
    AttrMatchView, HasChildPredicateView, LAYER_NAMES, RulePredicateView, StructuralFlags,
    StyleRulesView, TargetStateMatchView,
};

use crate::css::media::{
    anchored_fallback_attr_selector, write_named_container_css_condition,
    write_named_container_size_condition, write_with_media_wrappers,
};
use crate::css::{CssClassNaming, format_content_class_with};
use crate::patch_css::{PatchNodeCtx, write_patch_decls_opts};

/// Returns the anonymous group-ancestor marker class token (`nv-grp` or `_g`) under `naming`.
#[inline]
pub const fn group_class_with(naming: CssClassNaming) -> &'static str {
    match naming {
        CssClassNaming::Readable => "nv-grp",
        CssClassNaming::Compact => "_g",
    }
}

/// Returns the anonymous peer-sibling marker class token (`nv-peer` or `_e`) under `naming`.
#[inline]
pub const fn peer_class_with(naming: CssClassNaming) -> &'static str {
    match naming {
        CssClassNaming::Readable => "nv-peer",
        CssClassNaming::Compact => "_e",
    }
}

/// Returns the deterministic named group marker class (`nv-grp-<8hex>` or `_g<6b62>`) for `name`.
#[inline]
pub fn named_group_class_with(naming: CssClassNaming, name: &str) -> String {
    format_content_class_with(naming, "nv-grp-", "_g", &[name.as_bytes()])
}

/// Returns the deterministic named peer marker class (`nv-peer-<8hex>` or `_e<6b62>`) for `name`.
#[inline]
pub fn named_peer_class_with(naming: CssClassNaming, name: &str) -> String {
    format_content_class_with(naming, "nv-peer-", "_e", &[name.as_bytes()])
}

/// One compiled, content-addressed CSS conditional/state/compound rule targeting an exact slot
/// in [`LAYER_NAMES`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledStyleRule {
    /// Deterministic Option-5 `@layer` rank (`0..LAYER_COUNT`), indexing [`LAYER_NAMES`].
    pub layer_rank: u8,
    /// Content-addressed CSS class name attached to the node.
    pub class_name: String,
    /// Complete inner CSS rule text emitted inside `@layer <LAYER_NAMES[layer_rank]>{...}`.
    pub css_rule: String,
    /// `true` when the declarations set any `--nv-ho*` hit-outset custom property.
    pub has_hit_outset: bool,
}

impl CompiledStyleRule {
    /// Returns the CSS `@layer` name for this rule (e.g. `"nv-m"`, `"nv-st3-m"`, `"nv-st8-mcq"`).
    #[inline]
    pub fn layer_name(&self) -> &'static str {
        LAYER_NAMES
            .get(usize::from(self.layer_rank))
            .copied()
            .unwrap_or("nv-s")
    }

    /// Appends the inner CSS rule text into `out`.
    #[inline]
    pub fn write_css_rule_into(&self, out: &mut String) {
        out.push_str(&self.css_rule);
    }

    /// Returns a cloned copy of the inner CSS rule text.
    #[inline]
    pub fn to_css_rule(&self) -> String {
        self.css_rule.clone()
    }
}

/// Returns the static base-layer `(class_name, css_decl)` pair for a non-`Auto` [`CursorKind`],
/// or `None` for [`CursorKind::Auto`].
#[inline]
pub const fn format_cursor_rule_with(
    cursor: CursorKind,
    naming: CssClassNaming,
) -> Option<(&'static str, &'static str)> {
    match (cursor, naming) {
        (CursorKind::Auto, _) => None,
        (CursorKind::Default, CssClassNaming::Readable) => Some(("nv-c-default", "cursor:default;")),
        (CursorKind::Pointer, CssClassNaming::Readable) => Some(("nv-c-pointer", "cursor:pointer;")),
        (CursorKind::Text, CssClassNaming::Readable) => Some(("nv-c-text", "cursor:text;")),
        (CursorKind::Grab, CssClassNaming::Readable) => Some(("nv-c-grab", "cursor:grab;")),
        (CursorKind::Grabbing, CssClassNaming::Readable) => Some(("nv-c-grabbing", "cursor:grabbing;")),
        (CursorKind::NotAllowed, CssClassNaming::Readable) => Some(("nv-c-not-allowed", "cursor:not-allowed;")),
        (CursorKind::ColResize, CssClassNaming::Readable) => Some(("nv-c-col-resize", "cursor:col-resize;")),
        (CursorKind::RowResize, CssClassNaming::Readable) => Some(("nv-c-row-resize", "cursor:row-resize;")),
        (CursorKind::Move, CssClassNaming::Readable) => Some(("nv-c-move", "cursor:move;")),
        (CursorKind::Crosshair, CssClassNaming::Readable) => Some(("nv-c-crosshair", "cursor:crosshair;")),
        (CursorKind::Progress, CssClassNaming::Readable) => Some(("nv-c-progress", "cursor:progress;")),
        (CursorKind::Wait, CssClassNaming::Readable) => Some(("nv-c-wait", "cursor:wait;")),
        (CursorKind::Copy, CssClassNaming::Readable) => Some(("nv-c-copy", "cursor:copy;")),
        (CursorKind::Alias, CssClassNaming::Readable) => Some(("nv-c-alias", "cursor:alias;")),
        (CursorKind::Default, CssClassNaming::Compact) => Some(("_c0", "cursor:default;")),
        (CursorKind::Pointer, CssClassNaming::Compact) => Some(("_c1", "cursor:pointer;")),
        (CursorKind::Text, CssClassNaming::Compact) => Some(("_c2", "cursor:text;")),
        (CursorKind::Grab, CssClassNaming::Compact) => Some(("_c3", "cursor:grab;")),
        (CursorKind::Grabbing, CssClassNaming::Compact) => Some(("_c4", "cursor:grabbing;")),
        (CursorKind::NotAllowed, CssClassNaming::Compact) => Some(("_c5", "cursor:not-allowed;")),
        (CursorKind::ColResize, CssClassNaming::Compact) => Some(("_c6", "cursor:col-resize;")),
        (CursorKind::RowResize, CssClassNaming::Compact) => Some(("_c7", "cursor:row-resize;")),
        (CursorKind::Move, CssClassNaming::Compact) => Some(("_c8", "cursor:move;")),
        (CursorKind::Crosshair, CssClassNaming::Compact) => Some(("_c9", "cursor:crosshair;")),
        (CursorKind::Progress, CssClassNaming::Compact) => Some(("_ca", "cursor:progress;")),
        (CursorKind::Wait, CssClassNaming::Compact) => Some(("_cb", "cursor:wait;")),
        (CursorKind::Copy, CssClassNaming::Compact) => Some(("_cc", "cursor:copy;")),
        (CursorKind::Alias, CssClassNaming::Compact) => Some(("_cd", "cursor:alias;")),
    }
}

/// Returns the static base-layer `(class_name, css_decl)` pair using the default build naming mode.
#[inline]
pub const fn format_cursor_rule(cursor: CursorKind) -> Option<(&'static str, &'static str)> {
    let naming = if cfg!(debug_assertions) {
        CssClassNaming::Readable
    } else {
        CssClassNaming::Compact
    };
    format_cursor_rule_with(cursor, naming)
}

/// Formats a deterministic content-addressed state class token under `naming` (`nv-s-<8hex>`
/// or `_s<6base62>`) for `(state, decls)`.
pub fn format_state_class_with(
    naming: CssClassNaming,
    state: InteractionState,
    decls: &str,
) -> String {
    let bits = state.bits().to_le_bytes();
    format_content_class_with(naming, "nv-s-", "_s", &[&bits, decls.as_bytes()])
}

/// Formats a deterministic content-addressed class token for `(state, decls)` using
/// [`CssClassNaming::default`].
pub fn format_state_class(state: InteractionState, decls: &str) -> String {
    format_state_class_with(CssClassNaming::default(), state, decls)
}

fn write_escaped_css_str(val: &str, out: &mut String) {
    out.push('"');
    for ch in val.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '<' => out.push_str("\\3c "),
            '\n' | '\r' | '\0' => {}
            _ => out.push(ch),
        }
    }
    out.push('"');
}

fn write_attr_match(attr: AttrMatchView<'_>, out: &mut String) {
    out.push_str("[data-");
    out.push_str(attr.key);
    if let Some((_, val)) = attr.value {
        out.push('=');
        write_escaped_css_str(val, out);
    }
    out.push(']');
}

fn write_state_pseudos(state: InteractionState, include_disabled_is: bool, out: &mut String) {
    if state.contains(InteractionState::READ_ONLY) {
        out.push_str(":is(:read-only,[aria-readonly=\"true\"])");
    }
    if state.contains(InteractionState::CHECKED) {
        out.push_str(":is(:checked,[aria-checked=\"true\"])");
    }
    if state.contains(InteractionState::INDETERMINATE) {
        out.push_str(":is(:indeterminate,[aria-checked=\"mixed\"])");
    }
    if state.contains(InteractionState::SELECTED) {
        out.push_str("[aria-selected=\"true\"]");
    }
    if state.contains(InteractionState::OPEN) {
        out.push_str("[aria-expanded=\"true\"]");
    }
    if state.contains(InteractionState::INVALID) {
        out.push_str(":is(:invalid,[aria-invalid=\"true\"])");
    }
    if state.contains(InteractionState::PRESSED) {
        out.push_str("[aria-pressed=\"true\"]");
    }
    if state.contains(InteractionState::BUSY) {
        out.push_str("[aria-busy=\"true\"]");
    }
    if state.contains(InteractionState::REQUIRED) {
        out.push_str(":is(:required,[aria-required=\"true\"])");
    }
    if state.contains(InteractionState::CURRENT) {
        out.push_str("[aria-current]");
    }
    if state.contains(InteractionState::HAS_POPUP) {
        out.push_str("[aria-haspopup]");
    }
    if state.contains(InteractionState::FOCUS_WITHIN) {
        out.push_str(":focus-within");
    }
    if state.contains(InteractionState::HOVER) {
        out.push_str(":hover");
    }
    if state.contains(InteractionState::FOCUS) {
        out.push_str(":focus");
    }
    if state.contains(InteractionState::FOCUS_VISIBLE) {
        out.push_str(":focus-visible");
    }
    if state.contains(InteractionState::ACTIVE) {
        out.push_str(":is(:active,[data-nv-active])");
    }
    if state.contains(InteractionState::DRAG_OVER) {
        out.push_str("[data-nv-drag-over]");
    }
    if include_disabled_is && state.contains(InteractionState::DISABLED) {
        out.push_str(":is(:disabled,[aria-disabled=\"true\"])");
    }
}

fn normalize_group_bits(state: InteractionState) -> InteractionState {
    let mut normalized = state.difference(InteractionState::GROUP_MASK);
    if state.contains(InteractionState::GROUP_OPEN) {
        normalized |= InteractionState::OPEN;
    }
    if state.contains(InteractionState::GROUP_HOVER) {
        normalized |= InteractionState::HOVER;
    }
    if state.contains(InteractionState::GROUP_FOCUS_WITHIN) {
        normalized |= InteractionState::FOCUS_WITHIN;
    }
    if state.contains(InteractionState::GROUP_FOCUS) {
        normalized |= InteractionState::FOCUS;
    }
    if state.contains(InteractionState::GROUP_FOCUS_VISIBLE) {
        normalized |= InteractionState::FOCUS_VISIBLE;
    }
    if state.contains(InteractionState::GROUP_ACTIVE) {
        normalized |= InteractionState::ACTIVE;
    }
    if state.contains(InteractionState::GROUP_DISABLED) {
        normalized |= InteractionState::DISABLED;
    }
    normalized
}

fn write_target_state_pseudos(state: InteractionState, out: &mut String) {
    write_state_pseudos(normalize_group_bits(state), true, out);
}

fn write_has_child_pseudo(hc: HasChildPredicateView<'_>, out: &mut String) {
    out.push_str(":has(");
    if hc.direct_only {
        out.push_str("> ");
    }
    let start = out.len();
    write_state_pseudos(hc.state, true, out);
    if let Some(attr) = hc.attr {
        write_attr_match(attr, out);
    }
    if out.len() == start {
        out.push('*');
    }
    out.push(')');
}

/// Emits zero-specificity (`:where(...)`) relational prefixes (`group`, `peer`, and/or
/// `NOT_FIRST_CHILD` preceding-visible-sibling combinator) targeting `id` itself.
fn write_relational_prefix(
    pred: &RulePredicateView<'_>,
    naming: CssClassNaming,
    out: &mut String,
) {
    // 1a. Explicit `group` atom (anonymous or named).
    let mut emitted_unnamed_group = InteractionState::NONE;
    if let Some(TargetStateMatchView { name, state, .. }) = pred.group {
        out.push_str(":where(.");
        if let Some(name_str) = name {
            out.push_str(&named_group_class_with(naming, name_str));
        } else {
            out.push_str(group_class_with(naming));
            emitted_unnamed_group = state;
        }
        write_target_state_pseudos(state, out);
        out.push_str(") ");
    }
    // 1b. Legacy `GROUP_*` bits on `self_mask` (independent `if`, never clobbered by `pred.group`).
    if pred.self_mask.has_group() {
        let self_grp =
            normalize_group_bits(pred.self_mask.intersection(InteractionState::GROUP_MASK));
        if self_grp != emitted_unnamed_group {
            out.push_str(":where(.");
            out.push_str(group_class_with(naming));
            write_state_pseudos(self_grp, true, out);
            out.push_str(") ");
        }
    }

    // 2. Optional `peer` sibling combinator and/or `NOT_FIRST_CHILD` preceding-visible-sibling.
    let not_first = pred.structural.contains(StructuralFlags::NOT_FIRST_CHILD);
    const VIS_SIB: &str = ":not([hidden]):not([style*=\"display:none\"],[style*=\"display: none\"])";
    if let Some(TargetStateMatchView { name, state, .. }) = pred.peer {
        let mut peer_sel = String::new();
        peer_sel.push('.');
        if let Some(name_str) = name {
            peer_sel.push_str(&named_peer_class_with(naming, name_str));
        } else {
            peer_sel.push_str(peer_class_with(naming));
        }
        write_target_state_pseudos(state, &mut peer_sel);
        if not_first {
            let _ = write!(
                out,
                ":where({peer_sel}{VIS_SIB},{peer_sel} ~ {VIS_SIB},{VIS_SIB} ~ {peer_sel}) ~ "
            );
        } else {
            let _ = write!(out, ":where({peer_sel}) ~ ");
        }
    } else if not_first {
        let _ = write!(out, ":where({VIS_SIB}) ~ ");
    }
}

/// Emits `.class_name` plus any self state/attr/`:has(...)` modifiers wrapped inside `:where(...)`
/// so every rule has uniform `(0,1,0)` specificity matching Rust `StyleCascade` intra-layer order.
fn write_self_selector(pred: &RulePredicateView<'_>, class_name: &str, out: &mut String) {
    out.push('.');
    out.push_str(class_name);
    let self_only = pred.self_mask.difference(InteractionState::GROUP_MASK);
    if self_only.is_empty() && pred.attr_count == 0 && pred.has_child.is_none() {
        return;
    }
    if self_only == InteractionState::DISABLED && pred.attr_count == 0 && pred.has_child.is_none() {
        out.push_str(":where(:disabled,[aria-disabled=\"true\"])");
        return;
    }
    out.push_str(":where(");
    write_state_pseudos(self_only, true, out);
    for attr in pred.attrs.iter().flatten() {
        write_attr_match(*attr, out);
    }
    if let Some(hc) = pred.has_child {
        write_has_child_pseudo(hc, out);
    }
    out.push(')');
}

fn write_selector(
    pred: &RulePredicateView<'_>,
    class_name: &str,
    naming: CssClassNaming,
    scoped_prefix: bool,
    out: &mut String,
) {
    const VIS_SIB: &str = ":not([hidden]):not([style*=\"display:none\"],[style*=\"display: none\"])";
    let child_divide_suffix = pred
        .structural
        .contains(StructuralFlags::CHILDREN_NOT_FIRST);
    if !scoped_prefix {
        write_relational_prefix(pred, naming, out);
        write_self_selector(pred, class_name, out);
        if child_divide_suffix {
            let _ = write!(out, " > :where({VIS_SIB} ~ {VIS_SIB})");
        }
        return;
    }
    let mut rel = String::new();
    write_relational_prefix(pred, naming, &mut rel);
    let mut self_sel = String::new();
    write_self_selector(pred, class_name, &mut self_sel);
    if child_divide_suffix {
        let _ = write!(self_sel, " > :where({VIS_SIB} ~ {VIS_SIB})");
    }
    if rel.is_empty() {
        out.push_str(":scope ");
        out.push_str(&self_sel);
    } else {
        // Match both ancestors/peers outside the `@scope` root and ones inside it.
        let _ = write!(out, ":is({rel}:scope {self_sel},:scope {rel}{self_sel})");
    }
}

/// Emits nested `@container` wrappers + selector/decls (and any `@supports not (container-type:
/// anchored)` `@scope` fallback when an anchored-fallback container atom is present).
fn write_container_and_selector_body(
    pred: &RulePredicateView<'_>,
    class_name: &str,
    decls: &str,
    naming: CssClassNaming,
    out: &mut String,
) -> bool {
    let mut containers: [Option<(String, Option<AnchoredFallbackQuery>, String)>; 4] =
        [None, None, None, None];
    let mut c_count = 0usize;
    let mut any_fallback = false;
    let mut all_have_native = true;

    for atom in pred.containers.iter().flatten() {
        if !atom.query.is_valid() {
            return false;
        }
        let name = atom.name;
        let mut native_cond = String::new();
        let has_native = write_named_container_css_condition(name, &atom.query, &mut native_cond);
        let fbq = atom.query.anchored_fallback_opt();
        if !has_native && fbq.is_none() {
            return false;
        }
        if !has_native {
            all_have_native = false;
        }
        let mut fb_size = String::new();
        if fbq.is_some() {
            any_fallback = true;
            if atom.query.queries_size() {
                let _ = write_named_container_size_condition(name, &atom.query, &mut fb_size);
            }
        }
        containers[c_count] = Some((native_cond, fbq, fb_size));
        c_count += 1;
    }

    // Native rule path (when there are no containers or every container atom has a native condition).
    if c_count == 0 || all_have_native {
        for (cond, _, _) in containers[..c_count].iter().flatten() {
            let _ = write!(out, "@container {cond}{{");
        }
        write_selector(pred, class_name, naming, false, out);
        out.push('{');
        out.push_str(decls);
        out.push('}');
        for _ in 0..c_count {
            out.push('}');
        }
    }

    // Anchored-fallback `@scope` fallback path (handles `Side*` queries and browsers without
    // `container-type: anchored`).
    if any_fallback {
        let mut closes = 0usize;
        let mut needs_supports_not = false;
        for slot in &containers[..c_count] {
            if let Some((_, Some(fbq), _)) = slot
                && !fbq.is_side_query()
            {
                needs_supports_not = true;
                break;
            }
        }
        if needs_supports_not {
            out.push_str("@supports not (container-type: anchored){");
            closes += 1;
        }
        let mut scoped_prefix = false;
        for (native_cond, fbq, fb_size) in containers[..c_count].iter().flatten() {
            if let Some(fbq) = *fbq {
                if !fb_size.is_empty() {
                    let _ = write!(out, "@container {fb_size}{{");
                    closes += 1;
                }
                let sel = anchored_fallback_attr_selector(fbq);
                let limit = if fbq.is_side_query() {
                    "[data-nv-anchor-side],[data-nv-anchor-fallback]"
                } else {
                    "[data-nv-anchor-fallback]"
                };
                let _ = write!(out, "@scope ({sel}) to ({limit}){{");
                closes += 1;
                scoped_prefix = true;
            } else if !native_cond.is_empty() {
                let _ = write!(out, "@container {native_cond}{{");
                closes += 1;
            }
        }
        write_selector(pred, class_name, naming, scoped_prefix, out);
        out.push('{');
        out.push_str(decls);
        out.push('}');
        for _ in 0..closes {
            out.push('}');
        }
    }

    true
}

fn class_prefixes_for(pred: &RulePredicateView<'_>) -> (&'static str, &'static str) {
    let has_media = pred.media.is_some();
    let has_cont = pred.has_containers();
    let has_state = pred.state_tier().is_some();
    match (has_media, has_cont, has_state) {
        (true, false, false) => ("nv-m-", "_m"),
        (false, true, false) => ("nv-cq-", "_q"),
        (false, false, true) => ("nv-s-", "_s"),
        _ => ("nv-r-", "_r"),
    }
}

/// Compiles a zero-copy [`StyleRulesView`] into content-addressed [`CompiledStyleRule`]s in
/// deterministic `(layer_rank, cascade_sub_order, decl_order)` order under `naming`.
pub fn compile_node_style_rules_view_with(
    rules: StyleRulesView<'_>,
    store: Option<&NodeStore>,
    node_is_contents: bool,
    guard_hover_media: bool,
    naming: CssClassNaming,
    out: &mut Vec<CompiledStyleRule>,
) {
    compile_node_style_rules_view_opts(
        rules,
        store,
        node_is_contents,
        guard_hover_media,
        naming,
        PatchNodeCtx::default(),
        out,
    );
}

fn push_compiled_style_rule(
    pred: &RulePredicateView<'_>,
    decls: &str,
    guard_hover_media: bool,
    naming: CssClassNaming,
    out: &mut Vec<CompiledStyleRule>,
) {
    let layer_rank = pred.layer_rank();
    let wrap_hover = guard_hover_media && pred.has_hover();
    let mut key_body = String::new();
    let mut ok = true;
    write_with_media_wrappers(pred.media, wrap_hover, &mut key_body, |buf| {
        ok = write_container_and_selector_body(pred, "_", decls, naming, buf);
    });
    if !ok || key_body.is_empty() {
        return;
    }
    let (r_pref, c_pref) = class_prefixes_for(pred);
    // A class is shared by every node with the same rule and stands in the sheet where the first of
    // them put it, so sheet order says nothing about the order of one node's rules. Every selector
    // here weighs one class (states sit in `:where()`): the n-th rule of a node in a layer names its
    // class n times and thereby wins over the ones before it.
    let place = out.iter().filter(|earlier| earlier.layer_rank == layer_rank).count();
    let place_byte = [u8::try_from(place).unwrap_or(u8::MAX)];
    let class_name = format_content_class_with(
        naming,
        r_pref,
        c_pref,
        &[&[layer_rank], &place_byte, key_body.as_bytes()],
    );
    if out.iter().any(|existing| existing.class_name == class_name) {
        return;
    }
    let mut css_rule = String::with_capacity(key_body.len() + class_name.len() * 2);
    let selector = vec![class_name.as_str(); place + 1].join(".");
    write_with_media_wrappers(pred.media, wrap_hover, &mut css_rule, |buf| {
        let _ = write_container_and_selector_body(pred, &selector, decls, naming, buf);
    });
    let has_hit_outset = decls.contains("--nv-ho");
    out.push(CompiledStyleRule { layer_rank, class_name, css_rule, has_hit_outset });
}

/// Compiles a zero-copy [`StyleRulesView`] into content-addressed [`CompiledStyleRule`]s with
/// full node context (`PatchNodeCtx`) for composed padding and plugin patch decls.
pub(crate) fn compile_node_style_rules_view_opts(
    rules: StyleRulesView<'_>,
    store: Option<&NodeStore>,
    node_is_contents: bool,
    guard_hover_media: bool,
    naming: CssClassNaming,
    node: PatchNodeCtx<'_>,
    out: &mut Vec<CompiledStyleRule>,
) {
    if rules.is_empty() {
        return;
    }
    let mut ordered: Vec<_> = rules.iter().filter(|rv| !rv.patch.is_empty()).collect();
    ordered.sort_by_key(|rv| (rv.predicate.layer_rank(), rv.predicate.cascade_sub_order()));

    for rv in ordered {
        let pred = &rv.predicate;
        let omit_display = node_is_contents && pred.has_containers();
        let mut decls = String::new();
        let focused = pred.self_mask.intersects(InteractionState::FOCUS | InteractionState::FOCUS_VISIBLE);
        let is_child_divide = pred.structural.contains(StructuralFlags::CHILDREN_NOT_FIRST);
        let ctx = if is_child_divide {
            PatchNodeCtx { systems: node.systems, naming: node.naming, ..PatchNodeCtx::default() }
        } else {
            PatchNodeCtx { focused, ..node }
        };
        write_patch_decls_opts(rv.patch, store, omit_display, ctx, &mut decls);
        if decls.is_empty() {
            continue;
        }
        push_compiled_style_rule(pred, &decls, guard_hover_media, naming, out);
        // Preserve automatic `prefers-reduced-motion:reduce` parity for conditional motion
        // patches unless the rule already specifies `motion-reduce:` or `motion-safe:`.
        if pred.media.and_then(|m| m.reduced_motion_opt()).is_none()
            && let (Some(store), Some(systems)) = (store, node.systems)
        {
            let mut rm_decls = String::new();
            systems.write_patch_reduced_anim_css(store, node.node_id, naming, rv.patch, &mut rm_decls);
            if !rm_decls.is_empty() {
                let mut rm_pred = *pred;
                rm_pred.media = Some(pred.media.unwrap_or(nativeview_tables::MediaQuery::EMPTY).and_reduced_motion(true));
                push_compiled_style_rule(&rm_pred, &rm_decls, guard_hover_media, naming, out);
            }
        }
    }
}

/// Compiles a zero-copy [`StyleRulesView`] into content-addressed [`CompiledStyleRule`]s using
/// [`CssClassNaming::default`].
pub fn compile_node_style_rules_view(
    rules: StyleRulesView<'_>,
    store: Option<&NodeStore>,
    node_is_contents: bool,
    guard_hover_media: bool,
    out: &mut Vec<CompiledStyleRule>,
) {
    compile_node_style_rules_view_with(
        rules,
        store,
        node_is_contents,
        guard_hover_media,
        CssClassNaming::default(),
        out,
    );
}
