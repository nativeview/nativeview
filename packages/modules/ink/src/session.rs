//! Interactive ink drawing session ([`InkSession`]): stroke lifecycle (`begin`, `extend`, `end`,
//! `cancel`), coalesced `ValidatedEvent` ingestion, palm rejection, undo/redo, clear, viewport
//! resize mid-stroke, bounds, trim, scale-to-box, and time replay.

use nativeview_abi::{
    InteractionEvent, ValidatedEvent, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
};
use nativeview_physics::{PalmRejectionConfig, PalmRejectionFilter};

use crate::outline::StrokeOutline;
use crate::types::{
    finite_or, ExtendDelta, ExtendOutcome, InkDocument, InkEventOutcome, InkPoint, InkRect,
    InkStroke, PointerKind, ResizePolicy, StrokeStyle,
};

#[derive(Debug, Clone)]
struct ActiveStroke {
    pointer_id: u32,
    pointer_kind: PointerKind,
    points: Vec<InkPoint>,
    outline: StrokeOutline,
}

#[derive(Debug, Clone)]
enum UndoEntry { AddedStroke, Cleared(Vec<InkStroke>) }

#[derive(Debug, Clone)]
enum RedoEntry { AddStroke(InkStroke), Clear }

/// Interactive ink controller managing an active in-progress stroke, committed strokes,
/// undo/redo history, palm rejection, and safe mid-stroke viewport resizing.
#[derive(Debug, Clone)]
pub struct InkSession {
    width: f32,
    height: f32,
    style: StrokeStyle,
    strokes: Vec<InkStroke>,
    active: Option<ActiveStroke>,
    // Recycled backing buffers kept across strokes so starting/ending strokes minimizes allocs.
    recycled_points: Vec<InkPoint>,
    recycled_outline: StrokeOutline,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<RedoEntry>,
    palm: PalmRejectionFilter,
    palm_rejection: bool,
}

impl Default for InkSession {
    #[inline]
    fn default() -> Self {
        Self::new(0.0, 0.0)
    }
}

impl InkSession {
    /// Creates an empty [`InkSession`] for a drawing area of logical size `(width, height)`.
    #[must_use]
    pub fn new(width: f32, height: f32) -> Self {
        let style = StrokeStyle::default();
        Self {
            width: finite_or(width, 0.0).max(0.0),
            height: finite_or(height, 0.0).max(0.0),
            style,
            strokes: Vec::new(),
            active: None,
            recycled_points: Vec::new(),
            recycled_outline: StrokeOutline::new(style),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            palm: PalmRejectionFilter::new(PalmRejectionConfig::default()),
            palm_rejection: true,
        }
    }

    /// Pre-allocates active stroke buffers so steady-state `begin` + `extend` up to `points`
    /// performs zero heap allocations.
    #[must_use]
    pub fn with_active_capacity(mut self, points: usize) -> Self {
        self.reserve_active(points);
        self
    }

    /// Ensures the active stroke (or recycled stroke buffers) can hold at least `points` samples
    /// without reallocating.
    pub fn reserve_active(&mut self, points: usize) {
        if let Some(active) = &mut self.active {
            active.points.reserve(points.saturating_sub(active.points.len()));
            active.outline.reserve(points.saturating_sub(active.outline.len()));
        } else {
            self.recycled_points.reserve(points.saturating_sub(self.recycled_points.len()));
            self.recycled_outline.reserve(points);
        }
    }

    /// Sets the default [`StrokeStyle`] for subsequent strokes (builder form).
    #[inline]
    #[must_use]
    pub fn with_style(mut self, style: StrokeStyle) -> Self {
        self.style = style.sanitized();
        self
    }

    /// Updates the default [`StrokeStyle`] for subsequent strokes.
    #[inline]
    pub fn set_style(&mut self, style: StrokeStyle) {
        self.style = style.sanitized();
    }

    /// Current default [`StrokeStyle`].
    #[inline]
    #[must_use]
    pub const fn style(&self) -> StrokeStyle {
        self.style
    }

    /// Enables or disables resting-palm suppression when routing [`ValidatedEvent`]s.
    #[inline]
    pub fn set_palm_rejection(&mut self, enabled: bool) {
        self.palm_rejection = enabled;
    }

    /// Configures the underlying [`PalmRejectionFilter`].
    #[inline]
    pub fn set_palm_rejection_config(&mut self, config: PalmRejectionConfig) {
        self.palm = PalmRejectionFilter::new(config);
    }

