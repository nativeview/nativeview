//! Accessible toast notification queue (`ToastProvider`, `use_toast`, `ToastController`,
//! `ToastViewport`) with `accessibilityRole="status"` and `ariaLive="polite" | "assertive"`.

use nativeview_abi::Dimension;
use nativeview_interop::traits::{use_trait, SizeClass};
use nativeview_reactive::{provide_context, try_use_context, untrack, LocalSignal, ReadSignal};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_view::{
    component, AnyView, AriaProps, For, Node, OptProp, OptTextProp, Prop, Show, Text, View,
};

use crate::components::html_tables::{html_popover_mod, OverlaySpec};
use crate::components::interactive::InteractionProps;
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, ToastRecipe, ToastRecipeProps, ToastSlots,
};
use crate::theme::{use_theme, Layer};

/// Visual severity for a toast item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastVariant {
    /// Neutral informational toast.
    #[default]
    Info,
    /// Positive completion confirmation toast.
    Success,
    /// Caution / warning toast.
    Warning,
    /// Error / failure alert toast (defaults to [`ToastLive::Assertive`]).
    Danger,
}

/// ARIA live region politeness level for a toast item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastLive {
    /// Announced by assistive tech once the user is idle (`aria-live="polite"`).
    #[default]
    Polite,
    /// Announced immediately by assistive tech (`aria-live="assertive"`).
    Assertive,
}

impl ToastLive {
    /// Returns the ARIA attribute string (`"polite"` or `"assertive"`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Polite => "polite",
            Self::Assertive => "assertive",
        }
    }

}

/// Options used to enqueue a toast notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastOptions {
    /// Primary toast headline.
    pub title: String,
    /// Optional supporting description text.
    pub description: Option<String>,
    /// Visual severity variant.
    pub variant: ToastVariant,
    /// Optional explicit ARIA live politeness override.
    pub live: Option<ToastLive>,
    /// Auto-dismiss duration in milliseconds (`None` = sticky until dismissed).
    pub duration_ms: Option<u64>,
}

impl ToastOptions {
    /// Creates an informational toast with a default 4-second auto-dismiss timer.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            variant: ToastVariant::Info,
            live: None,
            duration_ms: Some(4_000),
        }
    }

    /// Attaches a secondary description string.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the visual [`ToastVariant`].
    pub fn with_variant(mut self, variant: ToastVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Overrides the ARIA live region politeness level.
    pub fn with_live(mut self, live: ToastLive) -> Self {
        self.live = Some(live);
        self
    }

    /// Sets the auto-dismiss duration in milliseconds (`None` for sticky).
    pub fn with_duration_ms(mut self, duration_ms: Option<u64>) -> Self {
        self.duration_ms = duration_ms;
        self
    }
}

/// Active toast entry stored in [`ToastQueue`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastItem {
    /// Monotonic identifier assigned when enqueued.
    pub id: u64,
    /// Primary toast headline.
    pub title: String,
    /// Optional supporting description text.
    pub description: Option<String>,
    /// Visual severity variant.
    pub variant: ToastVariant,
    /// Resolved ARIA live politeness level.
    pub live: ToastLive,
    /// Configured auto-dismiss duration in milliseconds, or `None` if sticky.
    pub duration_ms: Option<u64>,
    /// Elapsed display time accumulated via [`ToastQueue::tick`].
    pub elapsed_ms: u64,
}

/// Pure, deterministic toast queue state machine supporting enqueue, dismiss, clear, and tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastQueue {
    next_id: u64,
    max_visible: usize,
    items: Vec<ToastItem>,
}

impl Default for ToastQueue {
    fn default() -> Self {
        Self::new(5)
    }
}

impl ToastQueue {
    /// Creates an empty toast queue retaining at most `max_visible` active items (clamped to `>= 1`).
    pub fn new(max_visible: usize) -> Self {
        Self {
            next_id: 1,
            max_visible: max_visible.max(1),
            items: Vec::new(),
        }
    }

    /// Returns active toasts in insertion order.
    pub fn items(&self) -> &[ToastItem] {
        &self.items
    }

