//! Ingress-validated (`ValidatedEvents`) event dispatch into Dioxus listeners with reused
//! concrete `Rc<T>` event payload slots (`Rc::get_mut` = zero NVE-side heap allocations in steady
//! state; dioxus-core itself still boxes 2 per bubbling event, see `docs/UPSTREAM.md`).

use std::any::Any;
use std::rc::Rc;

use dioxus_core::Event;
use nve_abi::{
    DragDropEvent, InteractionEvent, LayoutEvent, ScrollEvent, TextInputEvent, ValidatedEvents,
    NVE_TABLE_CUSTOM, NVE_TABLE_DRAG_DROP, NVE_TABLE_INTERACTION, NVE_TABLE_LAYOUT,
    NVE_TABLE_SCROLL, NVE_TABLE_TEXT_INPUT,
};
use nve_tables::tables::{DragDrop, DropEffect, Interaction, Layout, Scroll, TextInput};

use crate::elements::{
    CompositionEventData, DragEventData, FocusEventData, KeyEventData, NveEventData,
    PointerEventData, PressEventData, ScrollEventData, SubmitEventData, TableEventData,
    TextEventData,
};
use crate::surface::DioxusSurface;
use crate::CustomEventData;

/// Concrete reusable `Rc<T>` slots mutated in place via `Rc::get_mut` before `handle_event`.
///
/// When handlers don't retain clones of the `Event<T>`, strong count returns to `1` immediately
/// after `handle_event`, so subsequent events reuse both the `Rc` box and any `String`/`Vec`
/// capacity with zero heap allocations. If a handler clones and stashes the `Event<T>`,
/// `Rc::get_mut` transparently allocates a fresh `Rc` without mutating the retained value.
pub(crate) struct EventSlots {
    press: Rc<PressEventData>,
    pointer: Rc<PointerEventData>,
    text: Rc<TextEventData>,
    scroll: Rc<ScrollEventData>,
    focus: Rc<FocusEventData>,
    key: Rc<KeyEventData>,
    submit: Rc<SubmitEventData>,
    composition: Rc<CompositionEventData>,
    drag: Rc<DragEventData>,
    table: Rc<TableEventData>,
    custom: Rc<CustomEventData>,
    raw: Rc<NveEventData>,
}

impl EventSlots {
    pub(crate) fn new() -> Self {
        Self {
            press: Rc::new(PressEventData::default()),
            pointer: Rc::new(PointerEventData::default()),
            text: Rc::new(TextEventData::default()),
            scroll: Rc::new(ScrollEventData::default()),
            focus: Rc::new(FocusEventData::default()),
            key: Rc::new(KeyEventData::default()),
            submit: Rc::new(SubmitEventData::default()),
            composition: Rc::new(CompositionEventData::default()),
            drag: Rc::new(DragEventData::default()),
            table: Rc::new(TableEventData::default()),
            custom: Rc::new(CustomEventData::default()),
            raw: Rc::new(NveEventData::default()),
        }
    }

    #[inline]
    fn reuse<T: Default + 'static>(slot: &mut Rc<T>, fill: impl FnOnce(&mut T)) -> Rc<dyn Any> {
        if let Some(inner) = Rc::get_mut(slot) {
            fill(inner);
        } else {
            let mut fresh = T::default();
            fill(&mut fresh);
            *slot = Rc::new(fresh);
        }
        Rc::clone(slot) as Rc<dyn Any>
    }
}

#[inline(always)]
const fn pointer_event_meta(kind: InteractionEvent) -> Option<(&'static str, bool)> {
    match kind {
        InteractionEvent::PointerDown => Some(("pointerdown", true)),
        InteractionEvent::PointerMove => Some(("pointermove", true)),
        InteractionEvent::PointerUp => Some(("pointerup", true)),
        InteractionEvent::PointerCancel => Some(("pointercancel", true)),
        InteractionEvent::PointerEnter => Some(("pointerenter", false)),
        InteractionEvent::PointerLeave => Some(("pointerleave", false)),
        _ => None,
    }
}

#[inline(always)]
const fn key_event_name(kind: InteractionEvent) -> Option<&'static str> {
    match kind {
        InteractionEvent::KeyDown => Some("keydown"),
        InteractionEvent::KeyUp => Some("keyup"),
        _ => None,
    }
}

#[inline(always)]
const fn composition_event_name(kind: TextInputEvent) -> Option<&'static str> {
    match kind {
        TextInputEvent::CompositionStart => Some("compositionstart"),
        TextInputEvent::CompositionUpdate => Some("compositionupdate"),
        TextInputEvent::CompositionEnd => Some("compositionend"),
        _ => None,
    }
}

