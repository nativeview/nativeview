//! Zero-allocation 240 Hz stylus/pen event bridge ([`StylusTracker`], [`StylusEventDecision`])
//! connecting `nativeview-abi` [`ValidatedEvent`] / `NvPointerExt` / coalesced `NvPointerSample`
//! streams directly to [`StylusStrokePredictor`] and [`PalmRejectionFilter`].

use nativeview_abi::{
    InteractionEvent, ValidatedEvent, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH,
};
pub use nativeview_physics::{
    pressure_to_stroke_width, tilt_to_azimuth_altitude, PalmRejectionConfig, PalmRejectionFilter,
    PredictedStylusSample, StylusPredictorConfig, StylusSample, StylusStrokePredictor,
};

const MAX_TRACKED_TOUCHES: usize = 8;

/// Outcome of feeding a pointer [`ValidatedEvent`] into [`StylusTracker::ingest`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StylusEventDecision {
    /// Active in-contact stylus sample (`PointerDown` or in-contact `PointerMove`) with optional
    /// forward prediction and the count of accepted coalesced sub-frame samples ingested.
    PenStroke {
        /// Latest measured stylus sample from the event.
        sample: StylusSample,
        /// Forward-predicted sample at the requested prediction horizon.
        predicted: Option<PredictedStylusSample>,
        /// Number of coalesced `NvPointerSample` records accepted by the predictor before the main
        /// event sample.
        coalesced_ingested: u32,
    },
    /// Hovering stylus sample (`PointerEnter` or `PointerMove` with no button/pressure contact);
    /// updates palm rejection proximity without emitting ink strokes or polluting prediction.
    PenHover {
        /// Latest measured hover sample.
        sample: StylusSample,
    },
    /// Stylus lifted or left (`PointerUp` / `PointerCancel` / `PointerLeave`); predictor reset and
    /// palm-rejection post-lift grace window started.
    PenEnded,
    /// Finger/touch contact accepted (neither an oversized palm contact nor suppressed by an
    /// active/recently-lifted stylus, or lifecycle completion of an already-accepted touch).
    TouchAccepted,
    /// Touch contact rejected as an accidental resting palm.
    PalmRejected,
    /// Event is not a stylus or touch pointer event (e.g. mouse or keyboard).
    NonStylus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct TrackedTouch {
    pointer_id: u32,
    accepted: bool,
    active: bool,
}

/// Combined zero-allocation `Copy` 240 Hz stylus stroke predictor and palm-rejection tracker.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StylusTracker {
    predictor: StylusStrokePredictor,
    palm: PalmRejectionFilter,
    pen_in_contact: bool,
    touches: [TrackedTouch; MAX_TRACKED_TOUCHES],
}

impl StylusTracker {
    /// Creates a [`StylusTracker`] with explicit predictor and palm-rejection configs.
    #[inline]
    pub const fn new(
        predictor_config: StylusPredictorConfig,
        palm_config: PalmRejectionConfig,
    ) -> Self {
        Self {
            predictor: StylusStrokePredictor::new(predictor_config),
            palm: PalmRejectionFilter::new(palm_config),
            pen_in_contact: false,
            touches: [TrackedTouch {
                pointer_id: 0,
                accepted: false,
                active: false,
            }; MAX_TRACKED_TOUCHES],
        }
    }

    /// Borrows the underlying [`StylusStrokePredictor`].
    #[inline]
    pub const fn predictor(&self) -> &StylusStrokePredictor {
        &self.predictor
    }

    /// Borrows the underlying [`PalmRejectionFilter`].
    #[inline]
    pub const fn palm(&self) -> &PalmRejectionFilter {
        &self.palm
    }

    /// Returns `true` while the stylus nib is actively in contact with the digitizer.
    #[inline]
    pub const fn is_pen_in_contact(&self) -> bool {
        self.pen_in_contact
    }

    /// Resets stroke prediction history, palm-rejection state, and active touch lifecycles.
    #[inline]
    pub fn reset(&mut self) {
        self.predictor.reset();
        self.palm.reset();
        self.pen_in_contact = false;
        for slot in &mut self.touches {
            slot.active = false;
        }
    }

    #[inline]
    fn record_touch(&mut self, pointer_id: u32, accepted: bool) {
        for slot in &mut self.touches {
            if slot.active && slot.pointer_id == pointer_id {
                slot.accepted = accepted;
                return;
            }
        }
        for slot in &mut self.touches {
            if !slot.active {
                *slot = TrackedTouch {
                    pointer_id,
                    accepted,
                    active: true,
                };
                return;
            }
        }
        // Full table fallback: evict oldest slot 0.
        self.touches[0] = TrackedTouch {
            pointer_id,
            accepted,
            active: true,
        };
    }

    #[inline]
    fn lookup_touch(&self, pointer_id: u32) -> Option<bool> {
        self.touches
            .iter()
            .find(|s| s.active && s.pointer_id == pointer_id)
            .map(|s| s.accepted)
    }