    /// Returns the number of active toasts.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` when no toasts are active.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Enqueues a toast and returns its monotonic ID. Drops oldest entries beyond `max_visible`.
    pub fn push(&mut self, opts: ToastOptions) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let live = opts.live.unwrap_or(match opts.variant {
            ToastVariant::Danger => ToastLive::Assertive,
            ToastVariant::Info | ToastVariant::Success | ToastVariant::Warning => ToastLive::Polite,
        });
        self.items.push(ToastItem {
            id,
            title: opts.title,
            description: opts.description,
            variant: opts.variant,
            live,
            duration_ms: opts.duration_ms,
            elapsed_ms: 0,
        });
        while self.items.len() > self.max_visible {
            self.items.remove(0);
        }
        id
    }

    /// Dismisses a toast by ID, returning `true` if removed.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|t| t.id != id);
        self.items.len() != before
    }

    /// Removes all active toasts from the queue.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Advances elapsed time by `delta_ms` and removes expired toasts, returning dismissed IDs.
    pub fn tick(&mut self, delta_ms: u64) -> Vec<u64> {
        let mut expired = Vec::new();
        self.items.retain_mut(|item| {
            item.elapsed_ms = item.elapsed_ms.saturating_add(delta_ms);
            if let Some(limit) = item.duration_ms
                && item.elapsed_ms >= limit
            {
                expired.push(item.id);
                false
            } else {
                true
            }
        });
        expired
    }
}

/// Imperative handle returned by [`use_toast()`] to push, dismiss, and tick notifications.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ToastController {
    queue: LocalSignal<ToastQueue>,
}

impl ToastController {
    /// Enqueues a toast with full [`ToastOptions`] and returns its ID.
    pub fn push(&self, opts: ToastOptions) -> u64 {
        self.queue.with_mut(|q| q.push(opts))
    }

    /// Enqueues an informational toast and returns its ID.
    pub fn info(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Info))
    }

    /// Enqueues a success toast and returns its ID.
    pub fn success(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Success))
    }

    /// Enqueues a warning toast and returns its ID.
    pub fn warning(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Warning))
    }

    /// Enqueues a danger/error toast and returns its ID.
    pub fn danger(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Danger))
    }

    /// Dismisses the toast matching `id`, returning `true` if removed.
    pub fn dismiss(&self, id: u64) -> bool {
        self.queue.with_mut(|q| q.dismiss(id))
    }

    /// Dismisses all active toasts.
    pub fn clear(&self) {
        self.queue.with_mut(|q| q.clear());
    }

    /// Advances toast auto-dismiss timers by `delta_ms` and returns expired IDs.
    pub fn tick(&self, delta_ms: u64) -> Vec<u64> {
        self.queue.with_mut(|q| q.tick(delta_ms))
    }

    /// Returns a snapshot of all currently active toasts.
    pub fn items(&self) -> Vec<ToastItem> {
        self.queue.with(|q| q.items().to_vec())
    }

    /// Returns the number of currently active toasts.
    pub fn len(&self) -> usize {
        self.queue.with(|q| q.len())
    }

    /// Returns `true` when no toasts are currently active.
    pub fn is_empty(&self) -> bool {
        self.queue.with(|q| q.is_empty())
    }
}

/// Provides a [`ToastController`] context and optionally renders [`ToastViewport`].
#[component]
pub fn ToastProvider(
    #[prop(default = 5)] max_visible: usize,
    #[prop(default = true)] render_viewport: bool,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let queue = LocalSignal::new(ToastQueue::new(max_visible));
    provide_context(ToastController { queue });

    let viewport = if render_viewport {
        Some(ToastViewport::builder().test_id(test_id).build())
    } else {
        None
    };

    (children, viewport)
}

/// Returns the [`ToastController`] from the nearest [`ToastProvider`].
///
/// Falls back to a component-local controller when called outside a provider.
pub fn use_toast() -> ToastController {
    if let Some(ctrl) = try_use_context::<ToastController>() {
        ctrl
    } else {
        let queue = LocalSignal::new(ToastQueue::default());
        ToastController { queue }
    }
}

