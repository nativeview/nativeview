//! Shared scaffold of every overview tile: per-mode metrics, the module title and crate header,
//! the centred artwork slot, the caption footer, and docs navigation.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::module_zoom_key;
use nativeview_docs::primitives::module::part;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::TextAlign;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Node, Text};

use crate::bento::primitives::{TileGlow, mosaic_tile, with_docs_nav, zoom_part};
use crate::bento::{BentoAccent, BentoMode, BentoPalette};

/// Sizes of one rendering of the overview grid. Artwork is drawn at docs size and multiplied by
/// `art`, so the same tiles fill a docs column, a `1280pt` marketing PNG, and the OG card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Metrics {
    /// Attach `<a href>`, `navigate_to`, and shared-element projection (docs only).
    pub interactive: bool,
    pub gap: f32,
    pub radius: f32,
    pub pad: f32,
    pub rows: [f32; 3],
    pub title: f32,
    pub mono: f32,
    pub caption: f32,
    pub art: f32,
}

impl Metrics {
    const DOCS: Self = Self {
        interactive: true,
        gap: 9.0,
        radius: 20.0,
        pad: 14.0,
        rows: [172.0, 172.0, 212.0],
        title: 16.0,
        mono: 10.5,
        caption: 11.5,
        art: 1.0,
    };
    const MARKETING: Self = Self {
        interactive: false,
        gap: 12.0,
        radius: 26.0,
        pad: 20.0,
        rows: [236.0, 236.0, 292.0],
        title: 21.0,
        mono: 12.5,
        caption: 13.5,
        art: 1.4,
    };
    pub(super) const OG: Self = Self {
        interactive: false,
        gap: 8.0,
        radius: 16.0,
        pad: 11.0,
        rows: [140.0, 140.0, 170.0],
        title: 13.5,
        mono: 9.0,
        caption: 9.5,
        art: 0.8,
    };

    pub(super) const fn for_mode(mode: BentoMode) -> Self {
        match mode {
            BentoMode::DocsEmbedded => Self::DOCS,
            BentoMode::MarketingCard => Self::MARKETING,
            BentoMode::OgSocial => Self::OG,
        }
    }

    /// Scales a docs-size length to this rendering.
    #[inline]
    pub(super) fn px(self, docs_px: f32) -> f32 {
        docs_px * self.art
    }
}

/// Identity, placement, and link target of one overview tile.
pub(super) struct TileSpec {
    pub test_id: &'static str,
    pub title: &'static str,
    pub crate_name: &'static str,
    /// Public docs route the tile opens (`/docs/modules/<slug>`).
    pub route: &'static str,
    /// Accessible link label.
    pub link_label: &'static str,
    /// Zoom source id: the tile's title, crate, and artwork fly into the module page's title,
    /// crate pill, and stage ([`module_zoom_key`]).
    pub zoom_source: &'static str,
    pub accent: BentoAccent,
    pub glow: TileGlow,
    pub cols: (i16, i16),
    pub rows: (i16, i16),
}

/// Builds a tile: header (title, crate, optional `badge`), centred `art`, and `footer`.
pub(super) fn overview_tile(
    spec: &TileSpec,
    m: Metrics,
    badge: Option<AnyView>,
    art: AnyView,
    footer: AnyView,
) -> Node {
    let accent = spec.accent;
    let (title, crate_name, source) = (spec.title, spec.crate_name, spec.zoom_source);
    let header = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_shrink(0.0)
                .flex_row()
                .align_items(FlexAlign::FlexStart)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0),
        )
        .child(
            Node::new()
                .style(TypedStyle::new().flex_col().gap(2.0).min_width_px(0.0))
                .child(zoom_part(source, part::TITLE, true, Text(title).style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, accent);
                    TypedStyle::new()
                        .font_size(m.title)
                        .font_weight(650)
                        .letter_spacing(-0.3)
                        .color(p.ink)
                })))
                .child(zoom_part(source, part::CRATE, true, Text(crate_name).style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, accent);
                    TypedStyle::new()
                        .font_size(m.mono)
                        .font_family(theme.typography.code.family.css())
                        .color(p.ink_subtle)
                }))),
        )
        .children(badge);

    let body = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                // Header, art, and footer keep their content height and the body takes the rest
                // of a grid cell. Stacked (mobile) tiles have auto height, where shrinkable rows
                // collapse under the artwork.
                .flex_grow(1.0)
                .flex_shrink(0.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center),
        )
        .child(zoom_part(source, part::STAGE, false, art));

    let content = Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_grow(1.0)
                .flex_col()
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0),
        )
        .child(header)
        .child(body)
        .child(Node::new().style(TypedStyle::new().width_pct(100.0).flex_shrink(0.0)).child(footer));

    let tile = mosaic_tile(
        spec.test_id,
        spec.accent,
        spec.glow,
        spec.cols,
        spec.rows,
        m.pad,
        m.radius,
        vec![AnyView::new(content)],
    );
    with_docs_nav(
        tile,
        !m.interactive,
        spec.route,
        spec.link_label,
        &module_zoom_key(spec.route.rsplit('/').next().unwrap_or_default()),
        spec.zoom_source,
    )
}

/// Left-aligned muted footer caption.
pub(super) fn caption(text: &'static str, m: Metrics, accent: BentoAccent) -> AnyView {
    AnyView::new(Text(text).style(move || {
        let theme = use_theme();
        let p = BentoPalette::resolve(&theme, accent);
        TypedStyle::new()
            .font_size(m.caption)
            .font_weight(500)
            .text_align(TextAlign::Left)
            .color(p.ink_muted)
    }))
}

/// Small rounded accent pill (`120 Hz`, `ProRAW`) scaled with the tile.
pub(super) fn pill(text: &'static str, m: Metrics, accent: BentoAccent) -> AnyView {
    AnyView::new(
        Node::new()
            .style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, accent);
                TypedStyle::new()
                    .flex_row()
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
                    .padding_xy(m.px(8.0), m.px(3.0))
                    .radius(999.0)
                    .bg(p.accent_soft)
                    .border(1.0, p.accent_border)
            })
            .child(Text(text).style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, accent);
                TypedStyle::new()
                    .font_size(m.px(10.5))
                    .font_weight(650)
                    .color(p.accent)
            })),
    )
}