    /// Logical viewport size `(width, height)`.
    #[inline]
    #[must_use]
    pub const fn viewport(&self) -> (f32, f32) { (self.width, self.height) }

    /// Returns `true` while a stroke is actively in progress.
    #[inline]
    #[must_use]
    pub const fn is_drawing(&self) -> bool { self.active.is_some() }

    /// Returns `true` when there are no committed strokes and no active stroke.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool { self.strokes.is_empty() && self.active.is_none() }

    /// Committed strokes in draw order.
    #[inline]
    #[must_use]
    pub fn strokes(&self) -> &[InkStroke] { &self.strokes }

    /// Active pointer id currently drawing, if any.
    #[inline]
    #[must_use]
    pub fn active_pointer_id(&self) -> Option<u32> { self.active.as_ref().map(|a| a.pointer_id) }

    /// Active pointer kind currently drawing, if any.
    #[inline]
    #[must_use]
    pub fn active_pointer_kind(&self) -> Option<PointerKind> { self.active.as_ref().map(|a| a.pointer_kind) }

    /// Live incremental [`StrokeOutline`] of the in-progress stroke, if drawing.
    #[inline]
    #[must_use]
    pub fn active_outline(&self) -> Option<&StrokeOutline> { self.active.as_ref().map(|a| &a.outline) }

    /// Raw points of the in-progress stroke, if drawing.
    #[inline]
    #[must_use]
    pub fn active_points(&self) -> Option<&[InkPoint]> { self.active.as_ref().map(|a| a.points.as_slice()) }

    /// Begins a new stroke for `pointer_id` / `pointer_kind` at `point`.
    ///
    /// Returns `false` if another stroke is already active (second finger while drawing) or if
    /// `point` has non-finite coordinates.
    pub fn begin(
        &mut self,
        pointer_id: u32,
        pointer_kind: PointerKind,
        point: InkPoint,
        style: Option<StrokeStyle>,
    ) -> bool {
        if self.active.is_some() {
            return false;
        }
        let Some(pt) = InkPoint::try_new(point.x, point.y, point.time_us, point.pressure) else {
            return false;
        };
        let style = style.unwrap_or(self.style).sanitized();
        let mut points = core::mem::take(&mut self.recycled_points);
        points.clear();
        points.push(pt);
        let mut outline = core::mem::replace(&mut self.recycled_outline, StrokeOutline::new(style));
        outline.reset(style);
        outline.push_point(pt);
        self.active = Some(ActiveStroke { pointer_id, pointer_kind, points, outline });
        true
    }

    /// Extends the active stroke incrementally in O(1) time (0 steady-state allocations).
    pub fn extend(
        &mut self,
        pointer_id: u32,
        pointer_kind: PointerKind,
        point: InkPoint,
    ) -> ExtendOutcome {
        let Some(active) = self.active.as_mut() else {
            return ExtendOutcome::NoActiveStroke;
        };
        if active.pointer_id != pointer_id {
            return ExtendOutcome::IgnoredSecondaryPointer;
        }
        if active.pointer_kind != pointer_kind {
            return ExtendOutcome::IgnoredPointerTypeMismatch;
        }
        let Some(pt) = InkPoint::try_new(point.x, point.y, point.time_us, point.pressure) else {
            return ExtendOutcome::IgnoredInvalidSample;
        };
        if let Some(last) = active.points.last()
            && pt.time_us < last.time_us
        {
            return ExtendOutcome::IgnoredInvalidSample;
        }
        let delta = active.outline.push_point(pt);
        if delta.accepted_samples > 0 || active.points.is_empty() {
            active.points.push(pt);
        }
        ExtendOutcome::Applied(delta)
    }

    /// Extends the active stroke with a slice of chronologically ordered samples, returning the
    /// combined incremental [`ExtendDelta`].
    pub fn extend_batch(
        &mut self,
        pointer_id: u32,
        pointer_kind: PointerKind,
        points: &[InkPoint],
    ) -> ExtendDelta {
        let mut first_changed = usize::MAX;
        let mut new_len = self.active.as_ref().map_or(0, |a| a.outline.len());
        let mut accepted = 0usize;
        for &pt in points {
            if let ExtendOutcome::Applied(d) = self.extend(pointer_id, pointer_kind, pt) {
                if d.changed() {
                    first_changed = first_changed.min(d.first_changed);
                }
                new_len = d.new_len;
                accepted += d.accepted_samples;
            }
        }
        ExtendDelta {
            first_changed: if first_changed == usize::MAX { new_len } else { first_changed },
            new_len,
            accepted_samples: accepted,
        }
    }

