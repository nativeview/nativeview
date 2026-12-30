//! A collection as a gallery: its records as cards next to each other, as many as there is room for. If the view names a
//! field with a picture, that is on top of the card.
//!
//! It is a list with several columns, so what a list can do, a gallery can do as well. What people do with a card is the
//! same as on a board.

use nativeview_primitives::dnd::Root;
use nativeview_reactive::{Memo, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_view::{IntoAnyView, KeyedRemount, View, use_node_ref};

use super::cards::menu::{self, What};
use super::cards::{Cards, Drag, Menus, hand};
use super::list::{List, Part, Seen, Shared};
use super::{CollectionFrame, Phrase, edges};
use crate::components::control_chrome::use_is_rtl;
use crate::theme::use_theme;

/// Shows a collection as a gallery. A layout of an app can have it as a part.
///
/// The `layout.roles` of the view can name the field with the `cover`. How wide a card is at least follows from
/// [`CollectionLook::rows`](super::CollectionLook::rows).
pub fn layout(frame: CollectionFrame) -> impl View {
    let frame = frame.for_list();
    let seen = StoredValue::new(Seen::default());
    let columns = Memo::new(move || Columns {
        width: use_theme().scaled_control_px(frame.look.get().rows.card_width()),
        is_rtl: use_is_rtl(None),
    });
    KeyedRemount::new(move || columns.get(), move |columns: &Columns| gallery(frame, *columns, seen))
}

/// What makes another gallery of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Columns {
    /// How wide a card is at least.
    pub(super) width: f32,
    pub(super) is_rtl: bool,
}

fn gallery(frame: CollectionFrame, columns: Columns, seen: StoredValue<Seen>) -> impl View {
    let node = use_node_ref();
    let cards = Cards {
        drag: Drag::new(frame, Some(columns)),
        menus: Menus::new(frame),
        ground: Memo::new(|| use_theme().surface.base),
        columns: Some(columns),
        gutter: Memo::new(<(f32, f32)>::default),
    };
    let shared = Shared::new(edges::follow(frame, node));
    let list = List::new(frame, Memo::new(move || Part::all(frame)), shared, Some(cards), seen.get());
    list.follow_hand(cards);
    list.on_seen(move |now| seen.set(now));
    let items = move |what: &What| {
        let What::Card(record, group) = what else {
            return Vec::new();
        };
        // The one before a card is beside it.
        let step = |up: bool| frame.say(if up == columns.is_rtl { Phrase::MoveRight } else { Phrase::MoveLeft });
        menu::of_card(cards, record, group, step, |_| Vec::new())
    };
    let choose = move |what: &What, item: &str| {
        if let What::Card(record, group) = what {
            menu::choose(cards, record, group, item);
        }
    };
    let view = list.view(node).child(hand::hand(cards, list)).child(menu::panel(cards.menus, node, "grid", items, choose));
    let around = TypedStyle::new().flex_col().flex_grow(1.0).width_pct(100.0).min_width_px(0.0).min_height_px(0.0);
    Root::builder().coordinator(cards.drag.coord).nv_style(around).children(view.into_any_view()).build()
}
