//! Cross-platform Rust scroll-spy state, programmatic ToC jump coordination, and timed copy-reset
//! scheduling shared identically across Web (`WebBackend`) and native desktop/mobile hosts
//! (`SkiaBackend` / `HeadlessBackend`).

use std::collections::BTreeMap;

use nativeview_mdx::TocHeading;
use nativeview_reactive::{create_effect, on_cleanup, StoredValue, Task};

use crate::hooks::DocsState;
use crate::primitives::stage::STAGE_ANCHOR;
use crate::search_helpers::active_heading_for_scroll_iter;

/// Vertical threshold (pt) from the top of `docs-main-scroll` below which a heading activates.
pub const SCROLL_SPY_OFFSET_PT: f32 = 48.0;

/// Top breathing room (pt) preserved above a heading when jumping via ToC / `#anchor` click.
pub const SCROLL_JUMP_TOP_PADDING_PT: f32 = 24.0;

/// Default auto-reset duration (ms) for `"✓ Copied"` feedback across Web and native hosts.
pub const DEFAULT_COPY_RESET_MS: u32 = 2000;

/// How far (pt) a scroll goes before it takes the place of the heading that a jump went to.
const PIN_EPS_PT: f32 = 2.0;

/// Bottom-of-page threshold (pt) so short trailing sections activate when scrolled to the bottom.
const AT_BOTTOM_EPS_PT: f32 = 2.0;

/// Fallback navbar height subtracted from the full viewport when container layout has not yet been
/// reported by a host.
const FALLBACK_NAVBAR_HEIGHT_PT: f32 = 56.0;

/// Where the scroll container lands when a page is entered.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PageScroll {
    /// A new history entry: the top of the page.
    Top,
    /// Leave the offset alone (a heading anchor jump or `StateSlab` scroll restoration follows).
    Keep,
}

/// Cross-platform scroll-spy and declarative programmatic-scroll state for `docs-main-scroll`.
#[derive(Debug, Clone, Default)]
pub struct DocsScrollSpyState {
    scroll_y: f32,
    content_height: f32,
    viewport_height: f32,
    container_top: Option<f32>,
    heading_order: Vec<String>,
    heading_abs_y: BTreeMap<String, f32>,
    heading_content_y: Vec<(String, f32)>,
    requested_scroll_y: Option<f32>,
    requested_scroll_seq: u32,
    /// Where the last jump went. Its heading stays active until people scroll away from there, also on a page that ends
    /// too early to bring the heading to the top.
    pinned_y: Option<f32>,
    pending_anchor_scroll: Option<String>,
}

impl DocsScrollSpyState {
    /// Seeds scroll-spy heading order for an initial page's ToC (H2 & H3 headings).
    pub fn for_page_toc(toc: &[TocHeading]) -> Self {
        let mut state = Self::default();
        state.set_heading_order_from_toc(toc);
        state
    }

    fn set_heading_order_from_toc(&mut self, toc: &[TocHeading]) {
        self.heading_order.clear();
        let has_h2 = toc.iter().any(|h| h.level == 2);
        for h in toc {
            if h.level == 2 || (!has_h2 && h.level == 3) {
                self.heading_order.push(h.id.clone());
            }
        }
    }

    /// Asks for a scroll. The number makes the same place a new request.
    fn bump_requested_scroll(&mut self, target_y: f32, is_pinned: bool) {
        let clamped = if target_y.is_finite() {
            target_y.max(0.0)
        } else {
            0.0
        };
        let next_seq = match self.requested_scroll_seq.wrapping_add(1) {
            0 => 1,
            s => s,
        };
        self.requested_scroll_y = Some(clamped);
        self.requested_scroll_seq = next_seq;
        self.pinned_y = is_pinned.then_some(clamped);
    }

    fn rebuild_content_offsets_from_abs(&mut self) {
        let Some(container_top) = self.container_top else {
            return;
        };
        if self.heading_abs_y.is_empty() {
            return;
        }
        self.heading_content_y.clear();
        if !self.heading_order.is_empty() {
            for id in &self.heading_order {
                if let Some(&abs_y) = self.heading_abs_y.get(id)
                    && abs_y.is_finite()
                {
                    self.heading_content_y
                        .push((id.clone(), (abs_y - container_top).max(0.0)));
                }
            }
        } else {
            for (id, &abs_y) in &self.heading_abs_y {
                if abs_y.is_finite() {
                    self.heading_content_y
                        .push((id.clone(), (abs_y - container_top).max(0.0)));
                }
            }
        }
    }

