//! Auto-linked inline code chip wrapped in an inline `nativeview_ui::HoverCard` showing the
//! symbol's kind badge, qualified path, highlighted Rust signature, and summary on hover.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::ApiItemKind;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Display, FlexWrap, TextDecoration};
use nativeview_ui::{HoverCard, Placement, link_href_modifier, use_theme, with_subtle_nav_states};
use nativeview_view::{AnyView, AriaProps, Node, Prop, Text, View, component};

use crate::api_view::{ApiKindBadge, ApiSignatureView};
use crate::render::{focusable_mod, html_data_attrs};
use crate::route::DocsRoute;
use crate::state::{navigate_to_target, use_docs_state};

/// Clickable inline code span linked to its embedded `/docs/api/...` page with a quick-doc hover
/// popover.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ApiInlineCodeLink(
    code: String,
    font_size: Prop<u32>,
    kind: ApiItemKind,
    display_path: String,
    signature: String,
    summary: String,
    target_route: DocsRoute,
    anchor: Option<String>,
    href: String,
) -> impl View {
    let state = use_docs_state();
    let font_size = font_size.into_copy();
    let trigger_route = target_route.clone();
    let trigger_anchor = anchor.clone();
    let trigger_href = href.clone();
    let card_route = target_route;
    let card_anchor = anchor;
    let card_href = href;
    let label = format!("{display_path} — API reference");

    let trigger = AnyView::new(
        Node::new()
            .test_id("docs-inline-api-link")
            .aria(AriaProps::new().role(AriaRole::Link).label(label))
            .with(focusable_mod())
            .with(link_href_modifier(trigger_href))
            .with(html_data_attrs(vec![(
                "api-symbol".to_owned(),
                display_path.clone(),
            )]))
            .style(move || {
                let theme = use_theme();
                let code_size = font_size.get().saturating_sub(1).max(11) as f32;
                let code_font = theme.typography.code.family.css();
                with_subtle_nav_states(
                    TypedStyle::new()
                        .display(Display::Inline)
                        .font_size(code_size)
                        .font_family(code_font)
                        .color(theme.text.link)
                        .padding_xy(4.0, 1.0)
                        .radius(4.0)
                        .bg(theme.status.accent.subtle)
                        .border(1.0, theme.status.accent.border)
                        .text_decoration(TextDecoration::UNDERLINE),
                    &theme,
                    false,
                )
            })
            .on_press(move |_| {
                navigate_to_target(state, Some(trigger_route.clone()), trigger_anchor.clone());
            })
            .child(Text(code).style(move || {
                let theme = use_theme();
                let code_size = font_size.get().saturating_sub(1).max(11) as f32;
                TypedStyle::new()
                    .display(Display::Inline)
                    .font_size(code_size)
                    .font_family(theme.typography.code.family.css())
                    .color(theme.text.link)
            })),
    );

    HoverCard::new(trigger)
        .inline(true)
        .placement(Placement::BottomStart)
        .children(move || {
            let path = display_path.clone();
            let sig = signature.clone();
            let sum = summary.clone();
            let open_route = card_route.clone();
            let open_anchor = card_anchor.clone();
            let open_href = card_href.clone();

            Node::new()
                .test_id("docs-api-hovercard")
                .style(
                    TypedStyle::new()
                        .width_px(380.0)
                        .max_width_pct(90.0)
                        .flex_col()
                        .gap(8.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0),
                        )
                        .child(ApiKindBadge::new(kind))
                        .child(Text(path).style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.label.size)
                                .font_weight(600)
                                .font_family(theme.typography.code.family.css())
                                .color(theme.text.primary)
                        })),
                )
                .child(ApiSignatureView::new(sig).compact(true))
                .child((!sum.is_empty()).then(|| {
                    Text(sum).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.label.size)
                            .color(theme.text.secondary)
                            .line_height_ratio(1.45)
                    })
                }))
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .width_pct(100.0)
                                .flex_row()
                                .justify_content(FlexJustify::FlexEnd),
                        )
                        .child(
                            Node::new()
                                .aria(AriaProps::new().role(AriaRole::Link))
                                .with(focusable_mod())
                                .with(link_href_modifier(open_href))
                                .on_press(move |_| {
                                    navigate_to_target(
                                        state,
                                        Some(open_route.clone()),
                                        open_anchor.clone(),
                                    );
                                })
                                .child(Text("Open API reference →").style(move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.caption.size)
                                        .font_weight(600)
                                        .color(theme.text.link)
                                })),
                        ),
                )
        })
}
