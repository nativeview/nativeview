//! Data-only fallback view, isolated per-cell preview mounts, forced pseudo-state cells, and
//! preview `id`/`test_id` sanitization for the Component Page overlay.

use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{
    ComponentPageSurroundings, PSEUDO_ACTIVE, PSEUDO_DISABLED, PSEUDO_FOCUS, PSEUDO_FOCUS_VISIBLE,
    PSEUDO_HOVER,
};
use nativeview_reactive::{
    create_child_scope, create_effect_with_payload_in_scope, current_scope_id, in_scope,
    try_use_context, untrack, ReadSignal,
};
use nativeview_store::{FlatResource, NodeId, RowPatch, RowPatchView, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::{
    style_rules_of, visit_state_style_rules_in_cascade, InteractionState,
};
use nativeview_tables::tables::{DebugId, Interaction, PointerEvents};

use super::super::capture::ComponentPageMountGuard;
use super::super::edits::watch_edits;
use super::theme::PageChrome;
use super::ui::{ComponentPageViewSpec, MONO_FONT};
use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::node::{Node, Text};
use crate::theme::{use_style_env, ThemeScope};
use crate::view::{AnyView, View};

/// Marker `test_id` on an inert preview cell wrapper so [`crate::events::EventRegistry`]
/// suppresses pointer/press events targeting nodes inside non-interactive preview cells even
/// if an inner widget explicitly sets `PointerEvents::Auto`.
pub(crate) const INERT_PREVIEW_TEST_ID: &str = "nv-comp-page-preview-inert";

/// Prefix applied to any user `test_id` inside a Component Page preview cell so real-app
/// `find_by_test_id` lookups and DOM queries never collide with preview clones.
pub(crate) const PREVIEW_TEST_ID_PREFIX: &str = "nv-comp-page-preview::";

pub(super) fn build_data_only_view<P: Fn() -> PageChrome + Copy + 'static>(
    spec: &ComponentPageViewSpec,
    missing_inputs: &[&'static str],
    pal: P,
) -> AnyView {
    let mut blocks: Vec<AnyView> = Vec::new();

    let banner_msg = if !missing_inputs.is_empty() {
        format!(
            "Data-only view — non-repeatable inputs: {}",
            missing_inputs.join(", ")
        )
    } else {
        "Data-only view — component is not currently mounted on screen.".to_owned()
    };
    blocks.push(AnyView::passed_on(
        Node::new()
            .test_id("nv-comp-page-missing-inputs")
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .padding_xy(12.0, 10.0)
                    .border_radius(8.0)
                    .border_width(1.0)
                    .border_color(p.warn_border)
                    .bg(p.warn_bg)
                    .font_size(12.0)
                    .text_color(p.warn_text)
            })
            .child(Text(banner_msg)),
    ));

    if let Some(meta) = spec.meta.as_ref() {
        if !meta.props.is_empty() {
            let rows: Vec<AnyView> = meta
                .props
                .iter()
                .map(|prop| {
                    let req = if prop.required {
                        "required".to_owned()
                    } else if let Some(ref def) = prop.default {
                        format!("default = {def}")
                    } else {
                        "optional".to_owned()
                    };
                    data_row(format!("{}: {}", prop.name, prop.ty), req, pal)
                })
                .collect();
            blocks.push(data_section("nv-comp-page-meta-props", "Props", rows, pal));
        }

        if let Some(ref recipe) = meta.recipe {
            let mut rows = vec![data_row(
                format!("Recipe {}", recipe.name),
                format!("slots: {}", recipe.slots.join(", ")),
                pal,
            )];
            for ax in &recipe.axes {
                rows.push(data_row(
                    format!("{}: {}", ax.name, ax.enum_name),
                    ax.cases.join(" | "),
                    pal,
                ));
            }
            blocks.push(data_section("nv-comp-page-meta-recipe", "Recipe & Axes", rows, pal));
        }

        if !meta.uses.is_empty() {
            let rows: Vec<AnyView> = meta
                .uses
                .iter()
                .map(|u| {
                    let args_str = u
                        .args
                        .iter()
                        .map(|(k, v)| format!("{k}: {v}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    data_row(format!("{}:{}:{}", u.file, u.line, u.col), args_str, pal)
                })
                .collect();
            blocks.push(data_section("nv-comp-page-meta-uses", "Uses", rows, pal));
        }

        if !meta.shared.is_empty() {
            let rows: Vec<AnyView> = meta
                .shared
                .iter()
                .map(|s| data_row(s.to_string(), s.code.clone().unwrap_or_default(), pal))
                .collect();
            blocks.push(data_section("nv-comp-page-meta-shared", "Shared Styles", rows, pal));
        }
    }

    AnyView::passed_on(
        Node::new()
            .test_id("nv-comp-page-data-only")
            .style(TypedStyle::new().flex_col().gap(14.0).width_pct(100.0))
            .children(blocks),
    )
}

fn data_section<P: Fn() -> PageChrome + Copy + 'static>(
    test_id: &'static str,
    title: &'static str,
    rows: Vec<AnyView>,
    pal: P,
) -> AnyView {
    AnyView::passed_on(
        Node::new()
            .test_id(test_id)
            .style(move || {
                let p = pal();
                TypedStyle::new()
                    .flex_col()
                    .gap(6.0)
                    .padding(12.0)
                    .border_radius(8.0)
                    .border_width(1.0)
                    .border_color(p.border)
                    .bg(p.card_bg)
            })
            .child(
                Node::new()
                    .style(move || {
                        TypedStyle::new()
                            .font_size(11.5)
                            .font_weight(600)
                            .text_color(pal().text_muted)
                    })
                    .child(Text(title)),
            )
            .children(rows),
    )
}

