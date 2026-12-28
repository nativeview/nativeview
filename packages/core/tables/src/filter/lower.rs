//! Lowering a [`FilterList`] to the three primitive [`FilterStage`]s hosts implement.

use nativeview_abi::Xxh64Hasher;
use nativeview_store::Rgba;

use super::{ColorMatrix, Filter, FilterList};

/// One primitive of a lowered filter chain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FilterStage {
    /// Gaussian blur with standard deviation `sigma` (logical pixels, `> 0`).
    Blur {
        /// Standard deviation.
        sigma: f32,
    },
    /// Color matrix on unpremultiplied sRGB; its output is clamped to `0..=1`.
    Matrix(ColorMatrix),
    /// The input's alpha silhouette, grown by `spread` (dilate `> 0`, erode `< 0`), blurred by
    /// `sigma`, offset by `(dx, dy)`, tinted `color`, drawn under the input.
    DropShadow {
        /// Horizontal offset.
        dx: f32,
        /// Vertical offset.
        dy: f32,
        /// Standard deviation (`>= 0`).
        sigma: f32,
        /// Silhouette growth in logical pixels.
        spread: f32,
        /// Straight shadow color (`a > 0`).
        color: Rgba,
    },
    /// Morphology: the maximum (`erode == false`) or minimum of each `rx` by `ry` neighborhood.
    Morphology {
        /// Erode instead of dilate.
        erode: bool,
        /// Horizontal radius (`>= 0`).
        rx: f32,
        /// Vertical radius (`>= 0`).
        ry: f32,
    },
    /// One-dimensional Gaussian blur along `angle_deg` with deviation `sigma` (`> 0`).
    DirectionalBlur {
        /// Standard deviation along the direction.
        sigma: f32,
        /// Direction in degrees (`0` = horizontal).
        angle_deg: f32,
    },
}

/// A lowered chain of at most [`FilterList::CAPACITY`] stages, applied in order (`Copy`, no heap).
#[derive(Clone, Copy, PartialEq)]
pub struct FilterStages {
    len: u8,
    items: [FilterStage; FilterList::CAPACITY],
}

impl core::fmt::Debug for FilterStages {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

impl Default for FilterStages {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl FilterStages {
    /// No stages: the input is unchanged.
    pub const EMPTY: Self = Self { len: 0, items: [FilterStage::Blur { sigma: 0.0 }; FilterList::CAPACITY] };

    /// The stages in application order.
    #[inline]
    pub fn as_slice(&self) -> &[FilterStage] {
        &self.items[..self.len as usize]
    }

    /// Number of stages.
    #[inline]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether the chain is a no-op.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    fn last_mut(&mut self) -> Option<&mut FilterStage> {
        let len = self.len();
        self.items[..len].last_mut()
    }

    /// Appends `stage` (`false` when full).
    pub(super) fn push(&mut self, stage: FilterStage) -> bool {
        if self.len() == FilterList::CAPACITY {
            return false;
        }
        self.items[self.len()] = stage;
        self.len += 1;
        true
    }

    /// The largest distance, in logical pixels, a stage can move paint outside the input's
    /// bounds (`3σ` per blur, `|offset| + 3σ + spread` per shadow, the radius per dilate),
    /// summed over the chain: the paint outset a renderer adds to a filtered node's bounds.
    #[must_use]
    pub fn paint_outset(&self) -> f32 {
        self.as_slice().iter().fold(0.0, |acc, s| match *s {
            FilterStage::Blur { sigma } => acc + 3.0 * sigma,
            FilterStage::DropShadow { dx, dy, sigma, spread, .. } => {
                acc + dx.abs().max(dy.abs()) + 3.0 * sigma + spread.max(0.0)
            }
            FilterStage::Morphology { erode: false, rx, ry } => acc + rx.max(ry),
            FilterStage::DirectionalBlur { sigma, .. } => acc + 3.0 * sigma,
            FilterStage::Matrix(_) | FilterStage::Morphology { erode: true, .. } => acc,
        })
    }

