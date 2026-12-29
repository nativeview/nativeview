//! 2D ARIA emoji grid and Fitzpatrick skin-tone selector sub-builders for [`super::EmojiPicker`].

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_primitives::emoji_picker::{
    EMOJI_CATALOG, EmojiPickerAction, EmojiPickerHandle, EmojiPickerState, SkinTone,
    apply_skin_tone,
};
use nativeview_primitives::is_ime_composition_event;
use nativeview_reactive::{Callback, CopyProp, LocalSignal, Memo, ReadSignal, untrack};
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AriaProps, For, Node, Prop, Show, Text, View};

use crate::parts::{InteractionProps, use_is_rtl};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Builds the 2D ARIA `grid` with roving keyboard navigation and RTL arrow flipping.
#[allow(clippy::too_many_arguments)]
pub fn build_emoji_grid(
    picker: EmojiPickerHandle,
    columns: usize,
    base_id: &str,
    grid_id: String,
    empty_copy: CopyProp<Cow<'static, str>>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    hovered_catalog: LocalSignal<Option<usize>>,
    commit_selection: Callback<usize>,
) -> impl View + use<> {
    let visible_empty = Memo::new(move || picker.with(|s| s.visible_len() == 0).unwrap_or(true));
    let focused_vis = Memo::new(move || picker.with(EmojiPickerState::focused_index).flatten());
    let grid_cols = columns.max(1);
    let base_id_grid = base_id.to_owned();

    Show::new(
        move || visible_empty.get(),
        move || {
            Node::new()
                .test_id(format!("{base_id_grid}-empty"))
                .data_slot("emoji-empty")
                .class(tw!("w-full min-h-24 flex items-center justify-center p-4 rounded-md bg-subtle text-sm text-muted-foreground"))
                .child(Text(move || empty_copy.get()))
        },
    )
    .fallback(move || {
        let gid = grid_id.clone();
        let rows_prop = Prop::Derived(Box::new(move || {
            picker
                .with(|s| {
                    let cols = s.columns().max(1);
                    s.visible_indices()
                        .chunks(cols)
                        .enumerate()
                        .map(|(row_idx, chunk)| (row_idx, chunk.to_vec()))
                        .collect::<Vec<(usize, Vec<usize>)>>()
                })
                .unwrap_or_default()
        }));
        Node::new()
            .test_id(gid)
            .data_slot("emoji-grid")
            .aria(AriaProps::new().role(AriaRole::Grid).label("Emoji grid"))
            .class(tw!("flex flex-col gap-1 max-h-[240px] overflow-y-auto"))
            .on_key(InteractionEvent::KeyDown, move |cx| {
                let ev = cx.event();
                let composing = is_ime_composition_event(ev);
                let rtl = untrack(|| use_is_rtl(dir_copy.get()));
                let action =
                    untrack(|| picker.write(|s| s.handle_grid_key(ev.key(), rtl, composing)))
                        .unwrap_or(EmojiPickerAction::None);
                match action {
                    EmojiPickerAction::None => {}
                    EmojiPickerAction::FocusChanged(_) => {
                        cx.prevent_default();
                        cx.stop_propagation();
                        hovered_catalog.set(None);
                    }
                    EmojiPickerAction::Select(cat_idx) => {
                        cx.prevent_default();
                        cx.stop_propagation();
                        let _ = commit_selection.try_call(cat_idx);
                    }
                }
            })
            .child(For::new(
                rows_prop,
                |(row_idx, _)| *row_idx,
                move |row_sig: ReadSignal<(usize, Vec<usize>)>| {
                    let row_idx = row_sig.peek().0;
                    let cells_prop = Prop::Derived(Box::new(move || {
                        row_sig.with(|(_, items)| {
                            items
                                .iter()
                                .enumerate()
                                .map(|(col_idx, &cat_idx)| (row_idx * grid_cols + col_idx, cat_idx))
                                .collect::<Vec<(usize, usize)>>()
                        })
                    }));
                    Node::new()
                        .data_slot("emoji-row")
                        .aria(AriaProps::new().role(AriaRole::Row))
                        .class(tw!("flex flex-row items-center gap-1"))
                        .child(For::new(
                            cells_prop,
                            |&(vis_idx, cat_idx)| (vis_idx, cat_idx),
                            move |cell_sig: ReadSignal<(usize, usize)>| {
                                let (vis_idx, cat_idx) = cell_sig.peek();
                                let entry = EMOJI_CATALOG.get(cat_idx);
                                let is_focused =
                                    Memo::new(move || focused_vis.get() == Some(vis_idx));
                                Node::new()
                                    .test_id(format!(
                                        "emoji-cell-{}",
                                        entry.map_or("unknown", |e| e.shortcode)
                                    ))
                                    .data_slot("emoji-cell")
                                    .aria(
                                        AriaProps::new()
                                            .role(AriaRole::GridCell)
                                            .label(entry.map_or("Emoji", |e| e.name))
                                            .selected(move || {
                                                Some(if is_focused.get() {
                                                    AriaTriState::True
                                                } else {
                                                    AriaTriState::False
                                                })
                                            }),
                                    )
                                    .with(InteractionProps::new().focusable(true).tab_index(
                                        move || if is_focused.get() { 0i16 } else { -1i16 },
                                    ))
                                    .style(move || {
                                        let theme = use_theme();
                                        let active = is_focused.get();
                                        TypedStyle::row()
                                            .align_items(FlexAlign::Center)
                                            .justify_content(FlexJustify::Center)
                                            .min_width_px(theme.scaled_control_px(34.0))
                                            .min_height_px(theme.scaled_control_px(34.0))
                                            .cursor(CursorKind::Pointer)
                                            .surface(TypedSurfaceStyle {
                                                background: if active {
                                                    theme.status.accent.subtle
                                                } else {
                                                    ColorRgba::TRANSPARENT
                                                },
                                                border_width: 1.0,
                                                border_color: if active {
                                                    theme.border.focus
                                                } else {
                                                    ColorRgba::TRANSPARENT
                                                },
                                                border_radius: theme.radius.sm,
                                                opacity: 1.0,
                                                box_shadow: None,
                                            })
                                    })
                                    .on_pointer(InteractionEvent::PointerEnter, move |_| {
                                        hovered_catalog.set(Some(cat_idx));
                                    })
                                    .on_pointer(InteractionEvent::PointerLeave, move |_| {
                                        if untrack(|| hovered_catalog.get()) == Some(cat_idx) {
                                            hovered_catalog.set(None);
                                        }
                                    })
                                    .on_focus(move |_| {
                                        let _ = picker.write(|s| s.set_focused(vis_idx));
                                    })
                                    .on_press(move |_| {
                                        let _ = picker.write(|s| s.set_focused(vis_idx));
                                        let _ = commit_selection.try_call(cat_idx);
                                    })
                                    .child(Text(move || {
                                        let tone = picker.skin_tone();
                                        EMOJI_CATALOG
                                            .get(cat_idx)
                                            .map_or(Cow::Borrowed(""), |e| apply_skin_tone(e, tone))
                                    }))
                            },
                        ))
                },
            ))
    })
}

