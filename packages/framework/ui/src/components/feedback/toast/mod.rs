//! Accessible toast notification queue (`ToastProvider`, `use_toast`, `ToastController`,
//! `ToastViewport`, `UndoToastBridge`) composed directly over [`nativeview_primitives::toast`]
//! (`OverlayLayer::Toast`, hoisted above `OverlayLayer::Modal`).

pub mod viewport;

pub use nativeview_primitives::toast::{
    CORNER_SWIPE_DISMISS_PX, CORNER_SWIPE_REVERSAL_VELOCITY_PX_S,
    CORNER_SWIPE_RUBBER_BAND_DIM_PX, CORNER_SWIPE_VELOCITY_PX_S, CornerToastSwipePhysics,
    DEFAULT_UNDO_TOAST_DURATION_MS, ManagedToastController as ToastController,
    ManagedToastQueue as ToastQueue, ToastAction, ToastItem, ToastLive, ToastMeta, ToastOptions,
    ToastPresentation, ToastSurface, ToastVariant, UndoToastBridge, UndoToastConfig,
    UndoToastHandle, UndoToastState, corner_toast_rubber_band_offset, provide_managed_toast,
    should_dismiss_corner_swipe, use_managed_toast as use_toast,
};
pub use viewport::ToastViewport;

use nativeview_interop::traits::{HostToolkit, SizeClass, use_trait};
use nativeview_reactive::{StoredValue, Task, create_effect, on_cleanup, untrack};
use nativeview_view::{AnyView, OptTextProp, Prop, Show, View, component};

use crate::components::feedback::island_toast::IslandToastViewport;
use crate::components::layout::safe_area::use_display_cutout;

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
    let ctrl = provide_managed_toast(max_visible);
    let pres_copy = presentation.into_copy();

    if auto_dismiss {
        let timer_task = StoredValue::new(Option::<Task>::None);
        on_cleanup(move || {
            if let Some(t) = timer_task.try_write(Option::take).ok().flatten() {
                t.cancel();
            }
        });
        create_effect(move || {
            let is_live = use_trait::<HostToolkit>() != HostToolkit::Headless;
            let active_timer = is_live && ctrl.has_timed_items() && !ctrl.is_paused();
            if !active_timer {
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
                    if !ctrl.is_alive() {
                        break;
                    }
                    if untrack(|| ctrl.is_paused() || !ctrl.has_timed_items()) {
                        break;
                    }
                    let _ = ctrl.tick(100);
                    if untrack(|| !ctrl.has_timed_items()) {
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
