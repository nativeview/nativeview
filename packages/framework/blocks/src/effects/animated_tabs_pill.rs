//! Copy-in motion effect: sliding-pill tabs and segmented selector (`animated-tabs-pill`).
//! Composes `nativeview_ui::{TabsRoot, TabList, TabTrigger, TabPanel, Badge}` with
//! `nativeview_motion::SpringSpec`, controlled or uncontrolled selection, optional per-option
//! badges (such as `"Save $60"`), reduced-motion compliance, and RTL mirroring.

use nativeview_abi::Dimension;
use nativeview_motion::SpringSpec;
use nativeview_reactive::Callback;
use nativeview_style::{tw, SemanticColor, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, PointerEvents};
use nativeview_ui::{
    Badge, BadgeVariant, TabList, TabListVariant, TabPanel, TabTrigger, TabsRoot, TabsSlots,
};
use nativeview_view::{
    component, use_controlled_signal, use_style_env, AnyView, AriaProps, ChildrenFn, Node, OptProp,
    OptTextProp, Prop, Text, View,
};

/// Spring preset driving the active pill transition.
#[must_use]
pub const fn tabs_pill_spring() -> SpringSpec {
    SpringSpec::snappy()
}

/// Computes `(left_pct, width_pct)` for the active sliding pill indicator, mirroring cleanly
/// under RTL layouts (`is_rtl = true`).
#[must_use]
pub fn pill_indicator_bounds(active_index: usize, count: usize, is_rtl: bool) -> (f32, f32) {
    let n = count.max(1);
    let clamped = active_index.min(n - 1);
    let visual_idx = if is_rtl { n - 1 - clamped } else { clamped };
    let width_pct = 100.0 / (n as f32);
    let left_pct = (visual_idx as f32) * width_pct;
    (left_pct, width_pct)
}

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

/// Sliding-pill tab bar and segmented selector built directly on [`TabsRoot`], [`TabList`],
/// [`TabTrigger`], [`TabPanel`], and [`Badge`].
///
/// Works both as a full tabbed panel switcher (when `panels` is non-empty) and as a standalone
/// sliding-pill selector (when `panels` is empty, such as a Monthly / Yearly billing toggle).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn AnimatedTabsPill(
    #[prop(default)] value: OptProp<String>,
    #[prop(default, into)] default_value: String,
    triggers: Vec<PillTab>,
    #[prop(default)] panels: Vec<(String, ChildrenFn)>,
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
        || !triggers.iter().any(|t| !t.disabled && t.value == default_value)
    {
        fallback_value.clone()
    } else {
        default_value
    };
    let active = use_controlled_signal(value, resolved_default.clone(), on_value_change);
    let trigger_values: Vec<String> = triggers.iter().map(|t| t.value.clone()).collect();
    let count = trigger_values.len().max(1);
    let pill_spring = tabs_pill_spring();

    // Always resolve controlled/uncontrolled values against the live trigger list (preferring the
    // first enabled tab) so an invalid external value keeps roving focus reachable.
    let vals_for_root = trigger_values.clone();
    let vals_for_pill = trigger_values.clone();
    let fb_root = fallback_value.clone();
    let fb_pill = fallback_value.clone();
    let effective_active = move |vals: &[String], fallback: &str| -> String {
        let cur = active.get();
        if vals.iter().any(|v| *v == cur) {
            cur
        } else {
            fallback.to_owned()
        }
    };

    let pill = Node::new()
        .data_slot("animated-tabs-pill-indicator")
        .aria(AriaProps::new().hidden(true))
        .class(tw!("rounded-lg border border-border-strong shadow-xs"))
        .style(move || {
            let cur = effective_active(&vals_for_pill, &fb_pill);
            let idx = vals_for_pill.iter().position(|v| *v == cur).unwrap_or(0);
            let env = use_style_env();
            let (left_pct, width_pct) = pill_indicator_bounds(idx, count, env.is_rtl);
            let base = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left(Dimension::Percent(left_pct))
                .width_pct(width_pct)
                .bg_semantic(SemanticColor::Popover)
                .pointer_events(PointerEvents::None);
            if env.reduced_motion {
                base
            } else {
                base.transition_all()
                    .duration_ms((pill_spring.settle_duration_s() * 1000.0).round() as u32)
                    .spring_snappy()
            }
        });

    let mut track = Node::new()
        .data_slot("animated-tabs-pill-track")
        .aria(AriaProps::new().role(AriaRole::Presentation))
        .class(tw!("relative isolate flex-row items-stretch w-full"))
        .child(pill);

    for tab in triggers {
        let tab_value = tab.value.clone();
        let tab_label = tab.label;
        let tab_disabled = tab.disabled;
        let vals_for_tab = trigger_values.clone();
        let fb_tab = fallback_value.clone();
        let is_active = move || effective_active(&vals_for_tab, &fb_tab) == tab_value;
        let is_active_btn = is_active.clone();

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

        track = track.child(
            TabTrigger::builder()
                .value(tab.value)
                .disabled(tab_disabled)
                .class(move || {
                    if is_active_btn() || tab_disabled {
                        tw!("relative z-[1] flex-1 min-w-0 items-center justify-center rounded-lg border-transparent bg-transparent px-3 py-2 hover:bg-transparent")
                    } else {
                        tw!("relative z-[1] flex-1 min-w-0 items-center justify-center rounded-lg border-transparent bg-transparent px-3 py-2 hover:bg-accent/40")
                    }
                })
                .children(AnyView::new(content))
                .build(),
        );
    }

    let list_inner = Node::new()
        .data_slot("animated-tabs-pill-list")
        .aria(AriaProps::new().role(AriaRole::Presentation))
        .class(tw!("flex-row items-center w-full rounded-xl bg-subtle p-1 border border-border"))
        .child(track);

    let tab_list = TabList::builder()
        .variant(TabListVariant::Plain)
        .accessibility_label(accessibility_label)
        .class(tw!("w-full p-0 border-0 bg-transparent"))
        .children(AnyView::new(list_inner))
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
        .slots(TabsSlots {
            trigger: tw!("border-transparent bg-transparent"),
            ..TabsSlots::default()
        })
        .on_change(Callback::new(move |next: String| {
            active.set(next);
        }))
        .children(AnyView::new(body))
        .build()
}
