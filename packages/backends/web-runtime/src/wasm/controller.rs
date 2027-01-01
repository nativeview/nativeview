//! Surface lifecycle controller ([`WebSurfaceController`]) backing host `wasm_bindgen` wrappers.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_engine::Viewport;
use wasm_bindgen::JsValue;

use crate::host_direct::{WebDirectDrainScratch, WebDirectState};
use crate::session::{WebAppSession, DEFAULT_SURFACE_ID};
use crate::wasm_api::{
    active_shell_count_raw, remove_active_shell_if_generation, set_hud_status,
    teardown_active_shell,
};
use crate::wasm::window_env::WindowEnvHandle;
use crate::wasm_snapshot::SnapshotTrigger;
#[cfg(feature = "ssr")]
use crate::wasm_ssr::SsrRenderResult;
use crate::wasm_wake::AsyncWakeHandle;

/// Pure-Rust handle for one mounted browser surface, wrapped by host `#[wasm_bindgen]` controllers.
pub struct WebSurfaceController {
    pub(crate) app_name: &'static str,
    pub(crate) mount_id: String,
    pub(crate) surface_id: SurfaceId,
    pub(crate) generation: u64,
    pub(crate) restored_from_snapshot: bool,
    pub(crate) suspended: Rc<Cell<bool>>,
    pub(crate) window_env: WindowEnvHandle,
    pub(crate) async_wake: AsyncWakeHandle,
    pub(crate) session: Rc<RefCell<WebAppSession>>,
    pub(crate) snapshot_trigger: Option<SnapshotTrigger>,
}

impl WebSurfaceController {
    /// The session of the surface.
    pub fn session(&self) -> &Rc<RefCell<WebAppSession>> { &self.session }

    /// Pumps queued DOM events synchronously on this surface; returns `true` if a frame committed.
    pub fn pump_events(&self) -> bool {
        self.session.try_borrow_mut().ok().and_then(|mut g| g.pump_events().ok()).flatten().is_some()
    }

    /// Pumps pending reactive/async work synchronously through this surface's live `WebFrameWaker`
    /// (never `Waker::noop()`); returns `true` if a frame committed.
    pub fn pump_async_work(&self) -> bool {
        let Ok(mut guard) = self.session.try_borrow_mut() else {
            self.async_wake.wake();
            return false;
        };
        let rendered = self.async_wake.run_async_pump(&mut guard);
        if rendered && let Some(t) = self.snapshot_trigger.as_ref() {
            t.schedule_debounced();
        }
        rendered
    }

    /// Pumps queued DOM events and drains ready Direct-FFI completions and push events from `direct`.
    pub fn pump_direct_events(&self, direct: &WebDirectState) -> bool {
        const MAX_ROUNDS: usize = 8;
        let mut changed = self.pump_events();
        if !direct.has_queued() {
            return changed;
        }
        let Ok(mut session) = self.session.try_borrow_mut() else {
            return changed;
        };
        let mut scratch = WebDirectDrainScratch::with_capacity(16, 1024);
        for _ in 0..MAX_ROUNDS {
            if !direct.has_queued() {
                break;
            }
            if direct.drain_into_scratch(&mut scratch) == 0 {
                break;
            }
            changed |= session
                .dispatch_direct_scratch(&scratch)
                .ok()
                .flatten()
                .is_some();
        }
        changed
    }

    /// Saves the state between visits. `None` when the surface keeps none.
    pub fn snapshot_trigger(&self) -> Option<&SnapshotTrigger> { self.snapshot_trigger.as_ref() }
    /// The name that the app was started with.
    pub fn app_name(&self) -> String { self.app_name.to_string() }
    /// The id of the element that holds the surface.
    pub fn mount_id(&self) -> String { self.mount_id.clone() }
    /// The number of the surface.
    pub fn surface_id(&self) -> u32 { self.surface_id.raw() }
    /// How many nodes the surface has.
    pub fn node_count(&self) -> usize { self.session.borrow().node_count() }
    /// The markup that the server would send for the current state.
    #[cfg(feature = "ssr")]
    pub fn render_html(&self) -> String { self.session.borrow().render_html() }
    /// The same markup with its styles and hashes.
    #[cfg(feature = "ssr")]
    pub fn render_ssr_bundle(&self) -> SsrRenderResult { SsrRenderResult::from_output(self.session.borrow().render_ssr()) }
    /// Whether the surface took over markup of the server.
    pub fn is_hydrated(&self) -> bool {
        #[cfg(feature = "hydrate")]
        { self.session.borrow().backend().hydration_report().hydrated }
        #[cfg(not(feature = "hydrate"))]
        { false }
    }

