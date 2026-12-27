//! Composable [`StageBoard`] view rendering horizontally scrollable stage columns, tone indicators,
//! item count badges, empty states, card selection, and 2D keyboard navigation.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_reactive::{create_effect, untrack, Callback, CopyProp, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind, Overflow};
use nativeview_view::{
    component, AnyView, AriaProps, For, IntoAnyView, ModifierList, Node, OptProp, OptTextProp,
    Prop, Show, Text, View,
};

use crate::components::actions::{is_activation_key, Badge, BadgeVariant};
use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::theme::use_theme;

use crate::components::stage_board::state::{
    use_stage_board, StageBoardAction, StageBoardHandle, StageCard, StageColumn, StageCoord,
    StageTone,
};

/// Context passed to a custom [`StageBoard`] `render_card` callback.
#[derive(Clone)]
pub struct StageCardRenderContext {
    /// Zero-based coordinate of the card.
    pub coord: StageCoord,
    /// Card data to render.
    pub card: StageCard,
    /// Whether this card is the active/selected card.
    pub active: bool,
    /// Invoke to select and activate this card.
    pub activate: Callback<()>,
}

/// Composable multi-column stage/pipeline/Kanban board with horizontally scrollable columns, item
/// count badges, tone indicators, empty states, card selection, and 2D keyboard navigation.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn StageBoard(
    /// Optional external [`StageBoardHandle`] from [`use_stage_board`].
    #[prop(optional, strip_option)]
    handle: Option<StageBoardHandle>,
    /// Stage columns used when `handle` is omitted (or reactively synced into the internal handle).
    #[prop(default)]
    columns: OptProp<Vec<StageColumn>>,
    /// Minimum column width in logical px (default `272.0`, clamped to `>= 140.0`).
    #[prop(default = 272.0)]
    column_width: Prop<f32>,
    /// Accessible label for the board (defaults to `"Stage board"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Invoked whenever active selection moves to a card.
    #[prop(optional, strip_option, into)]
    on_select: Option<Callback<(StageCoord, StageCard)>>,
    /// Invoked whenever a card is clicked or activated via `Enter`/`Space`.
    #[prop(optional, strip_option, into)]
    on_activate: Option<Callback<(StageCoord, StageCard)>>,
    /// Optional custom card renderer replacing the default themed card surface.
    #[prop(optional, strip_option, into)]
    render_card: Option<Callback<StageCardRenderContext, AnyView>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let columns_copy = columns.into_copy();
    let col_width_copy = column_width.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let owns_handle = handle.is_none();
    let board = handle.unwrap_or_else(|| {
        untrack(|| use_stage_board(columns_copy.get().unwrap_or_default()))
    });

    if owns_handle && columns_copy.is_reactive() {
        create_effect(move || {
            if let Some(cols) = columns_copy.get() {
                board.set_columns(cols);
            }
        });
    }

    let board_aria = OptTextProp::Derived(Box::new(move || {
        Some(aria_label_copy.get().unwrap_or(Cow::Borrowed("Stage board")))
    }));

    let col_views = For::new(
        move || {
            board
                .columns()
                .into_iter()
                .enumerate()
                .collect::<Vec<(usize, StageColumn)>>()
        },
        |(_, col): &(usize, StageColumn)| col.id.clone(),
        move |col_sig: ReadSignal<(usize, StageColumn)>| {
            render_stage_column(
                board,
                col_sig,
                col_width_copy,
                on_select,
                on_activate,
                render_card,
            )
        },
    );

    Node::new()
        .test_id(test_id)
        .data_slot("stage-board")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Grid).label(board_aria))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let key = cx.event().key();
            match board.handle_key(key) {
                StageBoardAction::None => {}
                StageBoardAction::Moved(coord) => {
                    cx.stop_propagation();
                    if let Some(cb) = on_select
                        && let Some(card) = board.with_state(|s| s.active_card().cloned())
                    {
                        let _ = cb.try_call((coord, card));
                    }
                }
                StageBoardAction::Activated { coord, .. } => {
                    cx.stop_propagation();
                    if let Some(cb) = on_activate
                        && let Some(card) = board.with_state(|s| s.active_card().cloned())
                    {
                        let _ = cb.try_call((coord, card));
                    }
                }
            }
        })
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::FlexStart)
                .overflow_x(Overflow::Auto)
                .gap(t.spacing.md)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(col_views)
}

