//! Flat-word [`Animations`] (`nv.res.animations`) codec and zero-copy [`AnimationsView`] /
//! [`AnimationSpecView`] readers.
//!
//! Layout: `[count, spec*]` where each spec is a 12-word header
//! `[id_lo, id_hi, duration_ms, delay_ms, iterations_f32, flags, easing_tag, easing[4], steps]`
//! followed by `steps` 20-word keyframe steps
//! `[mask | has_easing << 15 | easing_tag << 16, offset_f32, easing[4], value[14]]`.

use std::sync::Arc;

use nativeview_abi::{DurationMs, Key64};
use nativeview_physics::EasingCurve;
use nativeview_store::{FlatResource, ValidatedWords};

use crate::table_linear::{
    decode_easing_words_pooled, encode_easing_words_pooled, validate_easing_words_pooled,
    LinearStopPoolValidator, LinearStopPoolWriter, MAX_LINEAR_POOL_WORDS,
};

use super::{
    AnimationDirection, AnimationFillMode, AnimationPlayState, AnimationSpec, AnimationTiming,
    IterationCount, MotionChannel, KeyframeStep, ReducedMotionBehavior, TranslateUnit,
};

const MAX_ANIMATIONS: usize = 32;
const MAX_STEPS: usize = 64;
const HEADER_WORDS: usize = 12;
const STEP_VALUES: usize = 6;
const STEP_WORDS: usize = STEP_VALUES + MotionChannel::ALL.len();
/// Largest valid encoding: the count word plus `MAX_ANIMATIONS` full specs.
const MAX_WORDS: usize = 1 + MAX_ANIMATIONS * (HEADER_WORDS + MAX_STEPS * STEP_WORDS);
const CHANNEL_MASK: u32 = (1 << MotionChannel::ALL.len()) - 1;
const STEP_HAS_EASING: u32 = 1 << 15;
const FLAGS_KNOWN: u32 = 0xFF;

/// Owned keyframe animation list (`nv.res.animations`), applied in order (later animations win
/// on shared channels, like the CSS `animation` list).
#[derive(Debug, Clone, PartialEq)]
pub struct Animations(
    /// Ordered animations.
    pub Arc<[AnimationSpec]>,
);

impl Animations {
    /// Wraps `specs` into an immutable [`Animations`] resource.
    pub fn new(specs: impl Into<Arc<[AnimationSpec]>>) -> Self {
        Self(specs.into())
    }
}

#[inline]
fn pack_flags(s: &AnimationSpec) -> u32 {
    u32::from(s.direction as u8)
        | (u32::from(s.fill_mode as u8) << 2)
        | (u32::from(s.play_state as u8) << 4)
        | (u32::from(s.reduced_motion as u8) << 5)
        | (u32::from(s.translate_unit as u8) << 7)
}

const DIRECTIONS: [AnimationDirection; 4] = [
    AnimationDirection::Normal,
    AnimationDirection::Reverse,
    AnimationDirection::Alternate,
    AnimationDirection::AlternateReverse,
];
const FILLS: [AnimationFillMode; 4] = [
    AnimationFillMode::None,
    AnimationFillMode::Forwards,
    AnimationFillMode::Backwards,
    AnimationFillMode::Both,
];
const REDUCED: [ReducedMotionBehavior; 4] = [
    ReducedMotionBehavior::InstantEnd,
    ReducedMotionBehavior::Pause,
    ReducedMotionBehavior::FadeOnly,
    ReducedMotionBehavior::Keep,
];

#[inline]
fn easing_payload(w: &[u32]) -> [u32; 4] {
    [w[0], w[1], w[2], w[3]]
}

fn animations_body_len(words: &[u32]) -> Option<usize> {
    let count = *words.first()? as usize;
    if count > MAX_ANIMATIONS {
        return None;
    }
    let mut cursor = 1usize;
    for _ in 0..count {
        let header = words.get(cursor..cursor.checked_add(HEADER_WORDS)?)?;
        let n = header[11] as usize;
        if n > MAX_STEPS {
            return None;
        }
        cursor = cursor
            .checked_add(HEADER_WORDS)?
            .checked_add(n.checked_mul(STEP_WORDS)?)?;
        if cursor > words.len() {
            return None;
        }
    }
    Some(cursor)
}

