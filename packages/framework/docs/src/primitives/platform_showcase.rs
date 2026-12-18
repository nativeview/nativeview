//! Reusable cross-platform [`PlatformShowcase`] primitive for flipping between a live interactive
//! demo and real per-platform OS captures (`macOS`, `iOS`, `Android`, `Windows`, `Linux`, `Web`,
//! `Skia`, `TUI`) in Dark and Light mode.

use std::sync::Arc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, Display, FlexWrap, Overflow};
use nativeview_ui::{Image, ImageFit, ImageSrc, Separator, use_theme};
use nativeview_view::{AnyView, AriaProps, Match, ModifierList, Node, Text, View, component};

use crate::config::DocsSiteConfig;
use crate::hooks::try_use_docs_state;
use crate::primitives::tabs::{TabIndicator, TabItem, TabView};
use crate::render::html_data_attrs_with;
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

/// Optional tab-strip customization for [`build_showcase_parts`].
#[derive(Default)]
pub(crate) struct ShowcaseTabOpts {
    pub active: Option<LocalSignal<ShowcaseTab>>,
    pub compact: bool,
}

fn sanitize_scope_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

/// Builds the segmented platform selector (`role="tablist"`) and reactive body (`live_slot` kept
/// alive when hidden + themed `<Image>` frame when a platform tab is selected).
///
/// Returns `Err(live_slot)` when `entries` is empty so callers never drop `live_slot` and omit
/// all switcher chrome with zero overhead.
pub(crate) fn build_showcase_parts(
    id_prefix: String,
    demo_id: String,
    title: String,
    config: DocsSiteConfig,
    entries: Vec<DemoCaptureEntry>,
    live_slot: Option<AnyView>,
    tab_opts: ShowcaseTabOpts,
) -> Result<ShowcaseParts, Option<AnyView>> {
    let has_live = live_slot.is_some();
    let entries: Vec<DemoCaptureEntry> = if has_live {
        entries
            .into_iter()
            .filter(|e| e.platform != DemoPlatform::Web)
            .collect()
    } else {
        entries
    };
    if entries.is_empty() {
        return Err(live_slot);
    }

    let initial = if has_live {
        ShowcaseTab::Live
    } else {
        ShowcaseTab::Platform(entries[0].platform)
    };
    let active = tab_opts.active.unwrap_or_else(|| LocalSignal::new(initial));

    let live_panel_id = format!("{id_prefix}-live");
    let panel_id = format!("{id_prefix}-panel");

    let mut items = Vec::with_capacity(entries.len() + usize::from(has_live));
    if has_live {
        items.push(TabItem::new(ShowcaseTab::Live, "Live").controls(live_panel_id.clone()));
    }
    for entry in &entries {
        items.push(
            TabItem::new(ShowcaseTab::Platform(entry.platform), entry.platform.label())
                .controls(panel_id.clone()),
        );
    }

    let tab_view = TabView::bound(
        id_prefix.clone(),
        format!("{title} platforms"),
        items,
        active,
    )
    .indicator(TabIndicator::Segment)
    .wrap(true)
    .compact(tab_opts.compact);
    let tab_list = tab_view.tab_list();

    let live_tab_id = format!("{id_prefix}-tab-live");
    let live_container = live_slot.map(|slot| {
        Node::new()
            .test_id(live_panel_id.clone())
            .debug_id(live_panel_id)
            .aria(
                AriaProps::new()
                    .role(AriaRole::TabPanel)
                    .labelled_by(live_tab_id),
            )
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

    Ok(ShowcaseParts { tab_list, body })
}

#[allow(clippy::too_many_arguments)]
fn capture_image_view(
    src_url: String,
    alt_text: String,
    test_id: String,
    demo_id: String,
    platform: DemoPlatform,
    theme_variant: Option<&'static str>,
    width: u32,
    height: u32,
    visible_when_dark: Option<bool>,
) -> AnyView {
    let mut img_mods = ModifierList::new();
    img_mods.push(html_data_attrs_with(move || {
        let mut attrs = vec![
            ("demo".to_owned(), demo_id),
            ("platform".to_owned(), platform.slug().to_owned()),
            ("loading".to_owned(), "lazy".to_owned()),
        ];
        if let Some(variant) = theme_variant {
            attrs.push(("theme-variant".to_owned(), variant.to_owned()));
        }
        attrs
    }));

    let aspect = (width > 0 && height > 0).then_some(width as f32 / height as f32);
    let mut image = Image::new(ImageSrc::from(src_url))
        .alt(alt_text.clone())
        .fit(ImageFit::Contain)
        .accessibility_label(alt_text)
        .test_id(test_id)
        .with(img_mods)
        .nv_style(move || {
            let theme = use_theme();
            let display = match visible_when_dark {
                Some(show_dark) if theme.is_dark() != show_dark => Display::None,
                _ => Display::Block,
            };
            let mut st = TypedStyle::new()
                .width_pct(100.0)
                .height_auto()
                .max_width_pct(100.0)
                .radius(theme.radius.sm)
                .display(display);
            if let Some(ratio) = aspect {
                st = st.aspect_ratio(ratio);
            }
            Some(st)
        });

    if let Ok(w) = u16::try_from(width)
        && w > 0
    {
        image = image.intrinsic_width(w);
    }
    if let Ok(h) = u16::try_from(height)
        && h > 0
    {
        image = image.intrinsic_height(h);
    }
    AnyView::new(image)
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

    let dark_url = entry
        .dark
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|p| config.resolve_asset_href(p))
        .filter(|s| !s.is_empty());
    let light_url = entry
        .light
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|p| config.resolve_asset_href(p))
        .filter(|s| !s.is_empty());

    // When both dark and light captures exist, emit both `<img loading="lazy">` nodes and toggle
    // `Display::Block`/`Display::None` via CSS so SSR appearance overrides (`SsrBaseStyleSnapshot`
    // + `data-theme-variant`) pick the matching image before first paint with zero dark flash on
    // Light OS, zero double download (browsers do not fetch `display:none` lazy images), and 100%
    // structural parity for WASM hydration.
    let image_views: Vec<AnyView> = match (dark_url, light_url) {
        (Some(dark), Some(light)) if dark != light => vec![
            capture_image_view(
                dark,
                alt_text.clone(),
                format!("{id_prefix}-img-dark"),
                demo_id.clone(),
                platform,
                Some("dark"),
                entry.width,
                entry.height,
                Some(true),
            ),
            capture_image_view(
                light,
                alt_text,
                format!("{id_prefix}-img-light"),
                demo_id.clone(),
                platform,
                Some("light"),
                entry.width,
                entry.height,
                Some(false),
            ),
        ],
        (Some(only), _) | (_, Some(only)) => vec![capture_image_view(
            only,
            alt_text,
            format!("{id_prefix}-img"),
            demo_id.clone(),
            platform,
            None,
            entry.width,
            entry.height,
            None,
        )],
        (None, None) => Vec::new(),
    };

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
        .with(html_data_attrs_with(move || {
            vec![
                ("demo".to_owned(), demo_id),
                ("platform".to_owned(), platform.slug().to_owned()),
            ]
        }))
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
                .children(image_views),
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
///   switches `-dark` / `-light` screenshot variants automatically with the active docs theme.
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
    /// When `true`, omits the outer card border, radius, and elevated background so it embeds
    /// cleanly inside an existing card.
    #[prop(default)]
    frameless: bool,
    /// Optional unique scope key (passed automatically by MDX rendering) so duplicate showcases
    /// for the same `demo_id` on one page never collide on DOM `id` or motion `layout_id`.
    #[prop(default)]
    scope_key: Option<String>,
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

    let id_prefix = match scope_key
        .as_deref()
        .map(sanitize_scope_segment)
        .filter(|s| !s.is_empty())
    {
        Some(scope) => format!("docs-platform-showcase-{demo_id}-{scope}"),
        None => format!("docs-platform-showcase-{demo_id}"),
    };
    let display_title = title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| demo_id.clone(), str::to_owned);

    let parts = match build_showcase_parts(
        id_prefix.clone(),
        demo_id.clone(),
        display_title.clone(),
        resolved_config,
        entries,
        live_slot,
        ShowcaseTabOpts::default(),
    ) {
        Ok(parts) => parts,
        Err(Some(slot)) => return slot,
        Err(None) => return AnyView::new(()),
    };

    let header = Node::new()
        .test_id(format!("{id_prefix}-header"))
        .style(move || {
            let base = TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0);
            if frameless {
                base
            } else {
                base.padding_xy(14.0, 9.0)
            }
        })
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
        .with(html_data_attrs_with(move || {
            vec![("demo".to_owned(), demo_id)]
        }))
        .style(move || {
            let theme = use_theme();
            let base = TypedStyle::new()
                .width_pct(100.0)
                .min_width_px(0.0)
                .flex_col();
            if frameless {
                base.gap(10.0)
            } else {
                base.radius(card_radius(&theme))
                    .bg(surface::elevated(&theme))
                    .border(1.0, theme.border.default)
                    .overflow_mode(Overflow::Hidden)
            }
        })
        .child(header)
        .child((!frameless).then(Separator::new))
        .child(parts.body);

    AnyView::new(root)
}
