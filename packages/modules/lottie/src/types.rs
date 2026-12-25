//! Core Lottie vocabulary, playback state machine, configuration sanitization, and
//! [`LottieEvent`] ABI shared across `nativeview-lottie` and every platform leaf.

use nativeview_abi::{ColorRgba, EventEnum, NvAbi};
pub use nativeview_engine::ext::frame::TickDemand;
use nativeview_store::{NodeId, Rgba, Transaction, WordEnum};

use crate::format::{LottieAsset, LottieSlotOverrides};
use crate::policy::{
    LOTTIE_FLAG_INHERIT_TEXT_COLOR, LOTTIE_FLAG_MIRROR_DIRECTIONAL, LOTTIE_FLAG_REDUCED_MOTION,
    LOTTIE_MAX_DT_MS,
};
use crate::Lottie;

/// Bitflag on `Lottie::lottie_flags` forcing static `reduced_motion_frame` poster rendering.
pub const LOTTIE_REDUCED_MOTION_BIT: u8 = LOTTIE_FLAG_REDUCED_MOTION as u8;
/// Bitflag on `Lottie::lottie_flags` mirroring composition geometry horizontally under RTL layout.
pub const LOTTIE_MIRROR_DIRECTIONAL_BIT: u8 = LOTTIE_FLAG_MIRROR_DIRECTIONAL as u8;
/// Bitflag on `Lottie::lottie_flags` binding `"color.primary"` to inherited `Typography::color`
/// when `tint` is unset and `"color.primary"` is not overridden in `slots`.
pub const LOTTIE_INHERIT_TEXT_COLOR_BIT: u8 = LOTTIE_FLAG_INHERIT_TEXT_COLOR as u8;

/// Looping mode for [`Lottie`] playback.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum LottieLoopMode {
    /// Plays once across the active segment and stops on the final frame (emitting [`LottieEvent::Complete`]).
    Once = 0,
    /// Loops seamlessly from segment end back to segment start.
    #[default]
    Loop = 1,
    /// Alternates forward and backward across the active segment.
    PingPong = 2,
}

/// Aspect-ratio scaling mode mapping the Lottie composition box into the node's layout bounds.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum LottieFit {
    /// Uniformly scales to fit entirely inside the bounds, centered (letterboxed).
    #[default]
    Contain = 0,
    /// Uniformly scales to completely cover the bounds, centered (cropped).
    Cover = 1,
    /// Stretches independently on X and Y to fill the bounds exactly.
    Fill = 2,
}

/// Typed events emitted by [`Lottie`] (`nv.lottie`) back to the Rust runtime.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvLottieEvent", c_prefix = "NV_LOTTIE_EVENT_")]
pub enum LottieEvent {
    /// Emitted when a [`LottieLoopMode::Once`] animation finishes its active segment.
    Complete = 0,
}

/// Sanitized snapshot of a node's [`Lottie`] table row for playback stepping and rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LottieConfig {
    /// Whether free-running playback is enabled (ignored when scrubbed or reduced-motion).
    pub playing: bool,
    /// Playback looping mode (`Once`, `Loop`, `PingPong`).
    pub loop_mode: LottieLoopMode,
    /// Composition fit mode (`Contain`, `Cover`, `Fill`).
    pub fit: LottieFit,
    /// Raw `lottie_flags` bitmask (`LOTTIE_REDUCED_MOTION_BIT`, `LOTTIE_MIRROR_DIRECTIONAL_BIT`,
    /// `LOTTIE_INHERIT_TEXT_COLOR_BIT`).
    pub flags: u8,
    /// Playback speed multiplier (negative plays in reverse; `0.0` pauses time advancement).
    pub speed: f32,
    /// Explicit scrubbed progress in `0.0..=1.0`, or `None` when free-running.
    pub scrub_progress: Option<f32>,
    /// Optional segment start frame (`None` uses the asset's `in_frame`).
    pub start_frame: Option<f32>,
    /// Optional segment end frame (`None` uses the asset's `out_frame`).
    pub end_frame: Option<f32>,
    /// Optional reduced-motion poster frame (`None` uses segment start frame).
    pub reduced_motion_frame: Option<f32>,
    /// Monotonic restart counter (incrementing resets a finished `Once` playback).
    pub play_seq: u32,
    /// Optional convenience override for the `"color.primary"` property slot.
    pub tint: Option<Rgba>,
}

