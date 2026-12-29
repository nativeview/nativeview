//! Non-focusable controlled virtualized listbox (`AriaRole::ListBox` / `AriaRole::Option`)
//! rendered inside [`super::CommandPalette`] over `nativeview_virtual_list::VirtualList`.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::{untrack, Callback, CopyProp, LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, OverflowWrap, TextAlign};
use nativeview_view::{AriaProps, IntoAnyView, ModifierList, Node, Show, Text, TextProp, View};
use nativeview_virtual_list::{AriaConfig, VirtualList, VirtualListController};

use nativeview_primitives::command_palette::{
    CommandItem, CommandPaletteAction, CommandPaletteState,
};
use crate::components::actions::{Badge, BadgeVariant};
use crate::components::interactive::with_pressable_states;
use crate::parts::InteractionProps;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Builds the non-focusable controlled virtualized listbox (`AriaRole::ListBox`) for
/// [`crate::CommandPalette`].
#[allow(clippy::too_many_arguments)]
pub fn build_palette_listbox(
    lbid: String,
    items_copy: CopyProp<Vec<CommandItem>>,
    state: LocalSignal<CommandPaletteState>,
    filtered_len: Memo<usize>,
    selected_filtered: Memo<Option<usize>>,
    effective_row_height: Memo<u32>,
    list_height_copy: CopyProp<f32>,
    list_ctrl: VirtualListController,
    execute_orig_index: Callback<usize>,
) -> impl View {
    let row_prefix: Rc<str> = lbid.as_str().into();
    let mut with_mods = ModifierList::new();
    with_mods.push(InteractionProps::new().keep_focus_on_press(true));

    VirtualList::builder()
        .controller(list_ctrl)
        .item_count(move || Some(filtered_len.get()))
        .fixed_item_size(move || Some(effective_row_height.get() as f32))
        .viewport_override(move || Some(list_height_copy.get().max(1.0)))
        .aria(
            AriaConfig::new()
                .role(AriaRole::ListBox)
                .label("Commands")
                .set_semantics(false),
        )
        .test_id(lbid)
        .with(with_mods)
        .nv_style(move || {
            let theme = use_theme();
            Some(TypedStyle::new().surface(TypedSurfaceStyle {
                background: theme.surface.base,
                border_width: 1.0,
                border_color: theme.border.default,
                border_radius: theme.radius.md,
                opacity: 1.0,
                box_shadow: None,
            }))
        })
        .render_item(move |filtered_idx: usize| {
            let row_id = format!("{row_prefix}-row-{filtered_idx}");
            let item_memo = Memo::new(move || {
                let orig = state.with(|s| s.filtered_indices().get(filtered_idx).copied());
                orig.and_then(|idx| items_copy.with(|all| all.get(idx).cloned()))
            });
            let is_disabled = Memo::new(move || {
                item_memo.with(|it| it.as_ref().is_some_and(|i| i.disabled))
            });
            let is_active = Memo::new(move || {
                selected_filtered.get() == Some(filtered_idx) && !is_disabled.get()
            });

            let cat_view = Show::new(
                move || {
                    item_memo.with(|it| it.as_ref().and_then(|i| i.category.as_ref()).is_some())
                },
                move || {
                    Badge::builder()
                        .label(TextProp::Derived(Box::new(move || {
                            item_memo.with(|it| {
                                Cow::Owned(
                                    it.as_ref()
                                        .and_then(|i| i.category.clone())
                                        .unwrap_or_default(),
                                )
                            })
                        })))
                        .variant(BadgeVariant::Neutral)
                        .build()
                },
            );

            let shortcut_view = Show::new(
                move || {
                    item_memo.with(|it| it.as_ref().and_then(|i| i.shortcut.as_ref()).is_some())
                },
                move || {
                    Text(move || {
                        item_memo.with(|it| {
                            it.as_ref()
                                .and_then(|i| i.shortcut.clone())
                                .unwrap_or_default()
                        })
                    })
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .flex_shrink(0.0)
                            .padding_xy(theme.spacing.xs, 2.0)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .surface(TypedSurfaceStyle {
                                background: theme.surface.subtle,
                                border_width: 1.0,
                                border_color: theme.border.default,
                                border_radius: theme.radius.sm,
                                opacity: 1.0,
                                box_shadow: None,
                            })
                            .text_style(TypedTextStyle {
                                color: theme.text.secondary,
                                font_size: theme.typography.caption.size,
                                font_weight: 600,
                                text_align: TextAlign::Center,
                                opacity: 1.0,
                            })
                    })
                },
            );

            Node::new()
                .debug_id(row_id.clone())
                .test_id(row_id)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Option)
                        .selected(move || {
                            Some(if is_active.get() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        }),
                )
                .with(
                    InteractionProps::new()
                        .disabled(move || is_disabled.get())
                        .keep_focus_on_press(true),
                )
                .style(move || {
                    let theme = use_theme();
                    let disabled = is_disabled.get();
                    let active = is_active.get();
                    let row_bg = if active {
                        theme.status.accent.subtle
                    } else {
                        ColorRgba::TRANSPARENT
                    };
                    with_pressable_states(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .height_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .min_width_px(0.0)
                            .justify_content(FlexJustify::SpaceBetween)
                            .padding_xy(theme.spacing.md, theme.spacing.xs)
                            .gap(theme.spacing.sm)
                            .surface(TypedSurfaceStyle {
                                background: row_bg,
                                border_width: 1.0,
                                border_color: if active {
                                    theme.border.focus
                                } else {
                                    ColorRgba::TRANSPARENT
                                },
                                border_radius: 0.0,
                                opacity: if disabled { 0.45 } else { 1.0 },
                                box_shadow: None,
                            }),
                        &theme,
                        row_bg,
                        disabled,
                    )
                })
                .on_press(move |_| {
                    let action = untrack(|| {
                        items_copy.with(|all| {
                            state.with_mut(|s| s.activate_filtered(all, filtered_idx))
                        })
                    });
                    if let CommandPaletteAction::Execute(orig_idx) = action {
                        let _ = execute_orig_index.try_call(orig_idx);
                    }
                })
                .child(
                    Node::new()
                        .style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_1()
                                .min_width_px(0.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(theme.spacing.sm)
                        })
                        .child(cat_view)
                        .child(
                            Text(move || {
                                item_memo.with(|it| {
                                    it.as_ref().map(|i| i.label.clone()).unwrap_or_default()
                                })
                            })
                            .style(move || {
                                let theme = use_theme();
                                let disabled = is_disabled.get();
                                TypedStyle::new()
                                    .flex_1()
                                    .min_width_px(0.0)
                                    .overflow_wrap(OverflowWrap::BreakWord)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .text_style(TypedTextStyle {
                                        color: if disabled {
                                            theme.text.tertiary
                                        } else {
                                            theme.text.primary
                                        },
                                        font_size: theme.typography.ui.size,
                                        font_weight: 500,
                                        text_align: TextAlign::Start,
                                        opacity: 1.0,
                                    })
                            }),
                        ),
                )
                .child(shortcut_view)
                .into_any_view()
        })
        .build()
}
