//! Reusable cross-platform [`PlatformShowcase`] primitive for flipping between a live interactive
//! demo and real per-platform OS captures (`macOS`, `iOS`, `Android`, `Windows`, `Linux`, `Web`,
//! `Skia`, `TUI`) in Dark and Light mode.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Display, FlexWrap, Overflow};
use nativeview_ui::{Image, ImageFit, ImageSrc, Separator, use_theme};
use nativeview_view::{AnyView, AriaProps, Match, ModifierList, Node, Prop, Text, View, component};

use crate::config::DocsSiteConfig;
use crate::hooks::try_use_docs_state;
use crate::primitives::tabs::{TabIndicator, TabItem, TabView};
use crate::render::html_data_attrs;
use crate::state::{DemoCaptureEntry, DemoManifest, DemoPlatform};
use crate::tokens::{card_radius, surface, text};

/// MDX tag name for [`PlatformShowcase`] (`<PlatformShowcase demo="..." title="..." />`).
pub const PLATFORM_SHOWCASE_TAG: &str = "PlatformShowcase";

/// Active selection inside [`PlatformShowcase`] or an [`crate::InteractiveStage`] with captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowcaseTab {
    /// Interactive live preview slot.
    Live,
    /// Captured OS screenshot for a specific [`DemoPlatform`].
    Platform(DemoPlatform),
}

impl ShowcaseTab {
    /// Stable lowercase slug used in test IDs and data attributes (`"live"` or platform slug).
    #[inline]
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Platform(p) => p.slug(),
        }
    }
}

/// Resolved tab bar + reactive body parts shared between [`PlatformShowcase`] and
/// [`crate::InteractiveStage`].
pub(crate) struct ShowcaseParts {
    pub tab_list: Node,
    pub body: Node,
}

/// Builds the segmented platform selector (`role="tablist"`) and reactive body (`live_slot` kept
/// alive when hidden + themed `<Image>` frame when a platform tab is selected).
///
/// Returns `None` when `entries` is empty so callers omit all switcher chrome with zero overhead.
pub(crate) fn build_showcase_parts(
    id_prefix: String,
    demo_id: String,
    title: String,
    config: DocsSiteConfig,
    entries: Vec<DemoCaptureEntry>,
    live_slot: Option<AnyView>,
) -> Option<ShowcaseParts> {
    if entries.is_empty() {
        return None;
    }

    let has_live = live_slot.is_some();
    let initial = if has_live {
        ShowcaseTab::Live
    } else {
        ShowcaseTab::Platform(entries[0].platform)
    };
    let active = LocalSignal::new(initial);

    let mut items = Vec::with_capacity(entries.len() + usize::from(has_live));
    if has_live {
        items.push(TabItem::new(ShowcaseTab::Live, "Live"));
    }
    for entry in &entries {
        items.push(TabItem::new(
            ShowcaseTab::Platform(entry.platform),
            entry.platform.label(),
        ));
    }

    let tab_view = TabView::bound(
        id_prefix.clone(),
        format!("{title} platforms"),
        items,
        active,
    )
    .indicator(TabIndicator::Segment);
    let tab_list = tab_view.tab_list();

    let live_container = live_slot.map(|slot| {
        Node::new()
            .test_id(format!("{id_prefix}-live"))
            .style(move || {
                let st = TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_col();
                if active.get() == ShowcaseTab::Live {
                    st
                } else {
                    st.display(Display::None)
                }
            })
            .child(slot)
    });

    let panel_id = format!("{id_prefix}-panel");
    let entries_rc: Arc<[DemoCaptureEntry]> = Arc::from(entries);
    let screenshot_panel = Match::new(
        move || active.get(),
        move |tab: &ShowcaseTab| match *tab {
            ShowcaseTab::Live => AnyView::new(()),
            ShowcaseTab::Platform(platform) => {
                let Some(entry) = entries_rc.iter().find(|e| e.platform == platform).cloned()
                else {
                    return AnyView::new(());
                };
                AnyView::new(platform_capture_view(
                    id_prefix.clone(),
                    panel_id.clone(),
                    demo_id.clone(),
                    title.clone(),
                    config.clone(),
                    entry,
                ))
            }
        },
    );

    let body = Node::new()
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col())
        .child(live_container)
        .child(screenshot_panel);

    Some(ShowcaseParts { tab_list, body })
}

