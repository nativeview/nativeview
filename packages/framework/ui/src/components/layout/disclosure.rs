//! Accessible [`Disclosure`] and [`Accordion`] components emitting native HTML5
//! `<details>` / `<summary>` (working with 0 bytes of JavaScript on Web & static GitHub Pages)
//! paired with a [`SpringSpec`]-driven [`DisclosureSpring`] controller for smooth native motion.

use nativeview_abi::InteractionEvent;
use nativeview_motion::value::{use_animated_signal, with_spring};
use nativeview_motion::{ClipUncover, MotionPreference, SpringSpec, SpringState};
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, AriaTriState, Overflow};
use nativeview_view::{
    AnyView, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View,
    component, use_controlled_signal,
};

use crate::components::interactive::{InteractionProps, use_instance_id};
use crate::recipes::{
    AccordionRecipe, AccordionRecipeProps, AccordionSlots, merge_slot_and_class,
    try_use_recipe_theme,
};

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
            // Critical damping keeps a monotonic reveal from toggling between
            // measured and automatic height while the spring settles.
            spec: SpringSpec::from_damping_ratio(1.0, 0.32),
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
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: AccordionSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let open_ctrl = use_controlled_signal(open, default_open, on_open_change);
    // The browser animates native details content, including without JavaScript.
    // Match both `wasm32` and native Web SSR (`HostToolkit::WebDom`) so SSR and hydration
    // emit the exact same node tree with zero mismatches.
    // Other hosts measure the unshrunk child once per intrinsic-size change and
    // animate its parent's clip. This keeps wrapping stable through interruptions.
    let is_web_dom = nativeview_style::PlatformKind::runtime().is_web()
        || untrack(|| {
            nativeview_interop::traits::use_trait::<nativeview_interop::traits::HostToolkit>()
                == nativeview_interop::traits::HostToolkit::WebDom
        });
    let native = !(crate::parts::WEB_HTML_ENABLED && is_web_dom);
    let progress = native.then(|| {
        let initial = DisclosureSpring::new(untrack(|| open_ctrl.get()));
        use_animated_signal(initial.progress(), move || {
            with_spring(if open_ctrl.get() { 1.0 } else { 0.0 }, initial.spec)
        })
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
    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let AccordionSlots {
        item: slot_item,
        trigger: slot_trigger,
        trigger_label: slot_trigger_label,
        chevron: slot_chevron,
        content: slot_content,
        ..
    } = slots;
    let resolve_acc = move || {
        let props = AccordionRecipeProps {
            disabled: disabled.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_accordion(&props)),
            None => AccordionRecipe.resolve_slots(&props),
        }
    };
    let details_mod = crate::parts::html_details_mod(
        Prop::Derived(Box::new(move || open_ctrl.get())),
        group_name,
    );
    let summary_mod = crate::parts::html_summary_mod();
    let content_data_mod = crate::parts::html_data_attrs_mod(move || {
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
        .data_slot("disclosure")
        .with(details_mod)
        .with(with)
        .class(move || {
            merge_slot_and_class(resolve_acc().item, slot_item.clone(), class_copy.get())
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(
            Node::new()
                .test_id(summary_id)
                .data_slot("disclosure-trigger")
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
                .class(move || resolve_acc().trigger.merge(slot_trigger.clone()))
                .on_press(move |_| toggle())
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if !untrack(|| disabled.get())
                        && crate::components::actions::is_activation_key(cx.event())
                    {
                        cx.stop_propagation();
                        toggle();
                    }
                })
                .child(
                    Text(summary)
                        .data_slot("disclosure-trigger-label")
                        .class(move || {
                            resolve_acc()
                                .trigger_label
                                .merge(slot_trigger_label.clone())
                        }),
                )
                .child(
                    Text(move || if open_ctrl.get() { "▾" } else { "▸" })
                        .data_slot("disclosure-chevron")
                        .aria(AriaProps::new().hidden(true))
                        .class(move || resolve_acc().chevron.merge(slot_chevron.clone())),
                ),
        )
        .child({
            let content = Node::new()
                .debug_id(content_id.clone())
                .test_id(content_id)
                .data_slot("disclosure-content")
                .with(content_data_mod)
                .class(move || resolve_acc().content.merge(slot_content.clone()))
                .style(TypedStyle::new().flex_shrink(0.0));
            if let Some(progress) = progress {
                let measured = LocalSignal::new(None::<f32>);
                let content = content
                    .on_resize(move |cx| {
                        let height = cx.event().height();
                        if height.is_finite() && height >= 0.0 {
                            measured.set_if_changed(Some(height));
                        }
                    })
                    .child(children);
                AnyView::new(
                    Node::new()
                        .inert(move || progress.get() <= 0.0)
                        .style(move || {
                            let style = TypedStyle::new()
                                .overflow_mode(Overflow::Hidden)
                                .flex_shrink(0.0);
                            match (measured.get(), progress.get()) {
                                (_, p) if p <= 0.0 => style.height_px(0.0),
                                (_, 1.0) if open_ctrl.get() => style.height_auto(),
                                (Some(full), p) => style.height_px(ClipUncover::extent(full, p)),
                                (None, _) => style.height_auto(),
                            }
                        })
                        .child(content),
                )
            } else {
                AnyView::new(content.child(children))
            }
        })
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
#[allow(clippy::too_many_arguments)]
pub fn Accordion(
    items: Prop<Vec<AccordionItem>>,
    #[prop(default = true)] exclusive: bool,
    #[prop(optional, strip_option, into)] default_open_id: Option<String>,
    #[prop(optional, strip_option, into)] group_name: Option<String>,
    #[prop(optional, strip_option, into)] on_toggle: Option<Callback<(String, bool)>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: AccordionSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let open_ids: LocalSignal<Vec<String>> =
        LocalSignal::new(default_open_id.map(|id| vec![id]).unwrap_or_default());

    let tid_str = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
    let base_id = use_instance_id("nv-accordion", tid_str.as_deref());
    let resolved_group = if exclusive {
        Some(group_name.unwrap_or_else(|| format!("{base_id}-group")))
    } else {
        None
    };

    let class_copy = class.into_copy();
    let nv_style = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let slot_root = slots.root.clone();
    let slot_body_text = slots.body_text.clone();
    let item_slots = slots;
    let resolve_acc = move || {
        let props = AccordionRecipeProps::default();
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_accordion(&props)),
            None => AccordionRecipe.resolve_slots(&props),
        }
    };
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
            let sbt = slot_body_text.clone();

            let mut d = Disclosure::builder()
                .summary(move || item_sig.with(|it| it.summary.clone()))
                .id(item_test_id.clone())
                .test_id(item_test_id)
                .open(move || open_ids.with(|ids| ids.iter().any(|x| x == &item_id_open)))
                .disabled(move || item_sig.with(|it| it.disabled))
                .slots(item_slots.clone())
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
                .children(
                    Text(move || item_sig.with(|it| it.content.clone()))
                        .data_slot("accordion-body-text")
                        .class(move || resolve_acc().body_text.merge(sbt.clone())),
                );
            if let Some(g) = group {
                d = d.group_name(g);
            }
            d.build()
        },
    );

    Node::new()
        .test_id(base_id)
        .data_slot("accordion")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Region))
        .class(move || {
            merge_slot_and_class(resolve_acc().root, slot_root.clone(), class_copy.get())
        })
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(list)
}