fn validate_spec(h: &[u32], steps: &[u32], validator: &mut LinearStopPoolValidator<'_>) -> bool {
    let iterations = f32::from_bits(h[4]);
    if iterations.is_nan() || iterations < 0.0 || (h[5] & !FLAGS_KNOWN) != 0 {
        return false;
    }
    if !validate_easing_words_pooled(h[6], easing_payload(&h[7..11]), validator) {
        return false;
    }
    let mut prev = 0.0f32;
    for s in steps.as_chunks::<STEP_WORDS>().0 {
        let hdr = s[0];
        let offset = f32::from_bits(s[1]);
        let ok_hdr = (hdr & !(CHANNEL_MASK | STEP_HAS_EASING | (0xFF << 16))) == 0;
        let ok_easing = if hdr & STEP_HAS_EASING != 0 {
            validate_easing_words_pooled(
                (hdr >> 16) & 0xFF,
                easing_payload(&s[2..STEP_VALUES]),
                validator,
            )
        } else {
            (hdr >> 16) == 0 && s[2..STEP_VALUES].iter().all(|&w| w == 0)
        };
        let ok_values = MotionChannel::ALL.into_iter().all(|ch| {
            let w = s[STEP_VALUES + ch as usize];
            if hdr & u32::from(ch.bit()) == 0 {
                w == 0
            } else {
                ch.is_color() || f32::from_bits(w).is_finite()
            }
        });
        let ok_offset = (0.0..=1.0).contains(&offset) && offset >= prev;
        prev = offset;
        if !(ok_hdr && ok_easing && ok_values && ok_offset) {
            return false;
        }
    }
    true
}

/// Zero-copy view over validated [`Animations`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimationsView<'a>(&'a [u32]);

/// Zero-copy view over one validated [`AnimationSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimationSpecView<'a> {
    header: &'a [u32],
    steps: &'a [u32],
    pool: &'a [u32],
}

impl<'a> AnimationSpecView<'a> {
    /// Restart identity.
    #[inline]
    pub fn id(self) -> Key64 {
        Key64::from_halves(self.header[0], self.header[1])
    }

    /// Cycle length.
    #[inline]
    pub fn duration_ms(self) -> DurationMs {
        DurationMs(self.header[2])
    }

    /// Start delay.
    #[inline]
    pub fn delay_ms(self) -> DurationMs {
        DurationMs(self.header[3])
    }

    /// Cycle count.
    #[inline]
    pub fn iteration_count(self) -> IterationCount {
        IterationCount::from_f32(f32::from_bits(self.header[4]))
    }

    /// Cycle direction.
    #[inline]
    pub fn direction(self) -> AnimationDirection {
        DIRECTIONS[(self.header[5] & 3) as usize]
    }

    /// Fill mode.
    #[inline]
    pub fn fill_mode(self) -> AnimationFillMode {
        FILLS[((self.header[5] >> 2) & 3) as usize]
    }

    /// Play state.
    #[inline]
    pub fn play_state(self) -> AnimationPlayState {
        if (self.header[5] >> 4) & 1 == 1 { AnimationPlayState::Paused } else { AnimationPlayState::Running }
    }

    /// Reduced-motion behaviour.
    #[inline]
    pub fn reduced_motion(self) -> ReducedMotionBehavior {
        REDUCED[((self.header[5] >> 5) & 3) as usize]
    }

    /// Translation unit.
    #[inline]
    pub fn translate_unit(self) -> TranslateUnit {
        if (self.header[5] >> 7) & 1 == 1 { TranslateUnit::Percent } else { TranslateUnit::Px }
    }

    /// Default segment easing.
    #[inline]
    pub fn default_easing(self) -> EasingCurve {
        decode_easing_words_pooled(self.header[6], easing_payload(&self.header[7..11]), self.pool)
            .unwrap_or(EasingCurve::Ease)
    }

    /// Timing parameters.
    #[inline]
    pub fn timing(self) -> AnimationTiming {
        AnimationTiming {
            duration_s: f64::from(self.header[2]) / 1000.0,
            delay_s: f64::from(self.header[3]) / 1000.0,
            iterations: f64::from(f32::from_bits(self.header[4])),
            direction: self.direction(),
            fill_mode: self.fill_mode(),
        }
    }