    /// In how many places the markup of the server differed from what the app renders.
    pub fn hydration_mismatch_count(&self) -> usize {
        #[cfg(feature = "hydrate")]
        {
            self.session
                .borrow()
                .backend()
                .hydration_report()
                .mismatches
                .len()
        }
        #[cfg(not(feature = "hydrate"))]
        { 0 }
    }

    /// The same places as text, `node:expected->actual` with a space after each.
    pub fn hydration_mismatch_details(&self) -> String {
        #[cfg(feature = "hydrate")]
        {
            let session = self.session.borrow();
            let mut out = String::new();
            for m in &session.backend().hydration_report().mismatches {
                let _ = std::fmt::Write::write_fmt(
                    &mut out,
                    format_args!("{}:{}->{} ", m.node_id.raw(), m.expected_tag, m.actual_tag),
                );
            }
            out
        }
        #[cfg(not(feature = "hydrate"))]
        { String::new() }
    }

    /// How many elements of the server the app took over.
    pub fn hydration_adopted_count(&self) -> usize {
        #[cfg(feature = "hydrate")]
        {
            self.session
                .borrow()
                .backend()
                .hydration_report()
                .adopted_nodes as usize
        }
        #[cfg(not(feature = "hydrate"))]
        { 0 }
    }

    /// How many elements of the server the app had to replace.
    pub fn hydration_replaced_count(&self) -> usize {
        #[cfg(feature = "hydrate")]
        {
            self.session
                .borrow()
                .backend()
                .hydration_report()
                .replaced_nodes as usize
        }
        #[cfg(not(feature = "hydrate"))]
        { 0 }
    }

    /// How many CSS rules of the server the app uses on.
    pub fn hydration_seeded_rules(&self) -> usize {
        #[cfg(feature = "hydrate")]
        {
            self.session
                .borrow()
                .backend()
                .hydration_report()
                .reused_css_rules as usize
        }
        #[cfg(not(feature = "hydrate"))]
        { 0 }
    }

    /// How many CSS rules the surface has.
    pub fn stylesheet_rule_count(&self) -> usize {
        self.session.borrow().backend().stylesheet_rule_count()
    }

    /// How many events from before the start of the app were delivered to it.
    pub fn hydration_replayed_events(&self) -> usize {
        #[cfg(feature = "hydrate")]
        {
            self.session
                .borrow()
                .backend()
                .hydration_report()
                .replayed_events as usize
        }
        #[cfg(not(feature = "hydrate"))]
        { 0 }
    }

    /// How many controls kept what the reader had entered before the start of the app.
    pub fn hydration_reconciled_dirty_controls(&self) -> usize {
        #[cfg(feature = "hydrate")]
        {
            self.session
                .borrow()
                .backend()
                .hydration_report()
                .reconciled_dirty_controls as usize
        }
        #[cfg(not(feature = "hydrate"))]
        { 0 }
    }

    /// Whether the surface started with the state of an earlier visit.
    pub fn restored_from_snapshot(&self) -> bool {
        self.restored_from_snapshot
    }

    /// Saves the state at once. Returns `false` when nothing was saved.
    pub fn save_snapshot_now(&self) -> bool {
        self.snapshot_trigger
            .as_ref()
            .is_some_and(|t| t.flush_now(true))
    }

    /// Removes the saved state.
    pub fn clear_snapshot(&self) {
        if let Some(t) = self.snapshot_trigger.as_ref() {
            t.clear();
        }
    }

