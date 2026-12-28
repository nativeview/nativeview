//! Flat binary record writer (`FlatAssetWriter`) for `NVLT` v2 shared by the Lottie JSON parser
//! and procedural [`LottieBuilder`](super::LottieBuilder).

use nativeview_abi::Key64;

use crate::builder::{BezierPath, Easing, GradientStopInput, LottieDashItem};
use crate::format::{LottieAsset, MAX_LOTTIE_WORDS};
use crate::policy::{
    LOTTIE_ASSET_MAGIC, LOTTIE_ASSET_VERSION, LOTTIE_COMP_WORDS, LOTTIE_DASH_WORDS,
    LOTTIE_GRADIENT_WORDS, LOTTIE_HEADER_WORDS, LOTTIE_KEYFRAME_WORDS, LOTTIE_LAYER_WORDS,
    LOTTIE_MARKER_WORDS, LOTTIE_MAX_DASHES, LOTTIE_MAX_DASH_ITEMS, LOTTIE_MAX_GRADIENTS,
    LOTTIE_MAX_GRADIENT_STOPS, LOTTIE_MAX_LAYERS, LOTTIE_MAX_MARKERS, LOTTIE_MAX_SHAPES,
    LOTTIE_MAX_SLOTS, LOTTIE_NONE_INDEX, LOTTIE_PATH_KF_WORDS, LOTTIE_SHAPE_WORDS,
    LOTTIE_SLOT_WORDS, LOTTIE_TRACK_WORDS,
};

/// Raw flat record collector compiling layers, shapes, tracks, keyframes, markers, slots,
/// gradients, dashes, and floats into one validated `NVLT` v2 [`LottieAsset`].
#[derive(Debug, Clone)]
pub struct FlatAssetWriter {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) fps: f32,
    pub(crate) in_frame: f32,
    pub(crate) out_frame: f32,
    pub(crate) comps: Vec<[u32; 2]>,
    pub(crate) layers: Vec<[u32; 18]>,
    pub(crate) shapes: Vec<[u32; 12]>,
    pub(crate) tracks: Vec<[u32; 4]>,
    pub(crate) keyframes: Vec<[u32; 8]>,
    pub(crate) path_kfs: Vec<[u32; 8]>,
    pub(crate) markers: Vec<(u64, f32, f32)>,
    pub(crate) slots: Vec<(u64, u32, u32)>,
    pub(crate) gradients: Vec<[u32; 4]>,
    pub(crate) dashes: Vec<[u32; 2]>,
    pub(crate) floats: Vec<u32>,
    overflowed: bool,
}

impl FlatAssetWriter {
    /// Creates an empty writer with composition metadata.
    #[must_use]
    pub fn new(width: f32, height: f32, fps: f32, in_frame: f32, out_frame: f32) -> Self {
        Self {
            width: if width.is_finite() && width > 0.0 {
                width
            } else {
                100.0
            },
            height: if height.is_finite() && height > 0.0 {
                height
            } else {
                100.0
            },
            fps: if fps.is_finite() && fps > 0.0 {
                fps
            } else {
                60.0
            },
            in_frame: if in_frame.is_finite() { in_frame } else { 0.0 },
            out_frame: if out_frame.is_finite() && out_frame >= in_frame {
                out_frame
            } else {
                in_frame.max(0.0)
            },
            comps: Vec::new(),
            layers: Vec::new(),
            shapes: Vec::new(),
            tracks: Vec::new(),
            keyframes: Vec::new(),
            path_kfs: Vec::new(),
            markers: Vec::new(),
            slots: Vec::new(),
            gradients: Vec::new(),
            dashes: Vec::new(),
            floats: Vec::new(),
            overflowed: false,
        }
    }

