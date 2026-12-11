//! API symbol links shared by inline prose code, Rust code blocks, and signatures: a link to the
//! symbol's `/docs/api/...` page wrapped in a non-occluding side-anchored `nativeview_ui::HoverCard`
//! quick-help card (kind badge, qualified path, monospace signature, summary, quiet API link).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::{ApiItemKind, ApiMemberKind, ResolvedApiLink};
use nativeview_reactive::{CopyProp, Signal, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, Display, FlexWrap, OverflowWrap, TextDecoration};
use nativeview_ui::positioning::PositionOptions;
use nativeview_ui::{
    HoverCard, Placement, Theme, link_href_modifier, use_theme, with_subtle_nav_states,
};
use nativeview_view::{AnyView, AriaProps, Node, Prop, Text};

use crate::api_view::{ApiKindBadge, ApiSignatureView};
use crate::render::{focusable_mod, html_data_attrs};
use crate::route::DocsRoute;
use crate::state::{DocsAppState, DocsState, navigate_to_target};

/// Side-anchored quick-help positioning: prefers the right edge of the hovered token and flips
/// left (or above when constrained on both sides) so code lines directly below stay unobstructed.
pub(crate) fn quick_help_position_options() -> PositionOptions {
    PositionOptions::new(Placement::RightStart)
        .with_offset(10.0)
        .with_flip(true)
        .with_shift(true)
        .with_fallbacks(vec![Placement::LeftStart, Placement::TopStart])
}

/// A resolved API symbol: what its link targets and its quick-doc card shows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ApiSymbol {
    pub kind: ApiItemKind,
    /// Badge text of a member target (`method`, `field`, `variant`, …).
    pub member_label: Option<&'static str>,
    pub display_path: String,
    pub signature: String,
    pub summary: String,
    pub target: DocsRoute,
    pub anchor: Option<String>,
    pub href: String,
}

impl ApiSymbol {
    /// Owned symbol of `link`, routed through the site's docs prefix and base path.
    pub(crate) fn from_link(s: &DocsAppState, link: &ResolvedApiLink<'_>) -> Self {
        let target = s.config.docs_route_for_content(&link.route);
        let base = s.config.resolve_href(target.as_str());
        let href = match &link.anchor {
            Some(a) => format!("{base}#{a}"),
            None => base,
        };
        Self {
            kind: link.item.kind,
            member_label: link.member.map(|m| match m.kind {
                ApiMemberKind::Field => "field",
                ApiMemberKind::Variant => "variant",
                ApiMemberKind::Method => "method",
                ApiMemberKind::AssocType => "type",
                ApiMemberKind::AssocConst => "const",
            }),
            display_path: link.display_path.clone(),
            signature: link.signature.to_owned(),
            summary: link.summary.to_owned(),
            target,
            anchor: link.anchor.clone(),
            href,
        }
    }
}

/// How a symbol link looks.
#[derive(Clone, Copy)]
pub(crate) enum SymbolStyle {
    /// Inline prose code chip (accent background, link color) at the paragraph's font size.
    Chip(CopyProp<u32>),
    /// Code token: keeps its syntax color and box (zero layout shift), underlines on hover.
    Token,
}

/// Link to `symbol` around `label`; with `quick_doc`, hovering opens the side-anchored quick-help
/// card (off inside a card's own signature, so cards never nest). Dismissed cleanly by `Escape`,
/// mouse-leave, or any route/anchor navigation.
pub(crate) fn api_symbol_link(
    state: DocsState,
    symbol: ApiSymbol,
    label: AnyView,
    style: SymbolStyle,
    quick_doc: bool,
) -> AnyView {
    let route = symbol.target.clone();
    let anchor = symbol.anchor.clone();
    let open = quick_doc.then(|| Signal::new(false));

    if let Some(open_sig) = open {
        let last_loc = StoredValue::new(untrack(|| (state.active_route(), state.active_anchor())));
        create_effect(move || {
            let loc = (state.active_route(), state.active_anchor());
            let changed = last_loc.with_mut(|prev| {
                if *prev != loc {
                    *prev = loc;
                    true
                } else {
                    false
                }
            });
            if changed {
                let _ = open_sig.try_set(false);
            }
        });
    }

    let link = Node::new()
        .test_id(match style {
            SymbolStyle::Chip(_) => "docs-inline-api-link",
            SymbolStyle::Token => "docs-code-api-link",
        })
        .aria(AriaProps::new().role(AriaRole::Link).label(format!(
            "{} — {}",
            symbol.display_path,
            symbol.member_label.unwrap_or(symbol.kind.label())
        )))
        .with(focusable_mod())
        .with(link_href_modifier(symbol.href.clone()))
        .with(html_data_attrs(vec![(
            "api-symbol".to_owned(),
            symbol.display_path.clone(),
        )]))
        .style(move || symbol_style(&use_theme(), style))
        .on_press(move |_| {
            if let Some(open_sig) = open {
                let _ = open_sig.try_set(false);
            }
            navigate_to_target(state, Some(route.clone()), anchor.clone());
        })
        .child(label);

    let Some(open_sig) = open else {
        return AnyView::new(link);
    };

    AnyView::new(
        HoverCard::new(AnyView::new(link))
            .inline(true)
            .open(move || Some(open_sig.get()))
            .on_open_change(move |next| {
                let _ = open_sig.try_set(next);
            })
            .close_on_escape(true)
            .placement(Placement::RightStart)
            .position_options(quick_help_position_options())
            .children(move || quick_doc_card(state, symbol.clone(), open_sig)),
    )
}

