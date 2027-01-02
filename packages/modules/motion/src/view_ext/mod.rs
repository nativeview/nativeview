//! `nativeview-view` node modifiers ([`NodeMotionExt`], `feature = "view"`): `.transition(...)`,
//! `.spring_transition(...)`, `.animate(...)`, `.starting_pose(...)`, and
//! `.scroll_animation(...)` write the matching [`Motion`](crate::Motion) field directly, statically
//! or reactively, and clear it when the modifier's scope is disposed. `.entering(...)` and
//! `.exiting(...)` attach [`EnterExitPreset`]s for [`crate::Presence`]. `.layout()`,
//! `.layout_position()`, `.layout_preserve_aspect()`, `.layout_id(...)`, `.layout_id_with(...)`,
//! and `.layout_spring(...)` each own one part of the node's
//! [`LayoutProjection`](crate::LayoutProjection) (see [`crate::projection`]).
//!
//! Every modifier owns one `nv.motion` field and replaces it as a whole: pass a list
//! (`[spec_a, spec_b]` or a [`Transitions`] / [`Animations`] / [`ScrollAnimations`] value) to
//! attach several entries.
//!
//! `.motion_x(mv)`, `.motion_opacity(mv)`, `.motion_bg(color_mv)`, ... bind a
//! [`MotionValue`] directly to a node channel: the value drives the
//! published property every frame without re-rendering or committing, and the binding is removed
//! with the modifier's scope.
//!
//! With feature `gestures`, `.drag(config, x, y)` and `.edge_swipe_scrub(config, sink)` attach
//! gesture-driven physics ([`crate::drag`]).

use nativeview_store::{NodeId, Transaction};
use nativeview_view::{table_cleanup, table_effect, IntoProp, LeafNode, Modifier, MountCx, Node, Prop};

mod params;

pub use params::{
    motion_param_color_modifier, motion_param_i32_modifier, motion_param_modifier,
    motion_param_vec2_modifier, motion_param_vec3_modifier, motion_param_vec4_modifier,
    motion_path_length_modifier, MotionParamModifier, MotionPathLengthModifier,
};

use nativeview_abi::{ColorRgba, Key64};

use crate::value::{MotionChannel, MotionValue, MotionValueType};
use crate::presence::{entering_modifier, exiting_modifier, exiting_with_modifier};
use crate::projection::{layout_id_modifier, layout_modifier, layout_spring_modifier};
#[cfg(feature = "gestures")]
use crate::{
    drag::{
        DragConfig, DragController, DragControls, EdgeSwipeScrubConfig, EdgeSwipeScrubController,
        PinchZoomConfig, PinchZoomController,
    },
    projection::ProjectionCommand,
};
use crate::{
    EnterExitPreset, LayoutAnimMode, SharedElementConfig, write_animations, write_scroll_animations, write_scroll_name, write_starting_pose, write_transitions,
    AnimationSpec, Animations, MotionPose, ScrollAnimationSpec, ScrollAnimations, SpringSpec,
    TransitionProperty, TransitionSpec, Transitions,
};

/// [`IntoProp`] marker for single motion specs and fixed-size spec arrays.
pub struct MotionSpecMarker;

macro_rules! spec_into_list {
    ($spec:ty => $list:ident) => {
        impl IntoProp<$list, MotionSpecMarker> for $spec {
            #[inline]
            fn into_prop(self) -> Prop<$list> {
                Prop::Static($list::new([self]))
            }
        }

        impl<const N: usize> IntoProp<$list, MotionSpecMarker> for [$spec; N] {
            #[inline]
            fn into_prop(self) -> Prop<$list> {
                Prop::Static($list::new(self))
            }
        }

        impl From<$spec> for $list {
            #[inline]
            fn from(spec: $spec) -> Self {
                Self::new([spec])
            }
        }
    };
}

spec_into_list!(TransitionSpec => Transitions);
spec_into_list!(AnimationSpec => Animations);
spec_into_list!(ScrollAnimationSpec => ScrollAnimations);

/// Writes one `nv.motion` field (`None` clears it).
type FieldWriter<T> = fn(&mut Transaction<'_>, NodeId, Option<&T>);

/// Modifier binding a (static or reactive) value to one `nv.motion` field of its node.
pub struct MotionFieldModifier<T: 'static> {
    value: Prop<T>,
    write: FieldWriter<T>,
}

