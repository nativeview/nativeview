//! Accessible toast notification queue (`ToastProvider`, `use_toast`, `ToastController`,
//! `ToastViewport`) composed directly over [`nativeview_primitives::toast`].

use nativeview_abi::Dimension;
use nativeview_interop::traits::{use_trait, HostToolkit, SizeClass};
use nativeview_primitives::toast as prim_toast;
use nativeview_reactive::{
    create_effect, on_cleanup, provide_context, try_use_context, untrack, Callback, ReadSignal,
    StoredValue, Task,
};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_view::{
    component, AnyView, For, Node, OptProp, OptTextProp, Prop, Show, Text, View,
};

use super::island_toast::IslandToastViewport;
use crate::components::layout::safe_area::use_display_cutout;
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

/// Visual material surface for a toast item (especially [`IslandToastViewport`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastSurface {
    /// Automatically chooses obsidian pill on Dynamic Island / notch or honors `ChromeMaterial`.
    #[default]
    Auto,
    /// Solid high-contrast opaque surface.
    Opaque,
    /// Translucent Liquid Glass (`nv.glass`) material.
    Glass,
}

/// Presentation layout used by [`ToastProvider`] when `render_viewport` is `true`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastPresentation {
    /// Traditional corner stack ([`ToastViewport`]).
    #[default]
    Corner,
    /// Cutout-anchored spring-morphing capsule ([`IslandToastViewport`]).
    Island,
    /// Uses [`IslandToastViewport`] whenever a hardware cutout is active or on compact viewports,
    /// and [`ToastViewport`] on un-notched desktop viewports.
    Adaptive,
}

/// Optional interactive action button attached to a toast notification.
#[derive(Clone)]
pub struct ToastAction {
    /// Short action button label (e.g. `"Undo"`, `"Retry"`, `"Open"`).
    pub label: String,
    /// Callback invoked when the user presses the action button.
    pub on_action: Callback<()>,
    /// Whether pressing the action button also dismisses the toast (default `true`).
    pub dismiss_on_press: bool,
}

impl std::fmt::Debug for ToastAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToastAction")
            .field("label", &self.label)
            .field("dismiss_on_press", &self.dismiss_on_press)
            .finish()
    }
}

impl PartialEq for ToastAction {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label && self.dismiss_on_press == other.dismiss_on_press
    }
}

impl Eq for ToastAction {}

/// Styled metadata carried by each [`ToastItem`] in [`ToastQueue`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToastMeta {
    /// Visual severity variant.
    pub variant: ToastVariant,
    /// Visual surface material (`Auto`, `Opaque`, `Glass`).
    pub surface: ToastSurface,
    /// Optional interactive action button.
    pub action: Option<ToastAction>,
}

/// ARIA live region politeness level for a toast item (unified with
/// [`nativeview_primitives::toast::ToastPriority`]).
pub type ToastLive = prim_toast::ToastPriority;

/// Active toast entry stored in [`ToastQueue`] (unified with
/// [`nativeview_primitives::toast::ToastRecord`]).
pub type ToastItem = prim_toast::ToastRecord<ToastMeta>;

/// Options used to enqueue a toast notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastOptions {
    /// Primary toast headline.
    pub title: String,
    /// Optional supporting description text.
    pub description: Option<String>,
    /// Visual severity variant.
    pub variant: ToastVariant,
    /// Visual surface material (`Auto`, `Opaque`, `Glass`).
    pub surface: ToastSurface,
    /// Optional interactive action button (`"Undo"`, `"Retry"`, etc.).
    pub action: Option<ToastAction>,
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
            surface: ToastSurface::Auto,
            action: None,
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

    /// Sets the visual [`ToastSurface`] (`Auto`, `Opaque`, or `Glass`).
    pub fn with_surface(mut self, surface: ToastSurface) -> Self {
        self.surface = surface;
        self
    }

    /// Enables translucent Liquid Glass (`nv.glass`) material for this toast.
    pub fn with_glass(mut self) -> Self {
        self.surface = ToastSurface::Glass;
        self
    }

    /// Attaches an interactive action button to this toast.
    pub fn with_action(
        mut self,
        label: impl Into<String>,
        on_action: impl Into<Callback<()>>,
    ) -> Self {
        self.action = Some(ToastAction {
            label: label.into(),
            on_action: on_action.into(),
            dismiss_on_press: true,
        });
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

    #[inline]
    fn into_meta(self) -> (String, Option<String>, ToastLive, Option<u64>, ToastMeta) {
        let priority = self.resolved_priority();
        let meta = ToastMeta {
            variant: self.variant,
            surface: self.surface,
            action: self.action,
        };
        (self.title, self.description, priority, self.duration_ms, meta)
    }
}

/// Pure, deterministic toast queue state machine backed by
/// [`nativeview_primitives::toast::ToastQueue`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToastQueue {
    inner: prim_toast::ToastQueue<ToastMeta>,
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
        let (title, description, priority, duration_ms, meta) = opts.into_meta();
        self.inner
            .push_record(title, description, priority, duration_ms, meta)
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
    inner: prim_toast::ToastController<ToastMeta>,
}

