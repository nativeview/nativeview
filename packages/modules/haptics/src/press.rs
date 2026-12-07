//! Zero-allocation declarative press haptic dispatch and `SurfaceRuntime` X1 interceptor.
//!
//! [`dispatch_haptic_event`] implements the shared pre-dispatch rule for every host:
//! - Disabled subtrees (`is_subtree_disabled`) never fire.
//! - **All input modalities fire** (touch, pen, mouse, keyboard, AT activation).
//! - `PointerDown`: walks from target to nearest haptic/interactive owner (stopping at an inner
//!   pressable without haptics); fires `PressDown` immediately if set, otherwise calls
//!   `HapticsBackend::prepare` for `PressActivate` / `LongPress` to pre-warm platform generators.
//! - `Press`: fires `PressActivate` on the target node (never `LongPress`).
//! - `ContextMenu`: fires `LongPress` on the target node (never `PressActivate`).
//! - `ScrollEvent::Snap`: fires `Snap` on the target scroll container node.
//! - `NvModStatus::Unsupported` is swallowed silently so non-haptic platforms stay noise-free.

use nativeview_abi::{EventSet, InteractionEvent, NodeId, NvModStatus, ScrollEvent, ValidatedEvent};
use nativeview_engine::ext::input::{InputKinds, ScrollKinds};
use nativeview_engine::is_subtree_disabled;
use nativeview_store::{NodeStore, MAX_TREE_DEPTH};
use nativeview_tables::tables::Interaction;

use crate::table::{node_haptic_packed, unpack_haptic_trigger, HapticTrigger};
use crate::HapticsBackend;

/// Interaction event mask watched by declarative haptic interceptors:
/// `Press | PointerDown | ContextMenu`.
pub const HAPTICS_INPUT_KINDS: InputKinds = EventSet::from_raw(
    (1u32 << InteractionEvent::Press as u32)
        | (1u32 << InteractionEvent::PointerDown as u32)
        | (1u32 << InteractionEvent::ContextMenu as u32),
);

/// Scroll event mask watched by declarative haptic interceptors: `Snap`.
pub const HAPTICS_SCROLL_KINDS: ScrollKinds = EventSet::from_raw(1u32 << ScrollEvent::Snap as u32);

/// Finds the nearest node (starting at `target`) carrying a non-zero `nv.haptic` row for
/// `PointerDown`, stopping if an intervening ancestor owns a `Press` or `PointerDown` listener
/// without declaring a haptic (so pressing an inner button never triggers an outer container's
/// press-in or prepare haptic).
#[inline]
fn resolve_pointer_down_haptic(store: &NodeStore, target: NodeId) -> u32 {
    let mut cur = target;
    let mut depth = 0usize;
    while depth < MAX_TREE_DEPTH {
        let packed = node_haptic_packed(store, cur);
        if packed != 0 {
            return packed;
        }
        if let Some(inter) = store.try_row::<Interaction>(cur) {
            let listeners = inter.listeners();
            if listeners.contains(InteractionEvent::Press)
                || listeners.contains(InteractionEvent::PointerDown)
            {
                return 0;
            }
        }
        let Some(parent) = store.parent(cur) else {
            break;
        };
        if parent == cur || !store.is_live(parent) {
            break;
        }
        cur = parent;
        depth += 1;
    }
    0
}