impl<T: Clone + 'static> Modifier for MotionFieldModifier<T> {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let write = self.write;
        table_effect(self.value, move |tx, n, v: &T| write(tx, n, Some(v))).apply(cx, node);
        table_cleanup(move |tx, n| {
            if tx.store().is_live(n) {
                write(tx, n, None);
            }
        })
        .apply(cx, node);
    }
}

fn write_transition_field(tx: &mut Transaction<'_>, node: NodeId, v: Option<&Transitions>) {
    write_transitions(tx, node, v.map_or(&[][..], |t| &t.0));
}

fn write_animation_field(tx: &mut Transaction<'_>, node: NodeId, v: Option<&Animations>) {
    write_animations(tx, node, v.map_or(&[][..], |a| &a.0));
}

fn write_scroll_field(tx: &mut Transaction<'_>, node: NodeId, v: Option<&ScrollAnimations>) {
    write_scroll_animations(tx, node, v.map_or(&[][..], |s| &s.0));
}

fn write_pose_field(tx: &mut Transaction<'_>, node: NodeId, v: Option<&MotionPose>) {
    write_starting_pose(tx, node, v.copied());
}

/// `.transition(...)` modifier (usable in a `ModifierList`).
#[inline]
pub fn transition_modifier<M>(transitions: impl IntoProp<Transitions, M>) -> MotionFieldModifier<Transitions> {
    MotionFieldModifier { value: transitions.into_prop(), write: write_transition_field }
}

/// `.animate(...)` modifier (usable in a `ModifierList`).
#[inline]
pub fn animate_modifier<M>(animations: impl IntoProp<Animations, M>) -> MotionFieldModifier<Animations> {
    MotionFieldModifier { value: animations.into_prop(), write: write_animation_field }
}

/// `.starting_pose(...)` modifier (usable in a `ModifierList`).
#[inline]
pub fn starting_pose_modifier<M>(pose: impl IntoProp<MotionPose, M>) -> MotionFieldModifier<MotionPose> {
    MotionFieldModifier { value: pose.into_prop(), write: write_pose_field }
}

fn write_name_field(tx: &mut Transaction<'_>, node: NodeId, v: Option<&Key64>) {
    write_scroll_name(tx, node, v.copied());
}

/// `.scroll_name(...)` modifier (usable in a `ModifierList`).
#[inline]
pub fn scroll_name_modifier<M>(name: impl IntoProp<Key64, M>) -> MotionFieldModifier<Key64> {
    MotionFieldModifier { value: name.into_prop(), write: write_name_field }
}

/// `.scroll_animation(...)` modifier (usable in a `ModifierList`).
#[inline]
pub fn scroll_animation_modifier<M>(
    animations: impl IntoProp<ScrollAnimations, M>,
) -> MotionFieldModifier<ScrollAnimations> {
    MotionFieldModifier { value: animations.into_prop(), write: write_scroll_field }
}

/// Modifier binding a [`MotionValue`] to up to two channels of its node.
pub struct MotionBindModifier<T: MotionValueType> {
    value: MotionValue<T>,
    channels: [Option<MotionChannel>; 2],
}

impl<T: MotionValueType> Modifier for MotionBindModifier<T> {
    fn apply(self, _cx: &mut MountCx<'_>, node: NodeId) {
        let Self { value, channels } = self;
        for channel in channels.into_iter().flatten() {
            value.values().bind(node, channel, value);
        }
        // Unbinds as the scope disposes, whether or not the node is still live (an unmounted
        // node's binding never outlives it, so Web drops its animations at once).
        nativeview_reactive::on_cleanup(move || {
            for channel in channels.into_iter().flatten() {
                value.values().unbind_value(node, channel, value);
            }
        });
    }
}

/// `.motion_*` binding modifier for `channel` (usable in a `ModifierList`).
#[inline]
pub fn motion_bind_modifier<T: MotionValueType>(value: MotionValue<T>, channel: MotionChannel) -> MotionBindModifier<T> {
    MotionBindModifier { value, channels: [Some(channel), None] }
}

