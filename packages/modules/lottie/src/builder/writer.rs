//! Flat binary record writer (`FlatAssetWriter`) shared by the Lottie JSON parser and procedural
//! [`LottieBuilder`](super::LottieBuilder).

use crate::builder::{BezierPath, Easing};
use crate::format::LottieAsset;
use crate::policy::{LOTTIE_ASSET_MAGIC, LOTTIE_ASSET_VERSION, LOTTIE_HEADER_WORDS};

/// Raw flat record collector compiling layers, shapes, tracks, keyframes, and floats into one
/// validated [`LottieAsset`].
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
    pub(crate) floats: Vec<u32>,
}

impl FlatAssetWriter {
    /// Creates an empty writer with composition metadata.
    #[must_use]
    pub fn new(width: f32, height: f32, fps: f32, in_frame: f32, out_frame: f32) -> Self {
        Self {
            width: if width.is_finite() && width > 0.0 { width } else { 100.0 },
            height: if height.is_finite() && height > 0.0 { height } else { 100.0 },
            fps: if fps.is_finite() && fps > 0.0 { fps } else { 60.0 },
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
            floats: Vec::new(),
        }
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
        let first_float = self.floats.len() as u32;
        for &v in &values[..dims] {
            self.push_float(v);
        }
        let idx = self.tracks.len() as u32;
        self.tracks.push([dims as u32, first_float, 0, 0]);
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
        self.tracks
            .push([dims as u32, first_kf, frames.len() as u32, 0]);
        idx
    }

    /// Appends one or more bezier path keyframes and returns `(first_path_kf, count)`.
    pub fn add_path_keyframes(&mut self, frames: &[(f32, &BezierPath, Easing)]) -> (u32, u32) {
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

    /// Finalizes and validates the flat word buffer into a [`LottieAsset`].
    #[must_use]
    pub fn finish(self) -> Option<LottieAsset> {
        let total = LOTTIE_HEADER_WORDS
            + self.comps.len() * 2
            + self.layers.len() * 18
            + self.shapes.len() * 12
            + self.tracks.len() * 4
            + self.keyframes.len() * 8
            + self.path_kfs.len() * 8
            + self.floats.len();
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
        out.extend_from_slice(&self.floats);
        LottieAsset::from_built_words(out)
    }
}
