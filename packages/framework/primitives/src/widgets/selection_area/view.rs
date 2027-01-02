//! Reactive [`SelectionHandle`], [`FindInPageHandle`], clipboard exchange context, and
//! [`SelectionArea`] component wiring keyboard shortcuts, drag/multi-click selection, clipboard
//! copy, and find-in-page.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_engine::TextExchange;
use nativeview_reactive::{
    Callback, LocalSignal, on_cleanup, provide_context, try_use_context, untrack,
};
use nativeview_store::NvTable;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    Accessibility, AriaLive, ColorSchemeHint, DebugId, Display, Interaction, Layout, TextContent,
    Typography, UserSelect, Visibility, Visual,
};
use nativeview_view::{
    AnyModifier, AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
    on_reconcile_end, table_effect,
};

use super::controller::{SelectableParagraph, SelectionController};
use super::find_in_page::{FindInPageController, FindMatch, FindScrollTarget};

/// Brings the area at the node up to date, given whether it is disabled.
type SyncArea = dyn Fn(&mut nativeview_store::Transaction<'_>, nativeview_store::NodeId, bool);

/// Shared reactive handle to a clipboard [`TextExchange`] injected into the view tree.
#[derive(Clone)]
pub struct ClipboardExchangeHandle {
    inner: Rc<RefCell<Box<dyn TextExchange>>>,
}

impl ClipboardExchangeHandle {
    /// Wraps an OS or in-memory [`TextExchange`] implementation.
    pub fn new(exchange: Box<dyn TextExchange>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(exchange)),
        }
    }

    /// Writes `text` to the underlying clipboard exchange, returning `true` on success.
    pub fn set_text(&self, text: &str) -> bool {
        self.inner.borrow_mut().set_text(text)
    }

    /// Reads plain UTF-8 text from the underlying clipboard exchange, if available.
    pub fn get_text(&self) -> Option<String> {
        self.inner.borrow_mut().get_text()
    }
}

/// Provides a [`ClipboardExchangeHandle`] to descendant [`SelectionArea`]s.
pub fn provide_clipboard_exchange(exchange: Box<dyn TextExchange>) -> ClipboardExchangeHandle {
    let handle = ClipboardExchangeHandle::new(exchange);
    provide_context(handle.clone());
    handle
}

/// Returns the nearest provided [`ClipboardExchangeHandle`], if any.
#[inline]
pub fn use_clipboard_exchange() -> Option<ClipboardExchangeHandle> {
    try_use_context::<ClipboardExchangeHandle>()
}

/// A controller that several handles share and whose readers subscribe to its changes.
struct Tracked<C: 'static> {
    inner: Rc<RefCell<C>>,
    revision: LocalSignal<u32>,
}

impl<C: 'static> Clone for Tracked<C> {
    fn clone(&self) -> Self {
        Self { inner: Rc::clone(&self.inner), revision: self.revision }
    }
}

impl<C: 'static> Tracked<C> {
    fn new(controller: C) -> Self {
        Self { inner: Rc::new(RefCell::new(controller)), revision: LocalSignal::new(0) }
    }

    fn with<R>(&self, f: impl FnOnce(&C) -> R) -> R {
        let _ = self.revision.get();
        f(&self.inner.borrow())
    }

    fn with_mut<R>(&self, f: impl FnOnce(&mut C) -> R) -> R {
        let res = f(&mut self.inner.borrow_mut());
        self.revision.set(self.revision.peek().wrapping_add(1));
        res
    }
}

/// Shared reactive handle to the enclosing [`SelectionArea`]'s [`SelectionController`].
#[derive(Clone)]
pub struct SelectionHandle {
    controller: Tracked<SelectionController>,
}

impl SelectionHandle {
    /// Creates a new [`SelectionHandle`].
    pub fn new() -> Self {
        Self {
            controller: Tracked::new(SelectionController::new()),
        }
    }

    /// Reads the controller while subscribing to selection changes.
    pub fn with<R>(&self, f: impl FnOnce(&SelectionController) -> R) -> R {
        self.controller.with(f)
    }