/// Renders active toasts from the nearest [`ToastProvider`] with live-region semantics.
#[component]
pub fn ToastViewport(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: ToastSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let ctrl = use_toast();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let ToastSlots {
        viewport: slot_viewport,
        item: slot_item,
        body: slot_body,
        title: slot_title,
        description: slot_description,
        dismiss: slot_dismiss,
        dismiss_label: slot_dismiss_label,
    } = slots;
    let resolve_toast = move |props: &ToastRecipeProps| match recipe_theme {
        Some(sig) => sig.with(|rt| (rt.toast)(props)),
        None => ToastRecipe.resolve_slots(props),
    };
    let base_id = untrack(|| test_id.get())
        .map(std::borrow::Cow::into_owned)
        .unwrap_or_else(|| "nv-toast-viewport".to_owned());

    Show::new(
        move || !ctrl.is_empty(),
        move || {
            let base_id_stack = base_id.clone();
            let base_id_items = base_id.clone();
            let sv = slot_viewport.clone();
            let si = slot_item.clone();
            let sb = slot_body.clone();
            let st = slot_title.clone();
            let sdesc = slot_description.clone();
            let sdism = slot_dismiss.clone();
            let sdism_lbl = slot_dismiss_label.clone();

            let toast_list = For::new(
                move || ctrl.items(),
                |item| item.id,
                move |item_sig: ReadSignal<ToastItem>| {
                    let item = item_sig.peek();
                    let id = item.id;
                    let variant = item.variant;
                    let live = match item.live {
                        ToastLive::Polite => AriaLive::Polite,
                        ToastLive::Assertive => AriaLive::Assertive,
                    };
                    let toast_tid = format!("{base_id_items}-item-{id}");
                    let dismiss_tid = format!("{base_id_items}-dismiss-{id}");
                    let si_row = si.clone();
                    let sb_row = sb.clone();
                    let st_row = st.clone();
                    let sdesc_row = sdesc.clone();
                    let sdism_row = sdism.clone();
                    let sdism_lbl_row = sdism_lbl.clone();

                    let item_props = move || ToastRecipeProps {
                        variant,
                        stacked: use_theme().text_scale >= 1.5,
                        compact: matches!(use_trait::<SizeClass>(), SizeClass::Compact),
                    };

                    let body_col = Node::new()
                        .data_slot("toast-body")
                        .class(move || resolve_toast(&item_props()).body.merge(sb_row.clone()))
                        .child(
                            Text(item.title)
                                .data_slot("toast-title")
                                .class(move || {
                                    resolve_toast(&item_props()).title.merge(st_row.clone())
                                }),
                        )
                        .child(item.description.map(|d| {
                            let sdesc_d = sdesc_row.clone();
                            Text(d)
                                .data_slot("toast-description")
                                .class(move || {
                                    resolve_toast(&item_props())
                                        .description
                                        .merge(sdesc_d.clone())
                                })
                        }));

                    let dismiss_btn = Node::new()
                        .test_id(dismiss_tid)
                        .data_slot("toast-dismiss")
                        .aria(
                            AriaProps::new()
                                .role(AriaRole::Button)
                                .label("Dismiss notification"),
                        )
                        .with(InteractionProps::new().focusable(true).tab_index(0i16))
                        .class(move || {
                            resolve_toast(&item_props()).dismiss.merge(sdism_row.clone())
                        })
                        .on_press(move |_| {
                            let _ = ctrl.dismiss(id);
                        })
                        .child(
                            Text("Dismiss")
                                .data_slot("toast-dismiss-label")
                                .class(move || {
                                    resolve_toast(&item_props())
                                        .dismiss_label
                                        .merge(sdism_lbl_row.clone())
                                }),
                        );

                    Node::new()
                        .test_id(toast_tid)
                        .data_slot("toast-item")
                        .aria(AriaProps::new().role(AriaRole::Status).live(live))
                        .class(move || resolve_toast(&item_props()).item.merge(si_row.clone()))
                        .child(body_col)
                        .child(dismiss_btn)
                },
            );

            let toast_overlay =
                html_popover_mod(|| (true, OverlaySpec::manual_popover(true), Vec::new()));

            Node::new()
                .test_id(base_id_stack)
                .data_slot("toast-viewport")
                .with(toast_overlay)
                .class(move || {
                    let props = ToastRecipeProps {
                        compact: matches!(use_trait::<SizeClass>(), SizeClass::Compact),
                        ..ToastRecipeProps::default()
                    };
                    merge_slot_and_class(resolve_toast(&props).viewport, sv.clone(), class_copy.get())
                })
                .style(move || {
                    let is_compact = matches!(use_trait::<SizeClass>(), SizeClass::Compact);
                    let base_stack = TypedStyle::new().z_index(Layer::Toast.z());
                    let positioned = if is_compact {
                        base_stack
                    } else {
                        base_stack.max_width_px(358.0).at(
                            MediaQuery::max_width(390),
                            RowPatch::new()
                                .inset_left(Dimension::Points(16.0))
                                .max_width(Dimension::Auto),
                        )
                    };
                    positioned.merge_opt(nv_style_copy.get().as_ref())
                })
                .child(toast_list)
        },
    )
}
