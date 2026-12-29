//! Reactive [`VirtualFindController`] driving offscreen search, sticky-header-cleared navigation,
//! reduced-motion-aware smooth/instant jumps, automatic `replace_items` re-indexing, and focus
//! restoration.

use std::borrow::Cow;

use nativeview_reactive::{LocalSignal, ReadSignal, StoredValue, batch, create_effect, untrack};
use nativeview_tables::tables::FocusRequestToken;
use nativeview_view::{FrameLoop, use_frame_loop, use_style_env};

use crate::find::{
    FnFindSource, ItemFindHighlights, VirtualFindEngine, VirtualFindMatch, VirtualFindMatches,
    VirtualFindOptions, VirtualFindQuery, VirtualFindSource, VirtualFindStatus, VisitorFindSource,
};
use crate::view::controller::VirtualListController;

use super::keyboard::{VirtualFindInputFocusModifier, VirtualFindKeyModifier};
use super::scroll::SmoothScrollAnim;

#[derive(Clone, Copy)]
pub(super) struct FindSignals {
    pub is_open: LocalSignal<bool>,
    pub query: LocalSignal<VirtualFindQuery>,
    pub matches: LocalSignal<VirtualFindMatches>,
    pub active_index: LocalSignal<Option<usize>>,
    pub status: LocalSignal<VirtualFindStatus>,
    pub is_smooth_scrolling: LocalSignal<bool>,
    pub restore_focus_token: LocalSignal<FocusRequestToken>,
    pub focus_input_token: LocalSignal<FocusRequestToken>,
    pub reduced_motion_override: LocalSignal<Option<bool>>,
}

pub(super) struct FindState {
    pub source: Box<dyn VirtualFindSource>,
    pub engine: VirtualFindEngine,
    pub smooth_anim: Option<SmoothScrollAnim>,
    pub search_loop: Option<FrameLoop>,
    pub smooth_loop: Option<FrameLoop>,
    pub pending_initial_scroll: bool,
    pub last_mutation_epoch: u64,
}

/// `Copy` reactive controller handle for Find-in-Page across a virtualized list.
///
/// Allocates its internal state in the active `nativeview-reactive` scope and can be freely copied
/// into row renderers, keyboard handlers, search bars, and [`crate::ScrollMinimap`]. Every method
/// degrades cleanly to a no-op / empty result if either this controller's or the bound list's
/// reactive scope has been disposed.
#[derive(Clone, Copy)]
pub struct VirtualFindController {
    list: VirtualListController,
    pub(super) state: StoredValue<FindState>,
    pub(super) signals: FindSignals,
}

impl VirtualFindController {
    /// Creates a [`VirtualFindController`] scanning `source` and navigating `list`.
    pub fn new(list: VirtualListController, source: impl VirtualFindSource + 'static) -> Self {
        let initial_epoch = untrack(|| list.mutation_epoch().try_read()).unwrap_or(0);
        let signals = FindSignals {
            is_open: LocalSignal::new(false),
            query: LocalSignal::new(VirtualFindQuery::default()),
            matches: LocalSignal::new(VirtualFindMatches::empty()),
            active_index: LocalSignal::new(None),
            status: LocalSignal::new(VirtualFindStatus::default()),
            is_smooth_scrolling: LocalSignal::new(false),
            restore_focus_token: LocalSignal::new(FocusRequestToken::None),
            focus_input_token: LocalSignal::new(FocusRequestToken::None),
            reduced_motion_override: LocalSignal::new(None),
        };
        let state = StoredValue::new(FindState {
            source: Box::new(source),
            engine: VirtualFindEngine::new(),
            smooth_anim: None,
            search_loop: None,
            smooth_loop: None,
            pending_initial_scroll: false,
            last_mutation_epoch: initial_epoch,
        });
        let ctrl = Self { list, state, signals };

        let search_loop = use_frame_loop(move |_dt| ctrl.step_search());
        let smooth_loop = use_frame_loop(move |dt| ctrl.step_smooth_scroll(dt));
        let _ = state.try_write(|st| {
            st.search_loop = Some(search_loop);
            st.smooth_loop = Some(smooth_loop);
        });

        // Automatically prune out-of-bounds indices and re-index when `list` structurally mutates
        // (`replace_items`, `remove_at`, `prepend`, `append`, `insert_at`, `set_count`).
        create_effect(move || {
            let Ok(epoch) = list.mutation_epoch().try_read() else {
                return;
            };
            ctrl.sync_mutation_epoch(epoch);
        });

        ctrl
    }