    /// Finishes the active stroke owned by `pointer_id`, commits it to the document, pushes an
    /// undo entry, and clears redo history. Returns `false` if `pointer_id` is not drawing.
    pub fn end(&mut self, pointer_id: u32) -> bool {
        let matches = self.active.as_ref().is_some_and(|a| a.pointer_id == pointer_id);
        if !matches {
            return false;
        }
        let Some(mut active) = self.active.take() else {
            return false;
        };
        let committed = InkStroke::new(active.pointer_kind, active.outline.style(), active.points.clone());
        active.points.clear();
        self.recycled_points = active.points;
        self.recycled_outline = active.outline;
        if !committed.is_empty() {
            self.strokes.push(committed);
            self.undo_stack.push(UndoEntry::AddedStroke);
            self.redo_stack.clear();
        }
        true
    }

    /// Discards the active in-progress stroke without modifying committed strokes or undo history.
    pub fn cancel(&mut self) -> bool {
        let Some(mut active) = self.active.take() else {
            return false;
        };
        active.points.clear();
        self.recycled_points = active.points;
        self.recycled_outline = active.outline;
        true
    }

    /// Cancels the active stroke only if it belongs to `pointer_id`.
    pub fn cancel_pointer(&mut self, pointer_id: u32) -> bool {
        if self.active.as_ref().is_some_and(|a| a.pointer_id == pointer_id) {
            self.cancel()
        } else {
            false
        }
    }

    /// Routes a `nativeview-abi` pointer [`ValidatedEvent`] (including all coalesced
    /// `NvPointerSample` records oldest-first) into this session with zero steady-state heap
    /// allocations during `PointerMove`.
    pub fn handle_event(&mut self, ev: &ValidatedEvent<'_>) -> InkEventOutcome {
        let Some(kind) = ev.interaction() else {
            return InkEventOutcome::Ignored;
        };
        let raw_ptype = ev.pointer_type();
        let pkind = PointerKind::from_abi(raw_ptype);
        let pid = ev.pointer_id();
        let ts = ev.timestamp().0;
        let ext = ev.pointer_ext();

        if raw_ptype == NV_POINTER_TYPE_PEN {
            match kind {
                InteractionEvent::PointerDown
                | InteractionEvent::PointerMove
                | InteractionEvent::PointerEnter => {
                    self.palm.note_pen_active(ts, ev.x(), ev.y());
                }
                InteractionEvent::PointerUp
                | InteractionEvent::PointerCancel
                | InteractionEvent::PointerLeave => {
                    self.palm.note_pen_inactive(ts);
                }
                _ => {}
            }
        } else if raw_ptype == NV_POINTER_TYPE_TOUCH && self.palm_rejection {
            let (cw, ch) = ext.map_or((0.0, 0.0), |r| (r.width, r.height));
            if kind == InteractionEvent::PointerDown
                && self.palm.should_reject_touch(ts, ev.x(), ev.y(), cw, ch)
            {
                return InkEventOutcome::RejectedPalm;
            }
        }

        // Only pen and touch report real contact pressure; mouse pressure is absent/synthetic.
        let main_pressure = if raw_ptype == NV_POINTER_TYPE_PEN || raw_ptype == NV_POINTER_TYPE_TOUCH
        {
            ext.and_then(|r| (r.pressure > 0.0).then_some(r.pressure))
        } else {
            None
        };

        match kind {
            InteractionEvent::PointerDown => {
                // If a pen lands while an accidental touch is active under palm rejection, cancel
                // the touch stroke cleanly and let the pen draw.
                if raw_ptype == NV_POINTER_TYPE_PEN
                    && self.palm_rejection
                    && self.active.as_ref().is_some_and(|a| a.pointer_kind == PointerKind::Touch)
                {
                    self.cancel();
                } else if self.active.is_some() {
                    return InkEventOutcome::IgnoredSecondaryPointer;
                }
                let pt = InkPoint::new(ev.x(), ev.y(), ts, main_pressure);
                if self.begin(pid, pkind, pt, None) {
                    InkEventOutcome::Began
                } else {
                    InkEventOutcome::Ignored
                }
            }
            InteractionEvent::PointerMove => {
                let Some(active_pid) = self.active_pointer_id() else {
                    return InkEventOutcome::Ignored;
                };
                if active_pid != pid {
                    return InkEventOutcome::IgnoredSecondaryPointer;
                }
                let coalesced_count = ext.map_or(0, |r| r.coalesced_count as usize);
                let mut first_changed = usize::MAX;
                let mut new_len = self.active.as_ref().map_or(0, |a| a.outline.len());
                let mut accepted = 0usize;
                let mut last_coalesced_ts: Option<u64> = None;

                for i in 0..coalesced_count {
                    if let Some(cs) = ev.coalesced_sample(i) {
                        let p = if raw_ptype == NV_POINTER_TYPE_PEN
                            || raw_ptype == NV_POINTER_TYPE_TOUCH
                        {
                            (cs.pressure > 0.0).then_some(cs.pressure)
                        } else {
                            None
                        };
                        let Some(sample) = InkPoint::try_new(cs.x, cs.y, cs.timestamp.0, p) else {
                            continue;
                        };
                        if let ExtendOutcome::Applied(d) = self.extend(pid, pkind, sample) {
                            if d.changed() {
                                first_changed = first_changed.min(d.first_changed);
                            }
                            new_len = d.new_len;
                            accepted += d.accepted_samples;
                            last_coalesced_ts = Some(cs.timestamp.0);
                        }
                    }
                }
                // Avoid duplicating the main event when W3C `getCoalescedEvents()` already ended
                // with a sample at the exact event timestamp and position.
                let skip_main = last_coalesced_ts == Some(ts);
                if !skip_main
                    && let Some(main_pt) = InkPoint::try_new(ev.x(), ev.y(), ts, main_pressure)
                    && let ExtendOutcome::Applied(d) = self.extend(pid, pkind, main_pt)
                {
                    if d.changed() {
                        first_changed = first_changed.min(d.first_changed);
                    }
                    new_len = d.new_len;
                    accepted += d.accepted_samples;
                }
                InkEventOutcome::Extended(ExtendDelta {
                    first_changed: if first_changed == usize::MAX { new_len } else { first_changed },
                    new_len,
                    accepted_samples: accepted,
                })
            }
            InteractionEvent::PointerUp => {
                if self.active_pointer_id() != Some(pid) {
                    return if self.active.is_some() {
                        InkEventOutcome::IgnoredSecondaryPointer
                    } else {
                        InkEventOutcome::Ignored
                    };
                }
                if let Some(up_pt) = InkPoint::try_new(ev.x(), ev.y(), ts, main_pressure) {
                    let _ = self.extend(pid, pkind, up_pt);
                }
                if self.end(pid) { InkEventOutcome::Ended } else { InkEventOutcome::Ignored }
            }
            InteractionEvent::PointerCancel => {
                if pid == nativeview_abi::NV_POINTER_ID_ALL {
                    if self.cancel() {
                        InkEventOutcome::Cancelled
                    } else {
                        InkEventOutcome::Ignored
                    }
                } else if self.cancel_pointer(pid) {
                    InkEventOutcome::Cancelled
                } else if self.active.is_some() {
                    InkEventOutcome::IgnoredSecondaryPointer
                } else {
                    InkEventOutcome::Ignored
                }
            }
            _ => InkEventOutcome::Ignored,
        }
    }

