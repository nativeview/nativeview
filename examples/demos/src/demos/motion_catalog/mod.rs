//! Interactive Motion Catalog showcase: 24 physics-driven micro-interaction widgets arranged on
//! a responsive 4-column studio board (Smart Navigation, Segmented Tabs, Storage Ring, Pagination,
//! Photo Strip, Revenue Dot-Matrix, Voice Note Player, Studio Mug Radial Dial, Rolling Countdown,
//! After Hours Audio Room, Week Date Strip, Control Center, Heart Rate ECG, File Upload Progress,
//! Fanned Photo Stack, Active Users Sparkline, Flight Progress Tracker, Formatting Toolbar,
//! Weekly Focus Bars, Basketball Shot Button, Eye-Tracking Greeting Pill,
//! Cabin Sheet, Travel Inbox and Lake Photo).

mod audio_room;
mod date_controls;
mod gestures;
mod live_media;
mod mug_timer;
mod nav_card;
pub(crate) mod palette;
mod playful;
mod revenue_voice;
mod shared;
mod storage_strip;
#[cfg(test)]
mod tests;
mod toolbar_focus;
mod users_flight;
mod vector;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Overflow, UserSelect};
use nativeview_ui::parts::LayoutRect;
use nativeview_view::{
    AnyView, AriaProps, IntoAnyView, Node, SafeArea, SafeAreaEdges, Text, use_node_rect,
    use_node_ref,
};

use audio_room::audio_room_card;
use date_controls::{control_center_card, date_strip_card};
use live_media::{fanned_photos_card, file_upload_card, heart_rate_card};
use mug_timer::{countdown_timer_row, studio_mug_card};
use nav_card::{preview_column_one, smart_navigation_card};
use palette::{BLUE, palette, row_center};
use playful::{preview_column_right, say_hello_pill, shoot_three_button};
use revenue_voice::{revenue_dots_card, voice_note_card};
use storage_strip::{pagination_pill_bar, photo_strip_card, segmented_tabs_bar, storage_ring_card};
use toolbar_focus::{format_toolbar_card, weekly_focus_card};
use users_flight::{active_users_card, flight_tracker_card};

/// Determines the responsive board column count (`4` desktop studio board, `2` tablet/wide frame,
/// `1` compact handset) from the measured stage viewport width.
#[inline]
#[must_use]
pub(crate) fn board_column_count(rect: Option<LayoutRect>) -> usize {
    let Some(r) = rect.filter(|r| r.is_finite() && r.width > 1.0) else {
        return 4;
    };
    if r.width >= 1120.0 {
        4
    } else if r.width >= 600.0 {
        2
    } else {
        1
    }
}

/// Compact static zero-timer miniature gallery preview representing the 4-column Motion Catalog.
#[must_use]
pub fn preview() -> AnyView {
    let col_mid = Node::new()
        .style(TypedStyle::col().gap(8.0).flex_grow(1.0).min_width_px(0.0))
        .child(
            Node::new()
                .style(move || {
                    let p = palette();
                    TypedStyle::col()
                        .height_px(64.0)
                        .radius(12.0)
                        .bg(p.card)
                        .border(1.0, p.border)
                        .padding(8.0)
                        .justify_content(FlexJustify::SpaceBetween)
                })
                .child(Text("+42%").style(move || {
                    TypedStyle::new()
                        .font_size(13.0)
                        .font_weight(600)
                        .tabular_nums()
                        .color(palette().ink)
                }))
                .child(
                    Node::new()
                        .style(TypedStyle::row().gap(2.5).align_items(FlexAlign::FlexEnd))
                        .children(
                            (0..8)
                                .map(|i| {
                                    let h = [7.0, 12.0, 9.0, 16.0, 14.0, 9.0, 16.0, 20.0][i];
                                    Node::new()
                                        .style(move || {
                                            TypedStyle::new()
                                                .flex_grow(1.0)
                                                .height_px(h)
                                                .radius(2.0)
                                                .bg(if i >= 4 { BLUE } else { palette().muted_fill })
                                        })
                                        .into_any_view()
                                })
                                .collect::<Vec<AnyView>>(),
                        ),
                ),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = palette();
                    TypedStyle::row()
                        .height_px(56.0)
                        .radius(12.0)
                        .bg(p.card)
                        .border(1.0, p.border)
                        .padding(8.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                })
                .child(Text("32°C").style(move || {
                    TypedStyle::new()
                        .font_size(13.0)
                        .font_weight(600)
                        .tabular_nums()
                        .color(palette().ink)
                }))
                .child(Node::new().style(move || {
                    TypedStyle::new()
                        .width_px(26.0)
                        .height_px(26.0)
                        .radius(999.0)
                        .border(3.5, BLUE)
                        .bg(palette().inset)
                })),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = palette();
                    TypedStyle::row()
                        .height_px(38.0)
                        .radius(12.0)
                        .bg(p.card)
                        .border(1.0, p.border)
                        .padding_xy(8.0, 6.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                })
                .child(Text("70 bpm").style(move || {
                    TypedStyle::new()
                        .font_size(10.0)
                        .font_weight(600)
                        .tabular_nums()
                        .color(palette().ink)
                }))
                .child(Node::new().style(
                    TypedStyle::new().width_px(7.0).height_px(7.0).radius(999.0).bg(BLUE),
                )),
        )
        .into_any_view();

    Node::new()
        .test_id("motion-catalog-preview")
        .style(move || {
            let p = palette();
            row_center(10.0)
                .width_pct(100.0)
                .height_pct(100.0)
                .padding(18.0)
                .bg(p.canvas)
                .overflow(Overflow::Hidden)
                .user_select(UserSelect::None)
        })
        .child(preview_column_one())
        .child(col_mid)
        .child(preview_column_right())
        .into_any_view()
}

