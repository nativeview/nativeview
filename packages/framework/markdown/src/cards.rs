//! Card grid shared by `:::cards`, `<Cards cols={n}>`, and a standalone `<Card>`: a CSS Grid of
//! `cols` equal tracks that collapses to one column below `768pt`.

use nativeview_abi::FlexAlign;
use nativeview_mdx::CardItem;
use nativeview_style::TypedStyle;
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack, GridTrackUnit};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaRole, CursorKind, OverflowWrap};
use nativeview_tables::StylePatchExt;
use nativeview_ui::{hover_bg, link_href_modifier, use_theme};
use nativeview_view::{component, AnyView, AriaProps, Node, Text, View};

use crate::blocks::tasks::task_offsets;
use crate::blocks::BlocksView;
use crate::host::{resolve_safe_link, test_id_prefix, try_use_markdown_host_context};
use crate::html::{focusable_mod, html_hard_nav_mod, on_enter};
use crate::view::dispatch_markdown_link;

/// Column count used when `<Cards>` / `:::cards` sets none.
pub const DEFAULT_CARD_COLUMNS: u8 = 2;
/// Largest supported column count; larger requests clamp to it.
pub const MAX_CARD_COLUMNS: u8 = 4;

/// Clamps a requested column count into `1..=MAX_CARD_COLUMNS` (`None` -> [`DEFAULT_CARD_COLUMNS`]).
pub fn card_columns(requested: Option<i64>) -> u8 {
    requested.map_or(DEFAULT_CARD_COLUMNS, |n| {
        u8::try_from(n.clamp(1, i64::from(MAX_CARD_COLUMNS))).unwrap_or(DEFAULT_CARD_COLUMNS)
    })
}

/// Splits a trailing crate tag off a card title: `"Button (nativeview-button)"` ->
/// `("Button", Some("nativeview-button"))`. Only a lowercase crate-like identifier containing
/// `-` or `_` counts as a tag, so prose parentheticals such as `"(Beta)"` stay in the title.
pub fn split_crate_tag(title: &str) -> (&str, Option<&str>) {
    let trimmed = title.trim_end();
    let Some(body) = trimmed.strip_suffix(')') else {
        return (title, None);
    };
    let Some(open) = body.rfind(" (") else {
        return (title, None);
    };
    let tag = &body[open + 2..];
    let crate_like = tag.contains(['-', '_'])
        && tag.starts_with(|c: char| c.is_ascii_lowercase())
        && tag
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    let head = body[..open].trim_end();
    if crate_like && !head.is_empty() {
        (head, Some(tag))
    } else {
        (title, None)
    }
}

fn equal_tracks(cols: u8) -> Vec<GridTrack> {
    // `minmax(0, 1fr)` keeps long words or code from widening one track past its share.
    vec![GridTrack::Repeat(
        u16::from(cols.max(1)),
        GridSingleTrack::MinMax(GridTrackUnit::Px(0.0), GridTrackUnit::Fr(1.0)),
    )]
}