impl LottieConfig {
    /// Sanitizes raw column values read from a `Lottie` table row.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    #[must_use]
    pub fn sanitize(
        playing: bool,
        loop_mode: LottieLoopMode,
        fit: LottieFit,
        flags: u8,
        speed: f32,
        progress: f32,
        start_frame: f32,
        end_frame: f32,
        reduced_motion_frame: f32,
        play_seq: u32,
        tint: Option<Rgba>,
    ) -> Self {
        let speed = if speed.is_finite() {
            speed.clamp(-16.0, 16.0)
        } else {
            1.0
        };
        let scrub_progress = if progress.is_finite() && progress >= 0.0 {
            Some(progress.clamp(0.0, 1.0))
        } else {
            None
        };
        let start_frame = if start_frame.is_finite() && start_frame >= 0.0 {
            Some(start_frame)
        } else {
            None
        };
        let end_frame = if end_frame.is_finite() && end_frame >= 0.0 {
            Some(end_frame)
        } else {
            None
        };
        let reduced_motion_frame =
            if reduced_motion_frame.is_finite() && reduced_motion_frame >= 0.0 {
                Some(reduced_motion_frame)
            } else {
                None
            };
        Self {
            playing,
            loop_mode,
            fit,
            flags,
            speed,
            scrub_progress,
            start_frame,
            end_frame,
            reduced_motion_frame,
            play_seq,
            tint,
        }
    }

    /// Returns `true` when reduced-motion poster mode is enabled via `lottie_flags`.
    #[inline]
    #[must_use]
    pub const fn reduced_motion(&self) -> bool {
        (self.flags & LOTTIE_REDUCED_MOTION_BIT) != 0
    }

    /// Returns `true` when directional RTL horizontal mirroring is enabled via `lottie_flags`.
    #[inline]
    #[must_use]
    pub const fn mirror_directional(&self) -> bool {
        (self.flags & LOTTIE_MIRROR_DIRECTIONAL_BIT) != 0
    }

    /// Returns `true` when `"color.primary"` should fall back to inherited `Typography::color`.
    #[inline]
    #[must_use]
    pub const fn inherit_text_color(&self) -> bool {
        (self.flags & LOTTIE_INHERIT_TEXT_COLOR_BIT) != 0
    }

    /// Returns `tint` converted to [`ColorRgba`], if set.
    #[inline]
    #[must_use]
    pub fn tint_color(&self) -> Option<ColorRgba> {
        self.tint.map(ColorRgba::from)
    }

    /// Resolves effective `(seg_start, seg_end)` clamped to the asset's `[in_frame, out_frame]`.
    #[inline]
    #[must_use]
    pub fn resolve_segment(&self, in_frame: f32, out_frame: f32) -> (f32, f32) {
        let lo = in_frame.min(out_frame);
        let hi = in_frame.max(out_frame);
        let s = self.start_frame.map_or(lo, |f| f.clamp(lo, hi));
        let e = self.end_frame.map_or(hi, |f| f.clamp(lo, hi));
        if s <= e { (s, e) } else { (e, s) }
    }

    /// Resolves the static poster frame rendered when reduced motion is active.
    #[inline]
    #[must_use]
    pub fn resolve_poster_frame(&self, in_frame: f32, out_frame: f32) -> f32 {
        let lo = in_frame.min(out_frame);
        let hi = in_frame.max(out_frame);
        self.reduced_motion_frame.map_or_else(
            || self.resolve_segment(in_frame, out_frame).0,
            |f| f.clamp(lo, hi),
        )
    }
}

/// Outcome of advancing [`LottiePlaybackState::step`] by `dt_s`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LottiePlaybackStep {
    /// Frame number to evaluate and render for this tick.
    pub frame: f32,
    /// Normalized progress `0.0..=1.0` within the active segment.
    pub progress: f32,
    /// `TickDemand::Idle` at rest (0 Hz), or `TickDemand::NextFrame` while actively playing.
    pub demand: TickDemand,
    /// `true` on the exact frame a [`LottieLoopMode::Once`] animation finishes.
    pub completed: bool,
}

/// Zero-allocation per-node playback clock for `nv.lottie`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LottiePlaybackState {
    frame: f32,
    ping_dir: f32,
    initialized: bool,
    completed: bool,
    last_play_seq: u32,
    last_asset_hash: u64,
}

