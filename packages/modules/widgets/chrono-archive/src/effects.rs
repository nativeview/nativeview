//! Opt-in sparse `ChronoEffect` `NvTable` (`nv.chrono.effect`) for SpringBoard `_ArchivedViewHost`
//! GPU effects not yet represented in core 2D tables (`CATransform3D` `m34` perspective, live
//! `CABackdropLayer` refraction, `VariableBlurStyle` progressive blur, and Gaussian+`alphaThreshold`
//! liquid metaballs).

use nativeview_store::{NodeId, NvTable, Transaction};

/// Bitmask flags on [`ChronoEffect::effect_flags`].
pub const CHRONO_EFFECT_LIVE_BACKDROP: u8 = 1 << 0;
/// Enable `VariableBlurStyle` alpha-masked progressive blur (Filter tag 18).
pub const CHRONO_EFFECT_VARIABLE_BLUR: u8 = 1 << 1;
/// Enable `CompositingGroup` + Gaussian blur + `alphaThreshold` liquid metaball snapping.
pub const CHRONO_EFFECT_METABALL_GROUP: u8 = 1 << 2;
/// Enable `CATransform3D` `m34` perspective projection (Effect tag 22).
pub const CHRONO_EFFECT_TRANSFORM_3D: u8 = 1 << 3;

/// Sparse table (`nv.chrono.effect`) attaching experimental `_ArchivedViewHost` GPU effects
/// to any NativeView node without modifying core tables.
#[derive(NvTable)]
#[nv_table(name = "nv.chrono.effect", storage = "sparse", flags = "publish")]
pub struct ChronoEffect {
    /// Bitmask of `CHRONO_EFFECT_*` flags.
    #[effect(paint)]
    pub effect_flags: u8,
    /// `CATransform3D.m34` reciprocal perspective (e.g. `-1.0 / 500.0`).
    #[effect(paint)]
    pub perspective_m34: f32,
    /// 3D X-axis rotation in degrees.
    #[effect(paint)]
    pub rotate_x_deg: f32,
    /// 3D Y-axis rotation in degrees.
    #[effect(paint)]
    pub rotate_y_deg: f32,
    /// 3D Z-axis translation in points.
    #[effect(paint)]
    pub translate_z: f32,
    /// Blur radius in points for `VariableBlurStyle` or metaball `CAFilter` Gaussian blur.
    #[effect(paint)]
    pub blur_radius: f32,
    /// Alpha cutoff threshold in `[0.0, 1.0]` for metaball `alphaThreshold` snapping (e.g. `0.5`).
    #[effect(paint)]
    pub alpha_threshold: f32,
    /// Backdrop scale / refraction factor (default `1.0`).
    #[effect(paint)]
    pub backdrop_scale: f32,
}

impl Default for ChronoEffect {
    fn default() -> Self {
        Self {
            effect_flags: 0,
            perspective_m34: 0.0,
            rotate_x_deg: 0.0,
            rotate_y_deg: 0.0,
            translate_z: 0.0,
            blur_radius: 0.0,
            alpha_threshold: 0.5,
            backdrop_scale: 1.0,
        }
    }
}

impl ChronoEffect {
    /// Convenience constructor for a 3D perspective card (`Effect tag 22`).
    #[inline]
    pub const fn perspective_3d(m34: f32, rotate_x_deg: f32, rotate_y_deg: f32) -> Self {
        Self {
            effect_flags: CHRONO_EFFECT_TRANSFORM_3D,
            perspective_m34: m34,
            rotate_x_deg,
            rotate_y_deg,
            translate_z: 0.0,
            blur_radius: 0.0,
            alpha_threshold: 0.5,
            backdrop_scale: 1.0,
        }
    }

    /// Convenience constructor for a flicker-free Apple Liquid Glass surface (`CABackdropLayer`
    /// with opaque dithered blur, saturation boost, meniscus sheen, and specular bevel rim).
    #[inline]
    pub const fn live_glass(blur_radius: f32, backdrop_scale: f32) -> Self {
        Self {
            effect_flags: CHRONO_EFFECT_LIVE_BACKDROP,
            perspective_m34: 0.0,
            rotate_x_deg: 0.0,
            rotate_y_deg: 0.0,
            translate_z: 0.0,
            blur_radius,
            alpha_threshold: 0.5,
            backdrop_scale,
        }
    }

    /// Convenience constructor for a `VariableBlurStyle` alpha-masked progressive blur (Filter tag 18).
    #[inline]
    pub const fn variable_blur(blur_radius: f32) -> Self {
        Self {
            effect_flags: CHRONO_EFFECT_VARIABLE_BLUR,
            perspective_m34: 0.0,
            rotate_x_deg: 0.0,
            rotate_y_deg: 0.0,
            translate_z: 0.0,
            blur_radius,
            alpha_threshold: 0.5,
            backdrop_scale: 1.0,
        }
    }

    /// Convenience constructor for a real-time liquid metaball group (`CompositingGroup` +
    /// Gaussian blur + `alphaThreshold`).
    #[inline]
    pub const fn metaball_group(blur_radius: f32, alpha_threshold: f32) -> Self {
        Self {
            effect_flags: CHRONO_EFFECT_METABALL_GROUP,
            perspective_m34: 0.0,
            rotate_x_deg: 0.0,
            rotate_y_deg: 0.0,
            translate_z: 0.0,
            blur_radius,
            alpha_threshold,
            backdrop_scale: 1.0,
        }
    }

    /// Attaches this effect row to `node` inside a [`Transaction`].
    #[inline]
    pub fn apply_to(&self, tx: &mut Transaction<'_>, node: NodeId) {
        tx.set(node, Self::EFFECT_FLAGS, self.effect_flags);
        tx.set(node, Self::PERSPECTIVE_M34, self.perspective_m34);
        tx.set(node, Self::ROTATE_X_DEG, self.rotate_x_deg);
        tx.set(node, Self::ROTATE_Y_DEG, self.rotate_y_deg);
        tx.set(node, Self::TRANSLATE_Z, self.translate_z);
        tx.set(node, Self::BLUR_RADIUS, self.blur_radius);
        tx.set(node, Self::ALPHA_THRESHOLD, self.alpha_threshold);
        tx.set(node, Self::BACKDROP_SCALE, self.backdrop_scale);
    }
}