    /// Number of keyframe steps.
    #[inline]
    pub fn step_count(self) -> usize {
        self.steps.len() / STEP_WORDS
    }

    #[inline]
    fn step_words(self, i: usize) -> &'a [u32] {
        &self.steps[i * STEP_WORDS..(i + 1) * STEP_WORDS]
    }

    /// Offset of step `i` (`i < step_count()`).
    #[inline]
    pub fn step_offset(self, i: usize) -> f32 {
        f32::from_bits(self.step_words(i)[1])
    }

    /// Channel presence mask of step `i`.
    #[inline]
    pub fn step_mask(self, i: usize) -> u16 {
        (self.step_words(i)[0] & CHANNEL_MASK) as u16
    }

    /// Encoded value of `ch` at step `i` (meaningful only when `step_mask(i)` has `ch`).
    #[inline]
    pub fn step_value(self, i: usize, ch: MotionChannel) -> u32 {
        self.step_words(i)[STEP_VALUES + ch as usize]
    }

    /// Easing of the segment starting at step `i` (the default easing when unset).
    #[inline]
    pub fn step_easing(self, i: usize) -> EasingCurve {
        let w = self.step_words(i);
        if w[0] & STEP_HAS_EASING == 0 {
            return self.default_easing();
        }
        decode_easing_words_pooled(
            (w[0] >> 16) & 0xFF,
            easing_payload(&w[2..STEP_VALUES]),
            self.pool,
        )
        .unwrap_or_else(|| self.default_easing())
    }

    /// Union of every step's channel mask.
    pub fn channel_mask(self) -> u16 {
        (0..self.step_count()).fold(0, |m, i| m | self.step_mask(i))
    }

    /// Decodes step `i`.
    pub fn step(self, i: usize) -> Option<KeyframeStep> {
        if i >= self.step_count() {
            return None;
        }
        let w = self.step_words(i);
        let mut step = KeyframeStep::at(self.step_offset(i));
        if w[0] & STEP_HAS_EASING != 0 {
            step.easing = Some(self.step_easing(i));
        }
        let mask = self.step_mask(i);
        for ch in MotionChannel::ALL {
            if mask & ch.bit() != 0 {
                step.set_word(ch, self.step_value(i, ch));
            }
        }
        Some(step)
    }

    /// Decodes the whole spec (allocates its keyframe list).
    pub fn to_spec(self) -> AnimationSpec {
        let steps: Vec<KeyframeStep> = (0..self.step_count()).filter_map(|i| self.step(i)).collect();
        AnimationSpec {
            id: self.id(),
            duration_ms: self.duration_ms(),
            delay_ms: self.delay_ms(),
            default_easing: self.default_easing(),
            iteration_count: self.iteration_count(),
            direction: self.direction(),
            fill_mode: self.fill_mode(),
            play_state: self.play_state(),
            reduced_motion: self.reduced_motion(),
            translate_unit: self.translate_unit(),
            keyframes: steps.into(),
        }
    }
}

/// Zero-allocation iterator over [`AnimationSpecView`]s.
#[derive(Debug, Clone)]
pub struct AnimationsIter<'a> {
    words: &'a [u32],
    pool: &'a [u32],
    remaining: usize,
}

impl<'a> Iterator for AnimationsIter<'a> {
    type Item = AnimationSpecView<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let header = self.words.get(..HEADER_WORDS)?;
        let steps_len = (header[11] as usize).checked_mul(STEP_WORDS)?;
        let steps = self.words.get(HEADER_WORDS..HEADER_WORDS + steps_len)?;
        self.words = &self.words[HEADER_WORDS + steps_len..];
        self.remaining -= 1;
        Some(AnimationSpecView { header, steps, pool: self.pool })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for AnimationsIter<'_> {}

impl<'a> AnimationsView<'a> {
    /// Number of animations.
    #[inline]
    pub fn len(self) -> usize {
        self.0.first().map_or(0, |&c| c as usize)
    }

    /// Whether there are no animations.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Validated flat words (a content key for caches).
    #[inline]
    pub fn words(self) -> &'a [u32] {
        self.0
    }

