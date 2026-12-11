//! A crate's authoritative rustdoc (`//!` summary + public items grouped by kind) read from the
//! embedded API index (`api.nv-api`), and [`CrateApiSection`], which renders it inside any page.

use nativeview_abi::FlexAlign;
use nativeview_mdx::{ApiIndex, ApiItemKind};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{link_href_modifier, use_theme, with_subtle_nav_states, Separator};
use nativeview_view::{component, AnyView, AriaProps, Match, Node, Text, View};

use crate::api_view::{api_kind_tone, ApiKindBadge};
use crate::render::{focusable_mod, html_data_attrs};
use crate::route::DocsRoute;
use crate::state::{navigate_to, use_docs_state, DocsState};
use crate::tokens::{row_radius, text};

/// One public item of a [`CrateDoc`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateItemDoc {
    /// Item kind.
    pub kind: ApiItemKind,
    /// Name relative to the crate root (`module::Item`, `view!`).
    pub name: String,
    /// Formatted Rust signature.
    pub signature: String,
    /// First sentence of the item's `///` docs.
    pub summary: String,
    /// Content route of the item's API page (`/api/<crate>/<kind>.<Item>`).
    pub route: String,
}

/// Public items of one [`ApiItemKind`], sorted by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateItemGroup {
    /// Shared kind of every item.
    pub kind: ApiItemKind,
    /// Items sorted by [`CrateItemDoc::name`].
    pub items: Vec<CrateItemDoc>,
}

/// A crate's rustdoc as indexed in `api.nv-api`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateDoc {
    /// Cargo package name (`nativeview-camera`).
    pub name: String,
    /// Rust library name (`nativeview_camera`).
    pub lib_name: String,
    /// Package version.
    pub version: String,
    /// First sentence of the crate-level `//!` docs.
    pub summary: String,
    /// Full crate-level `//!` markdown.
    pub docs: String,
    /// Whether the crate is published on docs.rs.
    pub published: bool,
    /// Non-empty item groups in [`ApiItemKind::ALL`] order (the API page's section order).
    pub groups: Vec<CrateItemGroup>,
}

impl CrateDoc {
    /// Total number of public items across all groups.
    pub fn item_count(&self) -> usize {
        self.groups.iter().map(|g| g.items.len()).sum()
    }
}

/// Queries crate documentation from an [`ApiIndex`].
pub struct CrateDocSource;

impl CrateDocSource {
    /// The [`CrateDoc`] of `crate_name` (package name `nativeview-camera` or library name
    /// `nativeview_camera`), or `None` when the index does not contain it.
    pub fn query(index: &ApiIndex, crate_name: &str) -> Option<CrateDoc> {
        let (crate_idx, krate) = index.crate_by_name(crate_name)?;
        let groups = ApiItemKind::ALL
            .into_iter()
            .filter_map(|kind| {
                let mut items: Vec<CrateItemDoc> = index
                    .items_for_crate(crate_idx)
                    .filter(|it| it.kind == kind)
                    .map(|it| CrateItemDoc {
                        kind,
                        name: if it.module_path.is_empty() {
                            it.display_name()
                        } else {
                            format!("{}::{}", it.module_path, it.display_name())
                        },
                        signature: it.signature.clone(),
                        summary: it.summary.clone(),
                        route: it.route(&krate.name),
                    })
                    .collect();
                items.sort_by(|a, b| a.name.cmp(&b.name));
                (!items.is_empty()).then_some(CrateItemGroup { kind, items })
            })
            .collect();
        Some(CrateDoc {
            name: krate.name.clone(),
            lib_name: krate.lib_name.clone(),
            version: krate.version.clone(),
            summary: krate.summary.clone(),
            docs: krate.docs.clone(),
            published: krate.published,
            groups,
        })
    }

    /// Reactive [`Self::query`] against the mounted docs app's index (tracks index reloads).
    pub fn from_state(state: DocsState, crate_name: &str) -> Option<CrateDoc> {
        Self::query(&state.api_index(), crate_name)
    }
}