    /// Creates a [`VirtualFindController`] from a text extractor closure `Fn(usize) -> Cow<'static, str>`.
    ///
    /// Automatically reads `list.item_count()` so dataset count changes are reflected without extra wiring.
    pub fn with_extractor(
        list: VirtualListController,
        extractor: impl Fn(usize) -> Cow<'static, str> + 'static,
    ) -> Self {
        let source = FnFindSource::new(
            move || untrack(|| list.item_count().try_read()).unwrap_or(0),
            move |idx| {
                let len = untrack(|| list.item_count().try_read()).unwrap_or(0);
                (idx < len).then(|| extractor(idx))
            },
        );
        Self::new(list, source)
    }

    /// Creates a [`VirtualFindController`] from a zero-copy visitor closure `Fn(usize, &mut dyn FnMut(&str))`.
    ///
    /// Ideal for datasets stored inside `LocalSignal<Vec<...>>` or `RefCell` without cloning text.
    pub fn with_visitor(
        list: VirtualListController,
        visit: impl Fn(usize, &mut dyn FnMut(&str)) + 'static,
    ) -> Self {
        let source = VisitorFindSource::new(
            move || untrack(|| list.item_count().try_read()).unwrap_or(0),
            move |idx, cb| {
                let len = untrack(|| list.item_count().try_read()).unwrap_or(0);
                if idx < len {
                    visit(idx, cb);
                    true
                } else {
                    false
                }
            },
        );
        Self::new(list, source)
    }

    /// Underlying [`VirtualListController`] driven by this find controller.
    #[inline]
    pub const fn list(self) -> VirtualListController {
        self.list
    }

    /// Whether the find bar / session is currently open.
    #[inline]
    pub fn is_open(self) -> ReadSignal<bool> {
        self.signals.is_open.read_only()
    }

    /// Active [`VirtualFindQuery`].
    #[inline]
    pub fn query(self) -> ReadSignal<VirtualFindQuery> {
        self.signals.query.read_only()
    }

    /// Immutable `Arc`-backed snapshot of all recorded matches.
    #[inline]
    pub fn matches(self) -> ReadSignal<VirtualFindMatches> {
        self.signals.matches.read_only()
    }

    /// Currently active global match index (`0..match_count()`).
    #[inline]
    pub fn active_index(self) -> ReadSignal<Option<usize>> {
        self.signals.active_index.read_only()
    }

    /// Incremental scan progress and cap-truncation status.
    #[inline]
    pub fn status(self) -> ReadSignal<VirtualFindStatus> {
        self.signals.status.read_only()
    }

    /// `true` while a smooth find-jump scroll animation is currently in progress.
    #[inline]
    pub fn is_smooth_scrolling(self) -> ReadSignal<bool> {
        self.signals.is_smooth_scrolling.read_only()
    }

    /// Edge-triggered focus-request token incremented when [`Self::close`] restores focus.
    #[inline]
    pub fn restore_focus_token(self) -> ReadSignal<FocusRequestToken> {
        self.signals.restore_focus_token.read_only()
    }

    /// Edge-triggered focus-request token incremented when [`Self::open`] opens find.
    #[inline]
    pub fn focus_input_token(self) -> ReadSignal<FocusRequestToken> {
        self.signals.focus_input_token.read_only()
    }

    /// Reactive total count of recorded matches (`0` if disposed).
    #[inline]
    pub fn match_count(self) -> usize {
        self.signals
            .matches
            .try_with(VirtualFindMatches::len)
            .unwrap_or(0)
    }

    /// Reactive snapshot of the currently active [`VirtualFindMatch`], if any.
    #[inline]
    pub fn active_match(self) -> Option<VirtualFindMatch> {
        let idx = self.signals.active_index.try_with(|v| *v).ok().flatten()?;
        self.signals
            .matches
            .try_with(|m| m.get(idx).cloned())
            .ok()
            .flatten()
    }