/// Executes one pre-dispatch declarative haptic check against `store` and `backend` with **0 heap
/// allocations**. Returns `true` if a host op (`play` or `prepare`) was invoked and succeeded.
#[inline]
pub fn dispatch_haptic_event<B: HapticsBackend + ?Sized>(
    store: &NodeStore,
    ev: &ValidatedEvent<'_>,
    backend: &B,
) -> bool {
    let interaction = ev.interaction();
    let is_snap = interaction.is_none() && ev.scroll_event() == Some(ScrollEvent::Snap);
    if interaction.is_none() && !is_snap {
        return false;
    }
    let target = ev.node();
    if target.is_null() || !store.is_live(target) || !store.is_connected(target) {
        return false;
    }
    if is_subtree_disabled(store, target) {
        return false;
    }
    let res: Result<(), NvModStatus> = if is_snap {
        let packed = node_haptic_packed(store, target);
        let Some(style) = unpack_haptic_trigger(packed, HapticTrigger::Snap) else {
            return false;
        };
        style.play_on(backend)
    } else {
        match interaction.expect("checked interaction.is_some()") {
            InteractionEvent::Press => {
                let packed = node_haptic_packed(store, target);
                let Some(style) = unpack_haptic_trigger(packed, HapticTrigger::PressActivate) else {
                    return false;
                };
                style.play_on(backend)
            }
            InteractionEvent::PointerDown => {
                let packed = resolve_pointer_down_haptic(store, target);
                if packed == 0 {
                    return false;
                }
                if let Some(down_style) = unpack_haptic_trigger(packed, HapticTrigger::PressDown) {
                    down_style.play_on(backend)
                } else if let Some(prep_style) =
                    unpack_haptic_trigger(packed, HapticTrigger::PressActivate)
                        .or_else(|| unpack_haptic_trigger(packed, HapticTrigger::LongPress))
                {
                    backend.prepare(prep_style.to_style())
                } else {
                    return false;
                }
            }
            InteractionEvent::ContextMenu => {
                let packed = node_haptic_packed(store, target);
                let Some(style) = unpack_haptic_trigger(packed, HapticTrigger::LongPress) else {
                    return false;
                };
                style.play_on(backend)
            }
            _ => return false,
        }
    };
    match res {
        Ok(()) => true,
        // `Unsupported` (non-haptic desktop, iOS web `navigator.vibrate`, etc.) is intentionally silent.
        Err(NvModStatus::Unsupported) => false,
        Err(_) => false,
    }
}

#[cfg(feature = "runtime")]
mod runtime_adapter {
    use std::sync::Arc;

    use nativeview_abi::ValidatedEvent;
    use nativeview_engine::ext::input::{
        Disposition, InputHookId, InputInterceptor, InputPriority,
    };
    use nv_runtime::{RuntimeError, RuntimeInputCtx, SurfaceRuntime};

    use super::{dispatch_haptic_event, HAPTICS_INPUT_KINDS, HAPTICS_SCROLL_KINDS};
    use crate::HapticsBackend;

    /// Pass-through [`InputInterceptor`] (X1) for [`SurfaceRuntime`] firing declarative `nv.haptic`
    /// triggers pre-dispatch with **0 heap allocations**.
    pub struct HapticPressInterceptor<B: HapticsBackend + ?Sized = dyn HapticsBackend> {
        backend: Arc<B>,
    }

    impl<B: HapticsBackend + ?Sized> HapticPressInterceptor<B> {
        /// Creates a new interceptor backed by `backend`.
        #[inline]
        pub fn new(backend: Arc<B>) -> Self {
            Self { backend }
        }

        /// Borrows the underlying [`HapticsBackend`].
        #[inline]
        pub fn backend(&self) -> &Arc<B> {
            &self.backend
        }
    }

    impl<'a, B: HapticsBackend + ?Sized + 'static> InputInterceptor<RuntimeInputCtx<'a>>
        for HapticPressInterceptor<B>
    {
        #[inline]
        fn intercept(
            &mut self,
            ev: &ValidatedEvent<'_>,
            cx: &mut RuntimeInputCtx<'a>,
        ) -> Disposition {
            let _ = dispatch_haptic_event(cx.store(), ev, &*self.backend);
            Disposition::PassThrough
        }
    }

    /// Installs [`HapticPressInterceptor`] on `runtime` at [`InputPriority::HIGH`] for
    /// `Press | PointerDown | ContextMenu` and `ScrollEvent::Snap`.
    pub fn install_haptics_runtime<B: HapticsBackend + ?Sized + 'static>(
        runtime: &mut SurfaceRuntime,
        backend: Arc<B>,
    ) -> Result<InputHookId, RuntimeError> {
        runtime.add_input_interceptor_with_scroll_kinds(
            HAPTICS_INPUT_KINDS,
            HAPTICS_SCROLL_KINDS,
            InputPriority::HIGH,
            Box::new(HapticPressInterceptor::new(backend)),
        )
    }
}

#[cfg(feature = "runtime")]
pub use runtime_adapter::{install_haptics_runtime, HapticPressInterceptor};