    fn try_resolve_pending_anchor(&mut self) -> bool {
        let Some(anchor) = self.pending_anchor_scroll.clone() else {
            return false;
        };
        let found = self.heading_content_y.iter().any(|(id, _)| id == &anchor)
            || (self.container_top.is_some()
                && self.heading_abs_y.get(&anchor).is_some_and(|y| y.is_finite()));
        if found {
            self.pending_anchor_scroll = None;
            return self.jump_to_anchor(&anchor);
        }
        false
    }

    /// Resets per-page heading measurements on route navigation and requests `scroll`.
    pub fn reset_for_page(&mut self, toc: &[TocHeading], scroll: PageScroll) {
        self.scroll_y = 0.0;
        self.content_height = 0.0;
        // The stage stays mounted across the pages of a module, so a page that puts it at the same
        // place raises no new layout event for it.
        self.heading_abs_y.retain(|id, _| id == STAGE_ANCHOR);
        self.heading_content_y.clear();
        self.pinned_y = None;
        self.pending_anchor_scroll = None;
        self.set_heading_order_from_toc(toc);
        match scroll {
            PageScroll::Top => self.bump_requested_scroll(0.0, false),
            PageScroll::Keep => {}
        }
    }

    /// Seeds scroll-spy with restored `(scroll_y, content_height)` hydrated from `StateSlab` so
    /// the active heading highlights immediately: a host does not tell of a scroll that the app asked for.
    pub fn seed_restored_metrics(&mut self, scroll_y: f32, content_height: f32) {
        self.pending_anchor_scroll = None;
        self.pinned_y = None;
        if scroll_y.is_finite() {
            self.scroll_y = scroll_y.max(0.0);
        }
        if content_height.is_finite() && content_height > 0.0 {
            self.content_height = content_height;
        }
    }

    /// Requests a scroll to `y` (e.g. a restored history offset). It pins no heading, so scroll-spy
    /// evaluates the one at the new offset, which counts as current from now on. It replaces any
    /// anchor jump still waiting for its heading's layout (e.g. an unresolved `#missing` anchor),
    /// which would otherwise pin scroll-spy.
    pub fn request_scroll(&mut self, y: f32) {
        self.pending_anchor_scroll = None;
        self.bump_requested_scroll(y, false);
        if let Some(clamped) = self.requested_scroll_y {
            self.scroll_y = clamped;
        }
    }

    /// Records the laid-out absolute top and viewport height of `docs-main-scroll` from
    /// `LayoutEvent::Layout`. Returns `true` if a pending anchor jump resolved into a scroll request.
    pub fn record_container_layout(&mut self, container_top: f32, viewport_height: f32) -> bool {
        if container_top.is_finite() {
            self.container_top = Some(container_top);
        }
        if viewport_height.is_finite() && viewport_height > 0.0 {
            self.viewport_height = viewport_height;
        }
        self.rebuild_content_offsets_from_abs();
        self.try_resolve_pending_anchor()
    }

    /// Records a ToC heading's laid-out absolute pre-scroll Y coordinate from `LayoutEvent::Layout`.
    /// Returns `true` if a pending anchor jump resolved into a scroll request.
    pub fn record_heading_layout(&mut self, heading_id: &str, abs_y: f32) -> bool {
        if heading_id.is_empty() || !abs_y.is_finite() {
            return false;
        }
        self.heading_abs_y.insert(heading_id.to_owned(), abs_y);
        self.rebuild_content_offsets_from_abs();
        self.try_resolve_pending_anchor()
    }

    /// Installs content-space heading Y offsets and container viewport height measured directly by
    /// a host layout engine (e.g. browser DOM Flexbox on Web). Returns `true` if a pending anchor
    /// jump resolved into a scroll request.
    pub fn set_layout_metrics(
        &mut self,
        viewport_height: f32,
        headings: Vec<(String, f32)>,
    ) -> bool {
        if viewport_height.is_finite() && viewport_height > 0.0 {
            self.viewport_height = viewport_height;
        }
        self.heading_abs_y.clear();
        self.heading_content_y = headings
            .into_iter()
            .filter(|(id, y)| !id.is_empty() && y.is_finite())
            .collect();
        self.try_resolve_pending_anchor()
    }

