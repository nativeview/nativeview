//! Accessible [`Disclosure`] and [`Accordion`] components emitting native HTML5
//! `<details>` / `<summary>` (working with 0 bytes of JavaScript on Web & static GitHub Pages)
//! paired with a [`SpringSpec`]-driven [`DisclosureSpring`] controller for smooth native motion.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, InteractionEvent};
use nativeview_motion::{MotionPreference, SpringSpec, SpringState};
use nativeview_reactive::{create_effect, untrack, Callback, LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, AriaTriState, TextAlign};
use nativeview_view::{
    component, use_controlled_signal, AnyView, AriaProps, For, ModifierList, Node, OptProp,
    OptTextProp, Prop, Text, TextProp, View,
};

use crate::components::interactive::{use_instance_id, with_pressable_states, InteractionProps};
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle, TypedTextStyle};
use crate::theme::use_theme;

/// Physics-backed disclosure animation state using [`SpringSpec`] for native hosts while Web
/// delegates zero-JS expand/collapse directly to `<details>` / `<summary>`.
#[derive(Debug, Clone, PartialEq)]
pub struct DisclosureSpring {
    spec: SpringSpec,
    state: SpringState,
    open: bool,
    motion_preference: MotionPreference,
}

impl DisclosureSpring {
    /// Creates a settled disclosure spring starting in the given `open` state.
    pub fn new(open: bool) -> Self {
        let initial = if open { 1.0 } else { 0.0 };
        Self {
            spec: SpringSpec::snappy(),
            state: SpringState::settled(initial),
            open,
            motion_preference: MotionPreference::Full,
        }
    }

    /// Overrides the spring physics parameters.
    pub fn with_spec(mut self, spec: SpringSpec) -> Self {
        self.spec = spec;
        self
    }

    /// Sets the active [`MotionPreference`] (full animation vs reduced motion snapping).
    pub fn with_motion_preference(mut self, pref: MotionPreference) -> Self {
        self.motion_preference = pref;
        self
    }

    /// Returns the current logical open target.
    #[inline]
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Updates open target; under `MotionPreference::Reduce`, snaps immediately without oscillation.
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        let target = if open { 1.0 } else { 0.0 };
        self.state.retarget(target);
        if self.motion_preference == MotionPreference::Reduce {
            self.state.snap_to_target();
        }
    }

    /// Advances the disclosure spring by `dt_secs`, returning the clamped `[0.0, 1.0]` progress.
    pub fn step(&mut self, dt_secs: f32) -> f32 {
        self.state
            .step_or_snap(&self.spec, dt_secs, self.motion_preference.is_reduced());
        self.progress()
    }

    /// Returns the clamped `[0.0, 1.0]` expand progress of the spring.
    #[inline]
    pub fn progress(&self) -> f32 {
        self.state.value.clamp(0.0, 1.0)
    }

    /// Returns `true` when the spring has settled at its target state.
    #[inline]
    pub fn is_settled(&self) -> bool {
        self.state.is_settled(&self.spec)
    }
}

/// Accessible single disclosure emitting native HTML5 `<details>` and `<summary>`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Disclosure(
    summary: TextProp,
    #[prop(default)] open: OptProp<bool>,
    #[prop(default = false)] default_open: bool,
    #[prop(default)] group_name: OptTextProp,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_open_change: Option<Callback<bool>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let open_ctrl = use_controlled_signal(open, default_open, on_open_change);
    let spring = LocalSignal::new(DisclosureSpring::new(untrack(|| open_ctrl.get())));
    create_effect(move || {
        let is_open = open_ctrl.get();
        spring.with_mut(|s| {
            if s.is_open() != is_open {
                s.set_open(is_open);
            }
        });
    });

    let id_str = untrack(|| id.get()).map(std::borrow::Cow::into_owned);
    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id(
        "nv-disclosure",
        id_str
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(tid_str.as_deref()),
    );
    let details_id = id_str
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&base_id)
        .to_owned();
    let summary_id = format!("{base_id}-summary");
    let content_id = format!("{base_id}-content");

    let disabled = disabled.into_copy();
    let nv_style = nv_style.into_copy();
    let details_mod = crate::components::html_tables::html_details_mod(
        Prop::Derived(Box::new(move || open_ctrl.get())),
        group_name,
    );
    let summary_mod = crate::components::html_tables::html_summary_mod();
    let content_data_mod = crate::components::html_tables::html_data_attrs_mod(move || {
        let expanded = if open_ctrl.get() { "true" } else { "false" };
        vec![("nv-open".to_owned(), expanded.to_owned())]
    });

    let toggle = move || {
        if !untrack(|| disabled.get()) {
            let next = !untrack(|| open_ctrl.get());
            open_ctrl.set(next);
        }
    };

    Node::new()
        .debug_id(details_id)
        .test_id(base_id)
        .with(details_mod)
        .with(with)
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .width_pct(100.0)
                .min_width_px(0.0)
                .surface(TypedSurfaceStyle {
                    background: theme.surface.base,
                    border_width: if theme.is_high_contrast() { 2.0 } else { 1.0 },
                    border_color: theme.border.default,
                    border_radius: theme.radius.md,
                    opacity: if disabled.get() { 0.55 } else { 1.0 },
                    box_shadow: None,
                })
                .merge_opt(nv_style.get().as_ref())
        })
        .child(
            Node::new()
                .test_id(summary_id)
                .with(summary_mod)
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .expanded(move || {
                            Some(if open_ctrl.get() {
                                AriaTriState::True
                            } else {
                                AriaTriState::False
                            })
                        })
                        .controls(content_id.clone()),
                )
                .with(
                    InteractionProps::new()
                        .disabled(disabled)
                        .focusable(true)
                        .tab_index(move || Some(if disabled.get() { -1i16 } else { 0i16 })),
                )
                .style(move || {
                    let theme = use_theme();
                    with_pressable_states(
                        TypedStyle::new()
                            .flex_row()
                            .min_width_px(0.0)
                            .min_height_px(theme.scaled_control_px(38.0))
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .padding_xy(theme.spacing.md, theme.spacing.sm)
                            .surface(TypedSurfaceStyle {
                                background: ColorRgba::TRANSPARENT,
                                border_width: 1.0,
                                border_color: ColorRgba::TRANSPARENT,
                                border_radius: theme.radius.md,
                                opacity: 1.0,
                                box_shadow: None,
                            }),
                        &theme,
                        ColorRgba::TRANSPARENT,
                        disabled.get(),
                    )
                })
                .on_press(move |_| toggle())
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if !untrack(|| disabled.get())
                        && crate::components::actions::is_activation_key(cx.event())
                    {
                        cx.stop_propagation();
                        toggle();
                    }
                })
                .child(Text(summary).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_shrink(1.0)
                        .min_width_px(0.0)
                        .line_height_ratio(theme.typography.body.line_height)
                        .text_style(TypedTextStyle {
                            color: theme.text.primary,
                            font_size: theme.typography.body.size,
                            font_weight: 600,
                            text_align: TextAlign::Left,
                            opacity: 1.0,
                        })
                })),
        )
        .child(
            Node::new()
                .debug_id(content_id.clone())
                .test_id(content_id)
                .with(content_data_mod)
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_col()
                        .padding_xy(theme.spacing.md, theme.spacing.sm)
                        .gap(theme.spacing.xs)
                })
                .child(children),
        )
}

