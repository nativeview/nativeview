//! `DevToolsState` structural edit actions, `DevStatus` handling, and post-edit focus tracking.

use std::collections::BTreeSet;

use nativeview_engine::devtools::{
    ComponentCatalogEntry, DevToolsRequest, SourceChange, SourceEdit, SourcePlace, SourcePlacement,
    SourceRequest, TreeNodeInfo, TreeSnapshot,
};
use nativeview_reactive::untrack;

use super::matching::{
    can_unwrap_node, find_newly_inserted_node, find_node_for_place, is_editable_source_place,
    is_valid_component_name, sibling_move_target, structural_place_of,
};
use super::types::{
    ExtractFormState, InsertCategory, InsertPickerState, PendingFocus, TreeContextMenuState,
};
use crate::state::DevToolsState;

const PENDING_FOCUS_MAX_REFRESHES: u8 = 6;

impl DevToolsState {
    /// Cached insertable component catalog loaded from `SourceRequest::ListComponents`.
    pub fn component_catalog(&self) -> Vec<ComponentCatalogEntry> {
        self.source.structure.catalog.get()
    }

    /// Whether `SourceRequest::ListComponents` is currently loading.
    pub fn catalog_loading(&self) -> bool {
        self.source.structure.catalog_loading.get()
    }

    /// Latest catalog loading error, if `ListComponents` failed.
    pub fn catalog_error(&self) -> Option<String> {
        self.source.structure.catalog_error.get()
    }

    /// Whether any structural overlay (insert picker, extract form, or context menu) is open.
    pub fn has_structural_overlay_open(&self) -> bool {
        self.source.structure.insert_picker.with(Option::is_some)
            || self.source.structure.extract_form.with(Option::is_some)
            || self.source.structure.context_menu.with(Option::is_some)
    }

    /// Currently selected [`TreeNodeInfo`] in the Elements tree, if any.
    pub fn selected_tree_node(&self) -> Option<TreeNodeInfo> {
        let sel = self.selected_id.get()?;
        self.tree.with(|t| {
            t.as_ref()?
                .nodes
                .iter()
                .find(|n| n.node_id.raw() == sel)
                .cloned()
        })
    }

    /// Editable app-source [`SourcePlace`] for the currently selected node (preferring the
    /// component call site on boundary rows).
    pub fn selected_editable_place(&self) -> Option<SourcePlace> {
        let node = self.selected_tree_node()?;
        let detail = self.detail.get();
        structural_place_of(&node, detail.as_ref()).filter(is_editable_source_place)
    }

    /// Returns `true` when connected to `nv dev` and the selected node has an editable app place.
    pub fn can_edit_selected_structure(&self) -> bool {
        self.has_source() && self.selected_editable_place().is_some()
    }

    /// Returns `true` when the selected node can move by `delta` (`-1` up, `+1` down) among siblings.
    pub fn can_move_selected_sibling(&self, delta: isize) -> bool {
        if !self.has_source() {
            return false;
        }
        let Some(sel) = self.selected_id.get() else {
            return false;
        };
        self.tree.with(|t| {
            t.as_ref()
                .is_some_and(|tree| sibling_move_target(tree, sel, delta).is_some())
        })
    }

    /// Returns `true` when the selected node is an editable container with at least one child.
    pub fn can_unwrap_selected(&self) -> bool {
        self.has_source()
            && self
                .selected_tree_node()
                .is_some_and(|n| can_unwrap_node(&n))
    }

    /// Fetches `SourceRequest::ListComponents` and caches the result.
    pub fn refresh_component_catalog(&self) {
        if !untrack(|| self.has_source()) {
            return;
        }
        self.source.structure.catalog_loading.set(true);
        self.source.structure.catalog_error.set(None);
        self.ask_source(SourceRequest::ListComponents, |state, answer| {
            state.source.structure.catalog_loading.set(false);
            match answer {
                Ok(ans) => {
                    state.steps_changed(&ans);
                    state.source.structure.catalog_error.set(None);
                    state.source.structure.catalog.set(ans.components);
                }
                Err(why) => {
                    state.source.structure.catalog_error.set(Some(why.clone()));
                    state.status_error.set(Some(why));
                }
            }
        });
    }

    /// Loads the component catalog lazily if not yet cached.
    pub fn ensure_component_catalog(&self) {
        if untrack(|| self.source.structure.catalog.with(Vec::is_empty))
            && !untrack(|| self.source.structure.catalog_loading.get())
        {
            self.refresh_component_catalog();
        }
    }