    /// Asks for a scroll to `anchor` and pins its heading. If layout for `anchor` has not arrived yet, queues it as pending.
    pub fn jump_to_anchor(&mut self, anchor: &str) -> bool {
        if anchor.is_empty() {
            return false;
        }
        let heading_y = self
            .heading_content_y
            .iter()
            .find(|(id, _)| id == anchor)
            .map(|&(_, y)| y)
            .or_else(|| {
                let top = self.container_top?;
                let abs = *self.heading_abs_y.get(anchor)?;
                abs.is_finite().then(|| (abs - top).max(0.0))
            });
        let Some(heading_y) = heading_y else {
            self.pending_anchor_scroll = Some(anchor.to_owned());
            return false;
        };
        let mut target = (heading_y - SCROLL_JUMP_TOP_PADDING_PT).max(0.0);
        if self.content_height > 0.0 && self.viewport_height > 0.0 {
            let max_scroll = (self.content_height - self.viewport_height).max(0.0);
            target = target.min(max_scroll);
        }
        self.pending_anchor_scroll = None;
        self.bump_requested_scroll(target, true);
        // Like `request_scroll`: the host only says something else if the page ends before that.
        self.scroll_y = target;
        true
    }

    /// Scroll-spy decision at the current offset without a scroll event, for layout metrics that
    /// arrive after a restored scroll (Back / Forward). `None` while an anchor jump pins the active
    /// heading or before heading metrics exist.
    pub fn active_heading_at_offset(&self, fallback_viewport_height: f32) -> Option<Option<String>> {
        if self.pending_anchor_scroll.is_some() || self.pinned_y.is_some() {
            return None;
        }
        self.evaluate(self.effective_viewport_height(fallback_viewport_height))
    }

    fn effective_viewport_height(&self, fallback_viewport_height: f32) -> f32 {
        if self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            (fallback_viewport_height - FALLBACK_NAVBAR_HEIGHT_PT).max(0.0)
        }
    }

    /// The heading active at `self.scroll_y`; `None` before heading metrics exist.
    fn evaluate(&self, vp_h: f32) -> Option<Option<String>> {
        if self.heading_content_y.is_empty() {
            return None;
        }
        let at_bottom = self.scroll_y > 0.0
            && self.content_height > 0.0
            && vp_h > 0.0
            && (self.scroll_y + vp_h >= self.content_height - AT_BOTTOM_EPS_PT);
        let scroll_y = self.scroll_y;
        let active = active_heading_for_scroll_iter(
            self.heading_content_y
                .iter()
                .map(|(id, top)| (id.as_str(), *top - scroll_y)),
            SCROLL_SPY_OFFSET_PT,
            at_bottom,
        )
        .map(str::to_owned);
        Some(active)
    }

    /// Evaluates scroll-spy on a `ScrollEvent::Scroll` from `docs-main-scroll`.
    ///
    /// Returns `Some(next_anchor)` when scroll-spy produced a heading decision, or `None` while a jump
    /// pins its heading or when no heading metrics are recorded yet.
    pub fn on_scroll(
        &mut self,
        scroll_y: f32,
        content_height: f32,
        fallback_viewport_height: f32,
    ) -> Option<Option<String>> {
        if scroll_y.is_finite() {
            self.scroll_y = scroll_y.max(0.0);
        }
        if content_height.is_finite() && content_height > 0.0 {
            self.content_height = content_height;
        }
        let vp_h = self.effective_viewport_height(fallback_viewport_height);
        if let Some(target) = self.pinned_y {
            let has_end = self.content_height > 0.0 && vp_h > 0.0;
            let end = if has_end { (self.content_height - vp_h).max(0.0) } else { f32::INFINITY };
            if (self.scroll_y - target.min(end)).abs() <= PIN_EPS_PT {
                return None;
            }
            self.pinned_y = None;
        }
        self.evaluate(vp_h)
    }

    /// Current declarative scroll request `(requested_scroll_y, requested_scroll_seq)`.
    #[inline]
    pub const fn requested_scroll(&self) -> (Option<f32>, u32) {
        (self.requested_scroll_y, self.requested_scroll_seq)
    }

    /// Current vertical scroll offset in logical points.
    #[inline]
    pub const fn scroll_y(&self) -> f32 {
        self.scroll_y
    }

    /// Last measured scrollable content height in logical points.
    #[inline]
    pub const fn content_height(&self) -> f32 {
        self.content_height
    }

    /// Last measured scroll container viewport height in logical points.
    #[inline]
    pub const fn viewport_height(&self) -> f32 {
        self.viewport_height
    }

    /// Number of measured ToC headings currently tracked for scroll-spy.
    #[inline]
    pub fn heading_count(&self) -> usize {
        self.heading_content_y.len()
    }
}