    /// Returns the total encoded `u32` word count accumulated so far.
    #[inline]
    #[must_use]
    pub fn current_words(&self) -> usize {
        LOTTIE_HEADER_WORDS
            .saturating_add(self.comps.len().saturating_mul(LOTTIE_COMP_WORDS))
            .saturating_add(self.layers.len().saturating_mul(LOTTIE_LAYER_WORDS))
            .saturating_add(self.shapes.len().saturating_mul(LOTTIE_SHAPE_WORDS))
            .saturating_add(self.tracks.len().saturating_mul(LOTTIE_TRACK_WORDS))
            .saturating_add(self.keyframes.len().saturating_mul(LOTTIE_KEYFRAME_WORDS))
            .saturating_add(self.path_kfs.len().saturating_mul(LOTTIE_PATH_KF_WORDS))
            .saturating_add(self.markers.len().saturating_mul(LOTTIE_MARKER_WORDS))
            .saturating_add(self.slots.len().saturating_mul(LOTTIE_SLOT_WORDS))
            .saturating_add(self.gradients.len().saturating_mul(LOTTIE_GRADIENT_WORDS))
            .saturating_add(self.dashes.len().saturating_mul(LOTTIE_DASH_WORDS))
            .saturating_add(self.floats.len())
    }

    /// Returns `true` if any write exceeded `MAX_LOTTIE_WORDS` or section record limits.
    #[inline]
    #[must_use]
    pub fn is_overflowed(&self) -> bool {
        self.overflowed
    }

    #[inline]
    pub(crate) fn can_fit_words(&self, additional: usize) -> bool {
        !self.overflowed
            && self
                .current_words()
                .checked_add(additional)
                .is_some_and(|total| total <= MAX_LOTTIE_WORDS)
    }

    #[inline]
    pub(crate) fn mark_overflowed(&mut self) {
        self.overflowed = true;
    }

    #[inline]
    fn try_reserve_words(&mut self, additional: usize) -> bool {
        if self.can_fit_words(additional) {
            true
        } else {
            self.overflowed = true;
            false
        }
    }

    pub(crate) fn alloc_comps(&mut self, count: usize) -> bool {
        let Some(needed) = count.checked_mul(LOTTIE_COMP_WORDS) else {
            self.overflowed = true;
            return false;
        };
        if !self.try_reserve_words(needed) {
            return false;
        }
        self.comps.resize(count, [0, 0]);
        true
    }

    pub(crate) fn push_layer(&mut self, record: [u32; 18]) -> Option<u32> {
        if self.layers.len() >= LOTTIE_MAX_LAYERS || !self.try_reserve_words(LOTTIE_LAYER_WORDS) {
            self.overflowed = true;
            return None;
        }
        let idx = self.layers.len() as u32;
        self.layers.push(record);
        Some(idx)
    }

    pub(crate) fn push_shape(&mut self, record: [u32; 12]) -> Option<usize> {
        if self.shapes.len() >= LOTTIE_MAX_SHAPES || !self.try_reserve_words(LOTTIE_SHAPE_WORDS) {
            self.overflowed = true;
            return None;
        }
        let idx = self.shapes.len();
        self.shapes.push(record);
        Some(idx)
    }

    #[inline]
    fn push_float(&mut self, v: f32) -> u32 {
        let safe = if v.is_finite() { v } else { 0.0 };
        let idx = self.floats.len() as u32;
        self.floats.push(safe.to_bits());
        idx
    }

    /// Appends a static constant track of `values.len()` (`1..=4`) floats.
    pub fn add_static_track(&mut self, values: &[f32]) -> u32 {
        let dims = values.len().clamp(1, 4);
        if !self.try_reserve_words(LOTTIE_TRACK_WORDS + dims) {
            return LOTTIE_NONE_INDEX;
        }
        let first_float = self.floats.len() as u32;
        for &v in &values[..dims] {
            self.push_float(v);
        }
        let idx = self.tracks.len() as u32;
        self.tracks
            .push([dims as u32, first_float, 0, LOTTIE_NONE_INDEX]);
        idx
    }