fn data_row<P: Fn() -> PageChrome + Copy + 'static>(
    left: String,
    right: String,
    pal: P,
) -> AnyView {
    AnyView::passed_on(
        Node::new()
            .style(
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .gap(12.0),
            )
            .child(
                Node::new()
                    .style(move || {
                        TypedStyle::new()
                            .font_family(MONO_FONT)
                            .font_size(11.0)
                            .text_color(pal().text)
                    })
                    .child(Text(left)),
            )
            .child(
                Node::new()
                    .style(move || {
                        TypedStyle::new()
                            .font_family(MONO_FONT)
                            .font_size(10.5)
                            .text_color(pal().text_muted)
                    })
                    .child(Text(right)),
            ),
    )
}

/// Mounts a component factory output inside its own dedicated child reactive scope
/// (preventing `provide_context(...)` from leaking into sibling cells), guarded by
/// [`ComponentPageMountGuard`], with inert-by-default pointer gating and preview `id`/`test_id`
/// sanitization.
pub(super) struct GuardedMount<F> {
    factory: F,
    surroundings: ReadSignal<ComponentPageSurroundings>,
}

impl<F: FnOnce() -> AnyView> GuardedMount<F> {
    pub(super) fn new(
        surroundings: ReadSignal<ComponentPageSurroundings>,
        factory: F,
    ) -> Self {
        Self {
            factory,
            surroundings,
        }
    }
}

impl<F: FnOnce() -> AnyView> View for GuardedMount<F> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(cell_scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        let wrapper = mount_preview_wrapper(cx, target, cell_scope, self.surroundings);
        let mut buf = smallvec::SmallVec::<[NodeId; 8]>::new();
        let mut promoted = None;
        in_scope(cell_scope, || {
            let _guard = ComponentPageMountGuard::enter();
            let mut child_target = ChildTarget::direct(wrapper, &mut buf, &mut promoted);
            (self.factory)().mount(cx, &mut child_target);
        });
        finish_preview_children(cx, wrapper, &buf, promoted.is_some());
        cx.on_node_post_mount(wrapper, move |tx| {
            sanitize_preview_subtree(tx, wrapper);
        });
    }
}

