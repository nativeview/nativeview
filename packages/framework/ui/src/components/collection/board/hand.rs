//! What people see of the cards in the hand.

use nativeview_reactive::{Memo, StoredValue};
use nativeview_style::TypedStyle;
use nativeview_view::{ChildrenFn, IntoAnyView, KeyedRemount, Node, Text, View};

use super::Board;
use super::drag::Hand;
use crate::components::collection::footer::count_in;
use crate::components::collection::list::card_content;
use crate::components::collection::parts;
use crate::components::dnd::DragOverlay;
use crate::theme::use_theme;

/// The card that people hold, and how many go with it.
pub(super) fn hand(board: Board) -> impl View {
    let frame = board.frame;
    let preview = ChildrenFn::new(move || {
        // A card that people let go of is still on its way when the hand is empty, or has the next one.
        let last = StoredValue::new(None);
        let shown = Memo::new(move || {
            if let Some(hand) = board.cards.drag.hand() {
                last.set(Some(hand));
            }
            last.get()
        });
        KeyedRemount::new(move || shown.get(), move |hand: &Option<Hand>| {
            hand.as_ref().map(|hand| cards(board, hand))
        })
        .into_any_view()
    });
    DragOverlay::builder()
        .test_id(frame.id(format_args!("hand")))
        .is_aside(move || board.cards.drag.is_over_name())
        .children(preview)
        .build()
}

fn cards(board: Board, hand: &Hand) -> impl View + use<> {
    let (frame, count, nowhere) = (board.frame, hand.cards.len(), Memo::new(|| usize::MAX));
    Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .position_relative()
                .flex_col()
                .gap(6.0)
                .width_pct(100.0)
                .padding_xy(12.0, 10.0)
                .color(theme.text.primary)
                .font_size(frame.text_size(&theme))
        })
        .child(card_content(board.all, &hand.front.record, nowhere))
        .child((count > 1).then(|| {
            Node::new()
                .test_id(frame.id(format_args!("hand-count")))
                .style(|| {
                    let theme = use_theme();
                    parts::at_end(TypedStyle::new().position_absolute().inset_top_px(-9.0), -9.0)
                        .padding_xy(7.0, 2.0)
                        .radius(theme.radius.full)
                        .bg(theme.status.accent.solid)
                        .color(theme.status.accent.on_solid)
                        .font_size(theme.typography.caption.size)
                        .font_weight(600)
                })
                .child(Text(move || count_in(frame, count)))
        }))
}
