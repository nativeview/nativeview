//! Shared fast-lane style, paint, layout, event, ref, identity, and ARIA builder methods shared
//! cleanly between [`super::Node`] and [`super::LeafNode`] via [`super::ElementCore`].

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{
    ColorRgba, DragDropEvent, EventId, InteractionEvent, LayoutEvent, ScrollEvent,
};
use nativeview_reactive::{
    create_effect_with_payload_in_scope, current_scope_id, on_node_cleanup_in_scope,
};
use nativeview_store::{
    HasEvents, Length, NodeId, NvTable, Rgba, TableKey, Transaction, ValidatedEvent,
};
use nativeview_style::{
    TypedStyle, S_BORDER_RADIUS, S_BORDER_WIDTH, S_FONT_SIZE, S_OUTLINE_COLOR, S_OUTLINE_OFFSET,
    S_OUTLINE_WIDTH, S_Z_INDEX,
};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    DebugId, Display, DragDrop, Interaction, Layout, Responsive, Scroll, Transform, Typography,
    Visual,
};
use nativeview_tables::transform::Transform2D;

use crate::context::{with_mount_cx, MountCx};
use crate::events::{CustomEventModifier, EventCx, RawEventModifier, TypedEventModifier};
use crate::hooks::NodeRef;
use crate::modifier::{AriaProps, Modifier, WhenModifier, WhenTableModifier};
use crate::prop::{IntoOptProp, IntoOptTextProp, IntoProp, OptProp, OptTextProp, Prop};

use super::{ElementCore, LeafNode, Node, TextView};

#[inline]
fn color_to_rgba(c: ColorRgba) -> Rgba {
    Rgba::new(c.r, c.g, c.b, c.a)
}

#[inline]
fn write_transform(tx: &mut Transaction<'_>, node: NodeId, tf: Transform2D) {
    tx.edit::<Transform>(node)
        .translate_x(tf.translate_x)
        .translate_y(tf.translate_y)
        .scale_x(tf.scale_x)
        .scale_y(tf.scale_y)
        .rotate_deg(tf.rotate_deg)
        .origin_x(tf.origin_x)
        .origin_y(tf.origin_y);
}

#[inline]
fn write_show_on(tx: &mut Transaction<'_>, node: NodeId, q: Option<MediaQuery>) {
    match q {
        Some(mq) => {
            let (w, env) = Responsive::pack_media_query(mq);
            tx.edit::<Responsive>(node)
                .show_on_widths(w)
                .show_on_env(env);
        }
        None => {
            if tx.store().has::<Responsive>(node) {
                tx.edit::<Responsive>(node)
                    .show_on_widths(0)
                    .show_on_env(0);
            }
        }
    }
}

impl ElementCore {
    #[inline]
    pub(crate) fn set_style<M>(&mut self, prop: impl IntoProp<TypedStyle, M>) {
        self.style = Some(prop.into_prop());
    }
}

struct FastScalarMod<T: Copy + 'static>(Prop<T>, fn(&mut Transaction<'_>, NodeId, T));

impl<T: Copy + 'static> Modifier for FastScalarMod<T> {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let f = self.1;
        match self.0 {
            Prop::Static(v) => f(&mut cx.tx, node, v),
            reactive => {
                let scope = current_scope_id();
                create_effect_with_payload_in_scope(scope, move |payload| {
                    let v = reactive.with(|val| *val);
                    let _ = with_mount_cx(payload, |cx| {
                        if cx.tx.store().is_live(node) {
                            f(&mut cx.tx, node, v);
                        }
                    });
                });
            }
        }
    }
}

struct FastOptScalarMod<T: Copy + 'static>(OptProp<T>, fn(&mut Transaction<'_>, NodeId, Option<T>));

