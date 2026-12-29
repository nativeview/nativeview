//! Typed per-node parameter override modifiers ([`MotionParamModifier`], `.motion_param*`).

use nativeview_abi::{
    xxh64, ColorRgba, NV_PARAM_OVERRIDE_COLOR_RGBA, NV_PARAM_OVERRIDE_F32, NV_PARAM_OVERRIDE_I32,
    NV_PARAM_OVERRIDE_VEC2, NV_PARAM_OVERRIDE_VEC3, NV_PARAM_OVERRIDE_VEC4,
};
use nativeview_store::NodeId;
use nativeview_view::{Modifier, MountCx};

use crate::value::{MotionValue, MotionValueId, MotionValues};

/// Modifier binding 1..=4 [`MotionValue`] lanes to a typed per-node parameter override
/// (`NV_PARAM_OVERRIDE_*`), unbinding cleanly on scope disposal without clobbering replacements.
#[derive(Clone, Copy)]
pub struct MotionParamModifier {
    values: MotionValues,
    key: u64,
    kind: u32,
    lanes: [(MotionValueId, u32); 4],
    valid_arena: bool,
}

impl MotionParamModifier {
    #[inline]
    fn new(
        name: &str,
        values: MotionValues,
        kind: u32,
        lanes: [(MotionValueId, u32); 4],
        valid_arena: bool,
    ) -> Self {
        Self {
            values,
            key: xxh64(name.as_bytes(), 0),
            kind,
            lanes,
            valid_arena,
        }
    }
}

impl Modifier for MotionParamModifier {
    fn apply(self, _cx: &mut MountCx<'_>, node: NodeId) {
        if !self.valid_arena {
            return;
        }
        let Self { values, key, kind, lanes, .. } = self;
        if values.bind_param_checked(node, key, kind, lanes) {
            nativeview_reactive::on_cleanup(move || {
                values.unbind_param_checked(node, key, kind, lanes);
            });
        }
    }
}

/// `.motion_param(name, value)` modifier for a scalar `f32` parameter (usable in a `ModifierList`).
#[inline]
pub fn motion_param_modifier(name: &str, value: MotionValue<f32>) -> MotionParamModifier {
    let z = (MotionValueId(0), 0);
    MotionParamModifier::new(
        name,
        value.values(),
        NV_PARAM_OVERRIDE_F32,
        [(value.id(), value.generation()), z, z, z],
        true,
    )
}

/// `.motion_param_color(name, value)` modifier for an RGBA color parameter (usable in a `ModifierList`).
#[inline]
pub fn motion_param_color_modifier(
    name: &str,
    value: MotionValue<ColorRgba>,
) -> MotionParamModifier {
    let z = (MotionValueId(0), 0);
    MotionParamModifier::new(
        name,
        value.values(),
        NV_PARAM_OVERRIDE_COLOR_RGBA,
        [(value.id(), value.generation()), z, z, z],
        true,
    )
}

/// `.motion_param_vec2(name, x, y)` modifier for a 2-lane `vec2` parameter (usable in a `ModifierList`).
#[inline]
pub fn motion_param_vec2_modifier(
    name: &str,
    x: MotionValue<f32>,
    y: MotionValue<f32>,
) -> MotionParamModifier {
    let z = (MotionValueId(0), 0);
    MotionParamModifier::new(
        name,
        x.values(),
        NV_PARAM_OVERRIDE_VEC2,
        [(x.id(), x.generation()), (y.id(), y.generation()), z, z],
        y.values() == x.values(),
    )
}

/// `.motion_param_vec3(name, x, y, z)` modifier for a 3-lane `vec3` parameter (usable in a `ModifierList`).
#[inline]
pub fn motion_param_vec3_modifier(
    name: &str,
    x: MotionValue<f32>,
    y: MotionValue<f32>,
    z_val: MotionValue<f32>,
) -> MotionParamModifier {
    let zero = (MotionValueId(0), 0);
    MotionParamModifier::new(
        name,
        x.values(),
        NV_PARAM_OVERRIDE_VEC3,
        [
            (x.id(), x.generation()),
            (y.id(), y.generation()),
            (z_val.id(), z_val.generation()),
            zero,
        ],
        y.values() == x.values() && z_val.values() == x.values(),
    )
}

/// `.motion_param_vec4(name, x, y, z, w)` modifier for a 4-lane `vec4` parameter (usable in a `ModifierList`).
#[inline]
pub fn motion_param_vec4_modifier(
    name: &str,
    x: MotionValue<f32>,
    y: MotionValue<f32>,
    z_val: MotionValue<f32>,
    w: MotionValue<f32>,
) -> MotionParamModifier {
    MotionParamModifier::new(
        name,
        x.values(),
        NV_PARAM_OVERRIDE_VEC4,
        [
            (x.id(), x.generation()),
            (y.id(), y.generation()),
            (z_val.id(), z_val.generation()),
            (w.id(), w.generation()),
        ],
        y.values() == x.values() && z_val.values() == x.values() && w.values() == x.values(),
    )
}

/// `.motion_param_i32(name, value)` modifier for a rounded `i32` parameter (usable in a `ModifierList`).
#[inline]
pub fn motion_param_i32_modifier(name: &str, value: MotionValue<f32>) -> MotionParamModifier {
    let z = (MotionValueId(0), 0);
    MotionParamModifier::new(
        name,
        value.values(),
        NV_PARAM_OVERRIDE_I32,
        [(value.id(), value.generation()), z, z, z],
        true,
    )
}

/// Modifier behind `.motion_path_length(progress, path_length)`: derives a scoped
/// `stroke-dashoffset` [`MotionValue`] at mount time, binds [`crate::STROKE_DASHOFFSET_PARAM_KEY`],
/// and unbinds + disposes the derived slot on unmount (zero arena leaks).
#[derive(Clone, Copy)]
pub struct MotionPathLengthModifier {
    progress: MotionValue<f32>,
    path_length: f32,
}

impl Modifier for MotionPathLengthModifier {
    fn apply(self, _cx: &mut MountCx<'_>, node: NodeId) {
        let derived = self.progress.stroke_dashoffset(self.path_length);
        let values = derived.values();
        let z = (MotionValueId(0), 0);
        let lanes = [(derived.id(), derived.generation()), z, z, z];
        let key = crate::value::STROKE_DASHOFFSET_PARAM_KEY;
        if values.bind_param_checked(node, key, NV_PARAM_OVERRIDE_F32, lanes) {
            nativeview_reactive::on_cleanup(move || {
                values.unbind_param_checked(node, key, NV_PARAM_OVERRIDE_F32, lanes);
                derived.dispose();
            });
        } else {
            derived.dispose();
        }
    }
}

/// `.motion_path_length(progress, path_length)` modifier (usable in a `ModifierList`).
#[inline]
pub fn motion_path_length_modifier(
    progress: MotionValue<f32>,
    path_length: f32,
) -> MotionPathLengthModifier {
    MotionPathLengthModifier { progress, path_length }
}