    /// Reactively runs `f` with a zero-allocation borrowed slice of matches for `item_index`
    /// (passes `&[]` if this controller's scope has been disposed).
    #[inline]
    pub fn with_matches_for_item<R>(
        self,
        item_index: usize,
        f: impl FnOnce(&[VirtualFindMatch]) -> R,
    ) -> R {
        match self.signals.matches.try_read() {
            Ok(snap) => f(snap.matches_for_item(item_index)),
            Err(_) => f(&[]),
        }
    }

    /// Reactive list of matches inside `item_index`.
    #[inline]
    pub fn matches_for_item(self, item_index: usize) -> Vec<VirtualFindMatch> {
        self.with_matches_for_item(item_index, <[VirtualFindMatch]>::to_vec)
    }

    /// Reactive [`ItemFindHighlights`] for `item_index` (including local active-match emphasis).
    #[inline]
    pub fn highlights_for_item(self, item_index: usize) -> ItemFindHighlights {
        let active = self.signals.active_index.try_with(|v| *v).ok().flatten();
        self.signals
            .matches
            .try_with(|m| m.highlights_for_item(item_index, active))
            .unwrap_or_default()
    }

    /// Overrides reduced-motion detection (`None` = automatically read `use_style_env().reduced_motion`).
    pub fn set_reduced_motion_override(self, reduced: Option<bool>) {
        let _ = self.signals.reduced_motion_override.try_set(reduced);
        if reduced == Some(true) {
            self.finish_smooth_scroll_immediately();
        }
    }

    /// Returns whether reduced motion is currently active (override or ambient `StyleEnv`).
    #[inline]
    pub fn is_reduced_motion(self) -> bool {
        if let Ok(Some(ov)) = self.signals.reduced_motion_override.try_with_untracked(|&v| v) {
            return ov;
        }
        untrack(|| use_style_env().reduced_motion)
    }

    /// Opens the find session and advances [`Self::focus_input_token`] so a bound find input focuses.
    pub fn open(self) {
        let Ok(cur_tok) = self.signals.focus_input_token.try_with_untracked(|&v| v) else {
            return;
        };
        let next_focus = cur_tok.next();
        batch(|| {
            let _ = self.signals.is_open.try_set(true);
            let _ = self.signals.focus_input_token.try_set(next_focus);
        });
    }

    /// Closes the find session, cancels in-flight smooth scroll / incremental scan, updates
    /// `status.is_searching = false`, and advances [`Self::restore_focus_token`] so the list
    /// container restores keyboard focus cleanly.
    pub fn close(self) {
        self.cancel_animations_and_scan();
        let Ok(was_open) = self.signals.is_open.try_with_untracked(|&v| v) else {
            return;
        };
        let next_restore = self
            .signals
            .restore_focus_token
            .try_with_untracked(|&v| v)
            .map(FocusRequestToken::next)
            .unwrap_or(FocusRequestToken::None);
        let next_status = self.state.try_with(|st| st.engine.status()).ok();
        batch(|| {
            let _ = self.signals.is_open.try_set(false);
            if let Some(status) = next_status {
                let _ = self.signals.status.try_set(status);
            }
            if was_open && next_restore.is_some() {
                let _ = self.signals.restore_focus_token.try_set(next_restore);
            }
        });
    }

    /// Updates only the query text while preserving existing [`VirtualFindOptions`].
    pub fn set_query_text(self, text: impl Into<String>) {
        let Ok(options) = self.signals.query.try_with_untracked(|q| q.options) else {
            return;
        };
        self.set_query(VirtualFindQuery::with_options(text, options));
    }

    /// Updates [`VirtualFindOptions`] and re-runs the current query when non-empty.
    pub fn set_options(self, options: VirtualFindOptions) {
        let Ok(text) = self.signals.query.try_with_untracked(|q| q.text.clone()) else {
            return;
        };
        self.set_query(VirtualFindQuery::with_options(text, options));
    }

