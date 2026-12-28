//! Zero-allocation [`nv_runtime::SurfaceRuntime`] adapter for `nativeview-shortcuts`.
//!
//! [`ShortcutsRuntimeInterceptor`] implements `for<'a> InputInterceptor<RuntimeInputCtx<'a>>`,
//! syncing [`ActiveShortcuts`] from `cx.store()` only when `(store.instance_id(),
//! store.commit_epoch())` changes. When an active shortcut rule requests `preventDefault()`, it
//! sets `cx.prevent_default = true` and returns [`Disposition::PassThrough`] so the app's
//! `ShortcutProvider` still receives the `KeyDown` while native hosts learn `ConsumedPreventDefault`
//! from `dispatch_events_ex`.

use nativeview_abi::ValidatedEvent;
use nativeview_engine::ext::input::{Disposition, InputHookId, InputInterceptor, InputPriority, KEY_DOWN};
use nativeview_store::NodeStore;
use nv_runtime::{RuntimeError, RuntimeInputCtx, SurfaceRuntime};

use crate::{ActiveShortcuts, PlatformKeyStyle, ShortcutInput};

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StoreInstanceId(u64);

/// Pass-through [`InputInterceptor`] marking [`RuntimeInputCtx::prevent_default`] when the
/// highest-priority active shortcut rule matching a `KeyDown` requests `preventDefault()`.
#[derive(Debug, Clone)]
pub struct ShortcutsRuntimeInterceptor {
    active: ActiveShortcuts,
    platform: PlatformKeyStyle,
    synced_store_id: StoreInstanceId,
    synced_epoch: u64,
}

impl Default for ShortcutsRuntimeInterceptor {
    fn default() -> Self {
        Self::new()
    }
}

impl ShortcutsRuntimeInterceptor {
    /// Creates an interceptor using the compile-target [`PlatformKeyStyle`].
    pub fn new() -> Self {
        Self::with_platform(PlatformKeyStyle::current_compile_target())
    }

    /// Creates an interceptor with an explicit [`PlatformKeyStyle`] (useful in cross-platform tests).
    pub fn with_platform(platform: PlatformKeyStyle) -> Self {
        Self {
            active: ActiveShortcuts::new(),
            platform,
            synced_store_id: StoreInstanceId(0),
            synced_epoch: u64::MAX,
        }
    }

    /// Returns the cached [`ActiveShortcuts`] synced from the surface store.
    #[inline]
    pub fn active(&self) -> &ActiveShortcuts {
        &self.active
    }

    /// Returns the [`PlatformKeyStyle`] used to evaluate `ModFlags::PRIMARY`.
    #[inline]
    pub const fn platform(&self) -> PlatformKeyStyle {
        self.platform
    }

    #[inline]
    fn sync_if_needed(&mut self, store: &NodeStore) {
        let store_id = StoreInstanceId(store.instance_id());
        let epoch = store.commit_epoch();
        if store_id != self.synced_store_id || epoch != self.synced_epoch {
            self.active.refresh_from_store(store);
            self.synced_store_id = store_id;
            self.synced_epoch = epoch;
        }
    }
}

impl<'a> InputInterceptor<RuntimeInputCtx<'a>> for ShortcutsRuntimeInterceptor {
    // Note: `is_active()` intentionally keeps the default `true` because `NodeStore` is only
    // observable inside `intercept(cx)`. Returning `false` after an initially empty frame would
    // prevent re-syncing when shortcuts are mounted on a later commit.
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut RuntimeInputCtx<'a>) -> Disposition {
        self.sync_if_needed(cx.store());
        if self.active.is_empty() || ev.is_composing() {
            return Disposition::PassThrough;
        }
        let flags = ev.flags();
        let in_interactive_control = flags.in_interactive_control()
            || (!ev.node().is_null()
                && nativeview_engine::is_interactive_activation_target(cx.store(), ev.node()));
        let input = ShortcutInput {
            key: ev.key(),
            code: ev.code(),
            key_code: ev.key_code(),
            meta: flags.meta(),
            ctrl: flags.ctrl(),
            shift: flags.shift(),
            alt: flags.alt(),
            repeat: flags.repeat(),
            is_composing: flags.is_composing(),
            in_text_input: flags.in_text_input(),
            in_interactive_control,
        };
        if input.is_ime_composition() {
            return Disposition::PassThrough;
        }
        let now_ms = ev.timestamp().0 / 1_000;
        if self.active.matches_prevent_default_at(&input, self.platform, now_ms) {
            cx.prevent_default = true;
        }
        Disposition::PassThrough
    }
}

/// Installs [`ShortcutsRuntimeInterceptor`] on `runtime` for `KeyDown` events at
/// [`InputPriority::HIGH`].
pub fn install_shortcuts_runtime(
    runtime: &mut SurfaceRuntime,
    platform: PlatformKeyStyle,
) -> Result<InputHookId, RuntimeError> {
    runtime.add_input_interceptor_with_priority(
        KEY_DOWN,
        InputPriority::HIGH,
        Box::new(ShortcutsRuntimeInterceptor::with_platform(platform)),
    )
}