    /// Appends a keyframed numeric track of `dims` (`1..=4`) components.
    /// `frames` contains `(time, values, easing)` tuples in ascending frame order.
    pub fn add_keyframed_track(&mut self, dims: usize, frames: &[(f32, [f32; 4], Easing)]) -> u32 {
        let dims = dims.clamp(1, 4);
        if frames.is_empty() {
            return self.add_static_track(&[0.0; 4][..dims]);
        }
        if frames.len() == 1 {
            return self.add_static_track(&frames[0].1[..dims]);
        }
        let Some(needed) = frames
            .len()
            .checked_mul(LOTTIE_KEYFRAME_WORDS + dims)
            .and_then(|n| n.checked_add(LOTTIE_TRACK_WORDS))
        else {
            self.overflowed = true;
            return LOTTIE_NONE_INDEX;
        };
        if !self.try_reserve_words(needed) {
            return LOTTIE_NONE_INDEX;
        }
        let first_kf = self.keyframes.len() as u32;
        for &(time, vals, ease) in frames {
            let val_off = self.floats.len() as u32;
            for &v in &vals[..dims] {
                self.push_float(v);
            }
            let t = if time.is_finite() { time } else { 0.0 };
            self.keyframes.push([
                t.to_bits(),
                val_off,
                ease.ox.clamp(0.0, 1.0).to_bits(),
                if ease.oy.is_finite() { ease.oy } else { 0.0 }.to_bits(),
                ease.ix.clamp(0.0, 1.0).to_bits(),
                if ease.iy.is_finite() { ease.iy } else { 1.0 }.to_bits(),
                u32::from(ease.hold),
                0,
            ]);
        }
        let idx = self.tracks.len() as u32;
        self.tracks.push([
            dims as u32,
            first_kf,
            frames.len() as u32,
            LOTTIE_NONE_INDEX,
        ]);
        idx
    }

    /// Registers or updates a named marker (`Key64`, `time`, `duration`).
    pub fn add_marker(&mut self, key: Key64, time: f32, duration: f32) {
        let safe_t = if time.is_finite() { time } else { 0.0 };
        let safe_d = if duration.is_finite() && duration >= 0.0 {
            duration
        } else {
            0.0
        };
        if let Some(existing) = self.markers.iter_mut().find(|m| m.0 == key.0) {
            existing.1 = safe_t;
            existing.2 = safe_d;
        } else if self.markers.len() < LOTTIE_MAX_MARKERS
            && self.try_reserve_words(LOTTIE_MARKER_WORDS)
        {
            self.markers.push((key.0, safe_t, safe_d));
        }
    }

    /// Registers or retrieves a Lottie 2.0 property slot and returns its pre-sort slot index.
    ///
    /// Indices are automatically remapped to sorted [`Key64`] order inside [`Self::finish`].
    pub fn add_slot(&mut self, key: Key64, kind: u32, default_track: u32) -> u32 {
        if let Some((idx, existing)) = self
            .slots
            .iter_mut()
            .enumerate()
            .find(|(_, s)| s.0 == key.0)
        {
            if default_track != LOTTIE_NONE_INDEX && existing.2 == LOTTIE_NONE_INDEX {
                existing.2 = default_track;
            }
            existing.1 = kind;
            return idx as u32;
        }
        if self.slots.len() >= LOTTIE_MAX_SLOTS || !self.try_reserve_words(LOTTIE_SLOT_WORDS) {
            return LOTTIE_NONE_INDEX;
        }
        let idx = self.slots.len() as u32;
        self.slots.push((key.0, kind, default_track));
        idx
    }

    /// Binds `track_idx` to pre-sort `slot_idx` (`LOTTIE_NONE_INDEX` unbinds).
    #[inline]
    pub fn bind_track_slot(&mut self, track_idx: u32, slot_idx: u32) {
        if let Some(track) = self.tracks.get_mut(track_idx as usize) {
            track[3] = slot_idx;
        }
    }

    /// Appends a static normalized gradient (`1..=32` stops of `[offset, r, g, b, a]`) and returns
    /// its gradient index.
    pub fn add_static_gradient(&mut self, stops: &[GradientStopInput]) -> u32 {
        if self.gradients.len() >= LOTTIE_MAX_GRADIENTS {
            self.overflowed = true;
            return 0;
        }
        let fallback = [GradientStopInput::rgb(0.0, 0.0, 0.0, 0.0)];
        let slice = if stops.is_empty() {
            &fallback[..]
        } else {
            &stops[..stops.len().min(LOTTIE_MAX_GRADIENT_STOPS)]
        };
        if !self.try_reserve_words(LOTTIE_GRADIENT_WORDS + slice.len() * 5) {
            return 0;
        }
        let first_float = self.floats.len() as u32;
        for s in slice {
            self.push_float(s.offset.clamp(0.0, 1.0));
            self.push_float(s.r.clamp(0.0, 1.0));
            self.push_float(s.g.clamp(0.0, 1.0));
            self.push_float(s.b.clamp(0.0, 1.0));
            self.push_float(s.a.clamp(0.0, 1.0));
        }
        let idx = self.gradients.len() as u32;
        self.gradients.push([slice.len() as u32, first_float, 0, 0]);
        idx
    }