    #[inline]
    fn take_touch(&mut self, pointer_id: u32) -> Option<bool> {
        for slot in &mut self.touches {
            if slot.active && slot.pointer_id == pointer_id {
                slot.active = false;
                return Some(slot.accepted);
            }
        }
        None
    }

    /// Ingests one validated pointer event (consuming all coalesced `NvPointerSample` records in
    /// chronological order with zero heap allocations) and predicts `horizon_us` µs ahead.
    pub fn ingest(&mut self, ev: &ValidatedEvent<'_>, horizon_us: u64) -> StylusEventDecision {
        let Some(kind) = ev.interaction() else {
            return StylusEventDecision::NonStylus;
        };
        let ptype = ev.pointer_type();
        let ts = ev.timestamp().0;

        if ptype == NV_POINTER_TYPE_PEN {
            match kind {
                InteractionEvent::PointerDown
                | InteractionEvent::PointerMove
                | InteractionEvent::PointerEnter => {
                    let ext = ev.pointer_ext();
                    let (tilt_x, tilt_y, main_pressure, coalesced_count) = match ext {
                        Some(r) => (r.tilt_x, r.tilt_y, r.pressure, r.coalesced_count as usize),
                        None => (
                            0.0,
                            0.0,
                            if kind == InteractionEvent::PointerDown || ev.pointer_buttons() != 0 {
                                0.5
                            } else {
                                0.0
                            },
                            0,
                        ),
                    };
                    let in_contact = kind == InteractionEvent::PointerDown
                        || ev.pointer_buttons() != 0
                        || main_pressure > 0.0
                        || (kind == InteractionEvent::PointerMove && self.pen_in_contact);
                    let sample =
                        StylusSample::new(ts, ev.x(), ev.y(), main_pressure, tilt_x, tilt_y);
                    self.palm.note_pen_active(ts, sample.x, sample.y);

                    if !in_contact {
                        return StylusEventDecision::PenHover { sample };
                    }
                    if kind == InteractionEvent::PointerDown {
                        self.predictor.reset();
                    }
                    self.pen_in_contact = true;
                    let mut ingested = 0u32;
                    let mut last_coalesced_ts: Option<u64> = None;
                    for i in 0..coalesced_count {
                        if let Some(cs) = ev.coalesced_sample(i)
                            && self.predictor.push(StylusSample::new(
                                cs.timestamp.0,
                                cs.x,
                                cs.y,
                                cs.pressure,
                                tilt_x,
                                tilt_y,
                            ))
                        {
                            ingested += 1;
                            last_coalesced_ts = Some(cs.timestamp.0);
                        }
                    }
                    // Skip pushing a duplicate trailing sample when W3C `getCoalescedEvents()`
                    // already included the main event at `cs.timestamp == ev.timestamp`.
                    if last_coalesced_ts != Some(ts) {
                        let _ = self.predictor.push(sample);
                    }
                    let predicted = self.predictor.predict(horizon_us);
                    StylusEventDecision::PenStroke {
                        sample,
                        predicted,
                        coalesced_ingested: ingested,
                    }
                }
                InteractionEvent::PointerUp
                | InteractionEvent::PointerCancel
                | InteractionEvent::PointerLeave => {
                    self.pen_in_contact = false;
                    self.palm.note_pen_inactive(ts);
                    self.predictor.reset();
                    StylusEventDecision::PenEnded
                }
                _ => StylusEventDecision::NonStylus,
            }
        } else if ptype == NV_POINTER_TYPE_TOUCH {
            let pid = ev.pointer_id();
            let (cw, ch) = ev.pointer_ext().map_or((0.0, 0.0), |r| (r.width, r.height));
            match kind {
                InteractionEvent::PointerDown => {
                    let accepted = !self.palm.should_reject_touch(ts, ev.x(), ev.y(), cw, ch);
                    self.record_touch(pid, accepted);
                    if accepted {
                        StylusEventDecision::TouchAccepted
                    } else {
                        StylusEventDecision::PalmRejected
                    }
                }
                InteractionEvent::PointerMove | InteractionEvent::PointerEnter => {
                    let accepted = self.lookup_touch(pid).unwrap_or_else(|| {
                        !self.palm.should_reject_touch(ts, ev.x(), ev.y(), cw, ch)
                    });
                    if accepted {
                        StylusEventDecision::TouchAccepted
                    } else {
                        StylusEventDecision::PalmRejected
                    }
                }
                InteractionEvent::PointerUp | InteractionEvent::PointerCancel => {
                    let accepted = self.take_touch(pid).unwrap_or_else(|| {
                        !self.palm.should_reject_touch(ts, ev.x(), ev.y(), cw, ch)
                    });
                    if accepted {
                        StylusEventDecision::TouchAccepted
                    } else {
                        StylusEventDecision::PalmRejected
                    }
                }
                _ => StylusEventDecision::NonStylus,
            }
        } else {
            StylusEventDecision::NonStylus
        }
    }
}