    pub(crate) fn clear_pending_focus(&self) {
        if untrack(|| self.source.structure.pending_focus.with(Option::is_some)) {
            self.source.structure.pending_focus.set(None);
        }
    }

    pub(crate) fn set_pending_focus_place(&self, place: SourcePlace) {
        self.source.structure.pending_focus.set(Some(PendingFocus {
            place: Some(place),
            pre_edit_ids: None,
            target_parent_id: None,
            remaining_refreshes: PENDING_FOCUS_MAX_REFRESHES,
        }));
    }

    /// Resolves `pending_focus`, prunes stale row rects, updates `self.tree`, expands ancestors,
    /// and syncs host box-model overlay selection when a post-edit focus match is found.
    pub(crate) fn apply_tree_refresh_selection(
        &self,
        snap: TreeSnapshot,
        cur_sel: Option<u32>,
    ) -> Option<u32> {
        self.poll_dev_statuses_once();
        self.prune_stale_tree_row_rects(&snap);
        let focused = self.resolve_pending_focus(&snap);
        let host_sel = snap
            .selected_node
            .filter(|id| snap.nodes.iter().any(|n| n.node_id.raw() == *id));
        let next_sel = focused
            .or_else(|| cur_sel.filter(|id| snap.nodes.iter().any(|n| n.node_id.raw() == *id)))
            .or(host_sel)
            .or_else(|| snap.nodes.first().map(|n| n.node_id.raw()));
        self.tree.set(Some(snap));
        if let Some(fid) = focused {
            self.expand_ancestors(fid);
            let _ = self.request(&DevToolsRequest::SetOverlay {
                flags: None,
                selected: Some(Some(fid)),
                hovered: None,
            });
        }
        next_sel
    }

    fn resolve_pending_focus(&self, snap: &TreeSnapshot) -> Option<u32> {
        let mut pending = untrack(|| self.source.structure.pending_focus.get())?;
        let found = if let Some(ref ids) = pending.pre_edit_ids {
            find_newly_inserted_node(snap, ids, pending.target_parent_id).or_else(|| {
                let place = pending.place.as_ref()?;
                find_node_for_place(snap, place).filter(|id| !ids.contains(id))
            })
        } else {
            pending
                .place
                .as_ref()
                .and_then(|p| find_node_for_place(snap, p))
        };
        if let Some(found) = found {
            self.source.structure.pending_focus.set(None);
            return Some(found);
        }
        if untrack(|| self.is_source_building()) {
            return None;
        }
        pending.remaining_refreshes = pending.remaining_refreshes.saturating_sub(1);
        if pending.remaining_refreshes == 0 {
            self.source.structure.pending_focus.set(None);
        } else {
            self.source.structure.pending_focus.set(Some(pending));
        }
        None
    }

    fn snapshot_pre_edit_focus(
        &self,
        change: &SourceChange,
    ) -> (Option<BTreeSet<u32>>, Option<u32>) {
        if !matches!(
            change,
            SourceChange::Insert { .. } | SourceChange::Wrap { .. }
        ) {
            return (None, None);
        }
        untrack(|| {
            let Some(tree) = self.tree.get() else {
                return (None, None);
            };
            let ids: BTreeSet<u32> = tree.nodes.iter().map(|n| n.node_id.raw()).collect();
            let sel = self.selected_id.get();
            let sel_node = sel.and_then(|id| tree.nodes.iter().find(|n| n.node_id.raw() == id));
            let target_parent = match (change, sel_node) {
                (
                    SourceChange::Insert {
                        placement:
                            SourcePlacement::InsideFirst
                            | SourcePlacement::InsideLast
                            | SourcePlacement::InsideAt(_),
                        ..
                    },
                    Some(n),
                ) => Some(n.node_id.raw()),
                (_, Some(n)) => Some(n.parent_id.raw()),
                _ => None,
            };
            (Some(ids), target_parent)
        })
    }