    /// Returns `true` when [`Self::undo`] can revert a previous stroke or clear.
    #[inline]
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Returns `true` when [`Self::redo`] can replay a reverted stroke or clear.
    #[inline]
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Undoes the last committed stroke or [`Self::clear`] operation.
    pub fn undo(&mut self) -> bool {
        self.cancel();
        let Some(entry) = self.undo_stack.pop() else {
            return false;
        };
        match entry {
            UndoEntry::AddedStroke => {
                if let Some(stroke) = self.strokes.pop() {
                    self.redo_stack.push(RedoEntry::AddStroke(stroke));
                }
            }
            UndoEntry::Cleared(prev) => {
                self.strokes = prev;
                self.redo_stack.push(RedoEntry::Clear);
            }
        }
        true
    }

    /// Re-applies the most recently undone stroke or [`Self::clear`] operation.
    pub fn redo(&mut self) -> bool {
        self.cancel();
        let Some(entry) = self.redo_stack.pop() else {
            return false;
        };
        match entry {
            RedoEntry::AddStroke(stroke) => {
                self.strokes.push(stroke);
                self.undo_stack.push(UndoEntry::AddedStroke);
            }
            RedoEntry::Clear => {
                let prev = core::mem::take(&mut self.strokes);
                self.undo_stack.push(UndoEntry::Cleared(prev));
            }
        }
        true
    }

    /// Clears the active stroke and all committed strokes (undoable via [`Self::undo`]).
    /// Returns `true` if anything was cleared.
    pub fn clear(&mut self) -> bool {
        let had_active = self.cancel();
        if self.strokes.is_empty() {
            return had_active;
        }
        let prev = core::mem::take(&mut self.strokes);
        self.undo_stack.push(UndoEntry::Cleared(prev));
        self.redo_stack.clear();
        true
    }

