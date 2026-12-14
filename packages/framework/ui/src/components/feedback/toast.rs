//! Accessible toast notification queue (`ToastProvider`, `use_toast`, `ToastController`,
//! `ToastViewport`) composed directly over [`nativeview_primitives::toast`].

use nativeview_abi::Dimension;
use nativeview_interop::traits::{use_trait, SizeClass};
use nativeview_primitives::toast as prim_toast;
use nativeview_reactive::{provide_context, try_use_context, untrack, ReadSignal};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_view::{
    component, AnyView, For, Node, OptProp, OptTextProp, Prop, Show, Text, View,
};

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

/// ARIA live region politeness level for a toast item (unified with
/// [`nativeview_primitives::toast::ToastPriority`]).
pub type ToastLive = prim_toast::ToastPriority;

/// Active toast entry stored in [`ToastQueue`] (unified with
/// [`nativeview_primitives::toast::ToastRecord`]).
pub type ToastItem = prim_toast::ToastRecord<ToastVariant>;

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
            duration_ms: Some(prim_toast::DEFAULT_TOAST_DURATION_MS),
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

    #[inline]
    fn resolved_priority(&self) -> ToastLive {
        self.live.unwrap_or(match self.variant {
            ToastVariant::Danger => ToastLive::Assertive,
            ToastVariant::Info | ToastVariant::Success | ToastVariant::Warning => ToastLive::Polite,
        })
    }
}

/// Pure, deterministic toast queue state machine backed by
/// [`nativeview_primitives::toast::ToastQueue`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToastQueue {
    inner: prim_toast::ToastQueue<ToastVariant>,
}

impl ToastQueue {
    /// Creates an empty toast queue retaining at most `max_visible` active items (clamped to `>= 1`).
    pub fn new(max_visible: usize) -> Self {
        Self {
            inner: prim_toast::ToastQueue::new(max_visible),
        }
    }

    /// Returns active toasts in insertion order.
    #[inline]
    pub fn items(&self) -> &[ToastItem] {
        self.inner.items()
    }

    /// Returns the number of active toasts.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Returns `true` when no toasts are active.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Returns `true` when auto-dismiss timers are currently paused.
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.inner.is_paused()
    }

    /// Pauses or resumes auto-dismiss timers.
    #[inline]
    pub fn set_paused(&mut self, paused: bool) {
        self.inner.set_paused(paused);
    }

    /// Enqueues a toast and returns its monotonic ID. Drops oldest entries beyond `max_visible`.
    pub fn push(&mut self, opts: ToastOptions) -> u64 {
        let priority = opts.resolved_priority();
        self.inner.push_record(
            opts.title,
            opts.description,
            priority,
            opts.duration_ms,
            opts.variant,
        )
    }

    /// Dismisses a toast by ID, returning `true` if removed.
    #[inline]
    pub fn dismiss(&mut self, id: u64) -> bool {
        self.inner.dismiss(id)
    }

    /// Removes all active toasts from the queue.
    #[inline]
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    /// Advances elapsed time by `delta_ms` and removes expired toasts, returning dismissed IDs.
    #[inline]
    pub fn tick(&mut self, delta_ms: u64) -> Vec<u64> {
        self.inner.tick(delta_ms)
    }
}

/// Imperative handle returned by [`use_toast()`] to push, dismiss, pause, and tick notifications,
/// backed directly by [`nativeview_primitives::toast::ToastController`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ToastController {
    inner: prim_toast::ToastController<ToastVariant>,
}

impl ToastController {
    /// Enqueues a toast with full [`ToastOptions`] and returns its ID.
    pub fn push(&self, opts: ToastOptions) -> u64 {
        let priority = opts.resolved_priority();
        self.inner.push_with_meta(
            opts.title,
            opts.description,
            priority,
            opts.duration_ms,
            opts.variant,
        )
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
    #[inline]
    pub fn dismiss(&self, id: u64) -> bool {
        self.inner.dismiss(id)
    }

    /// Dismisses all active toasts.
    #[inline]
    pub fn clear(&self) {
        self.inner.clear();
    }

    /// Advances toast auto-dismiss timers by `delta_ms` (gated by pause) and returns expired IDs.
    #[inline]
    pub fn tick(&self, delta_ms: u64) -> Vec<u64> {
        self.inner.tick(delta_ms)
    }

    /// Returns a snapshot of all currently active toasts.
    #[inline]
    pub fn items(&self) -> Vec<ToastItem> {
        self.inner.items()
    }

    /// Returns the number of currently active toasts.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Returns `true` when no toasts are currently active.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Returns `true` while auto-dismiss timers are paused.
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.inner.is_paused()
    }

    /// Pauses or resumes auto-dismiss timers.
    #[inline]
    pub fn set_paused(&self, paused: bool) {
        self.inner.set_paused(paused);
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
    let ctrl = ToastController {
        inner: prim_toast::ToastController::new(max_visible),
    };
    provide_context(ctrl);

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
    try_use_context::<ToastController>().unwrap_or_else(|| ToastController {
        inner: prim_toast::ToastController::new(5),
    })
}

/// Renders active toasts from the nearest [`ToastProvider`] over
/// [`nativeview_primitives::toast::Viewport`] with live-region semantics and pause-on-hover.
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
        Some(sig) => sig.with(|rt| rt.resolve_toast(props)),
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
                    let variant = item.meta;
                    let priority = item.priority;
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

                    let dismiss_btn = prim_toast::Close::builder()
                        .toast_id(id)
                        .on_dismiss(move |tid| {
                            let _ = ctrl.dismiss(tid);
                        })
                        .test_id(dismiss_tid)
                        .accessibility_label("Dismiss notification")
                        .class(Prop::Derived(Box::new(move || {
                            resolve_toast(&item_props())
                                .dismiss
                                .merge(sdism_row.clone())
                        })))
                        .children(AnyView::new(
                            Text("Dismiss")
                                .data_slot("toast-dismiss-label")
                                .class(move || {
                                    resolve_toast(&item_props())
                                        .dismiss_label
                                        .merge(sdism_lbl_row.clone())
                                }),
                        ))
                        .build();

                    prim_toast::Root::builder()
                        .priority(priority)
                        .test_id(toast_tid)
                        .class(Prop::Derived(Box::new(move || {
                            resolve_toast(&item_props()).item.merge(si_row.clone())
                        })))
                        .children(AnyView::new((body_col, dismiss_btn)))
                        .build()
                },
            );

            prim_toast::Viewport::builder()
                .open(true)
                .test_id(base_id_stack)
                .on_pause_change(move |paused| ctrl.set_paused(paused))
                .class(Prop::Derived(Box::new(move || {
                    let props = ToastRecipeProps {
                        compact: matches!(use_trait::<SizeClass>(), SizeClass::Compact),
                        ..ToastRecipeProps::default()
                    };
                    merge_slot_and_class(
                        resolve_toast(&props).viewport,
                        sv.clone(),
                        class_copy.get(),
                    )
                })))
                .nv_style(OptProp::Derived(Box::new(move || {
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
                    Some(positioned.merge_opt(nv_style_copy.get().as_ref()))
                })))
                .children(AnyView::new(toast_list))
                .build()
        },
    )
}
