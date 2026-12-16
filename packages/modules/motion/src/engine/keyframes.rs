//! Per-node `@keyframes` clocks ([`KeyframePlayer`]) shared by `DeclarativeMotionTickHook` and
//! the Skia `MotionDriver`: delay, iteration count, direction, fill mode, play state,
//! `prefers-reduced-motion` behaviour, and restart-on-`id`-change, with zero allocations per
//! frame.

use nativeview_abi::Key64;

use crate::keyframes::{
    bits_of, channels_of, evaluate_animation, AnimationPlayState, AnimationSpecView, AnimationsView,
    KeyframeChannel, ReducedMotionBehavior, TranslateUnit,
};
use crate::spring::MotionPreference;

use super::channel::next_track_generation;
use super::node::{ChannelMask, ChannelValues};

const ALL_BITS: u16 = KeyframeChannel::ALL_BITS;

/// One animation's clock. `f64` seconds keep sub-frame precision for infinite animations.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Clock {
    id: Key64,
    elapsed_s: f64,
    generation: u32,
}

/// Read-only snapshot of one `@keyframes` track inside [`KeyframePlayer`] for compositor offload.
#[derive(Debug, Clone, Copy)]
pub(crate) struct KeyframeTrackView<'a> {
    pub spec: AnimationSpecView<'a>,
    pub elapsed_s: f64,
    pub generation: u32,
    pub filter: u16,
    pub visible: bool,
    pub running: bool,
    pub paused: bool,
}

/// What one animation contributes under the current preference.
#[derive(Debug, Clone, Copy)]
struct Effect {
    /// Keyframe progress, `None` when the animation shows nothing right now.
    progress: Option<f32>,
    /// Keyframe channels it may write.
    filter: u16,
    /// Whether its clock advances.
    running: bool,
}

fn effect_of(spec: AnimationSpecView<'_>, elapsed_s: f64, pref: MotionPreference) -> Effect {
    let timing = spec.timing();
    let channels = spec.channel_mask();
    let (t, filter, advances) = if pref.is_reduced() {
        match spec.reduced_motion() {
            // Finite animations jump to their end (visible only when they fill forwards);
            // infinite ones are removed. `nativeview-motion-web` applies the same rule.
            ReducedMotionBehavior::InstantEnd => {
                let progress = (!timing.is_infinite()).then(|| timing.progress_at(timing.end_s())).flatten();
                return Effect { progress, filter: ALL_BITS, running: false };
            }
            ReducedMotionBehavior::Pause => (elapsed_s, ALL_BITS, false),
            ReducedMotionBehavior::FadeOnly => (elapsed_s, KeyframeChannel::Opacity.bit(), true),
            ReducedMotionBehavior::Keep => (elapsed_s, ALL_BITS, true),
        }
    } else {
        (elapsed_s, ALL_BITS, true)
    };
    let running = advances
        && channels & filter != 0
        && spec.play_state() == AnimationPlayState::Running
        && !timing.is_finished(t);
    Effect { progress: timing.progress_at(t), filter, running }
}

/// Outcome of a [`KeyframePlayer`] update.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyframeChange {
    /// The presented keyframe pose may have changed.
    pub moved: bool,
    /// Channels no longer written by any animation (hosts clear their overrides).
    pub ended: ChannelMask,
}

/// Clocks of one node's [`crate::Animations`] list.
///
/// Holds a private copy of the validated resource words, so hosts that only see a commit view
/// during `on_commit` (C ABI) can keep stepping between commits.
#[derive(Debug, Clone, Default)]
pub struct KeyframePlayer {
    words: Vec<u32>,
    clocks: Vec<Clock>,
    previous: Vec<Clock>,
    pref: MotionPreference,
    running: bool,
    visible: ChannelMask,
    percent: bool,
}

