//! `nativeview-view` node modifiers ([`NodeMotionExt`], `feature = "view"`): `.transition(...)`,
//! `.spring_transition(...)`, `.animate(...)`, `.starting_pose(...)`, and
//! `.scroll_animation(...)` write the matching [`Motion`](crate::Motion) field directly, statically
//! or reactively, and clear it when the modifier's scope is disposed.
//!
//! Every modifier owns one `nv.motion` field and replaces it as a whole: pass a list
//! (`[spec_a, spec_b]` or a [`Transitions`] / [`Animations`] / [`ScrollAnimations`] value) to
//! attach several entries.

use nativeview_store::{NodeId, Transaction};
use nativeview_view::{table_cleanup, table_effect, IntoProp, LeafNode, Modifier, MountCx, Node, Prop};

use crate::{
    write_animations, write_scroll_animations, write_starting_pose, write_transitions,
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

/// `.scroll_animation(...)` modifier (usable in a `ModifierList`).
#[inline]
pub fn scroll_animation_modifier<M>(
    animations: impl IntoProp<ScrollAnimations, M>,
) -> MotionFieldModifier<ScrollAnimations> {
    MotionFieldModifier { value: animations.into_prop(), write: write_scroll_field }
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
}

macro_rules! impl_node_motion_ext {
    ($($node:ty),*) => {$(
        impl NodeMotionExt for $node {
            #[inline]
            fn transition<M>(self, transitions: impl IntoProp<Transitions, M>) -> Self {
                self.with(transition_modifier(transitions))
            }

            #[inline]
            fn animate<M>(self, animations: impl IntoProp<Animations, M>) -> Self {
                self.with(animate_modifier(animations))
            }

            #[inline]
            fn starting_pose<M>(self, pose: impl IntoProp<MotionPose, M>) -> Self {
                self.with(starting_pose_modifier(pose))
            }

            #[inline]
            fn scroll_animation<M>(self, animations: impl IntoProp<ScrollAnimations, M>) -> Self {
                self.with(scroll_animation_modifier(animations))
            }
        }
    )*};
}

impl_node_motion_ext!(Node, LeafNode);
