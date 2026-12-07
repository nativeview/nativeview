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

/// Outcome of feeding a pointer [`ValidatedEvent`] into [`StylusTracker::ingest`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StylusEventDecision {
    /// Active stylus sample (`PointerDown` / `PointerMove` / `PointerEnter`) with optional
    /// forward prediction and the count of coalesced sub-frame samples ingested.
    PenStroke {
        /// Latest measured stylus sample from the event.
        sample: StylusSample,
        /// Forward-predicted sample at the requested prediction horizon.
        predicted: Option<PredictedStylusSample>,
        /// Number of coalesced `NvPointerSample` records ingested before the main sample.
        coalesced_ingested: u32,
    },
    /// Stylus lifted or left (`PointerUp` / `PointerCancel` / `PointerLeave`); predictor reset and
    /// palm-rejection post-lift grace window started.
    PenEnded,
    /// Finger/touch contact accepted (neither an oversized palm contact nor suppressed by an
    /// active/recently-lifted stylus).
    TouchAccepted,
    /// Touch contact rejected as an accidental resting palm.
    PalmRejected,
    /// Event is not a stylus or touch pointer event (e.g. mouse or keyboard).
    NonStylus,
}

/// Combined zero-allocation `Copy` 240 Hz stylus stroke predictor and palm-rejection tracker.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StylusTracker {
    predictor: StylusStrokePredictor,
    palm: PalmRejectionFilter,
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

    /// Resets both stroke prediction history and palm-rejection pen state.
    #[inline]
    pub fn reset(&mut self) {
        self.predictor.reset();
        self.palm.reset();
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
                    if kind == InteractionEvent::PointerDown {
                        self.predictor.reset();
                    }
                    let ext = ev.pointer_ext();
                    let (tilt_x, tilt_y, main_pressure, coalesced_count) = match ext {
                        Some(r) => (r.tilt_x, r.tilt_y, r.pressure, r.coalesced_count as usize),
                        None => (0.0, 0.0, 0.5, 0),
                    };
                    let mut ingested = 0u32;
                    for i in 0..coalesced_count {
                        if let Some(cs) = ev.coalesced_sample(i) {
                            self.predictor.push(StylusSample::new(
                                cs.timestamp.0,
                                cs.x,
                                cs.y,
                                cs.pressure,
                                tilt_x,
                                tilt_y,
                            ));
                            ingested += 1;
                        }
                    }
                    let sample =
                        StylusSample::new(ts, ev.x(), ev.y(), main_pressure, tilt_x, tilt_y);
                    self.palm.note_pen_active(ts, sample.x, sample.y);
                    self.predictor.push(sample);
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
                    self.palm.note_pen_inactive(ts);
                    self.predictor.reset();
                    StylusEventDecision::PenEnded
                }
                _ => StylusEventDecision::NonStylus,
            }
        } else if ptype == NV_POINTER_TYPE_TOUCH {
            match kind {
                InteractionEvent::PointerDown
                | InteractionEvent::PointerMove
                | InteractionEvent::PointerUp
                | InteractionEvent::PointerEnter => {
                    let (cw, ch) = ev.pointer_ext().map_or((0.0, 0.0), |r| (r.width, r.height));
                    if self.palm.should_reject_touch(ts, ev.x(), ev.y(), cw, ch) {
                        StylusEventDecision::PalmRejected
                    } else {
                        StylusEventDecision::TouchAccepted
                    }
                }
                _ => StylusEventDecision::NonStylus,
            }
        } else {
            StylusEventDecision::NonStylus
        }
    }
}