impl Default for LottiePlaybackState {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl LottiePlaybackState {
    /// Creates an uninitialized playback state.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            frame: 0.0,
            ping_dir: 1.0,
            initialized: false,
            completed: false,
            last_play_seq: 0,
            last_asset_hash: 0,
        }
    }

    /// Returns the current frame position.
    #[inline]
    #[must_use]
    pub const fn current_frame(&self) -> f32 {
        self.frame
    }

    /// Returns `true` if a `Once` animation has already reached completion.
    #[inline]
    #[must_use]
    pub const fn is_completed(&self) -> bool {
        self.completed
    }

    /// Returns whether this node currently requires periodic VSync ticks (non-zero Hz).
    #[inline]
    #[must_use]
    pub fn wants_tick(
        &self,
        cfg: &LottieConfig,
        in_frame: f32,
        out_frame: f32,
        asset_hash: u64,
    ) -> bool {
        if cfg.reduced_motion() || cfg.scrub_progress.is_some() || !cfg.playing {
            return false;
        }
        if cfg.speed == 0.0 {
            return false;
        }
        let (seg_start, seg_end) = cfg.resolve_segment(in_frame, out_frame);
        if (seg_end - seg_start) <= 1e-4 {
            return false;
        }
        if cfg.loop_mode == LottieLoopMode::Once
            && self.initialized
            && self.completed
            && self.last_play_seq == cfg.play_seq
            && self.last_asset_hash == asset_hash
        {
            return false;
        }
        true
    }

    /// Advances playback by `dt_s` seconds and returns the frame to evaluate plus [`TickDemand`].
    #[must_use]
    pub fn step(
        &mut self,
        cfg: &LottieConfig,
        fps: f32,
        in_frame: f32,
        out_frame: f32,
        asset_hash: u64,
        dt_s: f32,
    ) -> LottiePlaybackStep {
        let (seg_start, seg_end) = cfg.resolve_segment(in_frame, out_frame);
        let span = (seg_end - seg_start).max(0.0);

        let reset_needed = !self.initialized
            || self.last_asset_hash != asset_hash
            || self.last_play_seq != cfg.play_seq;
        if reset_needed {
            self.initialized = true;
            self.last_asset_hash = asset_hash;
            self.last_play_seq = cfg.play_seq;
            self.completed = false;
            self.ping_dir = 1.0;
            self.frame = if cfg.speed < 0.0 { seg_end } else { seg_start };
        }

        // 1. Reduced motion always snaps cleanly to the poster frame with 0 Hz tick demand.
        if cfg.reduced_motion() {
            let poster = cfg.resolve_poster_frame(in_frame, out_frame);
            self.frame = poster;
            let progress = if span > 1e-5 {
                ((poster - seg_start) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            return LottiePlaybackStep {
                frame: poster,
                progress,
                demand: TickDemand::Idle,
                completed: false,
            };
        }

        // 2. Explicit scrubbed progress overrides free-running clock and yields 0 Hz at rest.
        if let Some(p) = cfg.scrub_progress {
            let clamped = p.clamp(0.0, 1.0);
            self.frame = seg_start + clamped * span;
            self.completed = false;
            return LottiePlaybackStep {
                frame: self.frame,
                progress: clamped,
                demand: TickDemand::Idle,
                completed: false,
            };
        }

        // Clamp current frame into segment bounds if segment changed.
        self.frame = self.frame.clamp(seg_start, seg_end);

        // 3. Paused, zero-speed, or degenerate single-frame segment => 0 Hz idle.
        if !cfg.playing || cfg.speed == 0.0 || span <= 1e-4 {
            let progress = if span > 1e-5 {
                ((self.frame - seg_start) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            return LottiePlaybackStep {
                frame: self.frame,
                progress,
                demand: TickDemand::Idle,
                completed: false,
            };
        }

        // 4. Already finished a `Once` animation => hold terminal frame at 0 Hz idle.
        if cfg.loop_mode == LottieLoopMode::Once && self.completed {
            let progress = ((self.frame - seg_start) / span).clamp(0.0, 1.0);
            return LottiePlaybackStep {
                frame: self.frame,
                progress,
                demand: TickDemand::Idle,
                completed: false,
            };
        }

        let safe_fps = if fps.is_finite() && fps > 0.0 {
            fps
        } else {
            60.0
        };
        let max_dt = (LOTTIE_MAX_DT_MS as f32) * 0.001;
        let dt = if dt_s.is_finite() && dt_s > 0.0 {
            dt_s.min(max_dt)
        } else {
            0.0
        };
        let dir = match cfg.loop_mode {
            LottieLoopMode::PingPong => self.ping_dir,
            LottieLoopMode::Once | LottieLoopMode::Loop => 1.0,
        };
        let delta_frames = dt * safe_fps * cfg.speed * dir;
        let mut next = self.frame + delta_frames;
        let mut just_completed = false;

        match cfg.loop_mode {
            LottieLoopMode::Once => {
                if cfg.speed > 0.0 && next >= seg_end {
                    next = seg_end;
                    self.completed = true;
                    just_completed = true;
                } else if cfg.speed < 0.0 && next <= seg_start {
                    next = seg_start;
                    self.completed = true;
                    just_completed = true;
                }
            }
            LottieLoopMode::Loop => {
                self.completed = false;
                let rel = (next - seg_start).rem_euclid(span);
                next = seg_start + rel;
            }
            LottieLoopMode::PingPong => {
                self.completed = false;
                let period = span * 2.0;
                let mut rel = next - seg_start;
                if rel > span || rel < 0.0 {
                    // Fold triangle wave cleanly without loops even on large speed spikes.
                    let phase = rel.rem_euclid(period);
                    if phase > span {
                        rel = period - phase;
                        self.ping_dir = -self.ping_dir;
                    } else {
                        rel = phase;
                        if next < seg_start {
                            self.ping_dir = -self.ping_dir;
                        }
                    }
                }
                next = seg_start + rel.clamp(0.0, span);
            }
        }

        self.frame = next.clamp(seg_start, seg_end);
        let progress = ((self.frame - seg_start) / span).clamp(0.0, 1.0);
        let demand = if cfg.loop_mode == LottieLoopMode::Once && self.completed {
            TickDemand::Idle
        } else {
            TickDemand::NextFrame
        };
        LottiePlaybackStep {
            frame: self.frame,
            progress,
            demand,
            completed: just_completed,
        }
    }
}

/// Ergonomic builder for writing a [`Lottie`] (`nv.lottie`) table row.
#[derive(Debug, Clone)]
pub struct LottieSpec {
    /// Compiled flat vector animation asset.
    pub asset: LottieAsset,
    /// Whether free-running playback is enabled.
    pub playing: bool,
    /// Looping mode (`Once`, `Loop`, `PingPong`).
    pub loop_mode: LottieLoopMode,
    /// Aspect-fit mode (`Contain`, `Cover`, `Fill`).
    pub fit: LottieFit,
    /// Bitflags (`LOTTIE_REDUCED_MOTION_BIT`, `LOTTIE_MIRROR_DIRECTIONAL_BIT`,
    /// `LOTTIE_INHERIT_TEXT_COLOR_BIT`).
    pub flags: u8,
    /// Playback speed multiplier (negative = reverse).
    pub speed: f32,
    /// Explicit scrubbed progress `0.0..=1.0`, or `< 0.0` for free-running playback.
    pub progress: f32,
    /// Optional segment start frame (`< 0.0` = asset `in_frame`).
    pub start_frame: f32,
    /// Optional segment end frame (`< 0.0` = asset `out_frame`).
    pub end_frame: f32,
    /// Optional reduced-motion poster frame (`< 0.0` = segment start frame).
    pub reduced_motion_frame: f32,
    /// Monotonic restart counter (`Once` mode restart trigger).
    pub play_seq: u32,
    /// Optional convenience override for `"color.primary"`.
    pub tint: Option<Rgba>,
    /// Optional semantic Lottie 2.0 property slot overrides resource.
    pub slots: Option<LottieSlotOverrides>,
}

impl LottieSpec {
    /// Creates a default playing, looping `Contain` spec for `asset`.
    #[inline]
    #[must_use]
    pub fn new(asset: LottieAsset) -> Self {
        Self {
            asset,
            playing: true,
            loop_mode: LottieLoopMode::Loop,
            fit: LottieFit::Contain,
            flags: 0,
            speed: 1.0,
            progress: -1.0,
            start_frame: -1.0,
            end_frame: -1.0,
            reduced_motion_frame: -1.0,
            play_seq: 0,
            tint: None,
            slots: None,
        }
    }

    /// Sets whether free-running playback is active.
    #[inline]
    #[must_use]
    pub const fn playing(mut self, playing: bool) -> Self {
        self.playing = playing;
        self
    }

    /// Sets the loop mode (`Once`, `Loop`, `PingPong`).
    #[inline]
    #[must_use]
    pub const fn loop_mode(mut self, mode: LottieLoopMode) -> Self {
        self.loop_mode = mode;
        self
    }

    /// Sets the aspect-ratio fit mode (`Contain`, `Cover`, `Fill`).
    #[inline]
    #[must_use]
    pub const fn fit(mut self, fit: LottieFit) -> Self {
        self.fit = fit;
        self
    }

    /// Sets playback speed multiplier (negative values play in reverse).
    #[inline]
    #[must_use]
    pub const fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    /// Pins playback to an explicit normalized progress (`Some(0.0..=1.0)`), or returns to
    /// free-running clock (`None`).
    #[inline]
    #[must_use]
    pub fn progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress.map_or(-1.0, |p| p.clamp(0.0, 1.0));
        self
    }

    /// Constrains playback to `[start, end]` frame bounds.
    #[inline]
    #[must_use]
    pub const fn segment(mut self, start_frame: f32, end_frame: f32) -> Self {
        self.start_frame = start_frame;
        self.end_frame = end_frame;
        self
    }

    /// Constrains playback to the frame range of named marker `name` in `asset` (no-op if absent).
    #[inline]
    #[must_use]
    pub fn marker(mut self, asset: &LottieAsset, name: &str) -> Self {
        if let Some(m) = asset.marker(name) {
            self.start_frame = m.time;
            self.end_frame = m.end_frame();
        }
        self
    }

    /// Enables or disables reduced-motion static poster mode.
    #[inline]
    #[must_use]
    pub const fn reduced_motion(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= LOTTIE_REDUCED_MOTION_BIT;
        } else {
            self.flags &= !LOTTIE_REDUCED_MOTION_BIT;
        }
        self
    }

    /// Enables or disables horizontal mirroring under RTL layout (`LOTTIE_MIRROR_DIRECTIONAL_BIT`).
    #[inline]
    #[must_use]
    pub const fn mirror_directional(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= LOTTIE_MIRROR_DIRECTIONAL_BIT;
        } else {
            self.flags &= !LOTTIE_MIRROR_DIRECTIONAL_BIT;
        }
        self
    }

    /// Enables or disables `"color.primary"` fallback to resolved `Typography::color`.
    #[inline]
    #[must_use]
    pub const fn inherit_text_color(mut self, enabled: bool) -> Self {
        if enabled {
            self.flags |= LOTTIE_INHERIT_TEXT_COLOR_BIT;
        } else {
            self.flags &= !LOTTIE_INHERIT_TEXT_COLOR_BIT;
        }
        self
    }

    /// Sets the static frame shown under reduced motion.
    #[inline]
    #[must_use]
    pub const fn reduced_motion_frame(mut self, frame: f32) -> Self {
        self.reduced_motion_frame = frame;
        self
    }

    /// Sets the monotonic restart sequence counter.
    #[inline]
    #[must_use]
    pub const fn play_seq(mut self, seq: u32) -> Self {
        self.play_seq = seq;
        self
    }

    /// Sets an optional convenience tint overriding the `"color.primary"` slot.
    #[inline]
    #[must_use]
    pub const fn tint(mut self, color: Option<Rgba>) -> Self {
        self.tint = color;
        self
    }

    /// Sets optional semantic Lottie 2.0 property slot overrides.
    #[inline]
    #[must_use]
    pub fn slots(mut self, slots: Option<LottieSlotOverrides>) -> Self {
        self.slots = slots;
        self
    }

    /// Writes this spec into `node`'s [`Lottie`] row in `tx`.
    pub fn apply_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        tx.edit::<Lottie>(node)
            .asset(Some(&self.asset))
            .playing(self.playing)
            .loop_mode(self.loop_mode)
            .fit(self.fit)
            .lottie_flags(self.flags)
            .speed(self.speed)
            .progress(self.progress)
            .start_frame(self.start_frame)
            .end_frame(self.end_frame)
            .reduced_motion_frame(self.reduced_motion_frame)
            .play_seq(self.play_seq)
            .tint(self.tint)
            .slots(self.slots.as_ref());
    }
}
