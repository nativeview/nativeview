//! Starter block: Conversion-focused pricing card (`pricing-card`).
//!
//! Composes existing engine primitives by universal factorization:
//! `Card` + `AnimatedTabsPill` + `NumberTicker` + `Collapsible(End)` + `Badge` + `Button`.

use std::borrow::Cow;

use nativeview_reactive::{untrack, Callback};
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole, Overflow, PointerEvents};
use nativeview_ui::parts::use_instance_id;
use nativeview_ui::{
    Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card, CardContent, CardDescription,
    CardFooter, CardHeader, CardTitle, CardVariant, Collapsible, CollapsibleSlots,
    CollapsibleTriggerPlacement,
};
use nativeview_view::{
    component, use_controlled_signal, use_style_env, AnyView, AriaProps, ChildrenFn, Node, OptProp,
    OptTextProp, Prop, Show, Text, View,
};

use super::super::effects::animated_tabs_pill::{AnimatedTabsPill, PillTab};
use super::super::effects::number_ticker::{format_ticker_value, NumberTicker};

/// One selectable billing cycle option for [`PricingCard`] (for example Monthly or Yearly).
#[derive(Debug, Clone, PartialEq)]
pub struct BillingCycle {
    /// Stable identifier emitted via `on_cycle_change` and `on_select` (e.g. `"yearly"`).
    pub id: String,
    /// Visible segment tab label (e.g. `"Yearly"`).
    pub label: String,
    /// Numeric price figure per cadence unit (e.g. `19.0`).
    pub amount: f64,
    /// Number of decimal digits displayed by [`NumberTicker`] (default `0`).
    pub decimals: usize,
    /// Currency prefix rendered before the figure (default `"$"`).
    pub currency: String,
    /// Optional non-numeric label replacing currency + ticker (e.g. `"Custom"`, `"Free"`).
    pub custom_price: Option<String>,
    /// Inline cadence suffix beside the figure (e.g. `"per month"`).
    pub cadence: String,
    /// Clear billing disclosure shown directly under the price (no asterisk fine print).
    pub billing_summary: String,
    /// Optional savings badge shown inside the billing selector tab (e.g. `"Save $60"`).
    pub savings_badge: Option<String>,
}

impl BillingCycle {
    /// Creates a numeric billing cycle with default `"$"` currency and `0` decimal places.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        amount: f64,
        cadence: impl Into<String>,
        billing_summary: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            amount,
            decimals: 0,
            currency: "$".to_owned(),
            custom_price: None,
            cadence: cadence.into(),
            billing_summary: billing_summary.into(),
            savings_badge: None,
        }
    }

    /// Creates a non-numeric billing cycle (for example `"Free"` or `"Custom"` enterprise pricing).
    #[must_use]
    pub fn custom(
        id: impl Into<String>,
        label: impl Into<String>,
        custom_price: impl Into<String>,
        billing_summary: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            amount: 0.0,
            decimals: 0,
            currency: String::new(),
            custom_price: Some(custom_price.into()),
            cadence: String::new(),
            billing_summary: billing_summary.into(),
            savings_badge: None,
        }
    }

    /// Sets the currency prefix symbol (e.g. `"$"`, `"€"`, `"£"`).
    #[must_use]
    pub fn currency(mut self, currency: impl Into<String>) -> Self {
        self.currency = currency.into();
        self
    }

    /// Sets the number of decimal digits rendered for [`Self::amount`].
    #[must_use]
    pub const fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals;
        self
    }

    /// Attaches an inline savings badge rendered inside the billing selector tab.
    #[must_use]
    pub fn savings_badge(mut self, badge: impl Into<String>) -> Self {
        self.savings_badge = Some(badge.into());
        self
    }

    /// Formats a single concise screen-reader announcement for this billing cycle.
    #[must_use]
    pub fn live_announcement(&self) -> String {
        let price = match &self.custom_price {
            Some(label) => label.clone(),
            None => format!(
                "{}{}",
                self.currency,
                format_ticker_value(self.amount, self.decimals)
            ),
        };
        let with_cadence = if self.cadence.is_empty() {
            price
        } else {
            format!("{price} {}", self.cadence)
        };
        if self.billing_summary.is_empty() {
            with_cadence
        } else {
            format!("{with_cadence}, {}", self.billing_summary)
        }
    }
}

