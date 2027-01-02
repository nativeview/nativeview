//! Shared fast-lane style, paint, layout, event, ref, identity, and ARIA builder methods shared
//! cleanly between [`super::Node`] and [`super::LeafNode`] via [`super::ElementCore`].

use std::borrow::Cow;
use std::rc::Rc;

use crate::origins;
use nativeview_abi::{
    ColorRgba, DragDropEvent, EventId, InteractionEvent, LayoutEvent, ScrollEvent,
    VisibilityOptions,
};
use nativeview_reactive::{
    create_effect_with_payload_in_scope, current_scope_id, on_node_cleanup_in_scope,
};
use nativeview_store::{HasEvents, Length, NodeId, NvTable, TableKey, ValidatedEvent};
use nativeview_style::{
    S_BORDER_RADIUS, S_BORDER_WIDTH, S_FONT_SIZE, S_OUTLINE_COLOR, S_OUTLINE_OFFSET,
    S_OUTLINE_WIDTH, S_Z_INDEX, TypedStyle,
};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{
    Accessibility, DebugId, Display, DragDrop, Interaction, KeyModifiers, Layout, MenuInputs, Scroll, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;

use crate::context::{MountCx, with_mount_cx};
use crate::events::{ContextMenuModifier, CustomEventModifier, EventCx, RawEventModifier, TypedEventModifier};
use crate::hooks::NodeRef;
use crate::modifier::{AriaProps, Modifier, OnVisibleModifier, WhenModifier, WhenTableModifier};
use crate::prop::{IntoOptProp, IntoOptTextProp, IntoProp, Prop};

use super::style_lanes::{color_to_rgba, write_show_on};
use super::{ElementCore, LeafNode, Node, TextView};

#[origins(callers)]
impl ElementCore {
    #[inline(always)]
    pub(crate) fn set_style_opt<M>(&mut self, prop: impl IntoOptProp<TypedStyle, M>) {
        match prop.into_static_or_opt_prop() {
            Ok(Some(style)) => self.set_style_static(style),
            Ok(None) => self.set_style_none(),
            Err(prop) => self.set_style_opt_prop(prop),
        }
    }
}

impl Modifier for NodeRef {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let node_ref = self;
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
        #[origins(callers)]
        impl $Ty {
            /// Applies a static or reactive [`TypedStyle`] to this node.
            #[inline(always)]
            pub fn style<M>(mut self, style: impl IntoProp<TypedStyle, M>) -> Self {
                self.core.set_style(style);
                self
            }

            /// Applies an optional static or reactive [`TypedStyle`] to this node without
            /// double-boxing `OptProp::Derived` closures or overwriting `.with(...)` modifiers
            /// when the value is `None`.
            #[inline(always)]
            pub fn style_opt<M>(mut self, style: impl IntoOptProp<TypedStyle, M>) -> Self {
                self.core.set_style_opt(style);
                self
            }

            /// Sets the node's visual opacity (`0.0..=1.0`), overriding `.style(...)` opacity.
            #[inline]
            pub fn opacity<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_opacity();
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Visual>(n).opacity(v);
                }));
                self
            }

            /// Sets the node's 2D [`Transform2D`], overriding `.style(...)` transform.
            #[inline]
            pub fn transform<M>(mut self, value: impl IntoProp<Transform2D, M>) -> Self {
                self.core.override_mask.mark_transform();
                self.core
                    .push_fast(value.into_fast_op(|tx, node, tf: Transform2D| tf.write(tx, node)));
                self
            }

            /// Sets the node's background [`ColorRgba`], overriding `.style(...)` background.
            #[inline]
            pub fn bg<M>(mut self, value: impl IntoProp<ColorRgba, M>) -> Self {
                self.core.override_mask.mark_bg();
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Visual>(n).background(color_to_rgba(v));
                }));
                self
            }

            /// Sets the node's text foreground [`ColorRgba`], overriding `.style(...)` color.
            #[inline]
            pub fn color<M>(mut self, value: impl IntoProp<ColorRgba, M>) -> Self {
                self.core.override_mask.mark_color();
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Typography>(n).color(color_to_rgba(v));
                }));
                self
            }

            /// Sets the node's border [`ColorRgba`], overriding `.style(...)` border color.
            #[inline]
            pub fn border_color<M>(mut self, value: impl IntoProp<ColorRgba, M>) -> Self {
                self.core.override_mask.mark_border_color();
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Visual>(n).border_color(color_to_rgba(v));
                }));
                self
            }

            /// Sets the node's uniform border width in logical points.
            #[inline]
            pub fn border_width<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_style(S_BORDER_WIDTH);
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Visual>(n).border_width(v);
                }));
                self
            }

            /// Sets the node's corner border radius in logical points.
            #[inline]
            pub fn border_radius<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_style(S_BORDER_RADIUS);
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Visual>(n).border_radius(v);
                }));
                self
            }

            /// Sets the node's focus/outline ring [`ColorRgba`].
            #[inline]
            pub fn outline_color<M>(mut self, value: impl IntoProp<ColorRgba, M>) -> Self {
                self.core.override_mask.mark_style(S_OUTLINE_COLOR);
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Visual>(n).outline_color(color_to_rgba(v));
                }));
                self
            }

            /// Sets the node's outline stroke width in logical points (clamped to `>= 0.0`).
            #[inline]
            pub fn outline_width<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_style(S_OUTLINE_WIDTH);
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Visual>(n).outline_width(if v.is_finite() {
                        v.max(0.0)
                    } else {
                        0.0
                    });
                }));
                self
            }

            /// Sets the node's outline offset distance in logical points.
            #[inline]
            pub fn outline_offset<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_style(S_OUTLINE_OFFSET);
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Visual>(n)
                        .outline_offset(if v.is_finite() { v } else { 0.0 });
                }));
                self
            }

            /// Sets an optional stacking `z_index` override on `Visual`.
            #[inline]
            pub fn z_index<M>(mut self, value: impl IntoOptProp<i32, M>) -> Self {
                self.core.override_mask.mark_style(S_Z_INDEX);
                self.core.push_fast(value.into_opt_fast_op(|tx, n, v| {
                    tx.edit::<Visual>(n).z_index(v);
                }));
                self
            }

            /// Sets the node's font size in logical points.
            #[inline]
            pub fn font_size<M>(mut self, value: impl IntoProp<f32, M>) -> Self {
                self.core.override_mask.mark_style(S_FONT_SIZE);
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Typography>(n).font_size(v);
                }));
                self
            }

            /// Sets the node's layout width [`Length`], overriding `.style(...)` width.
            #[inline]
            pub fn width<M>(mut self, value: impl IntoProp<Length, M>) -> Self {
                self.core.override_mask.mark_width();
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Layout>(n).width(v);
                }));
                self
            }

            /// Sets the node's layout height [`Length`], overriding `.style(...)` height.
            #[inline]
            pub fn height<M>(mut self, value: impl IntoProp<Length, M>) -> Self {
                self.core.override_mask.mark_height();
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Layout>(n).height(v);
                }));
                self
            }

            /// Sets the node's layout [`Display`] mode, overriding `.style(...)` display.
            #[inline]
            pub fn display<M>(mut self, value: impl IntoProp<Display, M>) -> Self {
                self.core.override_mask.mark_display();
                self.core.push_fast(value.into_fast_op(|tx, n, v| {
                    tx.edit::<Layout>(n).display(v);
                }));
                self
            }

            /// Conditionally displays the node only when the given [`MediaQuery`] matches.
            #[inline]
            pub fn show_on<M>(mut self, value: impl IntoOptProp<MediaQuery, M>) -> Self {
                self.core.override_mask.mark_show_on();
                self.core.push_fast(value.into_opt_fast_op(write_show_on));
                self
            }

            /// Appends an arbitrary [`Modifier`] onto this node.
            #[inline]
            pub fn with<Mod: Modifier + 'static>(mut self, modifier: Mod) -> Self {
                self.core.push_mod(modifier);
                self
            }

            /// Marks `STYLE_COLOR_*` channels as overridden by a standalone capability-module
            /// modifier before static or reactive `.style(...)` application runs.
            #[inline]
            pub fn mark_style_override_color_channels(mut self, channels: u8) -> Self {
                self.core.override_mask.mark_color_channels(channels);
                self
            }

            /// Conditionally applies the modifier returned by `factory` whenever `cond` is `true`.
            #[track_caller]
            #[inline]
            pub fn when<M, Mod: Modifier + 'static>(
                mut self,
                cond: impl IntoProp<bool, M>,
                factory: impl Fn() -> Mod + 'static,
            ) -> Self {
                self.core.push_mod(WhenModifier::new(cond, factory));
                self
            }

            /// Conditionally applies a modifier for table `T`, detaching `T` when `cond` becomes `false`.
            #[track_caller]
            #[inline]
            pub fn when_table<T: NvTable, M, Mod: Modifier + 'static>(
                mut self,
                cond: impl IntoProp<bool, M>,
                factory: impl Fn() -> Mod + 'static,
            ) -> Self {
                self.core
                    .push_mod(WhenTableModifier::<T, _, _>::new(cond, factory));
                self
            }

            /// Registers a typed event listener for `T::Event`, syncing `T::LISTENERS` automatically.
            #[inline(always)]
            pub fn on_event<T: HasEvents>(
                mut self,
                event: T::Event,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                T::mark_events(nativeview_abi::EventSet::one(event));
                self.core.push_static_mod(TypedEventModifier::<T> {
                    event,
                    listener: Rc::new(handler),
                });
                self
            }

            /// Registers a raw `(TableKey, EventId)` event listener on this node.
            #[inline]
            pub fn on_event_raw(
                mut self,
                table: TableKey,
                event: EventId,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.core.push_static_mod(RawEventModifier {
                    table,
                    event,
                    listener: Rc::new(handler),
                });
                self
            }

            /// Registers a named custom event (`NV_TABLE_CUSTOM`) listener on this node.
            #[inline]
            pub fn on_custom(
                mut self,
                name: impl Into<Cow<'static, str>>,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.core.push_static_mod(CustomEventModifier {
                    name: name.into(),
                    listener: Rc::new(handler),
                });
                self
            }

            /// Registers a primary press/click (`InteractionEvent::Press`) listener.
            #[inline]
            pub fn on_press(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(InteractionEvent::Press, handler)
            }

            /// Takes clicks with `modifiers` on this link away from the browser: they reach
            /// [`Self::on_press`], where `cx.event().alt()` and the others tell them apart. Without
            /// this, the browser has every click with a modifier for itself and opens a tab or a
            /// window, or downloads. A press of anything but a link comes with any modifiers.
            ///
            /// ```
            /// # use nativeview_view::{KeyModifiers, Text, prelude::*};
            /// Text("Chapter 2")
            ///     .on_press(|cx| if cx.event().alt() { /* beside */ } else { /* here */ })
            ///     .press_with(KeyModifiers::ALT);
            /// ```
            #[inline]
            pub fn press_with<M>(mut self, modifiers: impl IntoProp<KeyModifiers, M>) -> Self {
                self.core.push_fast(modifiers.into_fast_op(|tx, n, v| {
                    tx.edit::<Interaction>(n).press_modifiers(v);
                }));
                self
            }

            /// Registers a context-menu (`InteractionEvent::ContextMenu`) listener.
            #[inline]
            pub fn on_context_menu(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(InteractionEvent::ContextMenu, handler)
            }

            /// [`Self::on_context_menu`] for some requests only: `MenuInput::Touch` for a long press
            /// with a finger or a pen, `MenuInput::Pointer` for a mouse and the context-menu key.
            /// A request that no listener takes opens what the system or the browser has for it.
            #[inline]
            pub fn on_context_menu_for(
                mut self,
                inputs: impl Into<MenuInputs>,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                Interaction::mark_events(nativeview_abi::EventSet::one(InteractionEvent::ContextMenu));
                self.core.push_static_mod(ContextMenuModifier::new(inputs.into(), handler));
                self
            }

            /// Registers a pointer [`InteractionEvent`] listener on this node.
            #[inline]
            pub fn on_pointer(
                self,
                kind: InteractionEvent,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(kind, handler)
            }

            /// Registers a keyboard [`InteractionEvent`] listener on this node.
            #[inline]
            pub fn on_key(
                self,
                kind: InteractionEvent,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(kind, handler)
            }

            /// Registers a focus (`InteractionEvent::Focus`) listener on this node.
            #[inline]
            pub fn on_focus(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(InteractionEvent::Focus, handler)
            }

            /// Registers a blur (`InteractionEvent::Blur`) listener on this node.
            #[inline]
            pub fn on_blur(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(InteractionEvent::Blur, handler)
            }

            /// Registers a drag-and-drop [`DragDropEvent`] listener on this node.
            #[inline]
            pub fn on_drag(
                self,
                kind: DragDropEvent,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<DragDrop>(kind, handler)
            }

            /// Registers a scroll (`ScrollEvent::Scroll`) listener on this node.
            #[inline]
            pub fn on_scroll(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Scroll>(ScrollEvent::Scroll, handler)
            }

            /// Registers a scroll-snap (`ScrollEvent::Snap`) listener on this node.
            #[inline]
            pub fn on_scroll_snap(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Scroll>(ScrollEvent::Snap, handler)
            }

            /// Registers a speculative scroll-prepare (`ScrollEvent::Prepare`) listener on this node.
            #[inline]
            pub fn on_scroll_prepare(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Scroll>(ScrollEvent::Prepare, handler)
            }

            /// Registers a layout-change (`LayoutEvent::Layout`) listener on this node.
            #[inline]
            pub fn on_layout(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Layout>(LayoutEvent::Layout, handler)
            }

            /// Registers a size-only (`LayoutEvent::Resize`) listener on this node (skips `(x, y)` shifts / Web readbacks).
            #[inline]
            pub fn on_resize(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Layout>(LayoutEvent::Resize, handler)
            }

            /// Registers a viewport visibility (`LayoutEvent::Visibility`) listener with default
            /// options (`threshold = 0.0`, `root_margin = [0; 4]`, `once = false`).
            #[inline]
            pub fn on_visible(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_visible_with(VisibilityOptions::DEFAULT, handler)
            }

            /// Registers a viewport visibility (`LayoutEvent::Visibility`) listener with custom
            /// [`VisibilityOptions`] (`threshold`, `root_margin`, `once`).
            #[inline]
            pub fn on_visible_with(
                mut self,
                options: VisibilityOptions,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.core
                    .push_static_mod(OnVisibleModifier::new(options, handler));
                self
            }

            /// Registers a clipboard paste (`InteractionEvent::Paste`) listener on this node.
            ///
            /// Call [`EventCx::paste_payload`] to inspect plain text, sanitized/raw HTML, and
            /// zero-copy pasted image/file bytes, and [`EventCx::prevent_default`] to suppress
            /// the host's default text insertion.
            #[inline]
            pub fn on_paste(
                self,
                handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static,
            ) -> Self {
                self.on_event::<Interaction>(InteractionEvent::Paste, handler)
            }

            /// Opts this node into receiving surface-wide keyboard events when `enabled` is `true`.
            #[inline]
            pub fn global_key_target<M>(mut self, enabled: impl IntoProp<bool, M>) -> Self {
                self.core.push_mod(GlobalKeyTargetMod(enabled.into_prop()));
                self
            }

            /// Sets author-controlled HTML `inert` on this node and its subtree.
            #[inline]
            pub fn inert<M>(mut self, enabled: impl IntoProp<bool, M>) -> Self {
                self.core.push_fast(enabled.into_fast_op(|tx, n, v| {
                    tx.edit::<Interaction>(n).inert(v);
                }));
                self
            }

            /// Sets HTML `hidden="until-found"` collapsed-but-searchable state on this node.
            #[inline]
            pub fn until_found<M>(mut self, enabled: impl IntoProp<bool, M>) -> Self {
                self.core.push_fast(enabled.into_fast_op(|tx, n, v| {
                    tx.edit::<Accessibility>(n).until_found(v);
                }));
                self
            }

            /// Sets `aria-keyshortcuts` (`Accessibility::key_shortcuts`) on this node.
            #[inline]
            pub fn aria_keyshortcuts<M>(mut self, shortcuts: impl IntoOptTextProp<M>) -> Self {
                self.core
                    .push_fast(shortcuts.into_opt_text_fast_op(|tx, n, v| {
                        if v.is_some() || tx.store().has::<Accessibility>(n) {
                            tx.edit::<Accessibility>(n).key_shortcuts(v.unwrap_or(""));
                        }
                    }));
                self
            }

            /// Binds a [`NodeRef`] to capture this node's [`NodeId`] on mount and clear it on unmount.
            #[inline]
            pub fn node_ref(mut self, node_ref: NodeRef) -> Self {
                self.core.push_static_mod(node_ref);
                self
            }

            /// Sets the node's optional `DebugId::test_id` string for UI tests and hot-patch targeting.
            #[inline]
            pub fn test_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
                self.core.push_fast(id.into_opt_text_fast_op(|tx, n, v| {
                    if v.is_some() || tx.store().has::<DebugId>(n) {
                        tx.edit::<DebugId>(n).test_id(v.unwrap_or(""));
                    }
                }));
                self
            }
            /// Sets the node's optional `DebugId::id` identifier (also used by ARIA IDREFs).
            #[inline]
            pub fn debug_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
                self.core.push_fast(id.into_opt_text_fast_op(|tx, n, v| {
                    if v.is_some() || tx.store().has::<DebugId>(n) {
                        tx.edit::<DebugId>(n).id(v.unwrap_or(""));
                    }
                }));
                self
            }
            /// Sets the node's optional `DebugId::slot` diagnostic label.
            #[inline]
            pub fn slot<M>(mut self, slot: impl IntoOptTextProp<M>) -> Self {
                self.core.push_fast(slot.into_opt_text_fast_op(|tx, n, v| {
                    if v.is_some() || tx.store().has::<DebugId>(n) {
                        tx.edit::<DebugId>(n).slot(v.unwrap_or(""));
                    }
                }));
                self
            }
            /// Applies typed WAI-ARIA [`AriaProps`] to this node's `Accessibility` row.
            #[inline]
            pub fn aria(mut self, props: AriaProps) -> Self {
                self.core.push_mod(props);
                self
            }
        }
    };
}

impl_element_builders!(Node);
impl_element_builders!(LeafNode);
impl_element_builders!(TextView);