fn render_stage_column(
    board: StageBoardHandle,
    col_sig: ReadSignal<(usize, StageColumn)>,
    col_width: CopyProp<f32>,
    on_select: Option<Callback<(StageCoord, StageCard)>>,
    on_activate: Option<Callback<(StageCoord, StageCard)>>,
    render_card: Option<Callback<StageCardRenderContext, AnyView>>,
) -> impl View {
    let col_idx = col_sig.get().0;

    let tone_dot = Show::new(
        move || col_sig.get().1.tone.is_some(),
        move || {
            Node::new()
                .data_slot("stage-column-tone")
                .style(move || {
                    let t = use_theme();
                    let tone = col_sig.get().1.tone.unwrap_or(StageTone::Neutral);
                    TypedStyle::new()
                        .min_width_px(8.0)
                        .min_height_px(8.0)
                        .radius(t.radius.full)
                        .bg(tone.fill_color(&t))
                })
        },
    );

    let header = Node::new()
        .data_slot("stage-column-header")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(t.spacing.xs)
                .padding_xy(t.spacing.xs, t.spacing.xs)
        })
        .child(
            Node::new()
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                })
                .child(tone_dot)
                .child(Text(move || col_sig.get().1.title).style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.primary)
                        .font_size(t.typography.label.size)
                        .font_weight(600)
                })),
        )
        .child(
            Badge::builder()
                .label(move || col_sig.get().1.cards.len().to_string())
                .variant(BadgeVariant::Hairline)
                .test_id(format!("stage-col-count-{col_idx}"))
                .build(),
        );

    let empty_view = Show::new(
        move || col_sig.get().1.cards.is_empty(),
        move || {
            Node::new()
                .test_id(format!("stage-col-empty-{col_idx}"))
                .data_slot("stage-column-empty")
                .aria(AriaProps::new().role(AriaRole::Status))
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .padding(t.spacing.md)
                        .radius(t.radius.md)
                        .border(1.0, t.border.subtle)
                        .color(t.text.tertiary)
                        .font_size(t.typography.caption.size)
                })
                .child(Text(move || {
                    col_sig
                        .get()
                        .1
                        .empty_label
                        .unwrap_or_else(|| "No items".to_owned())
                }))
        },
    );

    let cards_view = For::new(
        move || {
            col_sig
                .get()
                .1
                .cards
                .into_iter()
                .enumerate()
                .collect::<Vec<(usize, StageCard)>>()
        },
        |(_, card): &(usize, StageCard)| card.id.clone(),
        move |card_sig: ReadSignal<(usize, StageCard)>| {
            let row_idx = card_sig.get().0;
            let cur_col = col_sig.get().0;
            let coord = StageCoord {
                col: cur_col,
                row: row_idx,
            };
            let activate_card = Callback::new(move |()| {
                let c = col_sig.get().0;
                let (r, card) = card_sig.get();
                let cur_coord = StageCoord { col: c, row: r };
                let _ = board.select(cur_coord.col, cur_coord.row);
                if let Some(cb) = on_select {
                    let _ = cb.try_call((cur_coord, card.clone()));
                }
                if let Some(cb) = on_activate {
                    let _ = cb.try_call((cur_coord, card));
                }
            });

            if let Some(custom) = render_card {
                let (_, card) = card_sig.get();
                let ctx = StageCardRenderContext {
                    coord,
                    card,
                    active: board.active() == Some(coord),
                    activate: activate_card,
                };
                if let Some(v) = custom.try_render(ctx) {
                    return v;
                }
            }

            render_default_card(board, col_sig, card_sig, activate_card).into_any_view()
        },
    );

    Node::new()
        .test_id(format!("stage-col-{col_idx}"))
        .data_slot("stage-column")
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(move || col_sig.get().1.title),
        )
        .style(move || {
            let t = use_theme();
            let w = col_width.get().max(140.0);
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .min_width_px(w)
                .flex_shrink(0.0)
                .padding(t.spacing.sm)
                .gap(t.spacing.sm)
                .bg(t.surface.sunken)
                .border(1.0, t.border.subtle)
                .radius(t.radius.lg)
        })
        .child(header)
        .child(empty_view)
        .child(cards_view)
}

fn render_default_card(
    board: StageBoardHandle,
    col_sig: ReadSignal<(usize, StageColumn)>,
    card_sig: ReadSignal<(usize, StageCard)>,
    activate: Callback<()>,
) -> impl View {
    let col_idx = col_sig.get().0;
    let row_idx = card_sig.get().0;
    let is_active = move || {
        let c = col_sig.get().0;
        let (r, _) = card_sig.get();
        board.active() == Some(StageCoord { col: c, row: r })
    };

    let subtitle_view = Show::new(
        move || card_sig.get().1.subtitle.is_some(),
        move || {
            Text(move || card_sig.get().1.subtitle.unwrap_or_default()).style(move || {
                let t = use_theme();
                TypedStyle::new()
                    .color(t.text.secondary)
                    .font_size(t.typography.caption.size)
            })
        },
    );

    let badge_view = Show::new(
        move || card_sig.get().1.badge.is_some(),
        move || {
            Node::new()
                .data_slot("stage-card-badge-row")
                .style(|| {
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                })
                .child(
                    Badge::builder()
                        .label(move || card_sig.get().1.badge.unwrap_or_default())
                        .variant(move || card_sig.get().1.tone.badge_variant())
                        .subtle(true)
                        .build(),
                )
        },
    );

    Node::new()
        .test_id(format!("stage-card-{col_idx}-{row_idx}"))
        .data_slot("stage-card")
        .aria(
            AriaProps::new()
                .role(AriaRole::Option)
                .label(move || card_sig.get().1.title)
                .selected(move || {
                    if is_active() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    }
                }),
        )
        .with(
            InteractionProps::new()
                .focusable(true)
                .tab_index(move || Some(if is_active() { 0i16 } else { -1i16 })),
        )
        .on_press(move |_| {
            let _ = activate.try_call(());
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if is_activation_key(cx.event()) {
                cx.stop_propagation();
                let _ = activate.try_call(());
            }
        })
        .style(move || {
            let t = use_theme();
            let active = is_active();
            let border = if active {
                t.border.focus
            } else {
                t.border.default
            };
            let bg = t.surface.base;
            let base = TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.xs)
                .padding(t.spacing.sm)
                .radius(t.radius.md)
                .bg(bg)
                .border(1.0, border)
                .cursor(CursorKind::Pointer);
            with_pressable_states(base, &t, bg, false)
        })
        .child(Text(move || card_sig.get().1.title).style(move || {
            let t = use_theme();
            TypedStyle::new()
                .color(t.text.primary)
                .font_size(t.typography.ui.size)
                .font_weight(500)
        }))
        .child(subtitle_view)
        .child(badge_view)
}
