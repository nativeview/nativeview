//! Interactive `<details>` / `<summary>` disclosure block renderer.

use nativeview_abi::FlexAlign;
use nativeview_mdx::{Block, Inline};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, UserSelect};
use nativeview_ui::{use_theme, with_subtle_nav_states};
use nativeview_view::{AriaProps, Node, Show, Text, View, component};
use nativeview_web_html::SemanticElement;

use crate::blocks::BlocksView;
use crate::host::test_id_prefix;
use crate::html::{data_slot_mod, focusable_mod, html_details_open, html_semantic, on_activate};
use crate::inlines::{InlinesView, inlines_plain_text};

/// Renders a sanitized `<details>` / `<summary>` block with keyboard + pointer disclosure toggle
/// and nested block support (including arbitrarily nested `<details>`).
#[component]
pub(super) fn DetailsBlockView(
    summary: Vec<Inline>,
    blocks: Vec<Block>,
    open: bool,
    scope_key: String,
    #[prop(default)] task_base: usize,
) -> impl View {
    let is_open = LocalSignal::new(open);
    let prefix = test_id_prefix();
    let summary_label = inlines_plain_text(&summary);
    let toggle = move || {
        let _ = is_open.try_write(|v| *v = !*v);
    };
    let on_press_toggle = toggle;

    let header = Node::new()
        .test_id(format!("{prefix}-details-summary-{scope_key}"))
        .with(data_slot_mod("md-details-summary"))
        .with(html_semantic(SemanticElement::Summary))
        .with(focusable_mod())
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(summary_label)
                .expanded(move || {
                    Some(if is_open.get() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }),
        )
        .style(move || {
            let theme = use_theme();
            let focus = theme.border.focus;
            with_subtle_nav_states(
                TypedStyle::new()
                    .width_pct(100.0)
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(8.0)
                    .padding_xy(12.0, 10.0)
                    .radius(6.0)
                    .user_select(UserSelect::None),
                &theme,
                false,
            )
            .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(2.0))
        })
        .on_press(move |_| on_press_toggle())
        .child(
            Text(move || if is_open.get() { "▾" } else { "▸" })
                .with(data_slot_mod("md-details-chevron"))
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.docs_body.size)
                        .color(theme.text.secondary)
                        .flex_shrink(0.0)
                }),
        )
        .child(
            Node::new()
                .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                .child(
                    InlinesView::new(summary)
                        .bold(true)
                        .font_size(move || use_theme().typography.docs_body.size.round() as u32)
                        .line_height(move || Some(use_theme().typography.docs_body.line_height)),
                ),
        );
    let header = on_activate(header, toggle);

    let body_key = format!("{scope_key}-details");
    let body_test_id = format!("{prefix}-details-body-{scope_key}");
    let outer_test_id = format!("{prefix}-details-{scope_key}");
    let body = Show::new(
        move || is_open.get(),
        move || {
            Node::new()
                .test_id(body_test_id.clone())
                .with(data_slot_mod("md-details-body"))
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .padding_xy(14.0, 12.0)
                        .border_top_width(1.0)
                        .border_top_color(theme.border.subtle)
                })
                .child(BlocksView::new(blocks.clone(), body_key.clone()).task_base(task_base))
        },
    );

    Node::new()
        .test_id(outer_test_id)
        .with(data_slot_mod("md-details"))
        .with(html_details_open(move || is_open.get()))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_col()
                .radius(8.0)
                .border(1.0, theme.border.subtle)
                .bg(theme.surface.subtle)
        })
        .child(header)
        .child(body)
}