    /// Wraps words already validated by [`Animations::validate`].
    #[inline]
    pub(crate) fn from_validated(words: &'a [u32]) -> Self {
        Self(words)
    }

    /// Wraps `words` after validating them.
    #[inline]
    pub fn from_words(words: &'a [u32]) -> Option<Self> {
        Animations::validate(words).then_some(Self(words))
    }

    /// Iterates the animations in order.
    #[inline]
    pub fn iter(self) -> AnimationsIter<'a> {
        let body_len = animations_body_len(self.0).unwrap_or(self.0.len());
        AnimationsIter {
            words: self.0.get(1..body_len).unwrap_or_default(),
            pool: self.0.get(body_len..).unwrap_or_default(),
            remaining: self.len(),
        }
    }

    /// The animation at `index`.
    #[inline]
    pub fn get(self, index: usize) -> Option<AnimationSpecView<'a>> {
        self.iter().nth(index)
    }

    /// Copies native-endian payload `bytes` into `out` when they hold valid [`Animations`]
    /// words (clears `out` and returns `false` otherwise). 0 allocations once `out` is warm.
    pub fn copy_validated_bytes_into(bytes: &[u8], out: &mut Vec<u32>) -> bool {
        out.clear();
        if bytes.is_empty()
            || !bytes.len().is_multiple_of(4)
            || bytes.len() / 4 > MAX_WORDS + MAX_LINEAR_POOL_WORDS
        {
            return false;
        }
        out.extend(bytes.as_chunks::<4>().0.iter().map(|&b| u32::from_ne_bytes(b)));
        if Animations::validate(out) {
            true
        } else {
            out.clear();
            false
        }
    }
}

impl FlatResource for Animations {
    const KIND: Key64 = Key64::of("nv.res.animations");
    type View<'a> = AnimationsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.0.len() > MAX_ANIMATIONS || self.0.iter().any(|s| s.keyframes.len() > MAX_STEPS) {
            return false;
        }
        let start = out.len();
        out.push(self.0.len() as u32);
        let mut pool = LinearStopPoolWriter::new();
        for s in self.0.iter() {
            let (tag, payload) = encode_easing_words_pooled(s.default_easing, &mut pool);
            out.extend_from_slice(&[
                s.id.lo(),
                s.id.hi(),
                s.duration_ms.0,
                s.delay_ms.0,
                s.iteration_count.as_f32().to_bits(),
                pack_flags(s),
                tag,
            ]);
            out.extend_from_slice(&payload);
            out.push(s.keyframes.len() as u32);
            for k in s.keyframes.iter() {
                let mask = u32::from(k.channel_mask());
                let (hdr, payload) = match k.easing {
                    Some(e) => {
                        let (tag, payload) = encode_easing_words_pooled(e, &mut pool);
                        (mask | STEP_HAS_EASING | (tag << 16), payload)
                    }
                    None => (mask, [0; 4]),
                };
                out.extend_from_slice(&[hdr, k.offset.to_bits()]);
                out.extend_from_slice(&payload);
                out.extend(MotionChannel::ALL.into_iter().map(|ch| k.word(ch).unwrap_or(0)));
            }
        }
        if !pool.is_empty() {
            out.extend_from_slice(pool.words());
        }
        if !Self::validate(&out[start..]) {
            out.truncate(start);
            return false;
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(body_len) = animations_body_len(words) else {
            return false;
        };
        let Some(mut validator) = LinearStopPoolValidator::new(&words[body_len..]) else {
            return false;
        };
        let count = words[0];
        let mut rest = &words[1..body_len];
        for _ in 0..count {
            let Some(header) = rest.get(..HEADER_WORDS) else {
                return false;
            };
            let n = header[11] as usize;
            let Some(steps) = rest.get(HEADER_WORDS..HEADER_WORDS + n * STEP_WORDS) else {
                return false;
            };
            if !validate_spec(header, steps, &mut validator) {
                return false;
            }
            rest = &rest[HEADER_WORDS + n * STEP_WORDS..];
        }
        rest.is_empty() && validator.finish()
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> AnimationsView<'_> {
        AnimationsView(words.as_slice())
    }
}