#[inline(always)]
const fn drag_event_meta(kind: DragDropEvent) -> (&'static str, bool) {
    match kind {
        DragDropEvent::DragStart => ("dragstart", true),
        DragDropEvent::DragMove => ("dragmove", true),
        DragDropEvent::DragEnd => ("dragend", true),
        DragDropEvent::DragEnter => ("dragenter", false),
        DragDropEvent::DragOver => ("dragover", true),
        DragDropEvent::DragLeave => ("dragleave", false),
        DragDropEvent::Drop => ("drop", true),
    }
}

impl DioxusSurface {
    /// Takes the close request of the last [`Self::dispatch_events`]: a close-request key down
    /// (`nve_abi::CLOSE_REQUEST_KEYS`, see `ValidatedEvent::is_close_request_key_down`) that reached
    /// no listener, or whose listeners neither stopped its propagation (bubbling events) nor
    /// prevented its default. At most one per batch. The runtime routes it to
    /// `LaidOutScene::close_request_target` ([INV:close-request-single-path]); the Web shell
    /// ignores it because browsers raise native close requests (`<dialog closedby>`, popovers).
    #[inline]
    pub fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close_request)
    }

    /// Takes whether the last key down of the last [`Self::dispatch_events`] went unconsumed
    /// (reached no listener, or none stopped its propagation or prevented its default): the Web
    /// host's `Escape` `preventDefault()` and key default actions (`nve_engine::ext::input`)
    /// read it. A batch without key downs reports `false`.
    #[inline]
    pub fn take_unconsumed_key(&mut self) -> bool {
        std::mem::take(&mut self.unconsumed_key)
    }

    /// Routes ingress-validated events (`ValidatedEvents`) straight into Dioxus handlers with zero
    /// deserialization and reused concrete `Rc<T>` slots (0 NVE-side steady-state allocations).
    pub fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled = false;
        self.close_request = false;
        self.unconsumed_key = false;
        for ev in events.iter() {
            let node = ev.node();
            match ev.table() {
                NVE_TABLE_INTERACTION => match ev.interaction() {
                    Some(InteractionEvent::Press) => {
                        let Some(el_id) = self.writer.resolve_listener::<Interaction>(
                            node,
                            InteractionEvent::Press,
                            ev.bubbles(),
                        ) else {
                            continue;
                        };
                        let data = EventSlots::reuse(&mut self.event_slots.press, |d| {
                            d.x = ev.x();
                            d.y = ev.y();
                        });
                        self.vdom
                            .runtime()
                            .handle_event("press", Event::new(data, ev.bubbles()), el_id);
                        handled = true;
                    }
                    Some(InteractionEvent::LongPress) => {
                        let Some(el_id) = self.writer.resolve_listener::<Interaction>(
                            node,
                            InteractionEvent::LongPress,
                            ev.bubbles(),
                        ) else {
                            continue;
                        };
                        let data = EventSlots::reuse(&mut self.event_slots.press, |d| {
                            d.x = ev.x();
                            d.y = ev.y();
                        });
                        self.vdom
                            .runtime()
                            .handle_event("longpress", Event::new(data, ev.bubbles()), el_id);
                        handled = true;
                    }
                    Some(kind) if pointer_event_meta(kind).is_some() => {
                        if let Some((name, default_bubbles)) = pointer_event_meta(kind) {
                            let bubbles = default_bubbles && ev.bubbles();
                            if let Some(el_id) =
                                self.writer.resolve_listener::<Interaction>(node, kind, bubbles)
                            {
                                let data = EventSlots::reuse(&mut self.event_slots.pointer, |d| {
                                    d.x = ev.x();
                                    d.y = ev.y();
                                    d.pointer_id = crate::dioxus_elements::PointerId(ev.pointer_id());
                                    d.button = ev.pointer_button();
                                    d.buttons = ev.pointer_buttons();
                                    d.pointer_type = ev.pointer_type();
                                    d.captured = ev.is_capture();
                                    d.shift = ev.shift();
                                    d.ctrl = ev.ctrl();
                                    d.alt = ev.alt();
                                    d.meta = ev.meta();
                                    d.norm_x = ev.target_norm_x();
                                    d.norm_y = ev.target_norm_y();
                                });
                                self.vdom
                                    .runtime()
                                    .handle_event(name, Event::new(data, bubbles), el_id);
                                handled = true;
                            }
                        }
                    }
                    Some(InteractionEvent::Wheel) => {
                        let Some(el_id) = self.writer.resolve_listener::<Interaction>(
                            node,
                            InteractionEvent::Wheel,
                            ev.bubbles(),
                        ) else {
                            continue;
                        };
                        let data = EventSlots::reuse(&mut self.event_slots.scroll, |d| {
                            d.x = ev.delta_x();
                            d.y = ev.delta_y();
                            d.content_width = ev.width();
                            d.content_height = ev.height();
                        });
                        self.vdom
                            .runtime()
                            .handle_event("wheel", Event::new(data, ev.bubbles()), el_id);
                        handled = true;
                    }
                    Some(InteractionEvent::Focus) => {
                        let Some(el_id) = self.writer.resolve_listener::<Interaction>(
                            node,
                            InteractionEvent::Focus,
                            false,
                        ) else {
                            continue;
                        };
                        let data = EventSlots::reuse(&mut self.event_slots.focus, |d| {
                            d.focus_visible = ev.focus_visible();
                        });
                        self.vdom
                            .runtime()
                            .handle_event("focus", Event::new(data, false), el_id);
                        handled = true;
                    }
                    Some(InteractionEvent::Blur) => {
                        let Some(el_id) = self.writer.resolve_listener::<Interaction>(
                            node,
                            InteractionEvent::Blur,
                            false,
                        ) else {
                            continue;
                        };
                        let data = EventSlots::reuse(&mut self.event_slots.focus, |d| {
                            d.focus_visible = false;
                        });
                        self.vdom
                            .runtime()
                            .handle_event("blur", Event::new(data, false), el_id);
                        handled = true;
                    }
                    Some(kind) if key_event_name(kind).is_some() => {
                        let close_key = ev.is_close_request_key_down();
                        let key_down = kind == InteractionEvent::KeyDown;
                        if let Some(name) = key_event_name(kind)
                            && let Some(el_id) = self
                                .writer
                                .resolve_listener::<Interaction>(node, kind, ev.bubbles())
                                .or_else(|| {
                                    (kind == InteractionEvent::KeyDown)
                                        .then(|| self.writer.resolve_shortcuts_listener())
                                        .flatten()
                                })
                        {
                            let data = EventSlots::reuse(&mut self.event_slots.key, |d| {
                                d.key.clear();
                                d.key.push_str(ev.key());
                                d.code.clear();
                                d.code.push_str(ev.code());
                                d.key_code = ev.key_code();
                                d.meta = ev.meta();
                                d.ctrl = ev.ctrl();
                                d.shift = ev.shift();
                                d.alt = ev.alt();
                                d.repeat = ev.repeat();
                                d.is_composing = ev.is_composing();
                                d.in_text_input = ev.in_text_input();
                            });
                            let event = Event::new(data, ev.bubbles());
                            // A probe clone shares the event's metadata `Rc` (no allocation) and
                            // drops right after dispatch so the payload slot stays reusable.
                            let probe = key_down.then(|| event.clone());
                            self.vdom.runtime().handle_event(name, event, el_id);
                            if let Some(probe) = probe {
                                let consumed = (ev.bubbles() && !probe.propagates())
                                    || !probe.default_action_enabled();
                                self.unconsumed_key = !consumed;
                                self.close_request |= close_key && !consumed;
                            }
                            handled = true;
                        } else if key_down {
                            self.unconsumed_key = true;
                            self.close_request |= close_key;
                        }
                    }
                    _ => {}
                },
                NVE_TABLE_TEXT_INPUT => match ev.text_input() {
                    Some(TextInputEvent::Change) => {
                        let Some(el_id) = self.writer.resolve_listener::<TextInput>(
                            node,
                            TextInputEvent::Change,
                            ev.bubbles(),
                        ) else {
                            continue;
                        };
                        let data = EventSlots::reuse(&mut self.event_slots.text, |d| {
                            d.value.clear();
                            d.value.push_str(ev.text());
                        });
                        self.vdom
                            .runtime()
                            .handle_event("change", Event::new(data, ev.bubbles()), el_id);
                        handled = true;
                    }
                    Some(TextInputEvent::Submit) => {
                        let Some(el_id) = self.writer.resolve_listener::<TextInput>(
                            node,
                            TextInputEvent::Submit,
                            ev.bubbles(),
                        ) else {
                            continue;
                        };
                        let data = EventSlots::reuse(&mut self.event_slots.submit, |d| {
                            d.value.clear();
                            d.value.push_str(ev.text());
                        });
                        self.vdom
                            .runtime()
                            .handle_event("submit", Event::new(data, ev.bubbles()), el_id);
                        handled = true;
                    }
                    Some(kind) if composition_event_name(kind).is_some() => {
                        if let Some(name) = composition_event_name(kind)
                            && let Some(el_id) = self
                                .writer
                                .resolve_listener::<TextInput>(node, kind, ev.bubbles())
                        {
                            let data = EventSlots::reuse(&mut self.event_slots.composition, |d| {
                                d.text.clear();
                                d.text.push_str(ev.text());
                            });
                            self.vdom
                                .runtime()
                                .handle_event(name, Event::new(data, ev.bubbles()), el_id);
                            handled = true;
                        }
                    }
                    _ => {}
                },
                NVE_TABLE_SCROLL => {
                    if matches!(ev.scroll_event(), Some(ScrollEvent::Scroll))
                        && let Some(el_id) = self.writer.resolve_listener::<Scroll>(
                            node,
                            ScrollEvent::Scroll,
                            false,
                        )
                    {
                        let data = EventSlots::reuse(&mut self.event_slots.scroll, |d| {
                            d.x = ev.x();
                            d.y = ev.y();
                            d.content_width = ev.width();
                            d.content_height = ev.height();
                        });
                        self.vdom
                            .runtime()
                            .handle_event("scroll", Event::new(data, false), el_id);
                        handled = true;
                    }
                }
                NVE_TABLE_LAYOUT => {
                    if matches!(ev.layout_event(), Some(LayoutEvent::Layout))
                        && let Some(el_id) = self.writer.resolve_listener::<Layout>(
                            node,
                            LayoutEvent::Layout,
                            false,
                        )
                    {
                        let data = EventSlots::reuse(&mut self.event_slots.raw, |d| {
                            d.raw = ev.raw();
                            d.bytes.clear();
                            d.bytes.extend_from_slice(ev.bytes());
                        });
                        self.vdom
                            .runtime()
                            .handle_event("layout", Event::new(data, false), el_id);
                        handled = true;
                    }
                }
                NVE_TABLE_DRAG_DROP => {
                    let Some(kind) = ev.drag_drop() else {
                        continue;
                    };
                    let (name, default_bubbles) = drag_event_meta(kind);
                    let bubbles = default_bubbles && ev.bubbles();
                    let Some(el_id) =
                        self.writer.resolve_listener::<DragDrop>(node, kind, bubbles)
                    else {
                        continue;
                    };
                    let data = EventSlots::reuse(&mut self.event_slots.drag, |d| {
                        let meta = ev.drag_meta();
                        d.x = ev.x();
                        d.y = ev.y();
                        d.session_id = meta.session_id;
                        d.source_kind = meta.source_kind;
                        d.drop_effect = DropEffect::try_from_word(meta.drop_effect as u32)
                            .unwrap_or(DropEffect::None);
                        d.allowed_effects = meta.allowed_effects;
                        d.dropped = meta.dropped();
                        d.cancelled = meta.cancelled();
                        d.source_node = meta.source_node;
                        d.item_count = meta.item_count;
                        d.shift = ev.shift();
                        d.ctrl = ev.ctrl();
                        d.alt = ev.alt();
                        d.meta = ev.meta();
                        if ev.bytes().is_empty()
                            || ev.decode_drag_payload_into(&mut d.payload).is_err()
                        {
                            d.payload.clear();
                        }
                    });
                    self.vdom
                        .runtime()
                        .handle_event(name, Event::new(data, bubbles), el_id);
                    handled = true;
                }
                NVE_TABLE_CUSTOM if ev.is_custom() => {
                    let Some(el_id) = self.writer.resolve_custom_listener(node, ev.bubbles())
                    else {
                        continue;
                    };
                    let name = ev.custom_name();
                    let data = EventSlots::reuse(&mut self.event_slots.custom, |d| {
                        d.name.clear();
                        d.name.push_str(name);
                        d.data.clear();
                        d.data.extend_from_slice(ev.custom_data());
                    });
                    // DOM `close` / `toggle` bridges arrive target-only (`bubbles() == false`).
                    self.vdom
                        .runtime()
                        .handle_event(name, Event::new(data, ev.bubbles()), el_id);
                    handled = true;
                }
                table_key => {
                    let bubbles = ev.bubbles();
                    if let Some(el_id) = self
                        .writer
                        .resolve_table_event_listener(node, table_key, ev.event(), bubbles)
                    {
                        let data = EventSlots::reuse(&mut self.event_slots.table, |d| {
                            d.table_key = table_key;
                            d.event_id = ev.event();
                            d.flags = ev.flags();
                            d.words = ev.payload();
                            d.payload.clear();
                            d.payload.extend_from_slice(ev.bytes());
                        });
                        self.vdom
                            .runtime()
                            .handle_event("tableevent", Event::new(data, bubbles), el_id);
                        handled = true;
                    }
                }
            }
        }
        handled
    }
}