/// Motion modifiers on [`Node`] and [`LeafNode`] (also usable as `view!` named arguments when in
/// scope).
///
/// ```rust
/// use nativeview_motion::{AnimationSpec, MotionPose, NodeMotionExt, SpringSpec};
/// use nativeview_view::Node;
///
/// let _card = Node::new()
///     .spring_transition(SpringSpec::snappy())
///     .starting_pose(MotionPose::new().opacity(0.0))
///     .animate(AnimationSpec::pulse());
/// ```
pub trait NodeMotionExt: Sized {
    /// Sets the node's transitions: one [`TransitionSpec`], an array of them, a [`Transitions`]
    /// list, or a reactive source of [`Transitions`].
    fn transition<M>(self, transitions: impl IntoProp<Transitions, M>) -> Self;

    /// Animates every property with `spring` (`TransitionSpec::spring(TransitionProperty::All,
    /// spring)`); use [`Self::transition`] with [`TransitionSpec::spring`] for one property.
    #[inline]
    fn spring_transition(self, spring: SpringSpec) -> Self {
        self.transition(TransitionSpec::spring(TransitionProperty::All, spring))
    }

    /// Sets the node's `@keyframes` animations: one [`AnimationSpec`], an array, an
    /// [`Animations`] list, or a reactive source (e.g. toggling
    /// [`crate::AnimationPlayState::Paused`]).
    fn animate<M>(self, animations: impl IntoProp<Animations, M>) -> Self;

    /// Sets the `@starting-style` pose the node enters from when it is created.
    fn starting_pose<M>(self, pose: impl IntoProp<MotionPose, M>) -> Self;

    /// Sets the node's scroll-driven animations: one [`ScrollAnimationSpec`], an array, a
    /// [`ScrollAnimations`] list, or a reactive source.
    fn scroll_animation<M>(self, animations: impl IntoProp<ScrollAnimations, M>) -> Self;

    /// Gives this scroll container a name, so that nodes anywhere on the surface can follow it with
    /// [`crate::ScrollTimelineSource::Named`].
    fn scroll_name<M>(self, name: impl IntoProp<Key64, M>) -> Self;

    /// Binds `value` to the node's `channel` (see [`MotionChannel`]).
    fn motion_bind<T: MotionValueType>(self, value: MotionValue<T>, channel: MotionChannel) -> Self;