/// Builds the Fitzpatrick skin-tone `radiogroup`.
pub fn build_skin_tone_radiogroup(
    picker: EmojiPickerHandle,
    base_id: &str,
    on_skin_tone_change: Option<Callback<SkinTone>>,
) -> Node {
    let mut group = Node::new()
        .test_id(format!("{base_id}-skin-tones"))
        .data_slot("emoji-skin-tones")
        .aria(AriaProps::new().role(AriaRole::RadioGroup).label("Skin tone"))
        .class(tw!("flex flex-row items-center gap-1 shrink-0"));
    for tone in SkinTone::ALL {
        let selected = Memo::new(move || picker.skin_tone() == tone);
        group = group.child(
            Node::new()
                .test_id(format!("{base_id}-tone-{}", tone as usize))
                .data_slot("emoji-skin-tone")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Radio)
                        .label(tone.label())
                        .checked(move || {
                            Some(if selected.get() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(InteractionProps::new().focusable(true).tab_index(move || {
                    if selected.get() { 0i16 } else { -1i16 }
                }))
                .style(move || {
                    let theme = use_theme();
                    let active = selected.get();
                    TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .min_width_px(theme.scaled_control_px(26.0))
                        .min_height_px(theme.scaled_control_px(26.0))
                        .cursor(CursorKind::Pointer)
                        .surface(TypedSurfaceStyle {
                            background: if active {
                                theme.status.accent.subtle
                            } else {
                                ColorRgba::TRANSPARENT
                            },
                            border_width: 1.0,
                            border_color: if active {
                                theme.border.focus
                            } else {
                                ColorRgba::TRANSPARENT
                            },
                            border_radius: theme.radius.full,
                            opacity: 1.0,
                            box_shadow: None,
                        })
                })
                .on_press(move |_| {
                    picker.set_skin_tone(tone);
                    if let Some(cb) = on_skin_tone_change {
                        let _ = cb.try_call(tone);
                    }
                })
                .child(Text(tone.swatch())),
        );
    }
    group
}