/// One capability row displayed inside [`PricingCard`]'s feature checklist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PricingFeature {
    /// Concise feature description (e.g. `"Unlimited projects"`).
    pub label: String,
    /// Marks the feature as included (`✓`) vs excluded (`–`) in this tier (default `true`).
    pub included: bool,
}

impl PricingFeature {
    /// Creates an included capability entry (`included = true`).
    #[must_use]
    pub fn included(label: impl Into<String>) -> Self {
        Self { label: label.into(), included: true }
    }

    /// Creates an excluded capability entry (`included = false`).
    #[must_use]
    pub fn excluded(label: impl Into<String>) -> Self {
        Self { label: label.into(), included: false }
    }
}

impl From<&str> for PricingFeature {
    fn from(label: &str) -> Self {
        Self::included(label)
    }
}

impl From<String> for PricingFeature {
    fn from(label: String) -> Self {
        Self::included(label)
    }
}

/// Pure, zero-allocation lookup resolving the active [`BillingCycle`] by `active_id`, falling back
/// to the first cycle when `active_id` does not match any entry.
#[must_use]
pub fn resolve_active_cycle<'a>(
    cycles: &'a [BillingCycle],
    active_id: &str,
) -> Option<&'a BillingCycle> {
    cycles.iter().find(|c| c.id == active_id).or_else(|| cycles.first())
}

/// Pure, zero-allocation split of `features` into `(always_visible, collapsible_overflow)`.
#[must_use]
pub fn partition_features(
    features: &[PricingFeature],
    visible_count: usize,
) -> (&[PricingFeature], &[PricingFeature]) {
    features.split_at(visible_count.min(features.len()))
}

/// Formats the collapsed disclosure prompt with grammatical singular/plural phrasing.
#[must_use]
pub fn format_see_all_features(total_features: usize) -> String {
    if total_features == 1 {
        "See 1 feature".to_owned()
    } else {
        format!("See all {total_features} features")
    }
}

fn feature_row(feature: &PricingFeature) -> Node {
    let (glyph, glyph_cls, label_cls) = if feature.included {
        (
            "✓",
            tw!("text-sm font-bold text-primary shrink-0"),
            tw!("text-sm font-medium text-foreground flex-1 min-w-0 break-words"),
        )
    } else {
        (
            "–",
            tw!("text-sm font-medium text-muted-foreground shrink-0"),
            tw!("text-sm text-muted-foreground flex-1 min-w-0 break-words"),
        )
    };
    Node::new()
        .data_slot("pricing-feature-item")
        .aria(AriaProps::new().role(AriaRole::ListItem))
        .class(tw!("flex-row items-center gap-2.5 min-w-0"))
        .child(Text(glyph).aria(AriaProps::new().hidden(true)).class(glyph_cls))
        .child(Text(feature.label.clone()).class(label_cls))
}

fn feature_list_node(slot: &'static str, items: &[PricingFeature]) -> Node {
    let mut list = Node::new()
        .data_slot(slot)
        .aria(AriaProps::new().role(AriaRole::List))
        .class(tw!("flex-col gap-2.5 min-w-0"));
    for feat in items {
        list = list.child(feature_row(feat));
    }
    list
}