/// Schedules a cross-platform cancel-on-drop timer (`nativeview-timer`) that resets
/// `copied_code_key` after `DocsSiteConfig::copy_reset_ms`.
///
/// Rapid re-copies cancel the prior timer immediately and are additionally guarded by
/// `copied_code_seq`; route navigation and unmount cancel any pending timer cleanly with zero leaks.
pub fn use_copy_reset_timer(state: DocsState) {
    let delay_ms = state.with_untracked(|s| s.config.copy_reset_ms);
    let pending: StoredValue<Option<Task>> = StoredValue::new(None);
    create_effect(move || {
        let seq = state.copied_code_seq();
        let has_key = state.signals.copied_code_key().with(Option::is_some);
        if let Some(prev) = pending.with_mut(Option::take) {
            prev.cancel();
        }
        if !has_key || seq == 0 {
            return;
        }
        let task = nativeview_reactive::spawn(async move {
            nativeview_timer::sleep_ms(delay_ms).await;
            let _ = pending.try_write(|slot| {
                slot.take();
            });
            let _ = state.clear_copied_code_if_seq(seq);
        });
        pending.with_mut(|slot| *slot = task);
    });
    on_cleanup(move || {
        if let Some(prev) = pending.with_mut(Option::take) {
            prev.cancel();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toc(ids: &[&str]) -> Vec<TocHeading> {
        ids.iter()
            .map(|id| TocHeading {
                level: 2,
                id: (*id).to_owned(),
                text: (*id).to_owned(),
                line: 1,
            })
            .collect()
    }

    #[test]
    fn scroll_spy_tracks_headings_across_scroll_and_clamps_bottom() {
        let mut spy = DocsScrollSpyState::for_page_toc(&toc(&["intro", "arch", "api", "faq"]));
        spy.set_layout_metrics(
            600.0,
            vec![
                ("intro".into(), 120.0),
                ("arch".into(), 500.0),
                ("api".into(), 1100.0),
                ("faq".into(), 1520.0),
            ],
        );

        assert_eq!(spy.on_scroll(0.0, 1700.0, 800.0), Some(Some("intro".into())));
        assert_eq!(
            spy.on_scroll(460.0, 1700.0, 800.0),
            Some(Some("arch".into()))
        );
        assert_eq!(
            spy.on_scroll(1060.0, 1700.0, 800.0),
            Some(Some("api".into()))
        );
        // Short trailing section (`faq` at 1520, content_h=1700, vp=600 -> max scroll=1100):
        // scrolling to bottom activates `faq` even though 1520 - 1100 = 420 > 48!
        assert_eq!(
            spy.on_scroll(1100.0, 1700.0, 800.0),
            Some(Some("faq".into()))
        );
    }

    #[test]
    fn a_jump_pins_its_heading_until_people_scroll_away() {
        let mut spy = DocsScrollSpyState::for_page_toc(&toc(&["intro", "arch", "api"]));
        spy.set_layout_metrics(
            600.0,
            vec![
                ("intro".into(), 100.0),
                ("arch".into(), 524.0),
                ("api".into(), 1224.0),
            ],
        );
        assert!(spy.jump_to_anchor("arch"));
        let (req_y, seq) = spy.requested_scroll();
        assert_eq!(req_y, Some(500.0));
        assert_eq!(seq, 1);

        // The first steps of a finger do not count yet, however small each of them is.
        for y in [500.5, 501.0, 499.0, 502.0] {
            assert_eq!(spy.on_scroll(y, 1800.0, 800.0), None, "{y}");
            assert_eq!(spy.active_heading_at_offset(800.0), None, "{y}");
        }
        assert_eq!(spy.on_scroll(503.0, 1800.0, 800.0), Some(Some("arch".into())));
        assert!(spy.active_heading_at_offset(800.0).is_some(), "the pin is gone");
        assert_eq!(
            spy.on_scroll(0.0, 1800.0, 800.0),
            Some(Some("intro".into()))
        );

        // A scroll to somewhere else counts at once.
        assert!(spy.jump_to_anchor("api"));
        assert_eq!(spy.requested_scroll(), (Some(1200.0), 2));
        assert_eq!(
            spy.on_scroll(0.0, 1800.0, 800.0),
            Some(Some("intro".into()))
        );
    }

    #[test]
    fn out_of_order_on_layout_preserves_document_order_and_resolves_pending_jump() {
        let mut spy = DocsScrollSpyState::for_page_toc(&toc(&["first", "second", "third"]));
        // Queue a jump before layout has arrived (e.g. cross-page search hit with #anchor).
        assert!(!spy.jump_to_anchor("second"));
        assert_eq!(spy.requested_scroll(), (None, 0));

        // Layout arrives out of order: third, then first, then container, then second.
        assert!(!spy.record_heading_layout("third", 956.0));
        assert!(!spy.record_heading_layout("first", 156.0));
        assert!(!spy.record_container_layout(56.0, 700.0));
        assert!(spy.record_heading_layout("second", 580.0));

        // Pending jump resolved: abs_y 580 - container_top 56 = 524; 524 - 24 = 500.
        assert_eq!(spy.requested_scroll(), (Some(500.0), 1));
        assert_eq!(spy.heading_count(), 3);
        // Verify document order is preserved: scrolling past first (100) to 490 activates second (524 - 490 = 34 <= 48).
        assert_eq!(
            spy.on_scroll(490.0, 1600.0, 700.0),
            Some(Some("second".into()))
        );
    }

    #[test]
    fn non_finite_inputs_never_corrupt_state() {
        let mut spy = DocsScrollSpyState::for_page_toc(&toc(&["a", "b"]));
        assert!(!spy.record_container_layout(f32::NAN, f32::INFINITY));
        assert!(!spy.record_heading_layout("a", f32::NAN));
        spy.set_layout_metrics(600.0, vec![("a".into(), 100.0), ("b".into(), f32::NAN)]);
        assert_eq!(spy.heading_count(), 1);
        assert_eq!(
            spy.on_scroll(f32::NAN, f32::INFINITY, 600.0),
            Some(Some("a".into()))
        );
    }

    #[test]
    fn anchor_jump_counts_as_the_current_offset() {
        let mut spy = DocsScrollSpyState::for_page_toc(&toc(&["intro", "arch"]));
        spy.set_layout_metrics(600.0, vec![("intro".into(), 100.0), ("arch".into(), 524.0)]);
        assert!(spy.jump_to_anchor("arch"));
        // No host tells of it: leaving the page now must remember the jump target.
        assert_eq!(spy.scroll_y(), 500.0);
        // The jump pins the clicked heading: no offset re-evaluation overrides it.
        assert_eq!(spy.active_heading_at_offset(800.0), None);
        // A pending (not yet laid out) jump pins it too.
        let mut pending = DocsScrollSpyState::for_page_toc(&toc(&["intro", "arch"]));
        assert!(!pending.jump_to_anchor("arch"));
        assert_eq!(pending.active_heading_at_offset(800.0), None);
    }

    #[test]
    fn restored_offset_re_evaluates_once_metrics_arrive_without_a_scroll_event() {
        let toc = toc(&["intro", "arch", "api", "faq"]);
        let mut spy = DocsScrollSpyState::for_page_toc(&toc);
        // Back / Forward to a scrolled-down page: no metrics yet, no decision.
        spy.reset_for_page(&toc, PageScroll::Keep);
        spy.seed_restored_metrics(1060.0, 0.0);
        assert_eq!(spy.scroll_y(), 1060.0);
        assert_eq!(spy.active_heading_at_offset(800.0), None);
        // Metrics arrive, and `api` is active without a scroll event.
        spy.set_layout_metrics(
            600.0,
            vec![
                ("intro".into(), 120.0),
                ("arch".into(), 500.0),
                ("api".into(), 1100.0),
                ("faq".into(), 1520.0),
            ],
        );
        assert_eq!(spy.active_heading_at_offset(800.0), Some(Some("api".into())));
        // A restore to the top lands on the first heading.
        spy.request_scroll(0.0);
        assert_eq!(spy.active_heading_at_offset(800.0), Some(Some("intro".into())));
        // Non-finite / negative requests clamp to the top.
        spy.request_scroll(f32::NAN);
        assert_eq!(spy.scroll_y(), 0.0);
        spy.request_scroll(-40.0);
        assert_eq!(spy.active_heading_at_offset(800.0), Some(Some("intro".into())));
    }

    /// Back / Forward to an entry left at the bottom: its remembered content height activates
    /// the short trailing section from layout metrics alone (no scroll event).
    #[test]
    fn restore_at_bottom_activates_trailing_section_without_a_scroll_event() {
        let page = toc(&["intro", "arch", "api", "faq"]);
        let metrics = || {
            vec![
                ("intro".into(), 120.0),
                ("arch".into(), 500.0),
                ("api".into(), 1100.0),
                ("faq".into(), 1520.0),
            ]
        };
        let mut spy = DocsScrollSpyState::for_page_toc(&page);
        spy.set_layout_metrics(600.0, metrics());
        // Content 1700, viewport 600: max scroll 1100, where `faq` (1520 - 1100 = 420 > 48) only
        // activates through the bottom clamp.
        assert_eq!(spy.on_scroll(1100.0, 1700.0, 800.0), Some(Some("faq".into())));
        let (left_y, left_h) = (spy.scroll_y(), spy.content_height());
        assert_eq!((left_y, left_h), (1100.0, 1700.0));

        spy.reset_for_page(&toc(&["other"]), PageScroll::Top);
        assert_eq!(spy.content_height(), 0.0, "a new page forgets the old height");
        spy.reset_for_page(&page, PageScroll::Keep);
        spy.seed_restored_metrics(left_y, left_h);
        assert_eq!(spy.content_height(), 1700.0);
        spy.set_layout_metrics(600.0, metrics());
        assert_eq!(spy.active_heading_at_offset(800.0), Some(Some("faq".into())));

        // Without a remembered height the same offset can only pick by heading position.
        spy.reset_for_page(&page, PageScroll::Keep);
        spy.seed_restored_metrics(1100.0, 0.0);
        spy.set_layout_metrics(600.0, metrics());
        assert_eq!(spy.active_heading_at_offset(800.0), Some(Some("api".into())));
    }

    /// A restore replaces an anchor jump still waiting for layout (`#missing`), so scroll-spy
    /// is not pinned on the same route afterwards.
    #[test]
    fn restore_clears_unresolved_anchor_jump() {
        let toc = toc(&["intro", "arch"]);
        let mut spy = DocsScrollSpyState::for_page_toc(&toc);
        spy.set_layout_metrics(600.0, vec![("intro".into(), 100.0), ("arch".into(), 524.0)]);
        assert!(!spy.jump_to_anchor("missing"));
        assert_eq!(spy.active_heading_at_offset(800.0), None, "the pending jump pins scroll-spy");
        spy.request_scroll(500.0);
        assert_eq!(spy.active_heading_at_offset(800.0), Some(Some("arch".into())));
        // A later layout update must not resurrect the stale jump.
        assert!(!spy.record_container_layout(0.0, 600.0));
        assert_eq!(spy.requested_scroll(), (Some(500.0), 1));
    }

    #[test]
    fn a_jump_past_the_end_of_the_page_pins_its_heading() {
        let mut spy = DocsScrollSpyState::for_page_toc(&toc(&["intro", "arch", "api", "faq"]));
        // Layout metrics arrived, but NO scroll event has ever arrived yet (`content_height == 0.0`).
        spy.set_layout_metrics(
            600.0,
            vec![
                ("intro".into(), 100.0),
                ("arch".into(), 500.0),
                ("api".into(), 1100.0),
                ("faq".into(), 1524.0),
            ],
        );
        assert_eq!(spy.content_height(), 0.0);
        // Jump to trailing `faq` requests unclamped 1500.0 because content_height is not yet known.
        assert!(spy.jump_to_anchor("faq"));
        assert_eq!(spy.requested_scroll(), (Some(1500.0), 1));

        // The page ends at 1700 - 600 = 1100, and the host says so.
        assert_eq!(spy.on_scroll(1100.0, 1700.0, 800.0), None);
        assert_eq!(spy.scroll_y(), 1100.0, "leaving the page now remembers where it really is");
        // An image above has loaded: the heading that was asked for stays active.
        assert_eq!(spy.active_heading_at_offset(800.0), None);
        // Subsequent manual scroll up must still update active heading normally.
        assert_eq!(
            spy.on_scroll(480.0, 1700.0, 800.0),
            Some(Some("arch".into()))
        );
    }
}
