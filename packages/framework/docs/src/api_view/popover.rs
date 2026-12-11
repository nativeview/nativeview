//! API symbol links shared by inline prose code, Rust code blocks, and signatures: a link to the
//! symbol's `/docs/api/...` page wrapped in an inline `nativeview_ui::HoverCard` quick-doc card
//! (kind badge, qualified path, highlighted signature, summary).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_mdx::{ApiItemKind, ApiMemberKind, ResolvedApiLink};
use nativeview_reactive::CopyProp;
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, BoxShadow, Display, FlexWrap, OverflowWrap, TextDecoration};
use nativeview_ui::{
    HoverCard, Placement, Theme, link_href_modifier, use_theme, with_subtle_nav_states,
};
use nativeview_view::{AnyView, AriaProps, Node, Prop, Text};

use crate::api_view::{ApiKindBadge, ApiSignatureView};
use crate::render::{focusable_mod, html_data_attrs};
use crate::route::DocsRoute;
use crate::state::{DocsAppState, DocsState, navigate_to_target};
use crate::tokens::press_ms;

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
    /// Quiet inline prose monospace symbol with a subtle bottom hairline at rest.
    Chip(CopyProp<u32>),
    /// Code token: keeps its syntax color and box (zero layout shift), underlines on hover.
    Token,
}

/// Link to `symbol` around `label`; with `quick_doc`, hovering opens the symbol's quick-doc card
/// (off inside a card's own signature, so cards never nest).
pub(crate) fn api_symbol_link(
    state: DocsState,
    symbol: ApiSymbol,
    label: AnyView,
    style: SymbolStyle,
    quick_doc: bool,
) -> AnyView {
    let route = symbol.target.clone();
    let anchor = symbol.anchor.clone();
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
        .on_press(move |_| navigate_to_target(state, Some(route.clone()), anchor.clone()))
        .child(label);
    if !quick_doc {
        return AnyView::new(link);
    }
    AnyView::new(
        HoverCard::new(AnyView::new(link))
            .inline(true)
            .placement(Placement::BottomStart)
            .children(move || quick_doc_card(state, symbol.clone())),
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
        let link = theme.text.link;
        TypedStyle::new()
            .display(Display::Inline)
            .font_size(chip_font_size(size.get()))
            .font_family(theme.typography.code.family.css())
            .color(theme.text.primary)
            .on_hover_with(|p| p.color(link))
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
        SymbolStyle::Chip(font_size) => {
            let link = theme.text.link;
            let hairline = theme.border.strong;
            with_subtle_nav_states(
                TypedStyle::new()
                    .display(Display::Inline)
                    .font_size(chip_font_size(font_size.get()))
                    .font_family(theme.typography.code.family.css())
                    .color(theme.text.primary)
                    .padding_xy(3.0, 1.0)
                    .radius(3.0)
                    .bg(ColorRgba::TRANSPARENT)
                    .box_shadows([BoxShadow::new(0.0, -1.0, 0.0, hairline.into()).inset()])
                    .transition_colors()
                    .duration_ms(press_ms(theme))
                    .ease_out(),
                theme,
                false,
            )
            .on_hover_with(|p| p.color(link).text_decoration(TextDecoration::UNDERLINE))
        }
        SymbolStyle::Token => with_subtle_nav_states(
            TypedStyle::new().display(Display::Inline).radius(2.0),
            theme,
            false,
        )
        .on_hover_with(|p| p.text_decoration(TextDecoration::UNDERLINE)),
    }
}

/// Quick-doc card: kind badge + qualified path, signature, summary, and an "open" link.
fn quick_doc_card(state: DocsState, symbol: ApiSymbol) -> AnyView {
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
                .line_height_ratio(1.45)
        })
    });
    let open = Node::new()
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
                .with(link_href_modifier(href))
                .on_press(move |_| navigate_to_target(state, Some(target.clone()), anchor.clone()))
                .child(Text("Open API reference →").style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .font_family(theme.typography.ui.family.css())
                        .font_weight(600)
                        .color(theme.text.link)
                })),
        );
    // Fills the hover card's content box (its `max-w` bounds the width).
    AnyView::new(
        Node::new()
            .test_id("docs-api-hovercard")
            .style(
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_col()
                    .gap(8.0),
            )
            .child(header)
            .child(
                ApiSignatureView::new(signature)
                    .compact(true)
                    .quick_doc(false),
            )
            .child(summary)
            .child(open),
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
    use nativeview_abi::ColorRgba;
    use nativeview_reactive::{CopyProp, ReactiveRuntime};
    use nativeview_ui::{AppBrand, Polarity, Theme};

    use super::{SymbolStyle, symbol_style};

    #[test]
    fn chip_symbol_style_is_quiet_inline_monospace_with_bottom_hairline() {
        let rt = ReactiveRuntime::new();
        let _guard = rt.enter();
        let size = CopyProp::from_static(16u32);
        for polarity in [Polarity::Light, Polarity::Dark] {
            let theme = Theme::preset(polarity, AppBrand::Docs);
            let style = symbol_style(&theme, SymbolStyle::Chip(size));
            assert_eq!(style.style().background, ColorRgba::TRANSPARENT, "{polarity:?}: no blue box fill");
            assert_eq!(style.style().border_width, 0.0, "{polarity:?}: no loud border box");
            assert_eq!(style.style().text_color, theme.text.primary, "{polarity:?}: quiet primary ink at rest");
            let shadows = style.box_shadows.as_ref().expect("bottom hairline inset shadow");
            assert_eq!(shadows.len(), 1);
            assert!(shadows[0].inset && shadows[0].offset_y < 0.0, "{polarity:?}: inset bottom hairline");
        }
    }
}
