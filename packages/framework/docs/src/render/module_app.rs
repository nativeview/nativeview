//! `<ModuleDocApp>`: a module's overview page as one app with **Overview · Playground · Guides ·
//! API** tabs, composed from [`TabView`], [`SpanGrid`] + [`SurfaceCard`], [`CrateApiSection`],
//! [`LiveDemoView`], [`ModuleBentoView`], and zoom navigation ([`ZoomNodeExt`]).
//!
//! The Overview panel renders the component's MDX children (server-rendered as the default tab,
//! and the body of the page's `.md` twin). Guides come from the page's nav folder, so a new guide
//! page appears without touching the overview page.

use std::rc::Rc;

use nativeview_island::IslandTrigger;
use nativeview_mdx::{Block, CompiledSite, NavNode, PropValue};
use nativeview_reactive::{create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_ui::use_theme;
use nativeview_view::{component, AnyView, Node, Text, View};

use crate::primitives::{
    CrateApiSection, DocsLinkExt, SpanGrid, SurfaceCard, TabIndicator, TabItem, TabView, ZoomNodeExt,
};
use crate::render::live_demo::{LiveDemoView, ModuleBentoView};
use crate::render::BlocksView;
use crate::state::{use_docs_state, DocsState};
use crate::tokens::text;

/// MDX tag name of [`ModuleDocApp`].
pub const MODULE_DOC_APP_TAG: &str = "ModuleDocApp";

/// [`crate::ZoomHandoff`] destination key of module `id`'s page header. Zoom sources opening the
/// module (e.g. overview tiles) pass it as `dest_key`.
#[must_use]
pub fn module_zoom_key(id: &str) -> String {
    format!("module-{id}")
}

/// One tab of a [`ModuleDocApp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleTab {
    /// Showcase and the page's own content.
    Overview,
    /// The module's live playground.
    Playground,
    /// Cards for every guide page of the module.
    Guides,
    /// The crate's public API from rustdoc.
    Api,
}

impl ModuleTab {
    /// Stable key stored in [`DocsState::active_tab`].
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Playground => "playground",
            Self::Guides => "guides",
            Self::Api => "api",
        }
    }

    /// Visible tab label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Playground => "Playground",
            Self::Guides => "Guides",
            Self::Api => "API",
        }
    }

    /// The tab stored under `key` (unknown keys select [`Self::Overview`]).
    #[must_use]
    pub fn from_key(key: &str) -> Self {
        [Self::Playground, Self::Guides, Self::Api].into_iter().find(|t| t.key() == key).unwrap_or(Self::Overview)
    }
}

/// One guide page of a module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleGuide {
    /// Sidebar title.
    pub title: String,
    /// Frontmatter description.
    pub description: String,
    /// Content route (`/modules/camera/frame-processors`).
    pub route: String,
    /// `<ModuleGuideHero id>` of the page, when it opens with one.
    pub hero: Option<String>,
}