/// Inline prose chip for `code` linking to `symbol`.
pub(crate) fn api_inline_code_link(
    state: DocsState,
    code: String,
    font_size: Prop<u32>,
    symbol: ApiSymbol,
) -> AnyView {
    let size = font_size.into_copy();
    let label = Text(code).style(move || {
        let theme = use_theme();
        TypedStyle::new()
            .display(Display::Inline)
            .font_size(chip_font_size(size.get()))
            .font_family(theme.typography.code.family.css())
            .color(theme.text.link)
    });
    api_symbol_link(
        state,
        symbol,
        AnyView::new(label),
        SymbolStyle::Chip(size),
        true,
    )
}

fn chip_font_size(paragraph: u32) -> f32 {
    paragraph.saturating_sub(1).max(11) as f32
}

/// Link style of a symbol; shared with plain (std, crate, repository file) code links.
pub(crate) fn symbol_style(theme: &Theme, style: SymbolStyle) -> TypedStyle {
    match style {
        SymbolStyle::Chip(font_size) => with_subtle_nav_states(
            TypedStyle::new()
                .display(Display::Inline)
                .font_size(chip_font_size(font_size.get()))
                .font_family(theme.typography.code.family.css())
                .color(theme.text.link)
                .padding_xy(4.0, 1.0)
                .radius(4.0)
                .bg(theme.status.accent.subtle)
                .border(1.0, theme.status.accent.border)
                .text_decoration(TextDecoration::UNDERLINE),
            theme,
            false,
        ),
        SymbolStyle::Token => with_subtle_nav_states(
            TypedStyle::new().display(Display::Inline).radius(2.0),
            theme,
            false,
        )
        .on_hover_with(|p| p.text_decoration(TextDecoration::UNDERLINE)),
    }
}

/// IDE-grade Quick-Help card: kind badge + qualified path, monospace signature block, concise
/// summary paragraph, hairline divider, and quiet `Open full API →` link.
fn quick_doc_card(state: DocsState, symbol: ApiSymbol, open_sig: Signal<bool>) -> AnyView {
    let ApiSymbol {
        kind,
        member_label,
        display_path,
        signature,
        summary,
        target,
        anchor,
        href,
    } = symbol;

    let header = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .flex_wrap(FlexWrap::Wrap)
                .gap(6.0),
        )
        .child(ApiKindBadge::new(kind).label(member_label))
        .child(qualified_path(&display_path));

    let summary = (!summary.is_empty()).then(|| {
        Text(summary).style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .font_size(theme.typography.label.size)
                .font_family(theme.typography.ui.family.css())
                .color(theme.text.secondary)
                .line_height_ratio(1.5)
        })
    });

    let footer = Node::new()
        .style(TypedStyle::new().width_pct(100.0).flex_col().gap(8.0))
        .child(Node::new().style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .height_px(1.0)
                .bg(theme.border.subtle)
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
                        .test_id("docs-api-hovercard-open")
                        .aria(AriaProps::new().role(AriaRole::Link).label("Open full API"))
                        .with(focusable_mod())
                        .with(link_href_modifier(href))
                        .style(move || {
                            let theme = use_theme();
                            with_subtle_nav_states(
                                TypedStyle::new().padding_xy(6.0, 2.0).radius(4.0),
                                &theme,
                                false,
                            )
                        })
                        .on_press(move |_| {
                            let _ = open_sig.try_set(false);
                            navigate_to_target(state, Some(target.clone()), anchor.clone());
                        })
                        .child(Text("Open full API →").style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(theme.typography.caption.size)
                                .font_family(theme.typography.ui.family.css())
                                .font_weight(500)
                                .color(theme.text.link)
                        })),
                ),
        );

    AnyView::new(
        Node::new()
            .test_id("docs-api-hovercard")
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_col()
                    .gap(10.0),
            )
            .child(header)
            .child(
                ApiSignatureView::new(signature)
                    .compact(true)
                    .quick_doc(false),
            )
            .child(summary)
            .child(footer),
    )
}

/// Qualified path (`nativeview_camera::DirectCameraClient::take_photo`) wrapping only between
/// segments: each `seg::` is an inline-block (a soft wrap opportunity on both sides), so copying
/// the path yields exactly the Rust path.
fn qualified_path(path: &str) -> Node {
    let mut segments: Vec<String> = Vec::new();
    let mut rest = path;
    while let Some((head, tail)) = rest.split_once("::") {
        segments.push(format!("{head}::"));
        rest = tail;
    }
    segments.push(rest.to_owned());
    Node::new()
        .style(
            TypedStyle::new()
                .display(Display::Block)
                .min_width_px(0.0)
                .max_width_pct(100.0),
        )
        .children(
            segments
                .into_iter()
                .map(|segment| {
                    Text(segment).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .display(Display::InlineBlock)
                            .max_width_pct(100.0)
                            .overflow_wrap(OverflowWrap::Anywhere)
                            .font_size(theme.typography.label.size)
                            .font_weight(600)
                            .font_family(theme.typography.code.family.css())
                            .color(theme.text.primary)
                    })
                })
                .collect::<Vec<_>>(),
        )
}

#[cfg(test)]
mod tests {
    use nativeview_ui::Placement;

    use super::quick_help_position_options;

    #[test]
    fn quick_help_anchors_to_side_with_left_fallback_never_bottom() {
        let opts = quick_help_position_options();
        assert_eq!(opts.placement, Placement::RightStart);
        assert!(opts.flip);
        assert!(opts.shift);
        assert_eq!(opts.fallback_placements.first(), Some(&Placement::LeftStart));
        assert!(
            !opts
                .fallback_placements
                .iter()
                .any(|p| matches!(p, Placement::Bottom | Placement::BottomStart | Placement::BottomEnd)),
            "quick-help must avoid covering code lines below the cursor: {:?}",
            opts.fallback_placements
        );
    }
}