/// Mounts a component instance in its own isolated child scope under a forced pseudo-state
/// (`PSEUDO_HOVER`, `PSEUDO_ACTIVE`, `PSEUDO_FOCUS`, `PSEUDO_DISABLED`) and re-applies matching
/// `StyleRules` patches after initial mount, Tier-1 live `SourceEdits`, and theme/surroundings
/// changes so forced states stay intact across light/dark and contrast toggles.
pub(super) struct ForcedPseudoCell {
    pub(super) pseudo_mask: u8,
    pub(super) surroundings: ReadSignal<ComponentPageSurroundings>,
    pub(super) factory: Rc<dyn Fn(&[(usize, usize)]) -> AnyView>,
}

impl View for ForcedPseudoCell {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(cell_scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        let wrapper = mount_preview_wrapper(cx, target, cell_scope, self.surroundings);

        let mut buf = smallvec::SmallVec::<[NodeId; 8]>::new();
        let mut promoted = None;
        in_scope(cell_scope, || {
            let _guard = ComponentPageMountGuard::enter();
            let mut child_target = ChildTarget::direct(wrapper, &mut buf, &mut promoted);
            (self.factory)(&[]).mount(cx, &mut child_target);
        });
        finish_preview_children(cx, wrapper, &buf, promoted.is_some());

        let mask = self.pseudo_mask;
        let forced = pseudo_mask_to_interaction_state(mask);
        cx.on_node_post_mount(wrapper, move |tx| {
            sanitize_preview_subtree(tx, wrapper);
            if mask != 0 {
                apply_forced_pseudo_subtree(tx, wrapper, mask, forced);
            }
        });

        if mask == 0 {
            return;
        }
        let surr = self.surroundings;
        let theme_scope = in_scope(cell_scope, try_use_context::<ThemeScope>);
        create_effect_with_payload_in_scope(cell_scope, move |payload| {
            watch_edits();
            let _ = surr.get();
            if let Some(ref ts) = theme_scope {
                ts.with_theme(|_| {});
            }
            let _ = use_style_env();
            let _ = with_mount_cx(payload, |mcx| {
                mcx.on_node_post_mount(wrapper, move |tx| {
                    sanitize_preview_subtree(tx, wrapper);
                    apply_forced_pseudo_subtree(tx, wrapper, mask, forced);
                });
            });
        });
    }
}

fn mount_preview_wrapper(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    cell_scope: nativeview_reactive::ScopeId,
    surroundings: ReadSignal<ComponentPageSurroundings>,
) -> NodeId {
    let wrapper = cx.tx.create();
    cx.set_node_scope(wrapper, cell_scope);
    TypedStyle::new().flex_col().apply_to_tx(&mut cx.tx, wrapper);
    let initial_interactive = untrack(|| surroundings.get().interactive);
    apply_wrapper_interactivity(&mut cx.tx, wrapper, initial_interactive);
    create_effect_with_payload_in_scope(cell_scope, move |payload| {
        let interactive = surroundings.get().interactive;
        let _ = with_mount_cx(payload, |mcx| {
            apply_wrapper_interactivity(&mut mcx.tx, wrapper, interactive);
        });
    });
    target.push_node(cx, wrapper);
    wrapper
}

fn apply_wrapper_interactivity(tx: &mut Transaction<'_>, wrapper: NodeId, interactive: bool) {
    tx.edit::<Interaction>(wrapper).pointer_events(Some(if interactive {
        PointerEvents::Auto
    } else {
        PointerEvents::None
    }));
    tx.edit::<DebugId>(wrapper).test_id(if interactive {
        "nv-comp-page-preview-live"
    } else {
        INERT_PREVIEW_TEST_ID
    });
}