fn column_shell(test_id: &'static str, cols: impl Fn() -> usize + Copy + 'static) -> Node {
    Node::new().test_id(test_id).style(move || {
        let count = cols();
        let mut st = TypedStyle::col()
            .gap(14.0)
            .min_width_px(0.0)
            .align_items(FlexAlign::Stretch);
        match count {
            4 => st = st.flex_grow(1.0).flex_basis_px(260.0).max_width_px(300.0),
            2 => st = st.flex_grow(1.0).flex_basis_pct(46.0).max_width_px(450.0),
            _ => st = st.width_pct(100.0).max_width_px(380.0),
        }
        st
    })
}

/// Full interactive Motion Catalog studio board presenting all 24 physics-driven widgets.
#[must_use]
pub fn view() -> AnyView {
    let stage_ref = use_node_ref();
    let stage_rect = use_node_rect(stage_ref);
    let storage_tab = LocalSignal::new(0usize);
    let cursor_pos = LocalSignal::new(Option::<(f32, f32)>::None);

    let cols = move || board_column_count(stage_rect.get());

    let col1 = column_shell("mc-col-1", cols)
        .child(smart_navigation_card())
        .child(segmented_tabs_bar(storage_tab))
        .child(storage_ring_card(storage_tab))
        .child(pagination_pill_bar())
        .child(photo_strip_card())
        .child(gestures::sheet());

    let col2 = column_shell("mc-col-2", cols)
        .child(revenue_dots_card())
        .child(voice_note_card())
        .child(studio_mug_card())
        .child(countdown_timer_row())
        .child(audio_room_card())
        .child(gestures::inbox());

    let col3 = column_shell("mc-col-3", cols)
        .child(date_strip_card())
        .child(control_center_card())
        .child(heart_rate_card())
        .child(file_upload_card())
        .child(fanned_photos_card())
        .child(gestures::photo());

    let col4 = column_shell("mc-col-4", cols)
        .child(active_users_card())
        .child(flight_tracker_card())
        .child(format_toolbar_card())
        .child(weekly_focus_card())
        .child(shoot_three_button())
        .child(say_hello_pill(cursor_pos));

    let board = Node::new()
        .test_id("motion-catalog-board")
        .style(move || {
            let count = cols();
            let mut st = TypedStyle::row()
                .width_pct(100.0)
                .max_width_px(1240.0)
                .align_items(FlexAlign::FlexStart)
                .justify_content(FlexJustify::Center)
                .gap(14.0)
                .padding_xy(if count == 1 { 12.0 } else { 18.0 }, 18.0);
            if count < 4 {
                st = st.flex_wrap(nativeview_tables::tables::FlexWrap::Wrap);
            }
            st
        })
        .child(col1)
        .child(col2)
        .child(col3)
        .child(col4);

    let scroller = Node::new()
        .node_ref(stage_ref)
        .test_id("motion-catalog-stage")
        .aria(AriaProps::new().role(AriaRole::Region).label("Interactive Motion Catalog"))
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            let (x, y) = (cx.event().x(), cx.event().y());
            if x.is_finite() && y.is_finite() {
                cursor_pos.set(Some((x, y)));
            }
        })
        .style(move || {
            let p = palette();
            TypedStyle::col()
                .width_pct(100.0)
                .height_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0)
                .align_items(FlexAlign::Center)
                .bg(p.canvas)
                .overflow_x(Overflow::Hidden)
                .overflow_y(Overflow::Auto)
        })
        .child(board);

    SafeArea::new()
        .edges(SafeAreaEdges::ALL)
        .nv_style(move || {
            Some(
                TypedStyle::new()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(0.0)
                    .bg(palette().canvas),
            )
        })
        .child(scroller)
        .into_any_view()
}
