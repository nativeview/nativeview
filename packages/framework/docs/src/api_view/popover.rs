//! API symbol links shared by inline prose code, code blocks across all SDK languages, and
//! signatures: a link to the symbol's `/docs/api/...` page wrapped in a non-occluding
//! side-anchored `nativeview_ui::HoverCard` quick-help card (kind badge, qualified path,
//! monospace signature, summary, quiet API link).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_mdx::{ApiItemKind, ApiLanguage, ApiMemberKind, ResolvedApiLink};
use nativeview_reactive::{CopyProp, Signal, StoredValue, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{
    AriaRole, CursorKind, Display, FlexWrap, OverflowWrap, TextDecoration, TextDecorationStyle,
};
use nativeview_ui::positioning::PositionOptions;
use nativeview_ui::{
    HoverCard, Placement, Theme, link_href_modifier, use_theme, with_subtle_nav_states,
};
use nativeview_view::{AnyView, AriaProps, Node, Prop, Text};

use crate::api_view::{ApiKindBadge, ApiSignatureView};
use crate::render::{focusable_mod, html_data_attrs_with};
use crate::route::DocsRoute;
use crate::state::{DocsAppState, DocsState, navigate_to_target};

/// Side-anchored quick-help positioning: prefers the right edge of the hovered token and flips
/// left on desktop so code lines directly below stay unobstructed (on narrow viewports the runtime
/// `Overlay` solver uses its standard cross-axis fallback order).
pub(crate) fn quick_help_position_options() -> PositionOptions {
    PositionOptions::new(Placement::RightStart)
        .with_offset(10.0)
        .with_flip(true)
        .with_shift(true)
}

/// A resolved API symbol: what its link targets and its quick-doc card shows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ApiSymbol {
    pub language: ApiLanguage,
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
        let target = s.localized_route_for_content(&link.route);
        let base = s.config.resolve_href(target.as_str());
        let href = match &link.anchor {
            Some(a) => format!("{base}#{a}"),
            None => base,
        };
        Self {
            language: link.item.language,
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
    /// Inline prose code chip (quiet neutral fill, subtle dotted/dashed underline, accent tint on
    /// hover) at the paragraph's font size.
    Chip {
        font_size: CopyProp<u32>,
        /// Uses dashed underline for external/repository links, dotted for internal API links.
        external: bool,
    },
    /// Code token: keeps its syntax color and box (zero layout shift), showing a dotted
    /// (internal API/crate) or dashed (external/std) underline on hover.
    Token { external: bool },
}

/// Link to `symbol` around `label`; with `quick_doc`, hovering opens the side-anchored quick-help
/// card (off inside a card's own signature, so cards never nest). Dismissed cleanly by `Escape`,
/// mouse-leave, press, or route navigation (subscribing only to `active_route`, never to
/// scroll-spy's `active_anchor`).
pub(crate) fn api_symbol_link(
    state: DocsState,
    symbol: ApiSymbol,
    label: AnyView,
    style: SymbolStyle,
    quick_doc: bool,
) -> AnyView {
    let route = symbol.target.clone();
    let anchor = symbol.anchor.clone();
    let symbol_lang = symbol.language;
    let open = quick_doc.then(|| Signal::new(false));

    if let Some(open_sig) = open {
        let last_route = StoredValue::new(untrack(|| state.active_route()));
        create_effect(move || {
            let cur_route = state.active_route();
            let changed = last_route.with_mut(|prev| {
                if *prev != cur_route {
                    *prev = cur_route;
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
        .group()
        .test_id(match style {
            SymbolStyle::Chip { .. } => "docs-inline-api-link",
            SymbolStyle::Token { .. } => "docs-code-api-link",
        })
        .aria(AriaProps::new().role(AriaRole::Link).label(format!(
            "{} — {}",
            symbol.display_path,
            symbol.member_label.unwrap_or(symbol.kind.label())
        )))
        .with(focusable_mod())
        .with(link_href_modifier(symbol.href.clone()))
        .with(html_data_attrs_with({
            let display_path = symbol.display_path.clone();
            move || vec![("api-symbol".to_owned(), display_path)]
        }))
        .style(move || symbol_style(&use_theme(), style))
        .on_press(move |_| {
            if let Some(open_sig) = open {
                let _ = open_sig.try_set(false);
            }
            let target_lang = symbol_lang;
            if state.language() != target_lang {
                state.set_language(target_lang);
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

/// Shared inline code label style for both [`api_inline_code_link`] and repository file links:
/// quiet primary ink with a dotted (internal API) or dashed (external source) underline at rest
/// (visible on both Web and Skia/native paragraphs), transitioning to link accent ink via
/// `.on_group_hover_with` when any part of the link chip is hovered.
pub(crate) fn inline_code_chip_label_style(
    theme: &Theme,
    paragraph_size: u32,
    external: bool,
) -> TypedStyle {
    let hover_fg = theme.text.link;
    let dec_style = if external {
        TextDecorationStyle::Dashed
    } else {
        TextDecorationStyle::Dotted
    };
    TypedStyle::new()
        .display(Display::Inline)
        .font_size(chip_font_size(paragraph_size))
        .font_family(theme.typography.code.family.css())
        .color(theme.text.primary)
        .text_decoration(TextDecoration::UNDERLINE)
        .text_decoration_style(dec_style)
        .on_group_hover_with(|p| p.color(hover_fg).decoration_solid())
}

/// Shared monospace label view for inline API and repository file chips.
pub(crate) fn inline_code_chip_label(code: String, size: CopyProp<u32>, external: bool) -> AnyView {
    AnyView::new(Text(code).style(move || inline_code_chip_label_style(&use_theme(), size.get(), external)))
}

/// Inline prose chip for `code` linking to `symbol`.
pub(crate) fn api_inline_code_link(
    state: DocsState,
    code: String,
    font_size: Prop<u32>,
    symbol: ApiSymbol,
) -> AnyView {
    let size = font_size.into_copy();
    let label = inline_code_chip_label(code, size, false);
    api_symbol_link(
        state,
        symbol,
        label,
        SymbolStyle::Chip {
            font_size: size,
            external: false,
        },
        true,
    )
}

fn chip_font_size(paragraph: u32) -> f32 {
    (paragraph as f32 * 0.9).max(11.0)
}

/// Link style of a symbol; shared with plain (std, crate, repository file) code links.
pub(crate) fn symbol_style(theme: &Theme, style: SymbolStyle) -> TypedStyle {
    match style {
        SymbolStyle::Chip { font_size, external } => {
            let hover_bg = theme.status.accent.subtle;
            let hover_fg = theme.text.link;
            let active_bg = theme.state.active;
            let focus_border = theme.border.focus;
            let dec_style = if external {
                TextDecorationStyle::Dashed
            } else {
                TextDecorationStyle::Dotted
            };
            TypedStyle::new()
                .display(Display::Inline)
                .font_size(chip_font_size(font_size.get()))
                .font_family(theme.typography.code.family.css())
                .color(theme.text.primary)
                .padding_xy(4.0, 1.5)
                .radius(4.0)
                .bg(theme.surface.sunken)
                .text_decoration(TextDecoration::UNDERLINE)
                .text_decoration_style(dec_style)
                .cursor(CursorKind::Pointer)
                .on_hover_with(|p| p.bg(hover_bg).color(hover_fg).decoration_solid())
                .on_active_with(|p| p.bg(active_bg))
                .on_focus_visible_with(|p| p.outline(2.0, focus_border).outline_offset(2.0))
        }
        SymbolStyle::Token { external } => {
            let dec_style = if external {
                TextDecorationStyle::Dashed
            } else {
                TextDecorationStyle::Dotted
            };
            with_subtle_nav_states(
                TypedStyle::new()
                    .display(Display::Inline)
                    .radius(2.0)
                    .text_decoration_style(dec_style),
                theme,
                false,
            )
            .on_hover_with(|p| {
                p.text_decoration(TextDecoration::UNDERLINE)
                    .text_decoration_style(dec_style)
            })
        }
    }
}

/// IDE-grade Quick-Help card: kind badge + qualified path, monospace signature block, concise
/// summary paragraph, hairline divider, and quiet `Open full API →` link.
fn quick_doc_card(state: DocsState, symbol: ApiSymbol, open_sig: Signal<bool>) -> AnyView {
    let ApiSymbol {
        language,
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
        .child(ApiKindBadge::new(kind).label(member_label).language(language))
        .child(qualified_path(&display_path, language.path_sep()));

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
                            let target_lang = language;
                            if state.language() != target_lang {
                                state.set_language(target_lang);
                            }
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
                    .language(language)
                    .compact(true)
                    .quick_doc(false),
            )
            .child(summary)
            .child(footer),
    )
}

/// Qualified path (`nativeview_camera::DirectCameraClient::take_photo` or
/// `ClipboardClient.readText`) wrapping only between segments: each `seg<sep>` is an
/// inline-block (a soft wrap opportunity on both sides), so copying yields the exact path.
fn qualified_path(path: &str, sep: &str) -> Node {
    let mut segments: Vec<String> = Vec::new();
    let mut rest = path;
    while let Some((head, tail)) = rest.split_once(sep) {
        segments.push(format!("{head}{sep}"));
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
    use nativeview_reactive::CopyProp;
    use nativeview_style::{S_BORDER_COLOR, S_BORDER_WIDTH};
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::tables::{
        TextDecoration, TextDecorationStyle, Typography, Visual,
    };
    use nativeview_ui::{Placement, Polarity, Skin, TenantBrand, Theme};

    use super::{
        SymbolStyle, inline_code_chip_label_style, quick_help_position_options, symbol_style,
    };

    #[test]
    fn quick_help_anchors_to_side_with_flip_and_shift() {
        let opts = quick_help_position_options();
        assert_eq!(opts.placement, Placement::RightStart);
        assert!(opts.flip);
        assert!(opts.shift);
        assert!(
            opts.fallback_placements.is_empty(),
            "Overlay drops custom fallback_placements; rely on RightStart + flip + shift"
        );
    }

    #[test]
    fn inline_symbol_chip_has_quiet_neutral_rest_zero_border_and_accent_hover() {
        let rt = nativeview_reactive::ReactiveRuntime::new();
        let _guard = rt.enter();
        for polarity in [
            Polarity::Light,
            Polarity::Dark,
            Polarity::HighContrastLight,
            Polarity::HighContrastDark,
        ] {
            let theme = Theme::preset(polarity, Skin::Precision).with_tenant(TenantBrand::DOCS);
            let chip = symbol_style(
                &theme,
                SymbolStyle::Chip {
                    font_size: CopyProp::from_static(15),
                    external: false,
                },
            );

            // Quiet neutral fill with zero border at rest (never a loud accent pill box).
            assert_eq!(
                chip.style().background,
                theme.surface.sunken,
                "{polarity:?}: chip rest bg must be neutral surface.sunken"
            );
            assert_eq!(
                chip.style_mask().bits() & (S_BORDER_WIDTH | S_BORDER_COLOR),
                0,
                "{polarity:?}: chip must have zero border at rest"
            );
            assert_eq!(
                chip.style().text_color,
                theme.text.primary,
                "{polarity:?}: chip rest ink must be text.primary"
            );
            assert_eq!(
                chip.text_decoration,
                Some(TextDecoration::UNDERLINE),
                "{polarity:?}: chip must stay underlined for both Web and Skia legibility"
            );
            assert_eq!(
                chip.text_ext_value().and_then(|e| e.text_decoration_style),
                Some(TextDecorationStyle::Dotted),
                "{polarity:?}: internal API chip must use dotted underline at rest"
            );

            // Hover applies a gentle accent tint + link color without adding a border.
            let hover = chip
                .style_rules()
                .iter()
                .find(|r| r.predicate == nativeview_tables::rules::RulePredicate::state(InteractionState::HOVER))
                .expect("chip hover rule");
            assert_eq!(
                hover.patch.patch.get_prop(Visual::BACKGROUND).map(ColorRgba::from),
                Some(theme.status.accent.subtle),
                "{polarity:?}: chip hover bg must be subtle accent tint"
            );
            assert_eq!(
                hover.patch.patch.get_prop(Typography::COLOR).map(ColorRgba::from),
                Some(theme.text.link),
                "{polarity:?}: chip hover ink must be text.link"
            );
            assert!(
                hover.patch.patch.get_prop(Visual::BORDER_WIDTH).is_none(),
                "{polarity:?}: chip hover must not add a border"
            );

            // Shared label style (used by both api_inline_code_link and repo_file_link) matches
            // rest color + dotted/dashed underline and highlights on group hover.
            let label = inline_code_chip_label_style(&theme, 15, false);
            assert_eq!(label.style().text_color, theme.text.primary);
            assert_eq!(label.text_decoration, Some(TextDecoration::UNDERLINE));
            assert_eq!(
                label.text_ext_value().and_then(|e| e.text_decoration_style),
                Some(TextDecorationStyle::Dotted)
            );
            let group_hover = label
                .style_rules()
                .iter()
                .find(|r| r.predicate == nativeview_tables::rules::RulePredicate::state(InteractionState::GROUP_HOVER))
                .expect("label group_hover rule");
            assert_eq!(
                group_hover.patch.patch.get_prop(Typography::COLOR).map(ColorRgba::from),
                Some(theme.text.link)
            );

            // Code token links emit dotted (API/crate) and dashed (external/std) hover underlines.
            for (external, expected_style) in [
                (false, TextDecorationStyle::Dotted),
                (true, TextDecorationStyle::Dashed),
            ] {
                let token = symbol_style(&theme, SymbolStyle::Token { external });
                let token_hover = token
                    .style_rules()
                    .iter()
                    .find(|r| r.predicate == nativeview_tables::rules::RulePredicate::state(InteractionState::HOVER))
                    .expect("token hover rule");
                assert_eq!(
                    token_hover.patch.patch.get_prop(Typography::TEXT_DECORATION),
                    Some(TextDecoration::UNDERLINE)
                );
                assert_eq!(
                    token_hover.patch.patch.get_prop(Typography::TEXT_DECORATION_STYLE),
                    Some(expected_style)
                );
            }
        }
    }
}