    /// Updates the logical drawing area size safely, even while a stroke is actively in progress.
    ///
    /// Non-finite or non-positive sizes are ignored without disrupting an active stroke.
    pub fn resize(&mut self, width: f32, height: f32, policy: ResizePolicy) {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return;
        }
        let old_w = self.width;
        let old_h = self.height;
        self.width = width;
        self.height = height;
        if policy == ResizePolicy::KeepCoordinates || old_w <= 0.0 || old_h <= 0.0 {
            return;
        }
        let (sx, sy, dx, dy) = match policy {
            ResizePolicy::KeepCoordinates => (1.0, 1.0, 0.0, 0.0),
            ResizePolicy::ScaleUniform => {
                let s = (width / old_w).min(height / old_h);
                let ox = (width - old_w * s) * 0.5;
                let oy = (height - old_h * s) * 0.5;
                (s, s, ox, oy)
            }
            ResizePolicy::ScaleStretch => (width / old_w, height / old_h, 0.0, 0.0),
        };
        for stroke in &mut self.strokes { stroke.transform_in_place(0.0, 0.0, sx, sy, dx, dy); }
        for entry in &mut self.undo_stack {
            if let UndoEntry::Cleared(prev) = entry {
                for stroke in prev { stroke.transform_in_place(0.0, 0.0, sx, sy, dx, dy); }
            }
        }
        for entry in &mut self.redo_stack {
            if let RedoEntry::AddStroke(stroke) = entry { stroke.transform_in_place(0.0, 0.0, sx, sy, dx, dy); }
        }
        if let Some(active) = &mut self.active {
            let mut tmp = InkStroke::new(
                active.pointer_kind,
                active.outline.style(),
                core::mem::take(&mut active.points),
            );
            tmp.transform_in_place(0.0, 0.0, sx, sy, dx, dy);
            tmp.build_outline_into(&mut active.outline);
            active.points = tmp.points;
        }
    }

    /// Tight bounding rectangle of all committed strokes plus any active stroke, or `None` if empty.
    #[must_use]
    pub fn bounds(&self) -> Option<InkRect> {
        let mut acc = self.to_document_committed().bounds();
        if let Some(active_bounds) = self.active.as_ref().and_then(|a| a.outline.bounds()) {
            acc = Some(match acc {
                Some(cur) => cur.union(active_bounds),
                None => active_bounds,
            });
        }
        acc
    }

    /// Returns a snapshot [`InkDocument`] of all committed strokes (excluding any in-progress stroke).
    #[must_use]
    pub fn to_document_committed(&self) -> InkDocument {
        InkDocument { width: self.width, height: self.height, strokes: self.strokes.clone() }
    }

    /// Returns a snapshot [`InkDocument`] including committed strokes and any active stroke.
    #[must_use]
    pub fn to_document(&self) -> InkDocument {
        let mut doc = self.to_document_committed();
        if let Some(active) = &self.active
            && !active.points.is_empty()
        {
            doc.strokes.push(InkStroke::new(
                active.pointer_kind,
                active.outline.style(),
                active.points.clone(),
            ));
        }
        doc
    }

    /// Replaces the session's strokes with `doc`, clearing active stroke and undo/redo history.
    pub fn load_document(&mut self, doc: InkDocument) {
        self.cancel();
        self.width = finite_or(doc.width, 0.0).max(0.0);
        self.height = finite_or(doc.height, 0.0).max(0.0);
        self.strokes = doc.strokes;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Returns a tightly trimmed [`InkDocument`] with `padding` around the drawn ink.
    #[must_use]
    pub fn trim(&self, padding: f32) -> InkDocument {
        self.to_document().trim(padding)
    }

    /// Returns an [`InkDocument`] scaled to fit inside `target`.
    #[must_use]
    pub fn scale_to_box(&self, target: InkRect, preserve_aspect: bool) -> InkDocument {
        self.to_document().scale_to_box(target, preserve_aspect)
    }

    /// Total replay duration in microseconds across all strokes.
    #[must_use]
    pub fn total_duration_us(&self) -> u64 {
        self.to_document().total_duration_us()
    }

    /// Materializes the replay state at `elapsed_us` microseconds from the start of the first stroke.
    #[must_use]
    pub fn replay_at(&self, elapsed_us: u64) -> InkDocument {
        self.to_document().replay_at(elapsed_us)
    }
}