fn platform_capture_view(
    id_prefix: String,
    panel_id: String,
    demo_id: String,
    title: String,
    config: DocsSiteConfig,
    entry: DemoCaptureEntry,
) -> Node {
    let platform = entry.platform;
    let alt_text = format!("{title} on {} ({})", platform.label(), platform.engine_subtitle());
    let entry_for_src = entry.clone();
    let cfg_for_src = config.clone();
    let src_prop = Prop::Derived(Box::new(move || {
        let is_dark = use_theme().is_dark();
        let url = entry_for_src
            .resolve_href(&cfg_for_src, is_dark)
            .unwrap_or_default();
        ImageSrc::from(url)
    }));

    let mut img_mods = ModifierList::new();
    img_mods.push(html_data_attrs(vec![
        ("demo".to_owned(), demo_id.clone()),
        ("platform".to_owned(), platform.slug().to_owned()),
        ("loading".to_owned(), "lazy".to_owned()),
    ]));

    let mut image = Image::new(src_prop)
        .alt(alt_text.clone())
        .fit(ImageFit::Contain)
        .accessibility_label(alt_text)
        .test_id(format!("{id_prefix}-img"))
        .with(img_mods)
        .nv_style(move || {
            let theme = use_theme();
            Some(
                TypedStyle::new()
                    .width_pct(100.0)
                    .max_width_pct(100.0)
                    .radius(theme.radius.sm),
            )
        });

    if let Ok(w) = u16::try_from(entry.width)
        && w > 0
    {
        image = image.intrinsic_width(w);
    }
    if let Ok(h) = u16::try_from(entry.height)
        && h > 0
    {
        image = image.intrinsic_height(h);
    }

    let caption = Node::new()
        .test_id(format!("{id_prefix}-caption"))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(14.0, 8.0)
                .bg(surface::sidebar(&theme))
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .gap(6.0),
                )
                .child(Text(platform.label()).style(|| {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 600, theme.text.primary)
                }))
                .child(Text("\u{00b7}").style(|| {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 500, theme.text.tertiary)
                }))
                .child(Text(platform.engine_subtitle()).style(|| {
                    let theme = use_theme();
                    text(theme.typography.caption.size, 500, theme.text.secondary)
                })),
        )
        .child(
            Text(move || {
                if use_theme().is_dark() {
                    "Dark"
                } else {
                    "Light"
                }
            })
            .test_id(format!("{id_prefix}-theme-label"))
            .style(|| {
                let theme = use_theme();
                text(theme.typography.caption.size, 500, theme.text.tertiary)
            }),
        );

    Node::new()
        .test_id(panel_id.clone())
        .debug_id(panel_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::TabPanel)
                .labelled_by(format!("{id_prefix}-tab-{}", platform.slug())),
        )
        .with(html_data_attrs(vec![
            ("demo".to_owned(), demo_id),
            ("platform".to_owned(), platform.slug().to_owned()),
        ]))
        .style(TypedStyle::new().width_pct(100.0).min_width_px(0.0).flex_col())
        .child(
            Node::new()
                .style(|| {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .min_width_px(0.0)
                        .flex_col()
                        .align_items(FlexAlign::Center)
                        .padding(12.0)
                        .bg(theme.surface.canvas)
                })
                .child(image),
        )
        .child(Separator::new())
        .child(caption)
}

/// Reusable domain-neutral showcase switching between an optional live interactive preview and
/// real per-platform OS captures from [`DemoManifest`].
///
/// - When `live_slot` is `Some` and captures exist, starts on **`Live`** with a segmented platform
///   selector (`Live | macOS | iOS | ...`).
/// - When `live_slot` is `Some` and no captures exist, renders `live_slot` directly with zero
///   extra chrome.
/// - When `live_slot` is `None` and captures exist, starts on the first captured platform and
///   switches `-dark` / `-light` screenshot URLs automatically with the active docs theme.
/// - When `live_slot` is `None` and no captures exist, renders nothing (never emits broken `<img>`
///   tags).
#[component]
pub fn PlatformShowcase(
    /// Canonical demo identifier matching keys in [`DemoManifest`] (e.g. `"camera"`, `"studio"`).
    demo_id: String,
    /// Optional interactive live preview slot displayed under the `"Live"` tab.
    #[prop(default)]
    live_slot: Option<AnyView>,
    /// Optional title displayed in the showcase header bar.
    #[prop(default)]
    title: Option<String>,
    /// Optional explicit [`DocsSiteConfig`]; defaults to the ambient [`crate::DocsState`] config.
    #[prop(default)]
    config: Option<DocsSiteConfig>,
    /// Optional explicit [`DemoManifest`]; defaults to `config.demo_manifest`.
    #[prop(default)]
    manifest: Option<Arc<DemoManifest>>,
    /// When `true`, omits the outer card border so it embeds cleanly inside an existing card.
    #[prop(default)]
    frameless: bool,
) -> impl View {
    let resolved_config = config
        .or_else(|| try_use_docs_state().map(|s| s.config()))
        .unwrap_or_default();
    let resolved_manifest = manifest.unwrap_or_else(|| Arc::clone(&resolved_config.demo_manifest));
    let entries: Vec<DemoCaptureEntry> = resolved_manifest
        .entries_for(&demo_id)
        .iter()
        .filter(|e| e.has_any_capture())
        .cloned()
        .collect();

    if entries.is_empty() {
        return match live_slot {
            Some(slot) => slot,
            None => AnyView::new(()),
        };
    }

    let id_prefix = format!("docs-platform-showcase-{demo_id}");
    let display_title = title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| demo_id.clone(), str::to_owned);

    let Some(parts) = build_showcase_parts(
        id_prefix.clone(),
        demo_id.clone(),
        display_title.clone(),
        resolved_config,
        entries,
        live_slot,
    ) else {
        return AnyView::new(());
    };

    let header = Node::new()
        .test_id(format!("{id_prefix}-header"))
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(14.0, 9.0),
        )
        .child(title.filter(|t| !t.trim().is_empty()).map(|t| {
            Text(t).style(|| {
                let theme = use_theme();
                text(theme.typography.ui.size, 600, theme.text.primary)
            })
        }))
        .child(parts.tab_list);

    let root = Node::new()
        .test_id(id_prefix)
        .aria(AriaProps::new().role(AriaRole::Region).label(display_title))
        .with(html_data_attrs(vec![("demo".to_owned(), demo_id)]))
        .style(move || {
            let theme = use_theme();
            let base = TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col()
                .radius(card_radius(&theme))
                .bg(surface::elevated(&theme))
                .overflow_mode(Overflow::Hidden);
            if frameless {
                base.border(1.0, theme.border.subtle)
            } else {
                base.border(1.0, theme.border.default)
            }
        })
        .child(header)
        .child(Separator::new())
        .child(parts.body);

    AnyView::new(root)
}
