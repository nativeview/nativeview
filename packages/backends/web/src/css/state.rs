//! Zero-serialization, zero-JS native CSS pseudo-class compilation for interactive
//! `StateStyleRule`s (`:hover`, `:focus`, `:focus-visible`, `:active`, `:disabled` /
//! `[aria-disabled="true"]`, plus compound selectors) and base [`CursorKind`] synchronization.
//!
//! Hover rules are wrapped in `@media (hover:hover)` by default so touch taps on mobile/hybrid
//! devices never suffer sticky `:hover` states.

use nativeview_tables::interaction::{CursorKind, InteractionState};
use nativeview_tables::tables::StateRulesView;
use nativeview_store::NodeStore;

use crate::css::{format_content_class_with, CssClassNaming};
use crate::patch_css::{PatchNodeCtx, write_patch_decls_opts};

/// Returns the group-ancestor marker class token (`nv-grp` or `_g`) under `naming`.
#[inline]
pub const fn group_class_with(naming: CssClassNaming) -> &'static str {
    match naming {
        CssClassNaming::Readable => "nv-grp",
        CssClassNaming::Compact => "_g",
    }
}

/// One compiled, content-addressed CSS interactive/semantic/group pseudo-state rule
/// (`nv-s-<8hex>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledStateRule {
    /// Content-addressed CSS class name.
    pub class_name: String,
    /// Group ancestor marker class (`nv-grp` or `_g`) used when `state.has_group()`.
    pub group_class: &'static str,
    /// Interactive/semantic/group state bitflags matched by this rule.
    pub state: InteractionState,
    /// CSS declarations applied while `state` is active.
    pub decls: String,
    /// When `true`, wraps hover selectors inside `@media (hover:hover)`.
    pub guard_hover_media: bool,
}

impl CompiledStateRule {
    #[inline]
    fn write_group_prefix(&self, out: &mut String) {
        if !self.state.has_group() {
            return;
        }
        out.push('.');
        out.push_str(if self.group_class.is_empty() {
            "nv-grp"
        } else {
            self.group_class
        });
        if self.state.contains(InteractionState::GROUP_OPEN) {
            out.push_str("[aria-expanded=\"true\"]");
        }
        if self.state.contains(InteractionState::GROUP_HOVER) {
            out.push_str(":hover");
        }
        if self.state.contains(InteractionState::GROUP_FOCUS_WITHIN) {
            out.push_str(":focus-within");
        }
        if self.state.contains(InteractionState::GROUP_FOCUS) {
            out.push_str(":focus");
        }
        if self.state.contains(InteractionState::GROUP_FOCUS_VISIBLE) {
            out.push_str(":focus-visible");
        }
        if self.state.contains(InteractionState::GROUP_ACTIVE) {
            out.push_str(":active");
        }
        if self.state.contains(InteractionState::GROUP_DISABLED) {
            out.push_str(":is(:disabled,[aria-disabled=\"true\"])");
        }
        out.push(' ');
    }

    #[inline]
    fn write_non_disabled_pseudos(non_disabled: InteractionState, out: &mut String) {
        if non_disabled.contains(InteractionState::READ_ONLY) {
            out.push_str(":is(:read-only,[aria-readonly=\"true\"])");
        }
        if non_disabled.contains(InteractionState::CHECKED) {
            out.push_str(":is(:checked,[aria-checked=\"true\"])");
        }
        if non_disabled.contains(InteractionState::INDETERMINATE) {
            out.push_str(":is(:indeterminate,[aria-checked=\"mixed\"])");
        }
        if non_disabled.contains(InteractionState::SELECTED) {
            out.push_str("[aria-selected=\"true\"]");
        }
        if non_disabled.contains(InteractionState::OPEN) {
            out.push_str("[aria-expanded=\"true\"]");
        }
        if non_disabled.contains(InteractionState::INVALID) {
            out.push_str(":is(:invalid,[aria-invalid=\"true\"])");
        }
        if non_disabled.contains(InteractionState::FOCUS_WITHIN) {
            out.push_str(":focus-within");
        }
        if non_disabled.contains(InteractionState::HOVER) {
            out.push_str(":hover");
        }
        if non_disabled.contains(InteractionState::FOCUS) {
            out.push_str(":focus");
        }
        if non_disabled.contains(InteractionState::FOCUS_VISIBLE) {
            out.push_str(":focus-visible");
        }
        if non_disabled.contains(InteractionState::ACTIVE) {
            out.push_str(":active");
        }
        if non_disabled.contains(InteractionState::DRAG_OVER) {
            out.push_str("[data-nv-drag-over]");
        }
    }