/// Accessible, theme-aware pricing card block solving the six common pricing UX pitfalls:
/// audience clarity, visible billing choice with savings badge, honest `tabular-nums` price +
/// billing breakdown, progressive feature disclosure, specific full-width CTA, and cancellation
/// reassurance linked via `aria-describedby`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn PricingCard(
    #[prop(into)] title: String,
    #[prop(into)] audience: String,
    #[prop(optional, strip_option, into)] badge: Option<String>,
    #[prop(optional)] emblem: Option<AnyView>,
    cycles: Vec<BillingCycle>,
    #[prop(default)] selected_cycle: OptProp<String>,
    #[prop(optional, strip_option, into)] default_cycle: Option<String>,
    #[prop(default = true)] show_cycle_selector: bool,
    #[prop(optional, strip_option, into)] on_cycle_change: Option<Callback<String>>,
    features: Vec<PricingFeature>,
    #[prop(default = 4)] visible_features: usize,
    #[prop(default)] features_expanded: OptProp<bool>,
    #[prop(optional, strip_option, into)] on_features_expanded_change: Option<Callback<bool>>,
    #[prop(into)] cta_label: String,
    #[prop(default = ButtonVariant::Primary)] cta_variant: ButtonVariant,
    #[prop(default = false)] cta_loading: Prop<bool>,
    #[prop(default = false)] cta_disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_select: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] reassurance: Option<String>,
    #[prop(default = "Billing period".to_owned(), into)] billing_period_label: String,
    #[prop(default = "Show fewer features".to_owned(), into)] show_fewer_label: String,
    #[prop(default = false)] featured: bool,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();
    let tid_str = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-pricing", tid_str.as_deref());
    let reassurance_id = format!("{base_id}-reassurance");

    let initial_cycle = default_cycle
        .filter(|id| cycles.iter().any(|c| c.id == *id))
        .or_else(|| cycles.first().map(|c| c.id.clone()))
        .unwrap_or_default();
    let active_cycle = use_controlled_signal(selected_cycle, initial_cycle, on_cycle_change);
    let expanded = use_controlled_signal(features_expanded, false, on_features_expanded_change);

    // 1. Header: Plan title (+ optional tier badge) + explicit audience + optional trailing emblem.
    let mut title_row = Node::new()
        .data_slot("pricing-title-row")
        .class(tw!("flex-row flex-wrap items-center gap-2 min-w-0"))
        .child(
            CardTitle::builder()
                .class(tw!("text-2xl font-bold tracking-tight text-foreground"))
                .children(AnyView::new(Text(title)))
                .build(),
        );
    if let Some(plan_badge) = badge {
        title_row = title_row.child(
            Badge::builder()
                .label(plan_badge)
                .variant(BadgeVariant::Accent)
                .subtle(true)
                .role(AriaRole::Presentation)
                .build(),
        );
    }

    let mut header_row = Node::new()
        .class(tw!("flex-row items-start justify-between gap-4 w-full min-w-0"))
        .child(
            Node::new()
                .class(tw!("flex-col gap-1 flex-1 min-w-0"))
                .child(title_row)
                .child(
                    CardDescription::builder()
                        .class(tw!("text-sm text-muted-foreground break-words"))
                        .children(AnyView::new(Text(audience)))
                        .build(),
                ),
        );
    if let Some(emblem_view) = emblem {
        header_row = header_row.child(
            Node::new()
                .data_slot("pricing-emblem")
                .class(tw!("shrink-0"))
                .child(emblem_view),
        );
    }
    let header = CardHeader::builder().children(AnyView::new(header_row)).build();

    // 2. Price readout + prominent billing summary + dedicated visually-hidden live announcer
    //    (mutates text once per cycle change, never on 60 Hz ticker frames).
    let pill_tabs: Vec<PillTab> = cycles
        .iter()
        .map(|c| {
            let mut tab = PillTab::new(c.id.clone(), c.label.clone());
            if let Some(ref s) = c.savings_badge {
                tab = tab
                    .badge(s.clone())
                    .badge_variant(BadgeVariant::Success)
                    .badge_subtle(true);
            }
            tab
        })
        .collect();

    let (c_custom, c_custom_txt, c_curr, c_amt, c_dec, c_cad, c_sum, c_live, c_sel) = (
        cycles.clone(),
        cycles.clone(),
        cycles.clone(),
        cycles.clone(),
        cycles.clone(),
        cycles.clone(),
        cycles.clone(),
        cycles.clone(),
        cycles.clone(),
    );

    let price_figure = Show::new(
        Prop::Derived(Box::new(move || {
            resolve_active_cycle(&c_custom, &active_cycle.get())
                .and_then(|c| c.custom_price.as_ref())
                .is_some()
        })),
        move || {
            let cl = c_custom_txt.clone();
            Text(move || {
                resolve_active_cycle(&cl, &active_cycle.get())
                    .and_then(|c| c.custom_price.clone())
                    .unwrap_or_default()
            })
            .data_slot("pricing-custom-price")
            .class(tw!("text-5xl font-bold leading-none tracking-tight text-foreground"))
        },
    )
    .fallback(move || {
        let (cc_show, cc_txt, ca, cd) = (c_curr.clone(), c_curr.clone(), c_amt.clone(), c_dec.clone());
        Node::new()
            .data_slot("pricing-numeric-figure")
            .class(tw!("flex-row items-start gap-0.5 min-w-0"))
            .child(Show::new(
                Prop::Derived(Box::new(move || {
                    resolve_active_cycle(&cc_show, &active_cycle.get())
                        .is_some_and(|c| !c.currency.is_empty())
                })),
                move || {
                    let cc = cc_txt.clone();
                    Text(move || {
                        resolve_active_cycle(&cc, &active_cycle.get())
                            .map(|c| c.currency.clone())
                            .unwrap_or_default()
                    })
                    .data_slot("pricing-currency")
                    .class(tw!("self-start pt-1.5 text-xl font-bold leading-none text-foreground"))
                },
            ))
            .child(
                NumberTicker::builder()
                    .target(move || resolve_active_cycle(&ca, &active_cycle.get()).map_or(0.0, |c| c.amount))
                    .decimals(move || resolve_active_cycle(&cd, &active_cycle.get()).map_or(0, |c| c.decimals))
                    .class(tw!("text-5xl font-bold leading-none tracking-tight text-foreground"))
                    .build(),
            )
    });

    let c_cad_show = c_cad.clone();
    let cadence_view = Show::new(
        Prop::Derived(Box::new(move || {
            resolve_active_cycle(&c_cad_show, &active_cycle.get())
                .is_some_and(|c| !c.cadence.is_empty())
        })),
        move || {
            let cc = c_cad.clone();
            Text(move || {
                resolve_active_cycle(&cc, &active_cycle.get())
                    .map(|c| c.cadence.clone())
                    .unwrap_or_default()
            })
            .data_slot("pricing-cadence")
            .class(tw!("pb-1 text-sm font-medium text-muted-foreground"))
        },
    );

    let live_announcer = Text(move || {
        resolve_active_cycle(&c_live, &active_cycle.get())
            .map(BillingCycle::live_announcement)
            .unwrap_or_default()
    })
    .data_slot("pricing-live-announcement")
    .aria(AriaProps::new().live(AriaLive::Polite))
    .style(
        TypedStyle::new()
            .position_absolute()
            .width_px(1.0)
            .height_px(1.0)
            .overflow_mode(Overflow::Hidden)
            .opacity(0.0)
            .pointer_events(PointerEvents::None),
    );

    let price_block = Node::new()
        .data_slot("pricing-price-block")
        .class(tw!("relative flex-col gap-1.5 min-w-0"))
        .child(
            Node::new()
                .class(tw!("flex-row flex-wrap items-end gap-1.5 min-w-0"))
                .child(price_figure)
                .child(cadence_view),
        )
        .child(
            Text(move || {
                resolve_active_cycle(&c_sum, &active_cycle.get())
                    .map(|c| c.billing_summary.clone())
                    .unwrap_or_default()
            })
            .data_slot("pricing-billing-summary")
            .class(tw!("text-sm font-medium text-foreground break-words")),
        )
        .child(live_announcer);

    // 3. Assemble CardContent (omitting features section when empty to avoid phantom gap).
    let mut content_inner = Node::new().class(tw!("flex-col flex-1 gap-5 w-full min-w-0"));
    if show_cycle_selector && cycles.len() > 1 {
        content_inner = content_inner.child(
            AnimatedTabsPill::builder()
                .test_id(format!("{base_id}-billing-cycle"))
                .accessibility_label(billing_period_label)
                .value(move || active_cycle.get())
                .triggers(pill_tabs)
                .on_value_change(Callback::new(move |next: String| active_cycle.set(next)))
                .build(),
        );
    }
    content_inner = content_inner.child(price_block);

    if !features.is_empty() {
        let total_features = features.len();
        let (always_visible, overflow) = partition_features(&features, visible_features);
        let overflow_owned: Vec<PricingFeature> = overflow.to_vec();
        let mut features_section = Node::new()
            .data_slot("pricing-features")
            .class(tw!("flex-col gap-2.5 min-w-0"));
        if !always_visible.is_empty() {
            features_section =
                features_section.child(feature_list_node("pricing-features-visible", always_visible));
        }
        if !overflow_owned.is_empty() {
            let collapsed_label = format_see_all_features(total_features);
            let expanded_label = show_fewer_label;
            let toggle_trigger = AnyView::new(
                Node::new()
                    .class(tw!("flex-row items-center gap-1"))
                    .child(
                        Text(move || {
                            if expanded.get() {
                                expanded_label.clone()
                            } else {
                                collapsed_label.clone()
                            }
                        })
                        .class(tw!("text-sm font-semibold text-primary")),
                    )
                    .child(
                        Text(move || {
                            if expanded.get() {
                                "▴"
                            } else if use_style_env().is_rtl {
                                "‹"
                            } else {
                                "›"
                            }
                        })
                        .aria(AriaProps::new().hidden(true))
                        .class(tw!("text-sm font-semibold text-primary")),
                    ),
            );
            features_section = features_section.child(
                Collapsible::builder()
                    .test_id(format!("{base_id}-features-disclosure"))
                    .trigger(toggle_trigger)
                    .trigger_placement(CollapsibleTriggerPlacement::End)
                    .show_chevron(false)
                    .open(move || expanded.get())
                    .on_open_change(Callback::new(move |next: bool| expanded.set(next)))
                    .slots(CollapsibleSlots {
                        trigger: tw!(
                            "w-auto self-start min-h-8 px-1.5 py-1 rounded-md bg-transparent hover:bg-accent/50"
                        ),
                        trigger_inner: tw!("flex-none"),
                        content: tw!("p-0 pb-2.5 gap-2.5"),
                        ..CollapsibleSlots::default()
                    })
                    .children(ChildrenFn::new(move || {
                        AnyView::new(feature_list_node("pricing-features-overflow", &overflow_owned))
                    }))
                    .build(),
            );
        }
        content_inner = content_inner.child(features_section);
    }

    let content = CardContent::builder()
        .class(tw!("flex-1 gap-5"))
        .children(AnyView::new(content_inner))
        .build();

    // 4. Specific primary CTA + cancellation reassurance microcopy linked via `aria-describedby`.
    let has_reassurance = reassurance.is_some();
    let mut cta_builder = Button::builder()
        .test_id(format!("{base_id}-cta"))
        .variant(cta_variant)
        .size(ButtonSize::Lg)
        .loading(cta_loading)
        .disabled(cta_disabled)
        .class(tw!("w-full rounded-xl font-semibold"))
        .children(AnyView::new(Text(cta_label)));
    if has_reassurance {
        cta_builder = cta_builder.aria_describedby(reassurance_id.clone());
    }
    if let Some(cb) = on_select {
        cta_builder = cta_builder.on_press(Callback::new(move |()| {
            let resolved_id = untrack(|| {
                let raw = active_cycle.get();
                resolve_active_cycle(&c_sel, &raw).map(|c| c.id.clone()).unwrap_or(raw)
            });
            let _ = cb.try_call(resolved_id);
        }));
    }

    let mut footer_inner = Node::new()
        .class(tw!("flex-col items-stretch gap-2.5 w-full"))
        .child(cta_builder.build());
    if let Some(note) = reassurance {
        footer_inner = footer_inner.child(
            Text(note)
                .debug_id(reassurance_id)
                .data_slot("pricing-reassurance")
                .class(tw!("text-xs font-medium text-muted-foreground text-center w-full")),
        );
    }
    let footer = CardFooter::builder()
        .class(tw!("flex-col items-stretch gap-2.5 pt-2 w-full"))
        .children(AnyView::new(footer_inner))
        .build();

    let card_base = if featured {
        tw!("w-full max-w-sm p-6 border-primary shadow-lg")
    } else {
        tw!("w-full max-w-sm p-6 shadow-md")
    };

    Card::builder()
        .test_id(base_id)
        .variant(CardVariant::Elevated)
        .class(move || card_base.clone().merge(class.get()))
        .nv_style(nv_style)
        .children(AnyView::new(
            Node::new()
                .data_slot("pricing-card-body")
                .class(tw!("flex-col flex-1 gap-5 w-full min-w-0"))
                .child(header)
                .child(content)
                .child(footer),
        ))
        .build()
}