    /// Drives `translate_x` (logical px) from `value`.
    #[inline]
    fn motion_x(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::TranslateX)
    }

    /// Drives `translate_y` (logical px) from `value`.
    #[inline]
    fn motion_y(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::TranslateY)
    }

    /// Drives both `scale_x` and `scale_y` from `value`.
    #[inline]
    fn motion_scale(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::ScaleX).motion_bind(value, MotionChannel::ScaleY)
    }

    /// Drives `scale_x` from `value`.
    #[inline]
    fn motion_scale_x(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::ScaleX)
    }

    /// Drives `scale_y` from `value`.
    #[inline]
    fn motion_scale_y(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::ScaleY)
    }

    /// Drives `rotate_deg` (degrees) from `value`.
    #[inline]
    fn motion_rotate(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::RotateDeg)
    }

    /// Drives 3D `rotate_x` (degrees) from `value`.
    #[inline]
    fn motion_rotate_x(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::RotateX)
    }

    /// Drives 3D `rotate_y` (degrees) from `value`.
    #[inline]
    fn motion_rotate_y(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::RotateY)
    }

    /// Drives 3D `translate_z` (logical px) from `value`.
    #[inline]
    fn motion_translate_z(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::TranslateZ)
    }

    /// Drives 3D `perspective` (logical px) from `value`.
    #[inline]
    fn motion_perspective(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::Perspective)
    }

    /// Drives `opacity` (clamped to `0..=1`) from `value`.
    #[inline]
    fn motion_opacity(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::Opacity)
    }

    /// Drives `border_radius` (logical px) from `value`.
    #[inline]
    fn motion_radius(self, value: MotionValue<f32>) -> Self {
        self.motion_bind(value, MotionChannel::BorderRadius)
    }

    /// Drives the background color from a derived color `value`.
    #[inline]
    fn motion_bg(self, value: MotionValue<ColorRgba>) -> Self {
        self.motion_bind(value, MotionChannel::Background)
    }

    /// Drives the border color from a derived color `value`.
    #[inline]
    fn motion_border_color(self, value: MotionValue<ColorRgba>) -> Self {
        self.motion_bind(value, MotionChannel::BorderColor)
    }

    /// Drives the text color from a derived color `value`.
    #[inline]
    fn motion_text_color(self, value: MotionValue<ColorRgba>) -> Self {
        self.motion_bind(value, MotionChannel::TextColor)
    }

    /// Drives a named scalar `f32` parameter override (`NV_PARAM_OVERRIDE_F32`) from `value`.
    fn motion_param(self, name: &str, value: MotionValue<f32>) -> Self;

    /// Drives a named normalized RGBA color parameter override (`NV_PARAM_OVERRIDE_COLOR_RGBA`)
    /// from `value`.
    fn motion_param_color(self, name: &str, value: MotionValue<ColorRgba>) -> Self;

    /// Drives a named 2-lane `vec2` parameter override (`NV_PARAM_OVERRIDE_VEC2`) from `(x, y)`.
    fn motion_param_vec2(self, name: &str, x: MotionValue<f32>, y: MotionValue<f32>) -> Self;

    /// Drives a named 3-lane `vec3` parameter override (`NV_PARAM_OVERRIDE_VEC3`) from `(x, y, z)`.
    fn motion_param_vec3(
        self,
        name: &str,
        x: MotionValue<f32>,
        y: MotionValue<f32>,
        z: MotionValue<f32>,
    ) -> Self;

    /// Drives a named 4-lane `vec4` parameter override (`NV_PARAM_OVERRIDE_VEC4`) from `(x, y, z, w)`.
    fn motion_param_vec4(
        self,
        name: &str,
        x: MotionValue<f32>,
        y: MotionValue<f32>,
        z: MotionValue<f32>,
        w: MotionValue<f32>,
    ) -> Self;

    /// Drives a named signed `i32` parameter override (`NV_PARAM_OVERRIDE_I32`) from `value`.
    fn motion_param_i32(self, name: &str, value: MotionValue<f32>) -> Self;

    /// Drives SVG `stroke-dashoffset` (`STROKE_DASHOFFSET_PARAM`) from `value`.
    #[inline]
    fn motion_stroke_dashoffset(self, value: MotionValue<f32>) -> Self {
        self.motion_param(crate::value::STROKE_DASHOFFSET_PARAM, value)
    }

    /// Drives SVG path draw/reveal from a normalized `progress` (`0.0..=1.0`) [`MotionValue`]
    /// over a path of `path_length` logical units, cleaning up its derived slot on unmount.
    fn motion_path_length(self, progress: MotionValue<f32>, path_length: f32) -> Self;

    /// Animates the node in when it is created: a pose preset sets its starting pose and the
    /// spec of that entry (and of its return from an interrupted [`crate::Presence`] exit); a
    /// keyframe preset plays on the node's `animations` field.
    fn entering(self, preset: impl Into<EnterExitPreset>) -> Self;

    /// Animates the node out when the nearest [`crate::Presence`] removes the child containing
    /// it; the child unmounts once every such animation settles. A keyframe preset plays on the
    /// node's `animations` field.
    fn exiting(self, preset: impl Into<EnterExitPreset>) -> Self;

    /// Like [`Self::exiting`], with the preset built by `build` when the exit begins (so it can
    /// depend on state that changed after the node mounted, e.g. which way a counter moved);
    /// `None` leaves the node as it is while the rest of the child exits.
    fn exiting_with(self, build: impl Fn() -> Option<EnterExitPreset> + 'static) -> Self;

    /// Animates the node's position and size whenever its laid-out box changes
    /// ([`LayoutAnimMode::Bounds`]).
    #[inline]
    fn layout(self) -> Self {
        self.layout_mode(LayoutAnimMode::Bounds)
    }

    /// Animates only the node's position when its laid-out box moves
    /// ([`LayoutAnimMode::Position`]).
    #[inline]
    fn layout_position(self) -> Self {
        self.layout_mode(LayoutAnimMode::Position)
    }

    /// Animates only intra-parent position shifts while riding rigidly when the parent container
    /// itself translates or reflows ([`LayoutAnimMode::LocalPosition`]).
    #[inline]
    fn layout_position_local(self) -> Self {
        self.layout_mode(LayoutAnimMode::LocalPosition)
    }

    /// Counter-scales the node while an ancestor's layout animation scales it
    /// ([`LayoutAnimMode::PreserveAspect`]).
    #[inline]
    fn layout_preserve_aspect(self) -> Self {
        self.layout_mode(LayoutAnimMode::PreserveAspect)
    }

    /// Sets the node's [`LayoutAnimMode`].
    fn layout_mode(self, mode: LayoutAnimMode) -> Self;

    /// Makes the node a shared element: when another node with the same `id` (namespaced by the
    /// enclosing [`crate::projection::LayoutGroup`]) unmounts or is covered, this one flies from
    /// its last position.
    #[inline]
    fn layout_id(self, id: &str) -> Self {
        self.layout_id_with(id, SharedElementConfig::new())
    }

    /// [`Self::layout_id`] with explicit [`SharedElementConfig`].
    fn layout_id_with(self, id: &str, config: SharedElementConfig) -> Self;

    /// Sets the spring layout and shared-element flights of this node use.
    fn layout_spring(self, spring: SpringSpec) -> Self;

    /// Makes the node draggable: a pan (matching `config`'s axis) moves `x` / `y`, bound to the
    /// node's `translate_x` / `translate_y`, and the release settles them per `config` (rubber
    /// band, momentum, snap points). The pan and bindings go with the modifier's scope; a drag
    /// interrupted by an unmount settles where it was left.
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    #[inline]
    fn drag(self, config: DragConfig, x: MotionValue<f32>, y: MotionValue<f32>) -> Self {
        self.drag_with(DragController::new(config, x, y))
    }

    /// [`Self::drag`] with a prepared [`DragController`] (callbacks set).
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    fn drag_with(self, controller: DragController) -> Self;

    /// Like [`Self::drag`], linking `controls` so a separate `.drag_handle(controls)` node can
    /// start and steer drags on this node. Set `config.drag_listener(false)` when only the handle
    /// should initiate drags.
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    #[inline]
    fn drag_with_controls(
        self,
        config: DragConfig,
        x: MotionValue<f32>,
        y: MotionValue<f32>,
        controls: DragControls,
    ) -> Self {
        self.drag_controller_with_controls(DragController::new(config, x, y), controls)
    }

    /// [`Self::drag_with_controls`] with a prepared [`DragController`].
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    fn drag_controller_with_controls(
        self,
        controller: DragController,
        controls: DragControls,
    ) -> Self;

    /// Turns this node into a separate drag handle that starts and steers the target linked to
    /// `controls`.
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    fn drag_handle(self, controls: DragControls) -> Self;

    /// Attaches simultaneous pinch-zoom and rotation gestures driving `scale` and `rotation`
    /// (degrees) with default [`PinchZoomConfig`], rubber-band overscale, and spring settle.
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    #[inline]
    fn pinch_zoom(self, scale: MotionValue<f32>, rotation: MotionValue<f32>) -> Self {
        self.pinch_zoom_controller(PinchZoomController::new(
            PinchZoomConfig::new(),
            scale,
            Some(rotation),
        ))
    }

    /// [`Self::pinch_zoom`] with explicit [`PinchZoomConfig`] and optional `rotation` value.
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    #[inline]
    fn pinch_zoom_with(
        self,
        config: PinchZoomConfig,
        scale: MotionValue<f32>,
        rotation: Option<MotionValue<f32>>,
    ) -> Self {
        self.pinch_zoom_controller(PinchZoomController::new(config, scale, rotation))
    }

    /// [`Self::pinch_zoom`] with a prepared [`PinchZoomController`] (e.g. centroid-anchored pan
    /// values or lifecycle callbacks).
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    fn pinch_zoom_controller(self, controller: PinchZoomController) -> Self;

    /// Scrubs the shared element `config.layout_id` with edge swipes on this node (usually the
    /// screen's root), sending the scrub and release commands to `sink` (e.g.
    /// `DeclarativeMotionHandle::send_projection`).
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    #[inline]
    fn edge_swipe_scrub(self, config: EdgeSwipeScrubConfig, sink: impl Fn(ProjectionCommand) + 'static) -> Self {
        self.edge_swipe_scrub_with(EdgeSwipeScrubController::new(config), sink)
    }

    /// [`Self::edge_swipe_scrub`] with a prepared [`EdgeSwipeScrubController`] (`on_activate` /
    /// `on_release` set).
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    fn edge_swipe_scrub_with(
        self,
        controller: EdgeSwipeScrubController,
        sink: impl Fn(ProjectionCommand) + 'static,
    ) -> Self;
}