/// Responsive cards grid shared by `:::cards`, `<Cards>`, and `<Card>`.
///
/// A card `href` with an unsafe scheme (`javascript:`, `vbscript:`, non-raster `data:`), raw or
/// host-rewritten, renders a non-interactive card region without a link target.
#[component]
pub fn CardsGridView(
    /// Card items to display.
    items: Vec<CardItem>,
    /// Stable scope key for test IDs.
    scope_key: String,
    /// Grid column count on viewports `>= 768pt` (clamped to `1..=4`).
    #[prop(default = DEFAULT_CARD_COLUMNS)]
    cols: u8,
    /// Task checkboxes rendered before these cards in document order.
    #[prop(default)]
    task_base: usize,
) -> impl View {
    let host = try_use_markdown_host_context();
    let prefix = test_id_prefix();
    let bases = task_offsets(task_base, items.iter().map(|i| i.blocks.as_slice()));
    let cols = cols.clamp(1, MAX_CARD_COLUMNS);

    let grid_style = TypedStyle::new()
        .width_pct(100.0)
        .display_grid()
        .grid_cols(equal_tracks(cols))
        .gap(12.0)
        .at_with(MediaQuery::max_width(767), |p| p.grid_cols(equal_tracks(1)));

    let card_views: Vec<AnyView> = items
        .into_iter()
        .zip(bases)
        .enumerate()
        .map(|(idx, (card, base))| {
            let link = card
                .href
                .and_then(|raw| resolve_safe_link(host.as_ref(), &raw).map(|r| (raw, r)));
            let has_href = link.is_some();
            let (title, crate_tag) = split_crate_tag(&card.title);
            let (title, crate_tag) = (title.to_owned(), crate_tag.map(str::to_owned));

            let icon_view = card.icon.map(|icon_txt| {
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_px(28.0)
                            .height_px(28.0)
                            .flex_shrink(0.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(nativeview_abi::FlexJustify::Center)
                            .radius(7.0)
                            .bg(theme.status.accent.subtle)
                    })
                    .child(Text(icon_txt).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.label.size)
                            .color(theme.status.accent.text)
                    }))
            });
            let arrow_view = has_href.then(|| {
                Text("→").style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_shrink(0.0)
                        .font_size(theme.typography.ui.size)
                        .color(theme.text.tertiary)
                })
            });
            let tag_view = crate_tag.map(|tag| {
                Node::new()
                    .style(TypedStyle::new().flex_row())
                    .child(Text(tag).style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .padding_xy(6.0, 1.0)
                            .radius(5.0)
                            .bg(theme.surface.subtle)
                            .border(1.0, theme.border.subtle)
                            .font_family(theme.typography.code.family.css())
                            .font_size(theme.typography.caption.size)
                            .color(theme.text.secondary)
                    }))
            });
            let desc_view = card.description.map(|desc| {
                Text(desc).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .line_height_ratio(1.5)
                        .color(theme.text.secondary)
                })
            });
            let blocks_view = (!card.blocks.is_empty()).then(|| {
                BlocksView::new(card.blocks, format!("{scope_key}-card-{idx}")).task_base(base)
            });

            let node = Node::new()
                .test_id(format!("{prefix}-card-{scope_key}-{idx}"))
                .aria(AriaProps::new().role(if has_href {
                    AriaRole::Link
                } else {
                    AriaRole::Region
                }))
                .style(move || {
                    let theme = use_theme();
                    let card = TypedStyle::new()
                        .min_width_px(0.0)
                        .flex_col()
                        .gap(8.0)
                        .padding(16.0)
                        .radius(12.0)
                        .bg(theme.surface.base)
                        .border(1.0, theme.border.default);
                    if !has_href {
                        return card;
                    }
                    let hover = hover_bg(&theme, theme.surface.base);
                    let (strong, focus) = (theme.border.strong, theme.border.focus);
                    card.cursor(CursorKind::Pointer)
                        .transition_all()
                        .duration_ms(160)
                        .ease_out()
                        .on_hover_with(|p| p.bg(hover).border_color(strong))
                        .on_active_with(|p| p.scale(0.98))
                        .on_focus_visible_with(|p| p.outline(2.0, focus).outline_offset(2.0))
                })
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(10.0),
                        )
                        .child(icon_view)
                        .child(Text(title).style(move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .flex_grow(1.0)
                                .min_width_px(0.0)
                                .overflow_wrap(OverflowWrap::Anywhere)
                                .font_size(theme.typography.body.size)
                                .font_weight(600)
                                .color(theme.text.primary)
                        }))
                        .child(arrow_view),
                )
                .child(tag_view)
                .child(desc_view)
                .child(blocks_view);

            let Some((raw, resolved)) = link else {
                return AnyView::new(node);
            };
            let card_host = host.clone();
            let href = resolved.href.clone();
            let activate = move || dispatch_markdown_link(card_host.as_ref(), &raw, &href);
            let press = activate.clone();
            let node = node
                .with(focusable_mod())
                .with(link_href_modifier(resolved.href))
                .with(html_hard_nav_mod(resolved.is_hard_nav))
                .on_press(move |_| press());
            AnyView::new(on_enter(node, activate))
        })
        .collect();

    Node::new()
        .test_id(format!("{prefix}-cards-{scope_key}"))
        .style(grid_style)
        .children(card_views)
}

#[cfg(test)]
mod tests {
    use super::{card_columns, split_crate_tag};

    #[test]
    fn crate_tags_split_only_for_crate_like_parentheticals() {
        assert_eq!(
            split_crate_tag("Button & Pressable (nativeview-button)"),
            ("Button & Pressable", Some("nativeview-button"))
        );
        assert_eq!(split_crate_tag("Store (my_crate) "), ("Store", Some("my_crate")));
        for plain in ["Charts (Beta)", "Plain", "(nativeview-x)", "Odd (nv x-y)", "A (Nv-ui)", "B ()"] {
            assert_eq!(split_crate_tag(plain), (plain, None), "{plain}");
        }
    }

    #[test]
    fn columns_default_to_two_and_clamp_to_one_through_four() {
        assert_eq!(card_columns(None), 2);
        assert_eq!(card_columns(Some(0)), 1);
        assert_eq!(card_columns(Some(3)), 3);
        assert_eq!(card_columns(Some(9)), 4);
        assert_eq!(card_columns(Some(-2)), 1);
    }
}