    /// Appends a keyframed normalized gradient where every keyframe carries `stop_count` stops.
    pub fn add_keyframed_gradient(
        &mut self,
        stop_count: usize,
        frames: &[(f32, &[GradientStopInput], Easing)],
    ) -> u32 {
        let sc = stop_count.clamp(1, LOTTIE_MAX_GRADIENT_STOPS);
        if frames.is_empty() {
            return self.add_static_gradient(&[]);
        }
        if frames.len() == 1 {
            return self.add_static_gradient(&frames[0].1[..frames[0].1.len().min(sc)]);
        }
        if self.gradients.len() >= LOTTIE_MAX_GRADIENTS {
            self.overflowed = true;
            return 0;
        }
        let Some(needed) = frames
            .len()
            .checked_mul(LOTTIE_KEYFRAME_WORDS + sc * 5)
            .and_then(|n| n.checked_add(LOTTIE_GRADIENT_WORDS))
        else {
            self.overflowed = true;
            return 0;
        };
        if !self.try_reserve_words(needed) {
            return 0;
        }
        let first_kf = self.keyframes.len() as u32;
        for &(time, stops, ease) in frames {
            let val_off = self.floats.len() as u32;
            let last_stop = stops
                .last()
                .copied()
                .unwrap_or(GradientStopInput::rgb(1.0, 0.0, 0.0, 0.0));
            for i in 0..sc {
                let s = stops.get(i).copied().unwrap_or(last_stop);
                self.push_float(s.offset.clamp(0.0, 1.0));
                self.push_float(s.r.clamp(0.0, 1.0));
                self.push_float(s.g.clamp(0.0, 1.0));
                self.push_float(s.b.clamp(0.0, 1.0));
                self.push_float(s.a.clamp(0.0, 1.0));
            }
            let t = if time.is_finite() { time } else { 0.0 };
            self.keyframes.push([
                t.to_bits(),
                val_off,
                ease.ox.clamp(0.0, 1.0).to_bits(),
                if ease.oy.is_finite() { ease.oy } else { 0.0 }.to_bits(),
                ease.ix.clamp(0.0, 1.0).to_bits(),
                if ease.iy.is_finite() { ease.iy } else { 1.0 }.to_bits(),
                u32::from(ease.hold),
                0,
            ]);
        }
        let idx = self.gradients.len() as u32;
        self.gradients
            .push([sc as u32, first_kf, frames.len() as u32, 0]);
        idx
    }

    /// Appends dash/gap items (clamped to `LOTTIE_MAX_DASH_ITEMS`) and returns `(first_dash, count)`.
    pub fn add_dashes(&mut self, items: &[LottieDashItem]) -> (u32, u32) {
        if items.is_empty() {
            return (0, 0);
        }
        let avail = LOTTIE_MAX_DASHES.saturating_sub(self.dashes.len());
        let count = items.len().min(LOTTIE_MAX_DASH_ITEMS).min(avail);
        if count == 0 || !self.try_reserve_words(count * LOTTIE_DASH_WORDS) {
            return (0, 0);
        }
        let first = self.dashes.len() as u32;
        for item in &items[..count] {
            self.dashes.push([item.kind as u32, item.track]);
        }
        (first, count as u32)
    }