impl<T: Copy + 'static> Modifier for FastOptScalarMod<T> {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let f = self.1;
        match self.0 {
            OptProp::Static(v) => f(&mut cx.tx, node, v),
            reactive => {
                let scope = current_scope_id();
                create_effect_with_payload_in_scope(scope, move |payload| {
                    let v = reactive.with(|opt| opt.copied());
                    let _ = with_mount_cx(payload, |cx| {
                        if cx.tx.store().is_live(node) {
                            f(&mut cx.tx, node, v);
                        }
                    });
                });
            }
        }
    }
}

struct FastOptTextMod(OptTextProp, fn(&mut Transaction<'_>, NodeId, Option<&str>));

impl Modifier for FastOptTextMod {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let f = self.1;
        match self.0 {
            OptTextProp::Static(opt) => f(&mut cx.tx, node, opt.as_deref()),
            reactive => {
                let scope = current_scope_id();
                create_effect_with_payload_in_scope(scope, move |payload| {
                    reactive.with_str(|s| {
                        let _ = with_mount_cx(payload, |cx| {
                            if cx.tx.store().is_live(node) {
                                f(&mut cx.tx, node, s);
                            }
                        });
                    });
                });
            }
        }
    }
}

struct NodeRefMod(NodeRef);

impl Modifier for NodeRefMod {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let node_ref = self.0;
        node_ref.bind(node);
        let cur_scope = current_scope_id();
        let node_scope = cx.node_scope(node).unwrap_or(cur_scope);
        on_node_cleanup_in_scope(cur_scope, node_scope, move |_payload, _| {
            node_ref.unbind(node);
        });
    }
}

struct GlobalKeyTargetMod(Prop<bool>);

impl Modifier for GlobalKeyTargetMod {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let cur_scope = current_scope_id();
        let node_scope = cx.node_scope(node).unwrap_or(cur_scope);
        match self.0 {
            Prop::Static(false) => {}
            Prop::Static(true) => {
                cx.tx.edit::<Interaction>(node).global_key_target(true);
                cx.events.add_global_key_target(node);
                on_node_cleanup_in_scope(cur_scope, node_scope, move |payload, _| {
                    let _ = with_mount_cx(payload, |cx| {
                        cx.events.remove_global_key_target(node);
                    });
                });
            }
            reactive => {
                let mut registered = false;
                create_effect_with_payload_in_scope(cur_scope, move |payload| {
                    let enabled = reactive.get();
                    let _ = with_mount_cx(payload, |cx| {
                        if !cx.tx.store().is_live(node) {
                            return;
                        }
                        cx.tx.edit::<Interaction>(node).global_key_target(enabled);
                        if enabled && !registered {
                            cx.events.add_global_key_target(node);
                            registered = true;
                        } else if !enabled && registered {
                            cx.events.remove_global_key_target(node);
                            registered = false;
                        }
                    });
                });
                on_node_cleanup_in_scope(cur_scope, node_scope, move |payload, _| {
                    let _ = with_mount_cx(payload, |cx| {
                        cx.events.remove_global_key_target(node);
                    });
                });
            }
        }
    }
}