/// Data item rendered inside an [`Accordion`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccordionItem {
    /// Stable identifier used for keying and open-state callbacks.
    pub id: String,
    /// Clickable summary heading text.
    pub summary: String,
    /// Body copy revealed when the item is expanded.
    pub content: String,
    /// When `true`, prevents the user from toggling this section.
    pub disabled: bool,
}

impl AccordionItem {
    /// Creates an enabled accordion section with `id`, `summary`, and `content`.
    pub fn new(
        id: impl Into<String>,
        summary: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            summary: summary.into(),
            content: content.into(),
            disabled: false,
        }
    }

    /// Sets whether this accordion item is disabled.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Accessible multi-item [`Accordion`] backed by native HTML5 `<details>` / `<summary>`.
#[component]
pub fn Accordion(
    items: Prop<Vec<AccordionItem>>,
    #[prop(default = true)] exclusive: bool,
    #[prop(optional, strip_option, into)] default_open_id: Option<String>,
    #[prop(optional, strip_option, into)] group_name: Option<String>,
    #[prop(optional, strip_option, into)] on_toggle: Option<Callback<(String, bool)>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let open_ids: LocalSignal<Vec<String>> = LocalSignal::new(
        default_open_id.map(|id| vec![id]).unwrap_or_default(),
    );

    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-accordion", tid_str.as_deref());
    let resolved_group = if exclusive {
        Some(group_name.unwrap_or_else(|| format!("{base_id}-group")))
    } else {
        None
    };

    let nv_style = nv_style.into_copy();
    let base_id_items = base_id.clone();

    let list = For::new(
        items,
        |item| item.id.clone(),
        move |item_sig: ReadSignal<AccordionItem>| {
            let item_id = item_sig.peek().id;
            let item_test_id = format!("{base_id_items}-item-{item_id}");
            let group = resolved_group.clone();
            let item_id_open = item_id.clone();
            let item_id_cb = item_id;

            let mut d = Disclosure::builder()
                .summary(move || item_sig.with(|it| it.summary.clone()))
                .id(item_test_id.clone())
                .test_id(item_test_id)
                .open(move || open_ids.with(|ids| ids.iter().any(|x| x == &item_id_open)))
                .disabled(move || item_sig.with(|it| it.disabled))
                .on_open_change(move |next: bool| {
                    open_ids.with_mut(|ids| {
                        if next {
                            if exclusive {
                                ids.clear();
                            }
                            if !ids.iter().any(|x| x == &item_id_cb) {
                                ids.push(item_id_cb.clone());
                            }
                        } else {
                            ids.retain(|x| x != &item_id_cb);
                        }
                    });
                    if let Some(handler) = on_toggle {
                        let _ = handler.try_call((item_id_cb.clone(), next));
                    }
                })
                .children(Text(move || item_sig.with(|it| it.content.clone())).style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .min_width_px(0.0)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .text_style(TypedTextStyle {
                            color: theme.text.secondary,
                            font_size: theme.typography.ui.size,
                            font_weight: 400,
                            text_align: TextAlign::Left,
                            opacity: 1.0,
                        })
                }));
            if let Some(g) = group {
                d = d.group_name(g);
            }
            d.build()
        },
    );

    Node::new()
        .test_id(base_id)
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Region))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .gap(theme.spacing.xs)
                .width_pct(100.0)
                .merge_opt(nv_style.get().as_ref())
        })
        .child(list)
}