    /// Writes the pseudo-class selector list (e.g. `.nv-s-01234567:hover:focus-visible`,
    /// `.nv-grp:hover .nv-s-01234567`, or
    /// `.nv-s-01234567:disabled,.nv-s-01234567[aria-disabled="true"]`) into `out`.
    pub fn write_selector_into(&self, out: &mut String) {
        let non_disabled = self.state.difference(InteractionState::DISABLED);
        if self.state.contains(InteractionState::DISABLED) {
            self.write_group_prefix(out);
            out.push('.');
            out.push_str(&self.class_name);
            Self::write_non_disabled_pseudos(non_disabled, out);
            out.push_str(":disabled,");
            self.write_group_prefix(out);
            out.push('.');
            out.push_str(&self.class_name);
            Self::write_non_disabled_pseudos(non_disabled, out);
            out.push_str("[aria-disabled=\"true\"]");
        } else {
            self.write_group_prefix(out);
            out.push('.');
            out.push_str(&self.class_name);
            Self::write_non_disabled_pseudos(non_disabled, out);
        }
    }

    /// Writes the raw unwrapped CSS rule (`<selector>{<decls>}`) into `out`.
    pub fn write_unwrapped_css_rule_into(&self, out: &mut String) {
        self.write_selector_into(out);
        out.push('{');
        out.push_str(&self.decls);
        out.push('}');
    }

    /// Appends the complete CSS rule into `out`, wrapping hover rules in
    /// `@media (hover:hover){...}` when [`Self::guard_hover_media`] is set.
    pub fn write_css_rule_into(&self, out: &mut String) {
        let wrap_hover = self.guard_hover_media
            && self
                .state
                .intersects(InteractionState::HOVER | InteractionState::GROUP_HOVER);
        if wrap_hover {
            out.push_str("@media (hover:hover){");
        }
        self.write_unwrapped_css_rule_into(out);
        if wrap_hover {
            out.push('}');
        }
    }

    /// Formats the complete CSS rule string.
    pub fn to_css_rule(&self) -> String {
        let mut out = String::with_capacity(self.class_name.len() * 2 + self.decls.len() + 48);
        self.write_css_rule_into(&mut out);
        out
    }

    /// Formats the unwrapped CSS rule string (without `@media (hover:hover)`).
    pub fn to_unwrapped_css_rule(&self) -> String {
        let mut out = String::with_capacity(self.class_name.len() * 2 + self.decls.len() + 32);
        self.write_unwrapped_css_rule_into(&mut out);
        out
    }
}

/// Returns the static base-layer `(class_name, css_decl)` pair for a non-`Auto` [`CursorKind`],
/// or `None` for [`CursorKind::Auto`]. Emitting cursors as dedicated zero-alloc base classes
/// avoids multiplying structural `.s<hash>` rules and guarantees zero duplicate CSS rules during
/// hydration.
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

/// Compiles a zero-copy [`StateRulesView`] into content-addressed [`CompiledStateRule`]s in
/// deterministic cascade order under `naming`.
pub fn compile_node_state_rules_view_with(
    rules: StateRulesView<'_>,
    store: Option<&NodeStore>,
    guard_hover_media: bool,
    naming: CssClassNaming,
    out: &mut Vec<CompiledStateRule>,
) {
    compile_node_state_rules_view_opts(rules, store, guard_hover_media, naming, PatchNodeCtx::default(), out);
}

pub(crate) fn compile_node_state_rules_view_opts(
    rules: StateRulesView<'_>,
    store: Option<&NodeStore>,
    guard_hover_media: bool,
    naming: CssClassNaming,
    node: PatchNodeCtx<'_>,
    out: &mut Vec<CompiledStateRule>,
) {
    if rules.is_empty() {
        return;
    }
    let mut ordered: Vec<(InteractionState, nativeview_store::RowPatchView<'_>)> = rules
        .iter()
        .filter(|(s, p)| !s.is_empty() && !p.is_empty())
        .collect();
    ordered.sort_by_key(|(s, _)| s.cascade_order());

    for (state, patch) in ordered {
        let mut decls = String::new();
        write_patch_decls_opts(patch, store, false, node, &mut decls);
        if decls.is_empty() {
            continue;
        }
        let class_name = format_state_class_with(naming, state, &decls);
        if !out.iter().any(|existing| existing.class_name == class_name) {
            out.push(CompiledStateRule {
                class_name,
                group_class: group_class_with(naming),
                state,
                decls,
                guard_hover_media,
            });
        }
    }
}

/// Compiles a zero-copy [`StateRulesView`] into content-addressed [`CompiledStateRule`]s using
/// [`CssClassNaming::default`].
pub fn compile_node_state_rules_view(
    rules: StateRulesView<'_>,
    store: Option<&NodeStore>,
    guard_hover_media: bool,
    out: &mut Vec<CompiledStateRule>,
) {
    compile_node_state_rules_view_with(rules, store, guard_hover_media, CssClassNaming::default(), out);
}