fn item_row(state: DocsState, item: CrateItemDoc) -> AnyView {
    let target: DocsRoute = state.config().docs_route_for_content(&item.route);
    let href = state.config().resolve_href(target.as_str());
    let kind = item.kind;
    AnyView::new(
        Node::new()
            .aria(AriaProps::new().role(AriaRole::Link).label(item.name.clone()))
            .with(focusable_mod())
            .with(link_href_modifier(href))
            .style(move || {
                let theme = use_theme();
                with_subtle_nav_states(
                    TypedStyle::new()
                        .width_pct(100.0)
                        .flex_row()
                        .align_items(FlexAlign::FlexStart)
                        .flex_wrap(FlexWrap::Wrap)
                        .padding_xy(10.0, 8.0)
                        .gap(12.0)
                        .radius(row_radius(&theme)),
                    &theme,
                    false,
                )
            })
            .on_press(move |_| navigate_to(state, target.clone()))
            .child(Text(item.name).style(move || {
                let theme = use_theme();
                let (_, _, fg) = api_kind_tone(kind, &theme);
                text(theme.typography.ui.size, 600, fg)
                    .min_width_px(210.0)
                    .font_family(theme.typography.code.family.css())
            }))
            .child(
                Node::new()
                    .style(TypedStyle::new().flex_grow(1.0).min_width_px(0.0))
                    .child(Text(item.summary).style(move || {
                        let theme = use_theme();
                        text(theme.typography.ui.size, 400, theme.text.secondary).line_height_ratio(1.45)
                    })),
            ),
    )
}

/// One kind section (`Structs`, `Traits`, …): a heading with the kind badge and its item rows.
/// `heading_level` 2 registers the `section-<kind>` table-of-contents anchor of API pages.
pub(crate) fn item_group_view(state: DocsState, group: CrateItemGroup, heading_level: u8) -> AnyView {
    let kind = group.kind;
    let rows: Vec<AnyView> = group.items.into_iter().map(|it| item_row(state, it)).collect();
    let count = rows.len();
    let mut heading = Node::new()
        .aria(AriaProps::new().role(AriaRole::Heading).level(heading_level))
        .style(TypedStyle::new().width_pct(100.0).flex_row().align_items(FlexAlign::Center).gap(8.0).padding_top(8.0))
        .child(ApiKindBadge::new(kind))
        .child(Text(kind.plural_label()).style(move || {
            let theme = use_theme();
            let size = if heading_level <= 2 { theme.typography.heading.size } else { theme.typography.title.size };
            text(size, 700, theme.text.primary)
        }))
        .child(Text(count.to_string()).style(move || {
            let theme = use_theme();
            text(theme.typography.caption.size, 500, theme.text.tertiary)
        }));
    if heading_level <= 2 {
        let section_id = format!("section-{}", kind.slug());
        heading = heading.debug_id(section_id.clone()).with(html_data_attrs(vec![("docs-heading-id".to_owned(), section_id)]));
    }
    AnyView::new(
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(8.0))
            .child(heading)
            .child(Separator::new())
            .child(Node::new().style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0)).children(rows)),
    )
}

/// A crate's public API (crate summary + items grouped by kind, each linking to its API page) for
/// use inside any docs page, e.g. a module's overview. Renders nothing until the index contains
/// `crate_name`.
#[component]
pub fn CrateApiSection(crate_name: String) -> impl View {
    let state = use_docs_state();
    let test_id = format!("docs-crate-api-{}", crate_name.replace('_', "-"));
    Match::new(
        move || state.signals.api_index_rev().get(),
        move |_: &u64| -> AnyView {
            let Some(doc) = CrateDocSource::from_state(state, &crate_name) else {
                return AnyView::new(());
            };
            let header = Node::new()
                .style(TypedStyle::new().flex_row().align_items(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(10.0))
                .child(Text(doc.lib_name.clone()).style(move || {
                    let theme = use_theme();
                    text(theme.typography.title.size, 700, theme.text.primary)
                        .font_family(theme.typography.code.family.css())
                }))
                .child(Text(format!("v{}", doc.version)).style(move || {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 500, theme.text.secondary)
                        .font_family(theme.typography.code.family.css())
                }));
            let summary = (!doc.summary.trim().is_empty()).then(|| {
                Text(doc.summary.clone()).style(move || {
                    let theme = use_theme();
                    text(theme.typography.body.size, 400, theme.text.secondary).line_height_ratio(1.55)
                })
            });
            let groups: Vec<AnyView> = doc.groups.into_iter().map(|g| item_group_view(state, g, 3)).collect();
            AnyView::new(
                Node::new()
                    .test_id(test_id.clone())
                    .style(TypedStyle::new().width_pct(100.0).flex_col().gap(12.0))
                    .child(header)
                    .child(summary)
                    .children(groups),
            )
        },
    )
}