    /// Mutates the controller and notifies reactive subscribers.
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut SelectionController) -> R) -> R {
        self.controller.with_mut(f)
    }

    /// Extracts the currently selected text across paragraphs.
    pub fn selected_text(&self) -> String {
        self.with(SelectionController::selected_text)
    }

    /// Starts dragging the start (`is_start == true`) or end touch handle, enabling crossing.
    pub fn begin_handle_drag(&self, is_start: bool) -> bool {
        self.with_mut(|c| c.begin_handle_drag(is_start))
    }

    /// Synchronizes selection and optional find-in-page highlights into `tx` for all paragraphs
    /// that carry a backing `NodeId`.
    #[cfg(feature = "overlays")]
    pub fn sync_highlights(
        &self,
        tx: &mut nativeview_store::Transaction<'_>,
        find: Option<&FindInPageHandle>,
        dark_scheme: bool,
    ) {
        self.with_mut(|sel| {
            if let Some(f) = find {
                f.with(|fc| sel.sync_highlights(tx, Some(fc), dark_scheme));
            } else {
                sel.sync_highlights(tx, None, dark_scheme);
            }
        });
    }

    pub(super) fn revision_signal(&self) -> LocalSignal<u32> {
        self.controller.revision
    }
}

impl Default for SelectionHandle {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns the [`SelectionHandle`] of the nearest enclosing [`SelectionArea`], if mounted.
#[inline]
pub fn use_selection_controller() -> Option<SelectionHandle> {
    try_use_context::<SelectionHandle>()
}

/// Shared reactive handle to the enclosing [`SelectionArea`]'s [`FindInPageController`].
#[derive(Clone)]
pub struct FindInPageHandle {
    controller: Tracked<FindInPageController>,
}

impl FindInPageHandle {
    /// Creates a new [`FindInPageHandle`].
    pub fn new() -> Self {
        Self {
            controller: Tracked::new(FindInPageController::new()),
        }
    }

    /// Reads the find-in-page controller while subscribing to updates.
    pub fn with<R>(&self, f: impl FnOnce(&FindInPageController) -> R) -> R {
        self.controller.with(f)
    }

    /// Mutates the find-in-page controller and notifies reactive subscribers.
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut FindInPageController) -> R) -> R {
        self.controller.with_mut(f)
    }

    /// Updates the query against `selection`'s paragraphs and returns the match count.
    pub fn set_query(&self, query: &str, selection: &SelectionHandle) -> usize {
        selection.with(|sel| {
            self.with_mut(|find| {
                find.set_query(query, sel.paragraphs());
                find.match_count()
            })
        })
    }

    /// Advances to the next match (wrap-around).
    pub fn next_match(&self) -> Option<FindMatch> {
        self.with_mut(FindInPageController::next_match)
    }

    /// Moves to the previous match (wrap-around).
    pub fn prev_match(&self) -> Option<FindMatch> {
        self.with_mut(FindInPageController::prev_match)
    }

    /// Scrolls the active match rectangle into view inside `scene` using `selection`'s paragraphs.
    #[cfg(feature = "overlays")]
    pub fn scroll_active_match_into_view<L: nativeview_layout::StoreLayoutEngine>(
        &self,
        store: &nativeview_store::NodeStore,
        scene: &mut nativeview_layout::LaidOutScene<L>,
        selection: &SelectionHandle,
        match_rect_local: Option<nativeview_engine::LayoutRect>,
        scrolled_containers: Option<&mut Vec<nativeview_store::NodeId>>,
    ) -> bool {
        selection.with(|sel| {
            self.with(|find| {
                find.scroll_active_match_into_view(
                    store,
                    scene,
                    sel.paragraphs(),
                    match_rect_local,
                    scrolled_containers,
                )
            })
        })
    }

    pub(super) fn revision_signal(&self) -> LocalSignal<u32> {
        self.controller.revision
    }
}