    /// Sets `query` and runs the first search chunk synchronously (completing immediately when
    /// `total_items <= chunk_size` or `chunk_size == 0`, and scheduling remaining chunks via the
    /// surface frame loop on huge lists).
    pub fn set_query(self, query: VirtualFindQuery) {
        self.cancel_smooth_scroll();
        let list_count = untrack(|| self.list.item_count().try_read()).unwrap_or(0);
        let cur_epoch = untrack(|| self.list.mutation_epoch().try_read()).unwrap_or(0);
        let Ok(scroll_target) = self.state.try_write(|st| {
            st.last_mutation_epoch = cur_epoch;
            let total = st.source.item_count().min(list_count);
            let chunk = query.options.chunk_size;
            st.engine.start(query.clone(), total);
            let more = st.engine.step(st.source.as_ref(), chunk);
            let first = st.engine.active_match().cloned();
            st.pending_initial_scroll = first.is_none() && more;
            if more && let Some(ref lp) = st.search_loop {
                lp.start();
            } else if let Some(ref lp) = st.search_loop {
                lp.stop();
            }
            first
        }) else {
            return;
        };
        self.sync_signals(true);
        if let Some(m) = scroll_target {
            self.scroll_to_match(&m);
        }
    }

    /// Clears the query text and all matches without closing the find session.
    pub fn clear(self) {
        self.cancel_animations_and_scan();
        let _ = self.state.try_write(|st| st.engine.clear());
        self.sync_signals(true);
    }

    /// Re-runs the active query against the current source (preserving the closest valid active
    /// match index cleanly).
    pub fn reindex(self) {
        let Ok(prev_active) = self.signals.active_index.try_with_untracked(|&v| v) else {
            return;
        };
        let Ok(query) = self.signals.query.try_with_untracked(Clone::clone) else {
            return;
        };
        if query.is_empty() {
            let _ = self.state.try_write(|st| {
                st.pending_initial_scroll = false;
                st.engine.clear();
            });
            self.sync_signals(true);
            return;
        }
        let list_count = untrack(|| self.list.item_count().try_read()).unwrap_or(0);
        let cur_epoch = untrack(|| self.list.mutation_epoch().try_read()).unwrap_or(0);
        let _ = self.state.try_write(|st| {
            st.last_mutation_epoch = cur_epoch;
            st.pending_initial_scroll = false;
            let total = st.source.item_count().min(list_count);
            let chunk = query.options.chunk_size;
            st.engine.start(query, total);
            let more = st.engine.step(st.source.as_ref(), chunk);
            if let Some(prev) = prev_active {
                let len = st.engine.match_count();
                if len > 0 {
                    let _ = st.engine.jump_to_match(prev.min(len - 1));
                }
            }
            if more && let Some(ref lp) = st.search_loop {
                lp.start();
            } else if let Some(ref lp) = st.search_loop {
                lp.stop();
            }
        });
        self.sync_signals(true);
    }

    /// Advances an incremental chunked search by one chunk (`options.chunk_size`).
    /// Returns `true` while additional chunks remain.
    pub fn step_search(self) -> bool {
        self.run_search_step(false)
    }

    /// Synchronously finishes all remaining chunks of an active incremental search.
    pub fn finish_search(self) {
        let _ = self.run_search_step(true);
    }

    fn run_search_step(self, drain_all: bool) -> bool {
        let Ok((more, changed, scroll_target)) = self.state.try_write(|st| {
            if !st.engine.status().is_searching {
                return (false, false, None);
            }
            let had_active = st.engine.active_match().is_some();
            let chunk = if drain_all {
                0
            } else {
                st.engine.query().options.chunk_size
            };
            let more = st.engine.step(st.source.as_ref(), chunk);
            let scroll_target = if !had_active && st.pending_initial_scroll {
                st.engine.active_match().cloned().inspect(|_| {
                    st.pending_initial_scroll = false;
                })
            } else {
                None
            };
            if !more || drain_all {
                st.pending_initial_scroll = false;
                if let Some(ref lp) = st.search_loop {
                    lp.stop();
                }
            }
            (more && !drain_all, true, scroll_target)
        }) else {
            return false;
        };
        if changed {
            self.sync_signals(false);
        }
        if let Some(m) = scroll_target {
            self.scroll_to_match(&m);
        }
        more
    }

    /// Advances to the next match (wrapping cleanly from last -> first) and scrolls the list.
    pub fn next_match(self) -> Option<VirtualFindMatch> {
        self.navigate_match(VirtualFindEngine::next_match)
    }