macro_rules! impl_node_motion_ext {
    ($($node:ty),*) => {$(
        impl NodeMotionExt for $node {
            #[inline] fn transition<M>(self, transitions: impl IntoProp<Transitions, M>) -> Self { self.with(transition_modifier(transitions)) }
            #[inline] fn animate<M>(self, animations: impl IntoProp<Animations, M>) -> Self { self.with(animate_modifier(animations)) }
            #[inline] fn starting_pose<M>(self, pose: impl IntoProp<MotionPose, M>) -> Self { self.with(starting_pose_modifier(pose)) }
            #[inline] fn scroll_animation<M>(self, animations: impl IntoProp<ScrollAnimations, M>) -> Self { self.with(scroll_animation_modifier(animations)) }
            #[inline] fn scroll_name<M>(self, name: impl IntoProp<Key64, M>) -> Self { self.with(scroll_name_modifier(name)) }
            #[inline] fn motion_bind<T: MotionValueType>(self, value: MotionValue<T>, channel: MotionChannel) -> Self { self.with(motion_bind_modifier(value, channel)) }
            #[inline] fn motion_param(self, name: &str, value: MotionValue<f32>) -> Self { self.with(motion_param_modifier(name, value)) }
            #[inline] fn motion_param_color(self, name: &str, value: MotionValue<ColorRgba>) -> Self { self.with(motion_param_color_modifier(name, value)) }
            #[inline] fn motion_param_vec2(self, name: &str, x: MotionValue<f32>, y: MotionValue<f32>) -> Self { self.with(motion_param_vec2_modifier(name, x, y)) }
            #[inline] fn motion_param_vec3(self, name: &str, x: MotionValue<f32>, y: MotionValue<f32>, z: MotionValue<f32>) -> Self { self.with(motion_param_vec3_modifier(name, x, y, z)) }
            #[inline] fn motion_param_vec4(self, name: &str, x: MotionValue<f32>, y: MotionValue<f32>, z: MotionValue<f32>, w: MotionValue<f32>) -> Self { self.with(motion_param_vec4_modifier(name, x, y, z, w)) }
            #[inline] fn motion_param_i32(self, name: &str, value: MotionValue<f32>) -> Self { self.with(motion_param_i32_modifier(name, value)) }
            #[inline] fn motion_path_length(self, progress: MotionValue<f32>, path_length: f32) -> Self { self.with(motion_path_length_modifier(progress, path_length)) }
            #[inline] fn entering(self, preset: impl Into<EnterExitPreset>) -> Self { self.with(entering_modifier(preset)) }
            #[inline] fn exiting(self, preset: impl Into<EnterExitPreset>) -> Self { self.with(exiting_modifier(preset)) }
            #[inline] fn exiting_with(self, build: impl Fn() -> Option<EnterExitPreset> + 'static) -> Self { self.with(exiting_with_modifier(build)) }
            #[inline] fn layout_mode(self, mode: LayoutAnimMode) -> Self { self.with(layout_modifier(mode)) }
            #[inline] fn layout_id_with(self, id: &str, config: SharedElementConfig) -> Self { self.with(layout_id_modifier(id, config)) }
            #[inline] fn layout_spring(self, spring: SpringSpec) -> Self { self.with(layout_spring_modifier(spring)) }
            #[cfg(feature = "gestures")] #[inline] fn drag_with(self, controller: DragController) -> Self { self.with(crate::drag::drag_modifier(controller)) }
            #[cfg(feature = "gestures")] #[inline] fn drag_controller_with_controls(self, controller: DragController, controls: DragControls) -> Self { self.with(crate::drag::drag_with_controls_modifier(controller, controls)) }
            #[cfg(feature = "gestures")] #[inline] fn drag_handle(self, controls: DragControls) -> Self { self.with(crate::drag::drag_handle_modifier(controls)) }
            #[cfg(feature = "gestures")] #[inline] fn pinch_zoom_controller(self, controller: PinchZoomController) -> Self { self.with(crate::drag::pinch_zoom_modifier(controller)) }
            #[cfg(feature = "gestures")] #[inline] fn edge_swipe_scrub_with(self, controller: EdgeSwipeScrubController, sink: impl Fn(ProjectionCommand) + 'static) -> Self { self.with(crate::drag::edge_swipe_scrub_modifier(controller, sink)) }
        }
    )*};
}

impl_node_motion_ext!(Node, LeafNode);