    /// Soft-keyboard height (CSS px) last delivered to the surface's `KeyboardInsets` trait.
    pub fn keyboard_inset_height(&self) -> f32 {
        self.window_env.keyboard().height
    }

    /// Whether the last delivered `KeyboardInsets` show a visible soft keyboard.
    pub fn keyboard_visible(&self) -> bool {
        self.window_env.keyboard().visible()
    }

    /// Whether the last delivered `KeyboardInsets` say the browser resized the page above the
    /// keyboard (`OS_ADJUSTS_RESIZE`).
    pub fn keyboard_os_resize(&self) -> bool {
        self.window_env.keyboard().os_adjusts_resize()
    }

    /// Applies the app's soft-keyboard presentation (document-wide: the VirtualKeyboard API's
    /// `overlaysContent` or the viewport meta's `interactive-widget`) and re-samples the keyboard.
    pub fn set_keyboard_mode(&self, mode: nativeview_abi::keyboard::KeyboardMode) {
        self.window_env.set_keyboard_mode(mode, &self.session, &self.async_wake);
    }

    /// The browser signal the keyboard is read from (`virtual-keyboard` or `visual-viewport`).
    pub fn keyboard_tier(&self) -> &'static str {
        self.window_env.keyboard_tier().name()
    }

    /// Returns `true` when the lazy per-node `ResizeObserver` is currently active on this surface.
    pub fn has_layout_observer(&self) -> bool {
        self.session.borrow().backend().has_layout_observer()
    }

    /// Returns the number of live non-root DOM elements currently observed for `LayoutEvent::Layout`.
    pub fn layout_observer_count(&self) -> usize {
        self.session.borrow().backend().layout_observer_count()
    }

    /// Gives the surface another size. Returns whether a frame was rendered.
    pub fn dispatch_viewport_resize(&self, width: f32, height: f32) -> Result<bool, JsValue> {
        let scale_factor = web_sys::window()
            .map(|w| w.device_pixel_ratio() as f32)
            .filter(|d| d.is_finite() && *d > 0.0)
            .unwrap_or(1.0);
        self.session
            .borrow_mut()
            .resize_viewport(Viewport {
                width,
                height,
                scale_factor,
            })
            .map(|timing| timing.is_some())
            .map_err(|e| JsValue::from_str(&format!("viewport resize failed: {e}")))
    }

    /// Presses a key. Returns whether a frame was rendered.
    pub fn dispatch_keydown(&self, key: &str, meta: bool, ctrl: bool) -> Result<bool, JsValue> {
        let changed = self
            .session
            .borrow_mut()
            .dispatch_keydown(key, meta, ctrl)
            .map(|timing| timing.is_some())
            .map_err(|e| JsValue::from_str(&format!("keydown dispatch failed: {e}")))?;
        if changed && let Some(t) = self.snapshot_trigger.as_ref() {
            t.schedule_debounced();
        }
        Ok(changed)
    }

    /// Stops the animations and frames of the surface, or resumes them.
    pub fn set_suspended(&self, paused: bool) {
        let was = self.suspended.replace(paused);
        if let Ok(mut guard) = self.session.try_borrow_mut() {
            guard.backend_mut().set_suspended(paused);
            if paused {
                guard.pacer_mut().cancel_all();
            } else if was {
                self.window_env.reprobe(&mut guard);
                self.async_wake.wake();
                let _ = self.async_wake.run_event_pump(&mut guard);
                let _ = guard.sync_tick_demand(crate::wake::raf::browser_now_ms());
            }
        } else if was && !paused {
            self.window_env.mark_pending_reprobe();
            self.async_wake.wake();
        }
    }

    /// Ends the surface and empties its element.
    pub fn unmount(&self) {
        if let Some(shell) = remove_active_shell_if_generation(self.surface_id, self.generation) {
            teardown_active_shell(shell, true);
            if let Some(el) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(&self.mount_id))
            {
                el.set_text_content(None);
            }
            if self.surface_id == DEFAULT_SURFACE_ID && active_shell_count_raw() == 0 {
                set_hud_status("offline", "Unmounted");
            }
        }
    }
}