    pub(crate) fn apply_structural_edit(&self, edit: SourceEdit, is_extract: bool) {
        let (pre_edit_ids, target_parent_id) = self.snapshot_pre_edit_focus(&edit.change);
        self.source_clear_draft();
        self.source.structure.verifying.set(true);
        self.source.structure.rollback_banner.set(None);
        self.status_error.set(None);
        self.ask_source(
            SourceRequest::Edit(edit),
            move |state, answer| match answer {
                Ok(ans) => {
                    if is_extract {
                        state.source.structure.extract_form.set(None);
                    }
                    if ans.focus_place.is_some() || pre_edit_ids.is_some() {
                        state.source.structure.pending_focus.set(Some(PendingFocus {
                            place: ans.focus_place.clone(),
                            pre_edit_ids,
                            target_parent_id,
                            remaining_refreshes: PENDING_FOCUS_MAX_REFRESHES,
                        }));
                    }
                    let needs_build = ans.needs_build.is_some();
                    let no_op = ans.saved.is_empty();
                    state.apply_source_answer_without_fetch(ans);
                    if (!needs_build && !state.has_dev_status_channel()) || no_op {
                        state.source.structure.verifying.set(false);
                    }
                    if is_extract {
                        state.refresh_component_catalog();
                    }
                    state.refresh();
                }
                Err(why) => {
                    state.source.structure.verifying.set(false);
                    if is_extract
                        && let Some(mut form) =
                            untrack(|| state.source.structure.extract_form.get())
                    {
                        form.submitting = false;
                        form.error = Some(why.clone());
                        state.source.structure.extract_form.set(Some(form));
                    }
                    state
                        .source
                        .structure
                        .rollback_banner
                        .set(Some(why.clone()));
                    state.status_error.set(Some(why));
                    state.source_answered();
                    state.connect_source();
                }
            },
        );
    }

    /// Inserts a new `view!` element or component relative to `target_place`.
    pub fn insert_element(
        &self,
        target_place: SourcePlace,
        placement: SourcePlacement,
        tag: String,
        props: Vec<(String, String)>,
        text: Option<String>,
    ) {
        self.apply_structural_edit(
            SourceEdit {
                place: target_place,
                change: SourceChange::Insert {
                    placement,
                    tag,
                    props,
                    text,
                },
                component: None,
            },
            false,
        );
    }

    /// Removes the `view!` element at `place`.
    pub fn remove_element(&self, place: SourcePlace) {
        self.apply_structural_edit(
            SourceEdit {
                place,
                change: SourceChange::Remove,
                component: None,
            },
            false,
        );
    }

    /// Removes the currently selected editable `view!` element.
    pub fn remove_selected_element(&self) {
        if let Some(place) = untrack(|| self.selected_editable_place()) {
            self.remove_element(place);
        }
    }

    /// Moves `source_place` to `target_place` at `placement`.
    pub fn move_element(
        &self,
        source_place: SourcePlace,
        target_place: SourcePlace,
        placement: SourcePlacement,
    ) {
        self.apply_structural_edit(
            SourceEdit {
                place: source_place,
                change: SourceChange::Move {
                    target: target_place,
                    placement,
                },
                component: None,
            },
            false,
        );
    }

    /// Moves the currently selected node up (`delta < 0`) or down (`delta > 0`) among siblings.
    pub fn move_selected_sibling(&self, delta: isize) {
        let Some(sel) = untrack(|| self.selected_id.get()) else {
            return;
        };
        let target = untrack(|| {
            self.tree.with(|t| {
                t.as_ref()
                    .and_then(|tree| sibling_move_target(tree, sel, delta))
            })
        });
        if let Some((src, dst, placement)) = target {
            self.move_element(src, dst, placement);
        }
    }

    /// Wraps `place` inside `tag(props...) { ... }`.
    pub fn wrap_element(&self, place: SourcePlace, tag: String, props: Vec<(String, String)>) {
        self.apply_structural_edit(
            SourceEdit {
                place,
                change: SourceChange::Wrap { tag, props },
                component: None,
            },
            false,
        );
    }

    /// Wraps the selected element inside `Node(class: "flex-col gap-2")`.
    pub fn wrap_selected_element(&self) {
        if let Some(place) = untrack(|| self.selected_editable_place()) {
            self.wrap_element(
                place,
                "Node".to_owned(),
                vec![("class".to_owned(), "\"flex-col gap-2\"".to_owned())],
            );
        }
    }

    /// Unwraps the container at `place`, hoisting its children into its parent.
    pub fn unwrap_element(&self, place: SourcePlace, force: bool) {
        self.apply_structural_edit(
            SourceEdit {
                place,
                change: SourceChange::Unwrap { force },
                component: None,
            },
            false,
        );
    }

    /// Unwraps the currently selected container element.
    pub fn unwrap_selected_element(&self, force: bool) {
        if !untrack(|| self.can_unwrap_selected()) {
            return;
        }
        if let Some(place) = untrack(|| self.selected_editable_place()) {
            self.unwrap_element(place, force);
        }
    }

