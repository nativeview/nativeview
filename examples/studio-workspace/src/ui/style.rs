//! Per-view styling recipes and X-Ray inspector overlay for **Aether Studio Workspace**.
//!
//! Layout, semantic colors, radii, and hover/transition rules are expressed declaratively via
//! `class: "..."`, `tw!`, `cn(...)`, and [`StudioControlRecipe`]. Only dynamic X-Ray inspection
//! borders and `LayoutMetrics` self-editing live in [`StudioStyle`].

use nativeview_abi::ColorRgba;
use nativeview_style::{recipe, SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{Accessibility, AriaRole, CursorKind, Interaction, Scroll};
use nativeview_ui::{Theme, use_theme};
use nativeview_view::{Modifier, Prop, table_effect, table_fn};

use crate::theme::{LayoutMetrics, XRayPalette};
use crate::ui::store::use_studio;

recipe! {
    /// Compile-time recipe for compact selectable Studio controls (nav tabs, segment toggles,
    /// and compact action buttons).
    pub(crate) struct StudioControlRecipe {
        slots: { root, label },
        base: {
            root: "flex-col justify-center items-stretch py-0 border transition-colors duration-150",
            label: "text-[11px]",
        },
        variants: {
            active: bool {
                true => {
                    root: "bg-accent border-accent-foreground",
                    label: "text-foreground",
                },
                false => {
                    root: "bg-subtle border-border hover:bg-muted",
                    label: "text-muted-foreground",
                },
            },
            pill: bool {
                true => { root: "rounded-full", },
                false => { root: "rounded-md", },
            },
        },
        default_variants: {
            active: false,
            pill: false,
        },
    }
}

/// Resolves the root [`StyleSpec`] for a selectable Studio control.
#[inline]
pub(crate) fn studio_control_class(active: bool, pill: bool) -> StyleSpec {
    StudioControlRecipe
        .resolve_slots(&StudioControlRecipeProps { active, pill })
        .root
}

/// Resolves the label [`StyleSpec`] for a selectable Studio control.
#[inline]
pub(crate) fn studio_control_label_class(active: bool) -> StyleSpec {
    StudioControlRecipe
        .resolve_slots(&StudioControlRecipeProps {
            active,
            pill: false,
        })
        .label
}

/// Border paint of one structural tier (used for dynamic X-Ray inspection).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Outline {
    pub width: u32,
    pub color: ColorRgba,
}

/// Resolved Studio theme, density/radius [`LayoutMetrics`], and optional X-Ray inspector overlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StudioStyle {
    pub t: Theme,
    pub m: LayoutMetrics,
    xray: Option<XRayPalette>,
}

impl StudioStyle {
    pub fn new(t: Theme, m: LayoutMetrics, xray: bool) -> Self {
        Self {
            t,
            m,
            xray: xray.then(|| XRayPalette::for_theme(&t)),
        }
    }

    pub const fn xray(&self) -> bool {
        self.xray.is_some()
    }

    /// X-Ray border overlay for top-level panes (empty `TypedStyle` when X-Ray is off).
    pub fn xray_panel(&self) -> TypedStyle {
        self.xray
            .map_or_else(TypedStyle::new, |x| TypedStyle::new().border(2.0, x.panel))
    }

    /// X-Ray border overlay for card surfaces (empty `TypedStyle` when X-Ray is off).
    pub fn xray_card(&self) -> TypedStyle {
        self.xray
            .map_or_else(TypedStyle::new, |x| TypedStyle::new().border(2.0, x.card))
    }

    /// X-Ray border overlay for inner rows and headers (empty `TypedStyle` when X-Ray is off).
    pub fn xray_row(&self) -> TypedStyle {
        self.xray
            .map_or_else(TypedStyle::new, |x| TypedStyle::new().border(1.0, x.row))
    }

    /// X-Ray border overlay for interactive controls (empty `TypedStyle` when X-Ray is off).
    pub fn xray_control(&self) -> TypedStyle {
        self.xray
            .map_or_else(TypedStyle::new, |x| TypedStyle::new().border(1.0, x.row))
    }

    /// Inner rows and header strips outline (used by custom tone badges in X-Ray mode).
    pub fn row(&self) -> Outline {
        match self.xray {
            Some(x) => Outline {
                width: 1,
                color: x.row,
            },
            None => Outline {
                width: 0,
                color: ColorRgba::TRANSPARENT,
            },
        }
    }
}

/// Reactive `data-*` attributes written directly via [`table_effect`].
pub(crate) fn data_attrs_effect<const N: usize>(
    f: impl Fn() -> [(&'static str, String); N] + 'static,
) -> impl Modifier {
    let prop = Prop::Derived(Box::new(move || {
        let pairs: Vec<(String, String)> =
            f().into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        nativeview_web_html::DataAttrList::from_pairs(pairs)
    }));
    table_effect(prop, |tx, node, list| {
        tx.edit::<nativeview_web_html::HtmlDataAttrs>(node)
            .entries(Some(list));
    })
}

/// Scroll-container table modifier attaching default [`Scroll`] metadata to a `Node`.
#[inline]
pub(crate) fn scroll_mod() -> impl Modifier {
    table_fn(|tx, node| {
        let _ = tx.edit::<Scroll>(node);
    })
}

/// Pressable interaction + default button ARIA role modifier (override role by chaining `.aria(...)` after).
#[inline]
pub(crate) fn pressable_mod() -> impl Modifier {
    table_fn(|tx, node| {
        tx.edit::<Interaction>(node)
            .cursor(CursorKind::Pointer)
            .focusable(true);
        tx.edit::<Accessibility>(node).role(Some(AriaRole::Button));
    })
}

/// The current [`StudioStyle`]; subscribes the active reactive observer to the theme and the
/// `style` domain (never to the panel toggle or content).
pub(crate) fn use_studio_style() -> StudioStyle {
    let t = use_theme();
    let config = use_studio().style.with(|s| s.config);
    StudioStyle::new(t, LayoutMetrics::from_studio(&config), config.xray)
}