macro_rules! impl_element_builders {
    ($Ty:ty) => {
        impl $Ty {
            #[inline]
            pub fn style<M>(mut self, style: impl IntoProp<TypedStyle, M>) -> Self {
                self.core.set_style(style);
                self
            }

            #[inline]
            pub fn opacity<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_opacity();
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Visual>(n).opacity(v);
                }));
                self
            }

            #[inline]
            pub fn transform<M>(mut self, value: impl IntoProp<Transform2D, M>) -> Self {
                self.core.override_mask.mark_transform();
                self.core
                    .modifiers
                    .push(FastScalarMod(value.into_prop(), write_transform));
                self
            }

            #[inline]
            pub fn bg<M>(mut self, value: impl IntoProp<ColorRgba, M>) -> Self {
                self.core.override_mask.mark_bg();
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Visual>(n).background(color_to_rgba(v));
                }));
                self
            }

            #[inline]
            pub fn color<M>(mut self, value: impl IntoProp<ColorRgba, M>) -> Self {
                self.core.override_mask.mark_color();
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Typography>(n).color(color_to_rgba(v));
                }));
                self
            }

            #[inline]
            pub fn border_color<M>(mut self, value: impl IntoProp<ColorRgba, M>) -> Self {
                self.core.override_mask.mark_border_color();
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Visual>(n).border_color(color_to_rgba(v));
                }));
                self
            }

            #[inline]
            pub fn border_width<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_style(S_BORDER_WIDTH);
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Visual>(n).border_width(v);
                }));
                self
            }

            #[inline]
            pub fn border_radius<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_style(S_BORDER_RADIUS);
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Visual>(n).border_radius(v);
                }));
                self
            }

            #[inline]
            pub fn outline_color<M>(mut self, value: impl IntoProp<ColorRgba, M>) -> Self {
                self.core.override_mask.mark_style(S_OUTLINE_COLOR);
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Visual>(n).outline_color(color_to_rgba(v));
                }));
                self
            }

            #[inline]
            pub fn outline_width<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_style(S_OUTLINE_WIDTH);
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Visual>(n).outline_width(if v.is_finite() { v.max(0.0) } else { 0.0 });
                }));
                self
            }

            #[inline]
            pub fn outline_offset<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_style(S_OUTLINE_OFFSET);
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Visual>(n).outline_offset(if v.is_finite() { v } else { 0.0 });
                }));
                self
            }

            #[inline]
            pub fn z_index<M>(mut self, value: impl IntoOptProp<i32, M>) -> Self {
                self.core.override_mask.mark_style(S_Z_INDEX);
                self.core
                    .modifiers
                    .push(FastOptScalarMod(value.into_opt_prop(), |tx, n, v| {
                        tx.edit::<Visual>(n).z_index(v);
                    }));
                self
            }

            #[inline]
            pub fn font_size<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_style(S_FONT_SIZE);
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Typography>(n).font_size(v);
                }));
                self
            }

            #[inline]
            pub fn width<M>(mut self, value: impl IntoProp<Length, M>) -> Self {
                self.core.override_mask.mark_width();
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Layout>(n).width(v);
                }));
                self
            }

            #[inline]
            pub fn height<M>(mut self, value: impl IntoProp<Length, M>) -> Self {
                self.core.override_mask.mark_height();
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Layout>(n).height(v);
                }));
                self
            }

            #[inline]
            pub fn display<M>(mut self, value: impl IntoProp<Display, M>) -> Self {
                self.core.override_mask.mark_display();
                self.core.modifiers.push(FastScalarMod(value.into_prop(), |tx, n, v| {
                    tx.edit::<Layout>(n).display(v);
                }));
                self
            }

            #[inline]
            pub fn show_on<M>(mut self, value: impl IntoOptProp<MediaQuery, M>) -> Self {
                self.core.override_mask.mark_show_on();
                self.core
                    .modifiers
                    .push(FastOptScalarMod(value.into_opt_prop(), write_show_on));
                self
            }

            #[inline]
            pub fn with<Mod: Modifier + 'static>(mut self, modifier: Mod) -> Self {
                self.core.modifiers.push(modifier);
                self
            }

            /// Marks `STYLE_COLOR_*` channels as overridden by a standalone capability-module
            /// modifier before static or reactive `.style(...)` application runs.
            #[inline]
            pub fn mark_style_override_color_channels(mut self, channels: u8) -> Self {
                self.core.override_mask.mark_color_channels(channels);
                self
            }

            #[inline]
            pub fn when<M, Mod: Modifier + 'static>(
                mut self,
                cond: impl IntoProp<bool, M>,
                factory: impl Fn() -> Mod + 'static,
            ) -> Self {
                self.core.modifiers.push(WhenModifier::new(cond, factory));
                self
            }

            #[inline]
            pub fn when_table<T: NvTable, M, Mod: Modifier + 'static>(
                mut self,
                cond: impl IntoProp<bool, M>,
                factory: impl Fn() -> Mod + 'static,
            ) -> Self {
                self.core
                    .modifiers
                    .push(WhenTableModifier::<T, _, _>::new(cond, factory));
                self
            }

            #[inline]
            pub fn on_event<T: HasEvents>(
                mut self,
                event: T::Event,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.core.modifiers.push(TypedEventModifier::<T> {
                    event,
                    listener: Rc::new(handler),
                });
                self
            }

            #[inline]
            pub fn on_event_raw(
                mut self,
                table: TableKey,
                event: EventId,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.core.modifiers.push(RawEventModifier {
                    table,
                    event,
                    listener: Rc::new(handler),
                });
                self
            }

            #[inline]
            pub fn on_custom(
                mut self,
                name: impl Into<Cow<'static, str>>,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.core.modifiers.push(CustomEventModifier {
                    name: name.into(),
                    listener: Rc::new(handler),
                });
                self
            }

            #[inline]
            pub fn on_press(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(InteractionEvent::Press, handler)
            }

            #[inline]
            pub fn on_context_menu(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(InteractionEvent::ContextMenu, handler)
            }

            #[inline]
            pub fn on_pointer(
                self,
                kind: InteractionEvent,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(kind, handler)
            }

            #[inline]
            pub fn on_key(
                self,
                kind: InteractionEvent,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(kind, handler)
            }

            #[inline]
            pub fn on_focus(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(InteractionEvent::Focus, handler)
            }

            #[inline]
            pub fn on_blur(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(InteractionEvent::Blur, handler)
            }

            #[inline]
            pub fn on_drag(
                self,
                kind: DragDropEvent,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<DragDrop>(kind, handler)
            }

            #[inline]
            pub fn on_scroll(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Scroll>(ScrollEvent::Scroll, handler)
            }

            #[inline]
            pub fn on_layout(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Layout>(LayoutEvent::Layout, handler)
            }

            #[inline]
            pub fn global_key_target<M>(mut self, enabled: impl IntoProp<bool, M>) -> Self {
                self.core
                    .modifiers
                    .push(GlobalKeyTargetMod(enabled.into_prop()));
                self
            }

            #[inline]
            pub fn node_ref(mut self, node_ref: NodeRef) -> Self {
                self.core.modifiers.push(NodeRefMod(node_ref));
                self
            }

            #[inline]
            pub fn test_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
                self.core
                    .modifiers
                    .push(FastOptTextMod(id.into_opt_text_prop(), |tx, n, v| {
                        if v.is_some() || tx.store().has::<DebugId>(n) {
                            tx.edit::<DebugId>(n).test_id(v.unwrap_or(""));
                        }
                    }));
                self
            }

            #[inline]
            pub fn debug_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
                self.core
                    .modifiers
                    .push(FastOptTextMod(id.into_opt_text_prop(), |tx, n, v| {
                        if v.is_some() || tx.store().has::<DebugId>(n) {
                            tx.edit::<DebugId>(n).id(v.unwrap_or(""));
                        }
                    }));
                self
            }

            #[inline]
            pub fn slot<M>(mut self, slot: impl IntoOptTextProp<M>) -> Self {
                self.core
                    .modifiers
                    .push(FastOptTextMod(slot.into_opt_text_prop(), |tx, n, v| {
                        if v.is_some() || tx.store().has::<DebugId>(n) {
                            tx.edit::<DebugId>(n).slot(v.unwrap_or(""));
                        }
                    }));
                self
            }

            #[inline]
            pub fn aria(mut self, props: AriaProps) -> Self {
                self.core.modifiers.push(props);
                self
            }
        }
    };
}

impl_element_builders!(Node);
impl_element_builders!(LeafNode);
impl_element_builders!(TextView);
