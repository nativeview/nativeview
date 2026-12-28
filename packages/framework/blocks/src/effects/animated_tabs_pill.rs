//! Copy-in motion effect: sliding-pill tabs and segmented selector (`animated-tabs-pill`).
//! Composes directly over `nativeview_ui::{TabsRoot, TabList, TabTrigger, TabPanel, Badge}` with
//! `TabList::gliding(true)` and `TabList::hover_glide(...)` — backed by the shared
//! `nativeview_primitives::glide` primitive for geometry-agnostic anchor-fill gliding across
//! variable-width tabs, badges, horizontal or vertical layouts, RTL, and reduced motion.

use nativeview_primitives::glide::{GlideFit, GlideMotion};
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_ui::{
    Badge, BadgeVariant, TabList, TabListVariant, TabPanel, TabTrigger, TabsRoot,
};
use nativeview_view::{
    component, use_controlled_signal, AnyView, ChildrenFn, Node, OptProp, OptTextProp, Prop, Text,
    View,
};

/// Option descriptor for [`AnimatedTabsPill`], supporting an optional trailing semantic [`Badge`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PillTab {
    /// Stable tab identifier emitted through `on_value_change`.
    pub value: String,
    /// Visible tab label.
    pub label: String,
    /// Optional trailing badge rendered beside the label (e.g. `"Save $60"`).
    pub badge: Option<String>,
    /// Visual tone for [`Self::badge`] (defaults to [`BadgeVariant::Success`]).
    pub badge_variant: BadgeVariant,
    /// Renders [`Self::badge`] with the quiet subtle surface when `true` (default `true`).
    pub badge_subtle: bool,
    /// Prevents selection of this tab when `true`.
    pub disabled: bool,
}

impl PillTab {
    /// Creates an enabled tab option with `value` and `label`.
    #[must_use]
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            badge: None,
            badge_variant: BadgeVariant::Success,
            badge_subtle: true,
            disabled: false,
        }
    }

    /// Attaches a trailing badge label (for example `"Save $60"` or `"New"`).
    #[must_use]
    pub fn badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Sets the semantic [`BadgeVariant`] used for [`Self::badge`].
    #[must_use]
    pub const fn badge_variant(mut self, variant: BadgeVariant) -> Self {
        self.badge_variant = variant;
        self
    }

    /// Sets whether [`Self::badge`] uses the subtle surface variant.
    #[must_use]
    pub const fn badge_subtle(mut self, subtle: bool) -> Self {
        self.badge_subtle = subtle;
        self
    }

    /// Marks this tab option disabled when `true`.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl From<(String, String)> for PillTab {
    fn from((value, label): (String, String)) -> Self {
        Self::new(value, label)
    }
}

impl From<(&str, &str)> for PillTab {
    fn from((value, label): (&str, &str)) -> Self {
        Self::new(value, label)
    }
}

/// Sliding-pill tab bar and segmented selector composed directly on [`TabsRoot`],
/// [`TabList`] (`gliding: true`), [`TabTrigger`], [`TabPanel`], and [`Badge`].
///
/// Works both as a full tabbed panel switcher (when `panels` is non-empty) and as a standalone
/// sliding-pill selector (when `panels` is empty, such as a Monthly / Yearly billing toggle),
/// gliding smoothly across variable-width tabs with optional magnetic hover highlight.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AnimatedTabsPill(
    #[prop(default)] value: OptProp<String>,
    #[prop(default, into)] default_value: String,
    triggers: Vec<PillTab>,
    #[prop(default)] panels: Vec<(String, ChildrenFn)>,
    #[prop(default = true)] hover_glide: bool,
    #[prop(default)] fit: Prop<GlideFit>,
    #[prop(default)] motion: Prop<GlideMotion>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
) -> impl View {
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();
    let fallback_value = triggers
        .iter()
        .find(|t| !t.disabled)
        .or_else(|| triggers.first())
        .map(|t| t.value.clone())
        .unwrap_or_default();
    let resolved_default = if default_value.is_empty()
        || !triggers
            .iter()
            .any(|t| !t.disabled && t.value == default_value)
    {
        fallback_value.clone()
    } else {
        default_value
    };
    let active = use_controlled_signal(value, resolved_default.clone(), on_value_change);
    let trigger_values: Vec<String> = triggers.iter().map(|t| t.value.clone()).collect();

    let vals_for_root = trigger_values.clone();
    let fb_root = fallback_value.clone();
    let effective_active = move |vals: &[String], fallback: &str| -> String {
        let cur = active.get();
        if vals.iter().any(|v| *v == cur) {
            cur
        } else {
            fallback.to_owned()
        }
    };

    let mut trigger_views: Vec<AnyView> = Vec::with_capacity(triggers.len());
    for tab in triggers {
        let tab_value = tab.value.clone();
        let tab_label = tab.label;
        let tab_disabled = tab.disabled;
        let vals_for_tab = trigger_values.clone();
        let fb_tab = fallback_value.clone();
        let is_active = move || effective_active(&vals_for_tab, &fb_tab) == tab_value;

        let mut content = Node::new()
            .class(tw!("flex-row flex-wrap items-center justify-center gap-1.5 min-w-0"))
            .child(Text(tab_label).class(move || {
                if is_active() {
                    tw!("text-sm font-semibold text-foreground")
                } else {
                    tw!("text-sm font-medium text-muted-foreground")
                }
            }));

        if let Some(badge_text) = tab.badge {
            content = content.child(
                Badge::builder()
                    .label(badge_text)
                    .variant(tab.badge_variant)
                    .subtle(tab.badge_subtle)
                    .role(AriaRole::Presentation)
                    .class(tw!("px-2 py-0.5 rounded-full border-transparent"))
                    .build(),
            );
        }

        trigger_views.push(AnyView::new(
            TabTrigger::builder()
                .value(tab.value)
                .disabled(tab_disabled)
                .class(tw!("flex-1 min-w-0 items-center justify-center rounded-lg px-3 py-2"))
                .children(AnyView::new(content))
                .build(),
        ));
    }

    let tab_list = TabList::builder()
        .variant(TabListVariant::Plain)
        .gliding(true)
        .hover_glide(hover_glide)
        .indicator_fit(fit)
        .glide_motion(motion)
        .accessibility_label(accessibility_label)
        .class(tw!("w-full rounded-xl bg-subtle p-1 border border-border"))
        .children(AnyView::new(trigger_views))
        .build();

    let has_panels = !panels.is_empty();
    let body = if !has_panels {
        Node::new().class(tw!("flex-col w-full")).child(tab_list)
    } else {
        let mut container = Node::new()
            .class(tw!("flex-col gap-3 w-full"))
            .child(tab_list);
        for (val, panel) in panels {
            container = container.child(TabPanel::builder().value(val).children(panel).build());
        }
        container
    };

    TabsRoot::builder()
        .test_id(test_id)
        .has_panels(has_panels)
        .value(move || Some(effective_active(&vals_for_root, &fb_root)))
        .default_value(resolved_default)
        .class(move || tw!("w-full").merge(class.get()))
        .nv_style(nv_style)
        .on_change(Callback::new(move |next: String| {
            active.set(next);
        }))
        .children(AnyView::new(body))
        .build()
}
