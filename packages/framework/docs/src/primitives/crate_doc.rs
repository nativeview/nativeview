//! A crate's authoritative rustdoc (`//!` summary + public items grouped by kind) read from the
//! embedded API index (`api.nv-api`), and the item-group view the API crate pages render.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::FlexAlign;
use nativeview_mdx::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiScope, CompiledPage, compile_document,
};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{use_theme, with_subtle_nav_states, Separator};
use nativeview_view::{AnyView, AriaProps, Node, Text};

use crate::api_view::{ApiKindBadge, api_kind_tone};
use crate::primitives::zoom::DocsLinkExt;
use crate::render::html_data_attrs;
use crate::route::DocsRoute;
use crate::state::DocsState;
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

impl CrateItemDoc {
    /// Row data of `item` in crate `crate_name` (package name).
    pub fn new(item: &ApiItem, crate_name: &str) -> Self {
        Self {
            kind: item.kind,
            name: if item.module_path.is_empty() {
                item.display_name()
            } else {
                format!("{}::{}", item.module_path, item.display_name())
            },
            signature: item.signature.clone(),
            summary: item.summary.clone(),
            route: item.route(crate_name),
        }
    }
}

/// Most items a crate's "Start here" section lists.
const KEY_ITEM_LIMIT: usize = 8;

thread_local! {
    /// Crate docs compiled last: `(route, docs markdown, page)`. The crate page body, its
    /// "Start here" list, and its table of contents share one compile.
    static CRATE_DOCS: RefCell<Option<(String, String, Rc<CompiledPage>)>> =
        const { RefCell::new(None) };
}

/// Crate-level `//!` docs of `krate` compiled as a docs page (`None` when empty).
pub(crate) fn compiled_crate_docs(krate: &ApiCrate) -> Option<Rc<CompiledPage>> {
    if krate.docs.trim().is_empty() {
        return None;
    }
    let route = krate.route();
    CRATE_DOCS.with(|cell| {
        if let Some((r, docs, page)) = cell.borrow().as_ref()
            && *r == route
            && *docs == krate.docs
        {
            return Some(Rc::clone(page));
        }
        let page = Rc::new(compile_document(
            &route,
            "",
            &crate::api_view::normalize_rustdoc_markdown(&krate.docs),
        ));
        *cell.borrow_mut() = Some((route, krate.docs.clone(), Rc::clone(&page)));
        Some(page)
    })
}

/// Indices of a crate's entry points: its items its own crate docs reference most (at most
/// [`KEY_ITEM_LIMIT`]), shared by the crate page's "Start here" section and its table of contents.
pub(crate) fn crate_key_items(index: &ApiIndex, crate_idx: usize) -> Vec<usize> {
    let krate = &index.crates[crate_idx];
    let Some(page) = compiled_crate_docs(krate) else {
        return Vec::new();
    };
    index
        .referenced_items(&page.blocks, &ApiScope::for_crate(Some(&krate.name)))
        .into_iter()
        .filter(|&idx| usize::from(index.items[idx].crate_idx) == crate_idx)
        .take(KEY_ITEM_LIMIT)
        .collect()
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
                    .map(|it| CrateItemDoc::new(it, &krate.name))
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
    let target: DocsRoute = state.with_untracked(|s| s.config.docs_route_for_content(&item.route));
    let kind = item.kind;
    AnyView::new(
        Node::new()
            .docs_link(target, &item.name)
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
                        text(theme.typography.ui.size, 400, theme.text.secondary)
                            .line_height_ratio(1.45)
                    })),
            ),
    )
}

/// One kind section (`Structs`, `Traits`, …): a heading with the kind badge and its item rows.
/// `heading_level` 2 registers the `section-<kind>` table-of-contents anchor of API pages.
pub(crate) fn item_group_view(
    state: DocsState,
    group: CrateItemGroup,
    heading_level: u8,
) -> AnyView {
    let kind = group.kind;
    items_section(
        state,
        Some(kind),
        kind.plural_label(),
        kind.slug(),
        group.items,
        heading_level,
    )
}

/// Titled list of item rows (optional kind badge before `title`, item count after it).
/// `heading_level` 2 registers the `section-<anchor>` table-of-contents anchor of API pages.
pub(crate) fn items_section(
    state: DocsState,
    badge: Option<ApiItemKind>,
    title: &'static str,
    anchor: &str,
    items: Vec<CrateItemDoc>,
    heading_level: u8,
) -> AnyView {
    let rows: Vec<AnyView> = items.into_iter().map(|it| item_row(state, it)).collect();
    let count = rows.len();
    let mut heading = Node::new()
        .aria(
            AriaProps::new()
                .role(AriaRole::Heading)
                .level(heading_level),
        )
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(8.0)
                .padding_top(8.0),
        )
        .child(badge.map(ApiKindBadge::new))
        .child(Text(title).style(move || {
            let theme = use_theme();
            let size = if heading_level <= 2 {
                theme.typography.heading.size
            } else {
                theme.typography.title.size
            };
            text(size, 700, theme.text.primary)
        }))
        .child(Text(count.to_string()).style(move || {
            let theme = use_theme();
            text(theme.typography.caption.size, 500, theme.text.tertiary)
        }));
    if heading_level <= 2 {
        let section_id = format!("section-{anchor}");
        heading = heading
            .debug_id(section_id.clone())
            .with(html_data_attrs(vec![(
                "docs-heading-id".to_owned(),
                section_id,
            )]));
    }
    AnyView::new(
        Node::new()
            .test_id(format!("docs-api-section-{anchor}"))
            .style(TypedStyle::new().width_pct(100.0).flex_col().gap(8.0))
            .child(heading)
            .child(Separator::new())
            .child(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).flex_col().gap(2.0))
                    .children(rows),
            ),
    )
}