impl Default for FindInPageHandle {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns the [`FindInPageHandle`] of the nearest enclosing [`SelectionArea`], if mounted.
#[inline]
pub fn use_find_in_page() -> Option<FindInPageHandle> {
    try_use_context::<FindInPageHandle>()
}

/// Cross-paragraph selectable text container with built-in find-in-page support.
///
/// Sets inherited `Typography::user_select(UserSelect::Text)` (or `UserSelect::None` when
/// `disabled: true`), provides both [`SelectionHandle`] and [`FindInPageHandle`] via context, and
/// routes `Cmd/Ctrl+A`, `Shift+Arrow*`, `Shift+Home/End`, `Cmd/Ctrl+F`, `Enter`/`Shift+Enter`
/// (find navigation), `Escape` (dismiss find then clear selection), and `Cmd/Ctrl+C` (writing to
/// the provided [`ClipboardExchangeHandle`] and invoking `on_copy`).
#[component]
pub fn SelectionArea(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_copy: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_scroll_to_match: Option<Callback<FindScrollTarget>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let handle = SelectionHandle::new();
    let find_handle = FindInPageHandle::new();
    let clipboard = use_clipboard_exchange();
    #[cfg(feature = "overlays")]
    let scroll_ctl = crate::into_view::use_scroll_into_view_controller(
        crate::into_view::ScrollIntoViewOptions::nearest()
            .behavior(crate::into_view::ScrollIntoViewBehavior::Instant),
    );
    provide_context(handle.clone());
    provide_context(find_handle.clone());

    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();

    let mut mods = ModifierList::new();
    let sel_rev = handle.revision_signal();
    let find_rev = find_handle.revision_signal();
    let sync_sel = handle.clone();
    let sync_find = find_handle.clone();
    let last_active_match: Rc<RefCell<Option<FindMatch>>> = Rc::new(RefCell::new(None));
    let sync_last_match = Rc::clone(&last_active_match);
    let last_doc_epochs: Rc<Cell<[u64; 6]>> = Rc::new(Cell::new([u64::MAX; 6]));
    let sync_epochs = Rc::clone(&last_doc_epochs);
    let read_epochs = |store: &nativeview_store::NodeStore| -> [u64; 6] {
        [
            store.structure_epoch(),
            store.text_slab_epoch(),
            store.table_epoch(TextContent::slot()),
            store.table_epoch(Typography::slot()),
            store.table_epoch(Visual::slot()),
            store.table_epoch(Layout::slot()),
        ]
    };
    let sync_area: Rc<SyncArea> = Rc::new(move |tx, node, d| {
        tx.edit::<Interaction>(node).focusable(!d);
        let mut pending_scroll_target: Option<FindScrollTarget> = None;
        {
            let mut sel_ref = sync_sel.controller.inner.borrow_mut();
            let mut docs_changed = false;
            if sel_ref.auto_registered || sel_ref.paragraphs.is_empty() {
                let prev_anchor_id = sel_ref
                    .anchor
                    .and_then(|p| sel_ref.paragraphs.get(p.paragraph).and_then(|x| x.node_id));
                let prev_focus_id = sel_ref
                    .focus
                    .and_then(|p| sel_ref.paragraphs.get(p.paragraph).and_then(|x| x.node_id));
                let mut stack = std::mem::take(&mut sel_ref.walk_stack_scratch);
                stack.clear();
                stack.push(node);
                let mut count = 0usize;
                let mut same = true;
                while let Some(id) = stack.pop() {
                    if tx
                        .store()
                        .try_row::<Layout>(id)
                        .is_some_and(|l| l.display() == Display::None)
                    {
                        continue;
                    }
                    if let Some(tc) = tx.store().try_row::<TextContent>(id)
                        && !tc.text().is_empty()
                    {
                        // Skip text hidden via inherited `Visibility::Hidden`.
                        let mut visible = true;
                        let mut vcur = Some(id);
                        while let Some(nid) = vcur {
                            if let Some(v) = tx.store().try_row::<Visual>(nid)
                                && v.visibility() != Visibility::Inherit
                            {
                                visible = v.visibility() == Visibility::Visible;
                                break;
                            }
                            vcur = tx.store().parent(nid);
                        }
                        if visible {
                            let mut us = if d {
                                UserSelect::None
                            } else {
                                UserSelect::Text
                            };
                            let mut cur = Some(id);
                            while let Some(nid) = cur {
                                if let Some(t) = tx.store().try_row::<Typography>(nid)
                                    && t.is_user_select_explicit()
                                {
                                    us = t.user_select();
                                    break;
                                }
                                if nid == node {
                                    break;
                                }
                                cur = tx.store().parent(nid);
                            }
                            if let Some(prev) = sel_ref.paragraphs.get(count)
                                && prev.node_id == Some(id)
                                && prev.text == tc.text()
                                && prev.user_select == us
                            {
                                // Unchanged paragraph at `count`: 0 allocations on warm sync!
                            } else {
                                same = false;
                                if count < sel_ref.paragraphs.len() {
                                    sel_ref.paragraphs[count].node_id = Some(id);
                                    sel_ref.paragraphs[count].text.clear();
                                    sel_ref.paragraphs[count].text.push_str(tc.text());
                                    sel_ref.paragraphs[count].user_select = us;
                                } else {
                                    sel_ref.paragraphs.push(
                                        SelectableParagraph::new(
                                            format!("node-{}", id.raw()),
                                            tc.text(),
                                        )
                                        .with_node(id)
                                        .with_user_select(us),
                                    );
                                }
                            }
                            count += 1;
                        }
                    }
                    for &child in tx.store().children(id).iter().rev() {
                        // Isolate nested SelectionAreas: stop traversal at nested area roots.
                        if child != node
                            && tx
                                .store()
                                .try_row::<DebugId>(child)
                                .is_some_and(|dbg| dbg.slot() == "selection-area")
                        {
                            continue;
                        }
                        stack.push(child);
                    }
                }
                sel_ref.walk_stack_scratch = stack;
                if count != sel_ref.paragraphs.len() {
                    sel_ref.paragraphs.truncate(count);
                    same = false;
                }
                if count > 0 {
                    sel_ref.auto_registered = true;
                    // Reconcile existing endpoints by generation-aware NodeId identity, clearing
                    // selection if either endpoint disappeared or became `user_select: none`.
                    if !same && let (Some(aid), Some(fid)) = (prev_anchor_id, prev_focus_id) {
                        let new_a = sel_ref
                            .paragraphs
                            .iter()
                            .position(|p| p.node_id == Some(aid) && p.is_selectable());
                        let new_f = sel_ref
                            .paragraphs
                            .iter()
                            .position(|p| p.node_id == Some(fid) && p.is_selectable());
                        if let (Some(na), Some(nf), Some(oa), Some(of)) =
                            (new_a, new_f, sel_ref.anchor, sel_ref.focus)
                        {
                            sel_ref.anchor = Some(sel_ref.clamp_point(
                                super::controller::SelectionPoint::new(na, oa.byte_offset),
                            ));
                            sel_ref.focus = Some(sel_ref.clamp_point(
                                super::controller::SelectionPoint::new(nf, of.byte_offset),
                            ));
                        } else {
                            sel_ref.clear();
                        }
                    }
                } else if sel_ref.auto_registered {
                    sel_ref.clear();
                }
                docs_changed = !same;
            }
            let mut dark_scheme = false;
            let mut cur = Some(node);
            while let Some(nid) = cur {
                if let Some(v) = tx.store().try_row::<Visual>(nid) {
                    match v.color_scheme() {
                        ColorSchemeHint::Dark => {
                            dark_scheme = true;
                            break;
                        }
                        ColorSchemeHint::Light => {
                            dark_scheme = false;
                            break;
                        }
                        ColorSchemeHint::Auto => {}
                    }
                }
                cur = tx.store().parent(nid);
            }
            let mut find_ref = sync_find.controller.inner.borrow_mut();
            if docs_changed && find_ref.is_open() {
                let q = find_ref.query().to_owned();
                find_ref.set_query(&q, sel_ref.paragraphs());
            }
            if d {
                sel_ref.clear();
            }
            #[cfg(feature = "overlays")]
            sel_ref.sync_highlights(tx, Some(&find_ref), dark_scheme);
            #[cfg(not(feature = "overlays"))]
            let _ = dark_scheme;
            if find_ref.is_open() {
                let status = match find_ref.current_match_display() {
                    Some((cur, total)) => format!("{cur} of {total} matches"),
                    None => String::from("No matches"),
                };
                tx.edit::<Accessibility>(node)
                    .live(Some(AriaLive::Polite))
                    .value_text(&status);
                let active = find_ref.active_match();
                if *sync_last_match.borrow() != active {
                    *sync_last_match.borrow_mut() = active;
                    pending_scroll_target =
                        find_ref.active_match_scroll_target(sel_ref.paragraphs());
                }
            } else {
                *sync_last_match.borrow_mut() = None;
                if tx
                    .store()
                    .try_row::<Accessibility>(node)
                    .is_some_and(|a| a.live().is_some())
                {
                    tx.edit::<Accessibility>(node).live(None).value_text("");
                }
            }
        }
        sync_epochs.set(read_epochs(tx.store()));
        // Both RefCell borrows are dropped before invoking scroll reveal / user callback.
        if let Some(target) = pending_scroll_target {
            #[cfg(feature = "overlays")]
            if let Some(target_node) = target.node_id {
                if target.start_byte < target.end_byte {
                    scroll_ctl.scroll_to_node_range(
                        target_node,
                        target.start_byte,
                        target.end_byte,
                    );
                } else {
                    scroll_ctl.scroll_to_node(target_node);
                }
            }
            if let Some(cb) = on_scroll_to_match {
                let _ = cb.try_call(target);
            }
        }
    });
    let sync_for_effect = Rc::clone(&sync_area);
    let sync_prop = Prop::Derived(Box::new(move || {
        (dis_copy.get(), sel_rev.get(), find_rev.get())
    }));
    mods.push(AnyModifier::new(table_effect(
        sync_prop,
        move |tx, node, &(d, _, _)| sync_for_effect(tx, node, d),
    )));
    let sync_for_reconcile = Rc::clone(&sync_area);
    let epochs_for_reconcile = Rc::clone(&last_doc_epochs);
    mods.push(AnyModifier::new(on_reconcile_end(move |tx, node| {
        let store = tx.store();
        let pending = store.has_pending_structure_changes()
            || store.has_pending_table_changes(TextContent::slot())
            || store.has_pending_table_changes(Typography::slot())
            || store.has_pending_table_changes(Visual::slot())
            || store.has_pending_table_changes(Layout::slot());
        if pending || read_epochs(store) != epochs_for_reconcile.get() {
            sync_for_reconcile(tx, node, untrack(|| dis_copy.get()));
        }
    })));
    let cleanup_sel = handle.clone();
    let cleanup_find = find_handle.clone();
    on_cleanup(move || {
        cleanup_sel.controller.inner.borrow_mut().clear();
        cleanup_find.controller.inner.borrow_mut().dismiss();
    });
    mods.extend_list(with);

    let key_handle = handle.clone();
    let key_find = find_handle.clone();
    Node::new()
        .test_id(test_id)
        .data_slot("selection-area")
        .class(class)
        .style(move || {
            let mode = if dis_copy.get() {
                UserSelect::None
            } else {
                UserSelect::Text
            };
            TypedStyle::new()
                .user_select(mode)
                .merge_opt(nv_copy.get().as_ref())
        })
        .with(mods)
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if untrack(|| dis_copy.get()) {
                return;
            }
            let ev = cx.event();
            let primary = ev.meta() || ev.ctrl();
            let shift = ev.shift();
            let alt = ev.alt();
            match ev.key() {
                "a" | "A" if primary => {
                    cx.stop_propagation();
                    key_handle.with_mut(SelectionController::select_all);
                }
                "c" | "C" if primary => {
                    let selected = key_handle.selected_text();
                    if !selected.is_empty() {
                        let copied_to_clip =
                            clipboard.as_ref().is_some_and(|cb| cb.set_text(&selected));
                        if copied_to_clip || on_copy.is_some() {
                            cx.stop_propagation();
                        }
                        if let Some(cb) = on_copy {
                            let _ = cb.try_call(selected);
                        }
                    }
                }
                "f" | "F" if primary => {
                    cx.stop_propagation();
                    key_find.with_mut(FindInPageController::open);
                }
                "Enter" if key_find.with(FindInPageController::is_open) => {
                    cx.stop_propagation();
                    // Active-match change ticks `find_rev`, which notifies `on_scroll_to_match`
                    // once from the centralized reactive effect with all borrows released.
                    let _ = if shift {
                        key_find.prev_match()
                    } else {
                        key_find.next_match()
                    };
                }
                "Escape" => {
                    if key_find.with(FindInPageController::is_open) {
                        cx.stop_propagation();
                        key_find.with_mut(FindInPageController::dismiss);
                    } else {
                        key_handle.with_mut(SelectionController::clear);
                    }
                }
                key @ ("ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" | "Home" | "End")
                    if shift =>
                {
                    let word_mod = alt || ev.ctrl();
                    let line_mod = ev.meta();
                    if key_handle.with_mut(|c| c.extend_by_key(key, true, word_mod, line_mod)) {
                        cx.stop_propagation();
                    }
                }
                _ => {}
            }
        })
        .child(children)
}
