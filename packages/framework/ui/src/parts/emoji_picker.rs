//! Public 2D ARIA emoji grid and Fitzpatrick skin-tone radiogroup builders backing
//! [`crate::EmojiPicker`].

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent, ValidatedEvent};
use nativeview_primitives::emoji_picker::{
    EMOJI_CATALOG, EmojiPickerAction, EmojiPickerHandle, EmojiPickerState, SkinTone,
    apply_skin_tone,
};
use nativeview_primitives::is_ime_composition_event;
use nativeview_reactive::{Callback, CopyProp, LocalSignal, Memo, ReadSignal, untrack};
use nativeview_style::{TypedStyle, tw};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AriaProps, For, Node, OptTextProp, Prop, Show, Text, View};

use crate::parts::{InteractionProps, RovingFocusRequest, use_is_rtl};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::use_theme;

/// Returns `true` when `event` carries a primary platform shortcut modifier (`Ctrl`/`Cmd`) or
/// `Alt`, so navigation handlers leave platform shortcuts to the host (`Shift` alone still
/// navigates the picker).
pub fn has_shortcut_modifier(event: &ValidatedEvent<'_>) -> bool {
    event.has_primary_modifier() || event.alt()
}

/// Builds the 2D ARIA `grid` with dynamic column counts, focus that follows the keyboard,
/// `aria-activedescendant`, RTL arrow flipping, `Escape` handling, and disposed-scope-safe
/// callbacks.
#[allow(clippy::too_many_arguments)]
pub fn build_emoji_grid(
    picker: EmojiPickerHandle,
    base_id: &str,
    grid_id: String,
    empty_copy: CopyProp<Cow<'static, str>>,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    hovered_catalog: LocalSignal<Option<usize>>,
    grid_focus: RovingFocusRequest,
    commit_selection: Callback<usize>,
) -> impl View + use<> {
    let visible_empty = Memo::new(move || picker.with(|s| s.visible_len() == 0).unwrap_or(true));
    // The active cell by place and emoji: a cell that a new search result replaces is not it.
    let active_cell = |s: &EmojiPickerState| {
        let index = s.focused_index()?;
        Some((index, *s.visible_indices().get(index)?))
    };
    let focused_cell = Memo::new(move || picker.with(active_cell).flatten());
    // Choosing an emoji moves it to the front of the recent ones, which mounts its cell again.
    let choose = move |cat_idx: usize| {
        let before = picker.with_untracked(active_cell).flatten();
        let _ = commit_selection.try_call(cat_idx);
        if picker.with_untracked(active_cell).flatten() != before {
            grid_focus.request();
        }
    };
    let base_id_empty = base_id.to_owned();
    let base_id_cells = base_id.to_owned();
    let base_id_ad = base_id.to_owned();

    Show::new(
        move || visible_empty.get(),
        move || {
            Node::new()
                .test_id(format!("{base_id_empty}-empty"))
                .data_slot("emoji-empty")
                .class(tw!("w-full min-h-24 flex items-center justify-center p-4 rounded-md bg-subtle text-sm text-muted-foreground"))
                .child(Text(move || empty_copy.get()))
        },
    )
    .fallback(move || {
        let gid = grid_id.clone();
        let bid_cells = base_id_cells.clone();
        let bid_ad = base_id_ad.clone();
        let rows_prop = Prop::Derived(Box::new(move || {
            picker
                .with(|s| {
                    let cols = s.columns().max(1);
                    s.visible_indices()
                        .chunks(cols)
                        .enumerate()
                        .map(|(row_idx, chunk)| (row_idx, cols, chunk.to_vec()))
                        .collect::<Vec<(usize, usize, Vec<usize>)>>()
                })
                .unwrap_or_default()
        }));
        Node::new()
            .test_id(gid)
            .data_slot("emoji-grid")
            .aria(
                AriaProps::new()
                    .role(AriaRole::Grid)
                    .label("Emoji grid")
                    .active_descendant(OptTextProp::Derived(Box::new(move || {
                        picker
                            .with(EmojiPickerState::focused_entry)
                            .flatten()
                            .map(|e| Cow::Owned(format!("{bid_ad}-cell-{}", e.shortcode)))
                    }))),
            )
            .class(tw!("flex flex-col gap-1 max-h-[240px] overflow-y-auto"))
            .on_key(InteractionEvent::KeyDown, move |cx| {
                let ev = cx.event();
                if has_shortcut_modifier(ev) {
                    return;
                }
                let composing = is_ime_composition_event(ev);
                let rtl = untrack(|| use_is_rtl(dir_copy.get()));
                let action =
                    untrack(|| picker.write(|s| s.handle_grid_key(ev.key(), rtl, composing)))
                        .unwrap_or(EmojiPickerAction::None);
                match action {
                    EmojiPickerAction::None | EmojiPickerAction::Dismiss => {}
                    EmojiPickerAction::QueryCleared | EmojiPickerAction::FocusChanged(_) => {
                        cx.prevent_default();
                        cx.stop_propagation();
                        let _ = hovered_catalog.try_set(None);
                        grid_focus.request();
                    }
                    EmojiPickerAction::Select(cat_idx) => {
                        cx.prevent_default();
                        cx.stop_propagation();
                        choose(cat_idx);
                    }
                }
            })
            .child(For::new(
                rows_prop,
                |(row_idx, cols, _)| (*row_idx, *cols),
                move |row_sig: ReadSignal<(usize, usize, Vec<usize>)>| {
                    let row_idx = untrack(|| row_sig.try_with(|(row, _, _)| *row)).unwrap_or(0);
                    let bid_row = bid_cells.clone();
                    let cells_prop = Prop::Derived(Box::new(move || {
                        row_sig
                            .try_with(|(_, cols, items)| {
                                let stride = (*cols).max(1);
                                items
                                    .iter()
                                    .enumerate()
                                    .map(|(col_idx, &cat_idx)| {
                                        (row_idx * stride + col_idx, cat_idx)
                                    })
                                    .collect::<Vec<(usize, usize)>>()
                            })
                            .unwrap_or_default()
                    }));
                    Node::new()
                        .data_slot("emoji-row")
                        .aria(AriaProps::new().role(AriaRole::Row))
                        .class(tw!("flex flex-row items-center gap-1"))
                        .child(For::new(
                            cells_prop,
                            |&(vis_idx, cat_idx)| (vis_idx, cat_idx),
                            move |cell_sig: ReadSignal<(usize, usize)>| {
                                let (vis_idx, cat_idx) =
                                    untrack(|| cell_sig.try_with(|v| *v)).unwrap_or((0, 0));
                                let entry = EMOJI_CATALOG.get(cat_idx);
                                let is_focused =
                                    Memo::new(move || focused_cell.get() == Some((vis_idx, cat_idx)));
                                let cell_id = format!(
                                    "{bid_row}-cell-{}",
                                    entry.map_or("unknown", |e| e.shortcode)
                                );
                                Node::new()
                                    .debug_id(cell_id.clone())
                                    .test_id(cell_id)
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
                                    .with(grid_focus.follow(move || is_focused.get()))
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
                                        let _ = hovered_catalog.try_set(Some(cat_idx));
                                    })
                                    .on_pointer(InteractionEvent::PointerLeave, move |_| {
                                        if hovered_catalog.try_with_untracked(|v| *v).ok()
                                            == Some(Some(cat_idx))
                                        {
                                            let _ = hovered_catalog.try_set(None);
                                        }
                                    })
                                    .on_focus(move |_| {
                                        let _ = picker.write(|s| s.set_focused(vis_idx));
                                    })
                                    .on_press(move |_| {
                                        let _ = picker.write(|s| s.set_focused(vis_idx));
                                        choose(cat_idx);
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

/// Builds the accessible Fitzpatrick skin-tone `radiogroup` with RTL-aware arrow/`Home`/`End`
/// keyboard navigation and focus that follows it.
pub fn build_skin_tone_radiogroup(
    picker: EmojiPickerHandle,
    base_id: &str,
    dir_copy: CopyProp<Option<LayoutDirection>>,
    on_skin_tone_change: Option<Callback<SkinTone>>,
) -> Node {
    let tone_focus = RovingFocusRequest::new();
    let mut group = Node::new()
        .test_id(format!("{base_id}-skin-tones"))
        .data_slot("emoji-skin-tones")
        .aria(
            AriaProps::new()
                .role(AriaRole::RadioGroup)
                .label("Skin tone"),
        )
        .class(tw!("flex flex-row items-center gap-1 shrink-0"));
    let total = SkinTone::ALL.len();
    for (idx, tone) in SkinTone::ALL.iter().copied().enumerate() {
        let selected = Memo::new(move || picker.skin_tone() == tone);
        group = group.child(
            Node::new()
                .test_id(format!("{base_id}-tone-{idx}"))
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
                .with(
                    InteractionProps::new()
                        .focusable(true)
                        .tab_index(move || if selected.get() { 0i16 } else { -1i16 }),
                )
                .with(tone_focus.follow(move || selected.get()))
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
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let ev = cx.event();
                    if is_ime_composition_event(ev) || has_shortcut_modifier(ev) {
                        return;
                    }
                    let rtl = untrack(|| use_is_rtl(dir_copy.get()));
                    let next_idx = match ev.key() {
                        "ArrowRight" => Some(if rtl {
                            (idx + total - 1) % total
                        } else {
                            (idx + 1) % total
                        }),
                        "ArrowLeft" => Some(if rtl {
                            (idx + 1) % total
                        } else {
                            (idx + total - 1) % total
                        }),
                        "ArrowDown" => Some((idx + 1) % total),
                        "ArrowUp" => Some((idx + total - 1) % total),
                        "Home" => Some(0),
                        "End" => Some(total - 1),
                        "Enter" | " " => Some(idx),
                        _ => None,
                    };
                    if let Some(ni) = next_idx {
                        cx.prevent_default();
                        cx.stop_propagation();
                        let target = SkinTone::ALL[ni];
                        picker.set_skin_tone(target);
                        if let Some(cb) = on_skin_tone_change {
                            let _ = cb.try_call(target);
                        }
                        tone_focus.request();
                    }
                })
                .child(Text(tone.swatch())),
        );
    }
    group
}