    /// Moves to the previous match (wrapping cleanly from first -> last) and scrolls the list.
    pub fn prev_match(self) -> Option<VirtualFindMatch> {
        self.navigate_match(VirtualFindEngine::prev_match)
    }

    /// Jumps directly to global match `index` (if in range) and scrolls the list.
    pub fn jump_to_match(self, index: usize) -> Option<VirtualFindMatch> {
        self.navigate_match(|eng| eng.jump_to_match(index))
    }

    fn navigate_match(
        self,
        step: impl FnOnce(&mut VirtualFindEngine) -> Option<&VirtualFindMatch>,
    ) -> Option<VirtualFindMatch> {
        self.sync_if_list_mutated();
        let matched = self
            .state
            .try_write(|st| {
                st.pending_initial_scroll = false;
                step(&mut st.engine).cloned()
            })
            .ok()
            .flatten();
        self.sync_active_signal();
        if let Some(ref m) = matched {
            self.scroll_to_match(m);
        }
        matched
    }

    /// Returns a composable [`nativeview_view::Modifier`] wiring `Cmd/Ctrl+F`, `Enter`/`F3`,
    /// `Shift+Enter`/`Shift+F3`, `Cmd/Ctrl+G`, `Escape`, and automatic focus restoration on close.
    #[inline]
    pub const fn key_shortcuts(self) -> VirtualFindKeyModifier {
        VirtualFindKeyModifier::new(self)
    }

    /// Returns a composable [`nativeview_view::Modifier`] focusing the attached find search input
    /// whenever [`Self::open`] is triggered.
    #[inline]
    pub const fn focus_input_modifier(self) -> VirtualFindInputFocusModifier {
        VirtualFindInputFocusModifier::new(self)
    }

    fn sync_if_list_mutated(self) {
        if let Ok(epoch) = untrack(|| self.list.mutation_epoch().try_read()) {
            self.sync_mutation_epoch(epoch);
        }
    }

    fn sync_mutation_epoch(self, epoch: u64) {
        let changed = self
            .state
            .try_write(|st| {
                if st.last_mutation_epoch != epoch {
                    st.last_mutation_epoch = epoch;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        if changed {
            self.on_list_mutated();
        }
    }

    fn on_list_mutated(self) {
        self.cancel_smooth_scroll();
        let new_count = untrack(|| self.list.item_count().try_read()).unwrap_or(0);
        let has_query = self
            .signals
            .query
            .try_with_untracked(|q| !q.is_empty())
            .unwrap_or(false);
        let _ = self.state.try_write(|st| {
            st.pending_initial_scroll = false;
            st.engine.prune_out_of_bounds(new_count);
        });
        if has_query {
            self.reindex();
        } else {
            self.sync_signals(false);
        }
    }

    fn cancel_animations_and_scan(self) {
        let _ = self.state.try_write(|st| {
            st.smooth_anim = None;
            st.pending_initial_scroll = false;
            st.engine.cancel_search();
            if let Some(ref lp) = st.smooth_loop {
                lp.stop();
            }
            if let Some(ref lp) = st.search_loop {
                lp.stop();
            }
        });
        if self
            .signals
            .is_smooth_scrolling
            .try_with_untracked(|&v| v)
            .unwrap_or(false)
        {
            let _ = self.signals.is_smooth_scrolling.try_set(false);
        }
    }

    fn sync_signals(self, include_query: bool) {
        let Ok((query_opt, matches, active, status)) = self.state.try_with(|st| {
            let q = include_query.then(|| st.engine.query().clone());
            let m = VirtualFindMatches::from_slice(st.engine.matches());
            (q, m, st.engine.active_index(), st.engine.status())
        }) else {
            return;
        };
        batch(|| {
            if let Some(q) = query_opt {
                let _ = self.signals.query.try_set(q);
            }
            let _ = self.signals.matches.try_set(matches);
            let _ = self.signals.active_index.try_set(active);
            let _ = self.signals.status.try_set(status);
        });
    }

    fn sync_active_signal(self) {
        let Ok(active) = self.state.try_with(|st| st.engine.active_index()) else {
            return;
        };
        let cur = self.signals.active_index.try_with_untracked(|&v| v).ok();
        if cur != Some(active) {
            let _ = self.signals.active_index.try_set(active);
        }
    }
}