impl KeyframePlayer {
    #[inline]
    fn view(&self) -> Option<AnimationsView<'_>> {
        (!self.words.is_empty()).then(|| AnimationsView::from_validated(&self.words))
    }

    /// Whether no animation is attached.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Whether any clock advances (the host must keep ticking).
    #[inline]
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Channels the animations currently write.
    #[inline]
    pub fn visible(&self) -> ChannelMask {
        self.visible
    }

    /// Whether a visible animation translates in percent of the node box (layout changes
    /// re-present it).
    #[inline]
    pub fn uses_box_size(&self) -> bool {
        self.percent
    }

    /// Replaces the animation list with validated [`crate::Animations`] words (empty = none).
    /// Animations whose `id` was already playing keep their clock; new ids start at `0`.
    /// Allocates only when the list grows.
    pub fn set_words(&mut self, words: &[u32], pref: MotionPreference) -> KeyframeChange {
        // An empty list (`[0]`) is the same as no animations.
        let words = if words == [0] { &[][..] } else { words };
        if self.words == words && self.pref == pref {
            return KeyframeChange::default();
        }
        if self.words != words {
            if !words.is_empty() && AnimationsView::from_words(words).is_none() {
                return self.set_words(&[], pref);
            }
            core::mem::swap(&mut self.clocks, &mut self.previous);
            self.clocks.clear();
            self.words.clear();
            self.words.extend_from_slice(words);
            let view = AnimationsView::from_validated(&self.words);
            for spec in view.iter() {
                let id = spec.id();
                // Each previous clock continues at most one animation.
                let kept = self.previous.iter().position(|c| c.id == id).map(|i| self.previous.remove(i).elapsed_s);
                self.clocks.push(Clock {
                    id,
                    elapsed_s: kept.unwrap_or(0.0),
                    generation: next_track_generation(),
                });
            }
            self.previous.clear();
        }
        self.pref = pref;
        let before = self.visible;
        self.refresh();
        KeyframeChange { moved: true, ended: before.without(self.visible) }
    }

    /// Applies a new motion preference (reduced motion re-resolves every animation).
    #[inline]
    pub fn set_preference(&mut self, pref: MotionPreference) -> KeyframeChange {
        if self.words.is_empty() || self.pref == pref {
            self.pref = pref;
            return KeyframeChange::default();
        }
        self.pref = pref;
        for clock in &mut self.clocks {
            clock.generation = next_track_generation();
        }
        let before = self.visible;
        self.refresh();
        KeyframeChange { moved: true, ended: before.without(self.visible) }
    }

    /// Bumps generations of any tracks using percent translations so hosts pick up new box sizes.
    pub(crate) fn bump_percent_generations(&mut self) {
        if !self.percent || self.words.is_empty() {
            return;
        }
        let view = AnimationsView::from_validated(&self.words);
        for (spec, clock) in view.iter().zip(self.clocks.iter_mut()) {
            if spec.translate_unit() == TranslateUnit::Percent {
                clock.generation = next_track_generation();
            }
        }
    }

    /// Visits every keyframe track in list order with its resolved preference effect.
    pub(crate) fn for_each_track(&self, mut f: impl FnMut(KeyframeTrackView<'_>)) {
        let Some(view) = self.view() else {
            return;
        };
        for (spec, clock) in view.iter().zip(&self.clocks) {
            let e = effect_of(spec, clock.elapsed_s, self.pref);
            let paused = spec.play_state() == AnimationPlayState::Paused
                || (self.pref.is_reduced() && spec.reduced_motion() == ReducedMotionBehavior::Pause);
            f(KeyframeTrackView {
                spec,
                elapsed_s: clock.elapsed_s,
                generation: clock.generation,
                filter: e.filter,
                visible: e.progress.is_some(),
                running: e.running,
                paused,
            });
        }
    }

    fn refresh(&mut self) {
        let (mut running, mut visible, mut percent) = (false, ChannelMask::NONE, false);
        if let Some(view) = self.view() {
            for (spec, clock) in view.iter().zip(&self.clocks) {
                let e = effect_of(spec, clock.elapsed_s, self.pref);
                running |= e.running;
                if e.progress.is_some() {
                    let bits = spec.channel_mask() & e.filter;
                    visible = visible.union(channels_of(bits));
                    percent |= spec.translate_unit() == TranslateUnit::Percent
                        && bits & (KeyframeChannel::TranslateX.bit() | KeyframeChannel::TranslateY.bit()) != 0;
                }
            }
        }
        self.running = running;
        self.visible = visible;
        self.percent = percent;
    }

    /// Advances every running clock by `dt_s` seconds. `moved` is set only when a visible
    /// animation's sampled progress changed (frames spent inside a delay or a held fill do not
    /// republish).
    pub fn step(&mut self, dt_s: f32) -> KeyframeChange {
        if !self.running || !(dt_s.is_finite() && dt_s > 0.0) {
            return KeyframeChange::default();
        }
        let view = AnimationsView::from_validated(&self.words);
        let mut moved = false;
        for (spec, clock) in view.iter().zip(self.clocks.iter_mut()) {
            let before = effect_of(spec, clock.elapsed_s, self.pref);
            if before.running {
                clock.elapsed_s += f64::from(dt_s);
                moved |= effect_of(spec, clock.elapsed_s, self.pref).progress != before.progress;
            }
        }
        let before = self.visible;
        self.refresh();
        KeyframeChange { moved: moved || before != self.visible, ended: before.without(self.visible) }
    }

    /// `base` with every channel in `only` that an animation currently writes replaced, in list
    /// order (later animations see earlier results as their underlying value). `box_size`
    /// resolves percent translations. Zero allocations.
    pub fn apply(
        &self,
        mut base: ChannelValues,
        box_size: [f32; 2],
        only: ChannelMask,
    ) -> (ChannelValues, ChannelMask) {
        let mut mask = ChannelMask::NONE;
        let Some(view) = self.view().filter(|_| !self.visible.and(only).is_empty()) else {
            return (base, mask);
        };
        let only = bits_of(only);
        for (spec, clock) in view.iter().zip(&self.clocks) {
            let e = effect_of(spec, clock.elapsed_s, self.pref);
            if let Some(p) = e.progress {
                let (v, m) = evaluate_animation(spec, p, base, box_size, e.filter & only);
                base = v;
                mask = mask.union(m);
            }
        }
        (base, mask)
    }
}