fn finish_preview_children(
    cx: &mut MountCx<'_>,
    wrapper: NodeId,
    buf: &[NodeId],
    promoted: bool,
) {
    if promoted {
        cx.regions_mut().mark_parent_dirty(wrapper);
    } else if !buf.is_empty() {
        cx.tx.set_children(wrapper, buf);
    }
}

/// Strips `DebugId::id` and prefixes non-empty user `DebugId::test_id` on every node mounted
/// inside a preview cell so ARIA `aria-labelledby`/`aria-controls`, popover anchors, and
/// `find_by_test_id` lookups on the live application never collide with preview clones.
fn sanitize_preview_subtree(tx: &mut Transaction<'_>, wrapper: NodeId) {
    let mut stack: Vec<NodeId> = tx.store().children(wrapper).to_vec();
    let mut nodes: Vec<NodeId> = Vec::new();
    while let Some(id) = stack.pop() {
        if !tx.store().is_live(id) {
            continue;
        }
        nodes.push(id);
        for &child in tx.store().children(id) {
            stack.push(child);
        }
    }
    for id in nodes {
        let Some(dbg) = tx.store().try_row::<DebugId>(id) else {
            continue;
        };
        let has_dom_id = !dbg.id().is_empty();
        let tid = dbg.test_id();
        let needs_tid_prefix = !tid.is_empty()
            && !tid.starts_with(PREVIEW_TEST_ID_PREFIX)
            && !tid.starts_with("nv-comp-page-");
        if has_dom_id || needs_tid_prefix {
            let next_tid = needs_tid_prefix.then(|| format!("{PREVIEW_TEST_ID_PREFIX}{tid}"));
            let mut ed = tx.edit::<DebugId>(id);
            if has_dom_id {
                ed = ed.id("");
            }
            if let Some(ref prefixed) = next_tid {
                let _ = ed.test_id(prefixed.as_str());
            }
        }
    }
}

fn pseudo_mask_to_interaction_state(mask: u8) -> InteractionState {
    let mut state = InteractionState::NONE;
    if mask & PSEUDO_HOVER != 0 {
        state |= InteractionState::HOVER;
    }
    if mask & PSEUDO_ACTIVE != 0 {
        state |= InteractionState::ACTIVE;
    }
    if mask & PSEUDO_FOCUS != 0 {
        state |= InteractionState::FOCUS;
    }
    if mask & PSEUDO_FOCUS_VISIBLE != 0 {
        state |= InteractionState::FOCUS_VISIBLE;
    }
    if mask & PSEUDO_DISABLED != 0 {
        state |= InteractionState::DISABLED;
    }
    state
}

fn apply_forced_pseudo_subtree(
    tx: &mut Transaction<'_>,
    wrapper: NodeId,
    pseudo_mask: u8,
    forced: InteractionState,
) {
    let mut stack: Vec<NodeId> = tx.store().children(wrapper).to_vec();
    let mut nodes: Vec<NodeId> = Vec::new();
    while let Some(id) = stack.pop() {
        if !tx.store().is_live(id) {
            continue;
        }
        nodes.push(id);
        for &child in tx.store().children(id) {
            stack.push(child);
        }
    }

    let mut words_buf: Vec<u32> = Vec::new();
    for id in nodes {
        if pseudo_mask & PSEUDO_DISABLED != 0
            && (tx.store().has::<Interaction>(id) || style_rules_of(tx.store(), id).is_some())
        {
            tx.edit::<Interaction>(id).disabled(true);
        }
        let mut merged = RowPatch::new();
        if let Some(rules) = style_rules_of(tx.store(), id) {
            visit_state_style_rules_in_cascade(rules, forced, |patch| {
                merged.merge_view(patch);
            });
        }
        if !merged.is_empty() {
            words_buf.clear();
            if merged.write_words(&mut words_buf)
                && let Some(view) = RowPatchView::from_words(&words_buf)
            {
                tx.apply_row_patch(id, view);
            }
        }
    }
}