impl ToastController {
    /// Enqueues a toast with full [`ToastOptions`] and returns its ID.
    pub fn push(&self, opts: ToastOptions) -> u64 {
        let (title, description, priority, duration_ms, meta) = opts.into_meta();
        self.inner
            .push_with_meta(title, description, priority, duration_ms, meta)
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

    /// Schedules `opts` to be pushed after `delay_ms` milliseconds on the reactive timer driver
    /// (useful for mid-flight spring retargeting demos and deferred confirmations).
    pub fn push_after_ms(&self, delay_ms: u32, opts: ToastOptions) {
        let ctrl = *self;
        let _ = nativeview_reactive::spawn(async move {
            nativeview_timer::sleep_ms(delay_ms).await;
            if ctrl.inner.is_alive() {
                let _ = ctrl.push(opts);
            }
        });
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

/// Provides a [`ToastController`] context and optionally renders [`ToastViewport`] or
/// [`IslandToastViewport`] (selected via `presentation`).
#[component]
pub fn ToastProvider(
    #[prop(default = 5)] max_visible: usize,
    #[prop(default = true)] render_viewport: bool,
    #[prop(default)] presentation: Prop<ToastPresentation>,
    #[prop(default = true)] auto_dismiss: bool,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let ctrl = ToastController {
        inner: prim_toast::ToastController::new(max_visible),
    };
    provide_context(ctrl);
    let pres_copy = presentation.into_copy();

    // Live auto-dismiss timer loop (respects hover/focus/drag pause, no-op in headless tests).
    if auto_dismiss {
        let timer_task = StoredValue::new(Option::<Task>::None);
        on_cleanup(move || {
            if let Some(t) = timer_task.try_write(Option::take).ok().flatten() {
                t.cancel();
            }
        });
        create_effect(move || {
            let is_live = use_trait::<HostToolkit>() != HostToolkit::Headless;
            let has_timed = ctrl.items().iter().any(|it| it.duration_ms.is_some());
            if !is_live || !has_timed {
                if let Some(t) = timer_task.try_write(Option::take).ok().flatten() {
                    t.cancel();
                }
                return;
            }
            if timer_task.try_with(|t| t.is_some()).unwrap_or(false) {
                return;
            }
            let task = nativeview_reactive::spawn(async move {
                loop {
                    nativeview_timer::sleep_ms(100).await;
                    if !ctrl.inner.is_alive() {
                        break;
                    }
                    let _ = ctrl.tick(100);
                    let still_timed = untrack(|| {
                        ctrl.items().iter().any(|it| it.duration_ms.is_some())
                    });
                    if !still_timed {
                        break;
                    }
                }
                let _ = timer_task.try_write(|slot| slot.take());
            });
            let _ = timer_task.try_write(|slot| *slot = task);
        });
    }

    let viewport = if render_viewport {
        let tid_init = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
        let tid_island = tid_init.clone();
        let use_island = move || match pres_copy.get() {
            ToastPresentation::Corner => false,
            ToastPresentation::Island => true,
            ToastPresentation::Adaptive => {
                use_display_cutout().has_cutout()
                    || matches!(use_trait::<SizeClass>(), SizeClass::Compact)
            }
        };
        Some((
            Show::new(
                move || !use_island(),
                move || {
                    let mut b = ToastViewport::builder();
                    if let Some(t) = tid_init.clone() {
                        b = b.test_id(t);
                    }
                    b.build()
                },
            ),
            Show::new(use_island, move || {
                let mut b = IslandToastViewport::builder();
                if let Some(t) = tid_island.clone() {
                    b = b.test_id(t);
                }
                b.build()
            }),
        ))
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
                    let variant = item.meta.variant;
                    let action = item.meta.action.clone();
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

                    let sdism_act_base = sdism_row.clone();
                    let sdism_lbl_act_base = sdism_lbl_row.clone();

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

                    let action_btn = action.map(|act| {
                        let action_tid = format!("{base_id_items}-action-{id}");
                        let sdism_act = sdism_act_base.clone();
                        let sdism_lbl_act = sdism_lbl_act_base.clone();
                        prim_toast::Action::builder()
                            .toast_id(id)
                            .dismiss_on_press(act.dismiss_on_press)
                            .on_action(act.on_action)
                            .on_dismiss(move |tid| {
                                let _ = ctrl.dismiss(tid);
                            })
                            .test_id(action_tid)
                            .class(Prop::Derived(Box::new(move || {
                                resolve_toast(&item_props())
                                    .dismiss
                                    .merge(sdism_act.clone())
                            })))
                            .children(AnyView::new(
                                Text(act.label)
                                    .data_slot("toast-action-label")
                                    .class(move || {
                                        resolve_toast(&item_props())
                                            .dismiss_label
                                            .merge(sdism_lbl_act.clone())
                                    }),
                            ))
                            .build()
                    });

                    prim_toast::Root::builder()
                        .priority(priority)
                        .test_id(toast_tid)
                        .class(Prop::Derived(Box::new(move || {
                            resolve_toast(&item_props()).item.merge(si_row.clone())
                        })))
                        .children(AnyView::new((body_col, action_btn, dismiss_btn)))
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
