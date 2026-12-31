//! The menus of cards, and of the stages that they are in. What people do with a card by dragging it can be done here with
//! a tap, with keys, and by screen readers.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_collection_view::prelude::Moved;
use nativeview_query::EntityId;
use nativeview_reactive::{Callback, LocalSignal, Memo, StoredValue, create_effect, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::Interaction;
use nativeview_view::{
    IntoAnyView, Modifier, Node, NodeRef, OptProp, OptTextProp, Prop, Show, TypedEventModifier, View, use_node_rect_when,
    use_node_ref, use_style_env,
};

use super::Cards;
use crate::components::collection::act::gives_up;
use crate::components::collection::group::Path;
use crate::components::collection::{CollectionFrame, Phrase, parts};
use crate::parts::{
    MenuItem, MenuPanelConfig, OverlayGeometry, OverlayMotionConfig, OverlayMotionOptions,
    build_menu_panel, use_close_latch, use_overlay_motion_with,
};
use crate::positioning::Rect;
use crate::theme::use_theme;

/// What a menu is about.
#[derive(Clone, PartialEq)]
pub(in crate::components::collection) enum What {
    /// A stage.
    Lane(Path),
    /// A card in this group.
    Card(EntityId, Path),
}

#[derive(Clone, PartialEq)]
struct Opened {
    what: What,
    is_open: bool,
    /// Counts how often a menu was opened, so that it takes the focus also if another one was open.
    times: u32,
}

/// The one menu that all cards and stages share. It keeps what it is about while it fades out.
#[derive(Clone, Copy)]
pub(in crate::components::collection) struct Menus {
    frame: CollectionFrame,
    opened: LocalSignal<Option<Opened>>,
    /// The button it opens at.
    at: LocalSignal<Option<Rect>>,
    /// What this button is called.
    button: LocalSignal<String>,
}

impl Menus {
    pub(in crate::components::collection) fn new(frame: CollectionFrame) -> Self {
        let button = LocalSignal::new(String::new());
        Self { frame, opened: LocalSignal::new(None), at: LocalSignal::new(None), button }
    }

    pub(in crate::components::collection) fn is_open(self) -> bool {
        self.opened.with(|menu| menu.as_ref().is_some_and(|menu| menu.is_open))
    }

    pub(in crate::components::collection) fn open(self, what: What) {
        self.frame.table.leave();
        self.opened.with_mut(|menu| {
            let times = menu.as_ref().map_or(0, |menu| menu.times) + 1;
            *menu = Some(Opened { what, is_open: true, times });
        });
    }

    pub(in crate::components::collection) fn close(self) {
        self.opened.with_mut(|menu| menu.iter_mut().for_each(|menu| menu.is_open = false));
    }

    /// What it is about, also while it fades out.
    fn what(self) -> Option<What> {
        self.opened.with(|menu| menu.as_ref().map(|menu| menu.what.clone()))
    }

    fn is_about(self, what: &What) -> bool {
        self.opened.with(|menu| menu.as_ref().is_some_and(|menu| menu.is_open && menu.what == *what))
    }

    /// The button that opens the menu of something. The menu stands at the button, whoever opens it.
    pub(in crate::components::collection) fn button(
        self,
        what: What,
        id: impl Fn() -> String + Copy + 'static,
        name: impl Fn() -> String + 'static,
    ) -> impl View {
        let node = use_node_ref();
        let is_open = Memo::new({
            let what = what.clone();
            move || self.is_about(&what)
        });
        let rect = use_node_rect_when(node, move || is_open.get());
        create_effect(move || {
            if let Some(rect) = rect.get().filter(|_| is_open.get()) {
                self.at.set(Some(Rect::new(rect.x, rect.y, rect.width, rect.height)));
                self.button.set_if_changed(id());
            }
        });
        let frame = self.frame;
        let label = move || frame.say(Phrase::OptionsOf(&name()));
        parts::button(move || Some(id()), label, parts::line_icon(parts::MORE, 16.0), move || self.open(what.clone()))
            .node_ref(node)
    }

    /// The button on a card. With a mouse it is there while the pointer is over the card, or the keys are on it. It covers
    /// what is below it with the color of the card, `ground`.
    pub(in crate::components::collection) fn of_card<N, H>(
        self,
        record: &EntityId,
        group: &Path,
        line: Memo<usize>,
        name: N,
        ground: Memo<ColorRgba>,
        is_near: H,
    ) -> impl View + use<N, H>
    where
        N: Fn() -> String + Clone + 'static,
        H: Fn() -> bool + 'static,
    {
        let what = What::Card(record.clone(), Rc::clone(group));
        let is_shown = Memo::new({
            let what = what.clone();
            move || use_style_env().coarse_pointer || is_near() || self.is_about(&what)
        });
        let frame = self.frame;
        Show::new(move || is_shown.get(), move || {
            Node::new()
                .style(move || {
                    let style = TypedStyle::new().position_absolute().inset_top_px(8.0);
                    parts::at_end(style, 8.0).bg(ground.get()).radius(use_theme().radius.sm)
                })
                .child(self.button(what.clone(), move || frame.id(format_args!("options-{}", line.get())), name.clone()))
        })
    }
}

/// Shows the menus over `node`. `items` says what people can do with what the menu is about, nothing if that is gone, and
/// `choose` does it. `around` is the id of what the buttons are in.
pub(in crate::components::collection) fn panel(
    menus: Menus,
    node: NodeRef,
    around: &str,
    items: impl Fn(&What) -> Vec<MenuItem> + 'static,
    choose: impl Fn(&What, &str) + 'static,
) -> impl View {
    let frame = menus.frame;
    let id = frame.id(format_args!("menu"));
    // What people choose changes what they can choose next, but not in a menu that fades out.
    let shown = StoredValue::new(Vec::new());
    let items = Memo::new(move || {
        if menus.is_open() && let Some(what) = menus.what() {
            shown.set(items(&what));
        }
        shown.get()
    });
    // What it is about can go while it is open, as when somebody else deletes the card.
    let is_open = Memo::new(move || menus.is_open() && !items.with(Vec::is_empty));
    let open = Prop::Derived(Box::new(move || is_open.get())).into_copy();
    let opened = move || menus.opened.with(|menu| menu.as_ref().map_or(0, |menu| menu.times));
    let mut motion_opts = OverlayMotionOptions::new(OverlayMotionConfig::STANDARD)
        .size_hint(move || {
            let count = items.with(Vec::len);
            (count > 0).then(|| OverlayGeometry::from_size(200.0, count as f32 * 36.0 + 16.0))
        })
        .fallback_geometry(OverlayGeometry::from_size(200.0, 160.0));
    if let Some(surface) = frame.visit_surface(format_args!("menu")) {
        motion_opts = motion_opts.visit_surface(surface);
    }
    build_menu_panel(MenuPanelConfig {
        open,
        motion: use_overlay_motion_with(open, motion_opts),
        items: Prop::Derived(Box::new(move || items.get())).into_copy(),
        menu_level: nativeview_primitives::menu::MenuLevelHandle::new(),
        latch: use_close_latch(open),
        on_select: Some(Callback::new(move |item: String| {
            let what = untrack(|| menus.what());
            // First, so that it does not change any more.
            menus.close();
            if let Some(what) = what {
                untrack(|| choose(&what, &item));
            }
            frame.focus();
        })),
        on_open_change: Some(Callback::new(move |is_open: bool| {
            if !is_open {
                menus.close();
            }
        })),
        keep_mounted: false,
        opened: Some(Prop::Derived(Box::new(opened)).into_copy()),
        anchor_rect: OptProp::Derived(Box::new(move || menus.at.get())).into_copy(),
        trigger_rect: use_node_rect_when(node, move || is_open.get()),
        overlay_size: OptProp::default().into_copy(),
        viewport: OptProp::default().into_copy(),
        position_options: OptProp::default().into_copy(),
        base_id: id.clone(),
        anchor_id: OptTextProp::Derived(Box::new(move || Some(Cow::Owned(menus.button.get())))).into_copy(),
        trigger_id: frame.id(format_args!("{around}")),
        menu_id: id,
        content_slot: StyleSpec::default(),
        item_slot: StyleSpec::default(),
        item_label_slot: StyleSpec::default(),
    })
    .into_any_view()
}

/// What people can do with a card, or nothing if it is gone. `step` says what it is called to put it in front of the one
/// before it, or behind the next one, if they set the order. What `more` adds comes before deleting.
pub(in crate::components::collection) fn of_card(
    cards: Cards,
    record: &EntityId,
    group: &Path,
    step: impl Fn(bool) -> String,
    more: impl FnOnce(&[Moved]) -> Vec<MenuItem>,
) -> Vec<MenuItem> {
    let Cards { drag, menus: Menus { frame, .. }, .. } = cards;
    let Some(card) = drag.card_of(record, group) else {
        return Vec::new();
    };
    // What people choose here means all that are selected with the card.
    let all = drag.all_with(&card);
    let item = |id: &str, name: Phrase<'_>| MenuItem::new(id, frame.say(name));
    let mut items = Vec::new();
    if frame.on_open.is_some() {
        items.push(item("open", Phrase::Open));
    }
    if card.has_children {
        items.push(item("below", Phrase::Below));
    }
    if drag.can_move() && drag.is_by_hand() {
        let steps = [("up", true), ("down", false)];
        items.extend(steps.map(|(id, up)| MenuItem::new(id, step(up)).disabled(!frame.table.can_step(&all, up))));
    }
    items.extend(more(&all));
    if frame.table.rules(|rules| rules.delete) {
        items.push(MenuItem::separator_id("end"));
        items.push(item("delete", Phrase::Delete).destructive(true));
    }
    items
}

/// Does what people chose for a card, and says whether it was something from [`of_card`].
pub(in crate::components::collection) fn choose(cards: Cards, record: &EntityId, group: &Path, item: &str) -> bool {
    let frame = cards.menus.frame;
    let table = frame.table;
    match item {
        "open" => {
            frame.open(record);
        }
        "below" => {
            let is_open = table.read(|shown| shown.outline.is_record_open(record)).unwrap_or(false);
            table.set_record_open(record, !is_open);
        }
        "up" | "down" | "delete" => {
            // As when people take the card in the hand: the others that are selected go with it.
            cards.drag.take(record, group);
            match item {
                "up" => drop(table.raise()),
                "down" => drop(table.lower()),
                _ => drop(table.delete()),
            }
        }
        _ => return false,
    }
    true
}

/// Opens the menu of the card that the keys go from with Alt and ↓, if `open` finds one, and closes it with Escape, Back
/// and Tab.
pub(in crate::components::collection) fn keys(cards: Cards, open: impl Fn() -> bool + 'static) -> impl Modifier {
    let (menus, frame) = (cards.menus, cards.menus.frame);
    TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.in_text_input() || untrack(|| frame.table.editing()).is_some() {
                return;
            }
            let is_done = if untrack(|| menus.is_open()) {
                // What means something in the menu never comes here.
                let is_left = gives_up(ev.key()) || ev.key() == "Tab";
                if is_left {
                    menus.close();
                    frame.focus();
                }
                is_left
            } else {
                let is_asked = ev.key() == "ArrowDown" && ev.alt() && !ev.shift() && !ev.meta() && !ev.ctrl();
                is_asked && !untrack(|| cards.is_busy()) && untrack(&open)
            };
            if is_done {
                cx.prevent_default();
                cx.stop_propagation();
            }
        }),
    }
}