    /// Appends one or more bezier path keyframes and returns `(first_path_kf, count)`.
    pub fn add_path_keyframes(&mut self, frames: &[(f32, &BezierPath, Easing)]) -> (u32, u32) {
        let mut total_verts = 0usize;
        for &(_, path, _) in frames {
            let Some(next) = total_verts.checked_add(path.vertices.len()) else {
                self.overflowed = true;
                return (0, 0);
            };
            total_verts = next;
        }
        let Some(needed) = frames
            .len()
            .checked_mul(LOTTIE_PATH_KF_WORDS)
            .and_then(|n| total_verts.checked_mul(6).and_then(|v| n.checked_add(v)))
        else {
            self.overflowed = true;
            return (0, 0);
        };
        if !self.try_reserve_words(needed) {
            return (0, 0);
        }
        let first = self.path_kfs.len() as u32;
        for &(time, path, ease) in frames {
            let foff = self.floats.len() as u32;
            for v in &path.vertices {
                self.push_float(v.pos[0]);
                self.push_float(v.pos[1]);
                self.push_float(v.in_tan[0]);
                self.push_float(v.in_tan[1]);
                self.push_float(v.out_tan[0]);
                self.push_float(v.out_tan[1]);
            }
            let flags = u32::from(ease.hold) | (u32::from(path.closed) << 1);
            let t = if time.is_finite() { time } else { 0.0 };
            self.path_kfs.push([
                t.to_bits(),
                path.vertices.len() as u32,
                foff,
                ease.ox.clamp(0.0, 1.0).to_bits(),
                if ease.oy.is_finite() { ease.oy } else { 0.0 }.to_bits(),
                ease.ix.clamp(0.0, 1.0).to_bits(),
                if ease.iy.is_finite() { ease.iy } else { 1.0 }.to_bits(),
                flags,
            ]);
        }
        (first, frames.len() as u32)
    }

    /// Finalizes, sorts markers & slots by [`Key64`], remaps track slot bindings, and validates
    /// the flat word buffer into a `NVLT` v2 [`LottieAsset`].
    #[must_use]
    pub fn finish(mut self) -> Option<LottieAsset> {
        if self.overflowed {
            return None;
        }
        let total = self.current_words();
        if total > MAX_LOTTIE_WORDS {
            return None;
        }
        self.markers.sort_unstable_by_key(|m| m.0);

        let slot_count = self.slots.len();
        let mut slot_order: Vec<usize> = (0..slot_count).collect();
        slot_order.sort_unstable_by_key(|&i| self.slots[i].0);
        let mut slot_remap = vec![LOTTIE_NONE_INDEX; slot_count];
        for (new_idx, &old_idx) in slot_order.iter().enumerate() {
            slot_remap[old_idx] = new_idx as u32;
        }
        for track in &mut self.tracks {
            if track[3] != LOTTIE_NONE_INDEX {
                track[3] = slot_remap
                    .get(track[3] as usize)
                    .copied()
                    .unwrap_or(LOTTIE_NONE_INDEX);
            }
        }

        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&[
            LOTTIE_ASSET_MAGIC,
            LOTTIE_ASSET_VERSION,
            0,
            0,
            self.width.to_bits(),
            self.height.to_bits(),
            self.fps.to_bits(),
            self.in_frame.to_bits(),
            self.out_frame.to_bits(),
            self.layers.len() as u32,
            self.shapes.len() as u32,
            self.tracks.len() as u32,
            self.keyframes.len() as u32,
            self.path_kfs.len() as u32,
            self.floats.len() as u32,
            self.comps.len() as u32,
            self.markers.len() as u32,
            slot_count as u32,
            self.gradients.len() as u32,
            self.dashes.len() as u32,
        ]);
        for c in &self.comps {
            out.extend_from_slice(c);
        }
        for l in &self.layers {
            out.extend_from_slice(l);
        }
        for s in &self.shapes {
            out.extend_from_slice(s);
        }
        for t in &self.tracks {
            out.extend_from_slice(t);
        }
        for k in &self.keyframes {
            out.extend_from_slice(k);
        }
        for pk in &self.path_kfs {
            out.extend_from_slice(pk);
        }
        for &(key, time, dur) in &self.markers {
            out.extend_from_slice(&[key as u32, (key >> 32) as u32, time.to_bits(), dur.to_bits()]);
        }
        for &old_idx in &slot_order {
            let (key, kind, def_track) = self.slots[old_idx];
            out.extend_from_slice(&[key as u32, (key >> 32) as u32, kind, def_track]);
        }
        for g in &self.gradients {
            out.extend_from_slice(g);
        }
        for d in &self.dashes {
            out.extend_from_slice(d);
        }
        out.extend_from_slice(&self.floats);
        LottieAsset::from_built_words(out)
    }
}