    /// Deterministic 64-bit content hash over the lowered stage chain (`xxh64`, zero allocations).
    /// Canonicalizes `-0.0` to `+0.0` so equivalent stages always share the same cache entry.
    #[inline]
    #[must_use]
    pub fn stage_hash(&self) -> u64 {
        #[inline(always)]
        fn canon_f32_bits(v: f32) -> u32 {
            if v == 0.0 { 0 } else { v.to_bits() }
        }
        let mut h = Xxh64Hasher::new(0x4649_4C54_5354_4731);
        h.update_u32(u32::from(self.len));
        for stage in self.as_slice() {
            match *stage {
                FilterStage::Blur { sigma } => {
                    h.update_u32(1);
                    h.update_u32(canon_f32_bits(sigma));
                }
                FilterStage::Matrix(m) => {
                    h.update_u32(2);
                    for v in m.0 {
                        h.update_u32(canon_f32_bits(v));
                    }
                }
                FilterStage::DropShadow { dx, dy, sigma, spread, color } => {
                    h.update_u32(3);
                    h.update_u32(canon_f32_bits(dx));
                    h.update_u32(canon_f32_bits(dy));
                    h.update_u32(canon_f32_bits(sigma));
                    h.update_u32(canon_f32_bits(spread));
                    h.update_u32(color.0);
                }
                FilterStage::Morphology { erode, rx, ry } => {
                    h.update_u32(4);
                    h.update_u32(u32::from(erode));
                    h.update_u32(canon_f32_bits(rx));
                    h.update_u32(canon_f32_bits(ry));
                }
                FilterStage::DirectionalBlur { sigma, angle_deg } => {
                    h.update_u32(5);
                    h.update_u32(canon_f32_bits(sigma));
                    h.update_u32(canon_f32_bits(angle_deg));
                }
            }
        }
        h.digest()
    }
}

impl FilterList {
    /// Lowers the list to its primitive chain: sanitizes every function, drops identities (zero
    /// blurs, transparent shadows, identity matrices), and folds a color matrix into the previous
    /// matrix stage when that stage maps the unit cube into itself, so the clamp the spec applies
    /// after every primitive never cuts a value the fold would carry ([`ColorMatrix::then`]).
    /// Zero allocations.
    #[must_use]
    pub fn lower(&self) -> FilterStages {
        let mut out = FilterStages::EMPTY;
        for f in self.as_slice() {
            let f = f.sanitized();
            let stage = match f {
                Filter::Blur(sigma) if sigma > 0.0 => FilterStage::Blur { sigma },
                Filter::Blur(_) => continue,
                Filter::DropShadow { color, .. } if color.a() == 0 => continue,
                Filter::DropShadow { x, y, blur, spread, color } => {
                    FilterStage::DropShadow { dx: x, dy: y, sigma: blur, spread, color }
                }
                Filter::Dilate { x, y } | Filter::Erode { x, y } if x == 0.0 && y == 0.0 => continue,
                Filter::Dilate { x, y } => FilterStage::Morphology { erode: false, rx: x, ry: y },
                Filter::Erode { x, y } => FilterStage::Morphology { erode: true, rx: x, ry: y },
                Filter::DirectionalBlur { blur: 0.0, .. } => continue,
                Filter::DirectionalBlur { angle, blur } => FilterStage::DirectionalBlur { sigma: blur, angle_deg: angle },
                _ => {
                    let Some(m) = f.color_matrix().filter(|m| !m.is_identity()) else { continue };
                    if let Some(FilterStage::Matrix(prev)) = out.last_mut()
                        && prev.preserves_unit_cube()
                    {
                        *prev = prev.then(&m);
                        if prev.is_identity() {
                            out.len -= 1;
                        }
                        continue;
                    }
                    FilterStage::Matrix(m)
                }
            };
            out.push(stage);
        }
        out
    }
}