/// Guide pages below `index_route` in `site`'s navigation, in sidebar order: every page of the
/// nav folder whose index page is `index_route` (as the folder link or a listed child), except
/// the index itself.
#[must_use]
pub fn module_guides(site: &CompiledSite, index_route: &str) -> Vec<ModuleGuide> {
    fn find<'a>(items: &'a [NavNode], index_route: &str) -> Option<&'a [NavNode]> {
        items.iter().find_map(|node| {
            let NavNode::Folder { index_route: folder_index, children, .. } = node else {
                return None;
            };
            let owns_index = folder_index.as_deref() == Some(index_route)
                || children.iter().any(|c| matches!(c, NavNode::Page { route, .. } if route == index_route));
            if owns_index { Some(children.as_slice()) } else { find(children, index_route) }
        })
    }
    fn collect(items: &[NavNode], index_route: &str, site: &CompiledSite, out: &mut Vec<ModuleGuide>) {
        for node in items {
            match node {
                NavNode::Page { title, route, .. } if route != index_route => {
                    let Some(page) = site.pages.iter().find(|p| &p.route == route) else { continue };
                    let hero = page.blocks.iter().find_map(|b| match b {
                        Block::Component(c) if c.name == "ModuleGuideHero" => match c.prop("id") {
                            Some(PropValue::String(id)) => Some(id.clone()),
                            _ => None,
                        },
                        _ => None,
                    });
                    out.push(ModuleGuide {
                        title: title.clone(),
                        description: page.description.clone(),
                        route: route.clone(),
                        hero,
                    });
                }
                NavNode::Folder { children, .. } => collect(children, index_route, site, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    if let Some(children) = find(&site.nav.items, index_route) {
        collect(children, index_route, site, &mut out);
    }
    out
}

fn guide_card(state: DocsState, module_id: &str, guide: &ModuleGuide) -> AnyView {
    let route = state.config().docs_route_for_content(&guide.route);
    let slug = guide.route.rsplit('/').next().unwrap_or_default();
    let card = SurfaceCard::new()
        .interactive()
        .node()
        .test_id(format!("module-{module_id}-guide-{slug}"))
        .child(Text(guide.title.clone()).style(|| {
            let theme = use_theme();
            text(theme.typography.ui.size + 1.0, 600, theme.text.primary)
        }))
        .child((!guide.description.is_empty()).then(|| {
            Text(guide.description.clone()).style(|| {
                let theme = use_theme();
                text(theme.typography.label.size, 400, theme.text.secondary).line_height_ratio(1.5)
            })
        }));
    AnyView::new(match &guide.hero {
        Some(hero) => card.zoom_link(route, &guide.title, hero, &format!("module-guide-{hero}")),
        None => card.docs_link(route, &guide.title),
    })
}

/// A module overview page as an app: a header (crate name + tabs), then the selected tab's panel;
/// the app adopts the zoom source recorded for [`module_zoom_key`]`(id)`. The selected tab is kept
/// per module in [`DocsState::active_tab`], so leaving for a guide and coming back restores it.
#[component]
pub fn ModuleDocApp(
    /// Module slug (`camera`), naming test ids and the zoom destination key.
    id: String,
    /// Cargo package documented by the API tab (`nativeview-camera`).
    crate_name: String,
    /// `<ModuleBento>` id shown at the top of the Overview tab.
    showcase: Option<String>,
    /// `<LiveDemo>` id of the Playground tab (the tab is omitted without one).
    playground: Option<String>,
    /// MDX body of the Overview tab.
    children: Vec<Block>,
    /// Scope key prefixing child test ids.
    scope_key: String,
) -> impl View {
    let state = use_docs_state();
    let index_route = state.with_untracked(|s| s.current_page().map(|p| p.route.clone())).unwrap_or_default();
    let guides = Rc::new(state.with_untracked(|s| module_guides(&s.site, &index_route)));

    let mut items = vec![TabItem::new(ModuleTab::Overview, ModuleTab::Overview.label())];
    if playground.is_some() {
        items.push(TabItem::new(ModuleTab::Playground, ModuleTab::Playground.label()));
    }
    if !guides.is_empty() {
        items.push(TabItem::new(ModuleTab::Guides, ModuleTab::Guides.label()).badge(guides.len().to_string()));
    }
    items.push(TabItem::new(ModuleTab::Api, ModuleTab::Api.label()));

    let group = format!("module-app-{id}");
    let select_group = group.clone();
    // "On this page" links target Overview headings: following one shows the Overview tab.
    let (anchor_group, opened_seq) = (group.clone(), state.with_untracked(|s| s.anchor_nav_seq));
    create_effect(move || {
        if state.anchor_nav_seq() != opened_seq {
            untrack(|| state.set_active_tab(anchor_group.clone(), ModuleTab::Overview.key()));
        }
    });
    let children = Rc::new(children);
    let (module_id, api_crate) = (id.clone(), crate_name.clone());
    let tabs = TabView::new(
        format!("module-{id}"),
        format!("{crate_name} sections"),
        items,
        move || ModuleTab::from_key(&state.active_tab(&group, ModuleTab::Overview.key())),
        move |tab: ModuleTab| state.set_active_tab(select_group.clone(), tab.key()),
    )
    .indicator(TabIndicator::Underline)
    .panels(move |tab: &ModuleTab| -> AnyView {
        match tab {
            ModuleTab::Overview => AnyView::new(
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(20.0))
                    .child(showcase.clone().map(|bento| ModuleBentoView::new(bento, IslandTrigger::Visible)))
                    .child(BlocksView::new((*children).clone(), scope_key.clone())),
            ),
            ModuleTab::Playground => AnyView::new(playground.clone().map(|demo| {
                LiveDemoView::new(demo, IslandTrigger::Load, None, None, None, Vec::new(), scope_key.clone())
            })),
            ModuleTab::Guides => AnyView::new(
                SpanGrid::new(2)
                    .gap(12.0)
                    .build(guides.iter().map(|g| guide_card(state, &module_id, g)).collect())
                    .test_id(format!("module-{module_id}-guides")),
            ),
            ModuleTab::Api => AnyView::new(CrateApiSection::new(api_crate.clone())),
        }
    });
    let (list, panel) = tabs.split();

    let header = Node::new()
        .test_id(format!("module-{id}-header"))
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(10.0))
        .child(Text(crate_name).style(|| {
            let theme = use_theme();
            text(theme.typography.label.size, 500, theme.text.secondary).font_family(theme.typography.code.family.css())
        }))
        .child(list);

    // The whole app (not the thin header) is the destination: `ClipMorph` cover-scales the node
    // over the source rect, so a ~12:1 header would fly at ~5× scale behind a tile-sized clip,
    // while the app opens out of the tile at under 1×.
    Node::new()
        .test_id(format!("module-{id}-app"))
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col().gap(20.0))
        .child(header)
        .child(panel)
        .zoom_destination(&module_zoom_key(&id), None)
}