    /// Extracts the `view!` subtree at `place` into a new `#[component] fn <name>`.
    pub fn extract_component(&self, place: SourcePlace, name: String) {
        if let Err(msg) = is_valid_component_name(&name) {
            if let Some(mut form) = untrack(|| self.source.structure.extract_form.get()) {
                form.error = Some(msg.to_owned());
                self.source.structure.extract_form.set(Some(form));
            } else {
                self.status_error.set(Some(msg.to_owned()));
            }
            return;
        }
        let clean_name = name.trim().to_owned();
        if let Some(mut form) = untrack(|| self.source.structure.extract_form.get()) {
            if form.submitting {
                return;
            }
            form.draft = clean_name.clone();
            form.error = None;
            form.submitting = true;
            self.source.structure.extract_form.set(Some(form));
        }
        self.status_note
            .set(Some(format!("Extracting & building {clean_name}\u{2026}")));
        self.apply_structural_edit(
            SourceEdit {
                place,
                change: SourceChange::ExtractComponent { name: clean_name },
                component: None,
            },
            true,
        );
    }

    /// Opens the inline searchable Insert picker anchored at the selected node.
    pub fn open_insert_picker(&self, placement: SourcePlacement) {
        if let Some(place) = untrack(|| self.selected_editable_place()) {
            self.open_insert_picker_at(place, placement);
        }
    }

    /// Opens the inline searchable Insert picker anchored at an explicit `place`.
    pub fn open_insert_picker_at(&self, target_place: SourcePlace, placement: SourcePlacement) {
        if !untrack(|| self.has_source()) || !is_editable_source_place(&target_place) {
            return;
        }
        self.source.structure.context_menu.set(None);
        self.source.structure.extract_form.set(None);
        let generation = untrack(|| self.source.structure.picker_gen.get()).wrapping_add(1);
        self.source.structure.picker_gen.set(generation);
        self.source
            .structure
            .insert_picker
            .set(Some(InsertPickerState {
                target_place,
                placement,
                query: String::new(),
                category: InsertCategory::All,
                highlighted: 0,
                generation,
            }));
        self.ensure_component_catalog();
    }

    /// Opens the inline Extract Component form anchored at the selected node.
    pub fn open_extract_form(&self) {
        if let Some(place) = untrack(|| self.selected_editable_place()) {
            self.open_extract_form_at(place);
        }
    }

    /// Opens the inline Extract Component form anchored at an explicit `place`.
    pub fn open_extract_form_at(&self, target_place: SourcePlace) {
        if !untrack(|| self.has_source()) || !is_editable_source_place(&target_place) {
            return;
        }
        self.source.structure.context_menu.set(None);
        self.source.structure.insert_picker.set(None);
        let generation = untrack(|| self.source.structure.extract_gen.get()).wrapping_add(1);
        self.source.structure.extract_gen.set(generation);
        self.source
            .structure
            .extract_form
            .set(Some(ExtractFormState {
                target_place,
                draft: String::new(),
                error: None,
                submitting: false,
                generation,
            }));
    }

    /// Selects `node_id` and opens the Elements tree context menu at `(x, y)` in root surface coords.
    pub fn open_tree_context_menu(&self, node_id: u32, x: f32, y: f32) {
        self.select_node(node_id);
        let (place, used_place) = untrack(|| {
            let tree_node = self.tree.with(|t| {
                t.as_ref()?
                    .nodes
                    .iter()
                    .find(|n| n.node_id.raw() == node_id)
                    .cloned()
            });
            let detail = self.detail.get();
            let detail_matching = detail.as_ref().filter(|d| d.node_id.raw() == node_id);
            let def_place = detail_matching
                .and_then(|d| d.place.clone())
                .or_else(|| tree_node.as_ref().and_then(|n| n.place.clone()));
            let used = tree_node.as_ref().and_then(|n| {
                n.component_used.as_ref()?;
                structural_place_of(n, detail_matching)
            });
            (def_place, used)
        });
        self.source
            .structure
            .context_menu
            .set(Some(TreeContextMenuState {
                node_id,
                place,
                used_place,
                x,
                y,
            }));
    }

    /// Closes any open context menu, insert picker, extract form (unless building), or active drag.
    pub fn close_structural_overlays(&self) {
        self.source.structure.context_menu.set(None);
        self.source.structure.insert_picker.set(None);
        self.cancel_tree_drag();
        let can_close_extract = untrack(|| {
            self.source
                .structure
                .extract_form
                .with(|f| f.as_ref().is_some_and(|form| !form.submitting))
        });
        if can_close_extract {
            self.source.structure.extract_form.set(None);
        }
    }
}
