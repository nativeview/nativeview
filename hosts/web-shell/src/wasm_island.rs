//! Island entrypoint (`mount_island`) and [`IslandController`] for `nve-web-shell` bundles.
//!
//! Matches the ES-module contract expected by `packages/modules/island/web/src/loader.rs`:
//! `mount_island(app, mountId, config)` returns a controller with `suspend()`, `resume()`,
//! `reset()`, and `unmount()`.

use std::cell::{Cell, RefCell};

use nve_abi::SurfaceId;
use nve_island::{island_storage_key, IslandAction, IslandCommand, IslandConfig, IslandState};
use wasm_bindgen::prelude::*;

use crate::session::{SessionApp, WebAppSession};
use crate::wasm_api::{start_surface_app_with_mode, MountMode, WebAppController};
use crate::wasm_snapshot::clear_persisted_snapshot;

thread_local! {
    static NEXT_ISLAND_SURFACE_ID: Cell<u32> = const { Cell::new(100) };
}

fn next_island_surface_id() -> SurfaceId {
    NEXT_ISLAND_SURFACE_ID.with(|cell| {
        let mut raw = cell.get();
        loop {
            let next = raw.wrapping_add(1).max(100);
            cell.set(next);
            if let Some(id) = SurfaceId::from_raw(raw) {
                return id;
            }
            raw = next;
        }
    })
}

fn mount_for_slug(
    slug: &str,
    mount_id: &str,
    cfg: &IslandConfig,
    hydrate: bool,
    force_reset: bool,
) -> Result<WebAppController, JsValue> {
    let sid = next_island_surface_id();
    let ws_url = cfg.effective_ws_url();
    let mode = MountMode::Island {
        instance: mount_id,
        reset: force_reset || cfg.reset,
    };
    match slug {
        #[cfg(feature = "app-studio")]
        "studio" => start_surface_app_with_mode(
            "StudioWorkspaceApp",
            sid,
            mount_id,
            ws_url,
            hydrate,
            mode,
            WebAppSession::new_studio_workspace,
            None,
        ),
        #[cfg(feature = "app-kitchen-sink")]
        "kitchen-sink" => start_surface_app_with_mode(
            "KitchenSinkApp",
            sid,
            mount_id,
            ws_url,
            hydrate,
            mode,
            WebAppSession::new_kitchen_sink,
            None,
        ),
        other => Err(JsValue::from_str(&format!(
            "nve-web-shell bundle does not include island app '{other}'"
        ))),
    }
}

/// Lifecycle controller returned by [`mount_island`] to the host page's island loader.
#[wasm_bindgen]
pub struct IslandController {
    slug: String,
    mount_id: String,
    cfg: IslandConfig,
    state: Cell<IslandState>,
    inner: RefCell<Option<WebAppController>>,
}

impl IslandController {
    fn clear_storage(&self) {
        if let Some(ver) = SessionApp::schema_version_for_slug(&self.slug) {
            let key = island_storage_key(&self.slug, Some(&self.mount_id));
            clear_persisted_snapshot(&key, ver);
        }
    }
}

#[wasm_bindgen]
impl IslandController {
    /// Pauses event/async pumping and snapshot scheduling while keeping the live session and DOM
    /// intact (zero state loss, zero flash on resume).
    fn step(&self, cmd: IslandCommand) -> IslandAction {
        let mut st = self.state.get();
        let act = st.transition(cmd);
        self.state.set(st);
        act
    }

    fn remount(&self, force_reset: bool) -> Result<(), JsValue> {
        if let Some(ctrl) = self.inner.borrow_mut().take() { ctrl.unmount(); }
        *self.inner.borrow_mut() = Some(mount_for_slug(&self.slug, &self.mount_id, &self.cfg, false, force_reset)?);
        Ok(())
    }

    pub fn suspend(&self) {
        if self.step(IslandCommand::Suspend) == IslandAction::SuspendLive
            && let Some(ctrl) = self.inner.borrow().as_ref()
        { ctrl.set_suspended(true); }
    }

    /// Resumes a suspended island, applying any reset requested while paused (no-op after unmount).
    pub fn resume(&self) -> Result<(), JsValue> {
        match self.step(IslandCommand::Resume) {
            IslandAction::ResumeLive => {
                if let Some(ctrl) = self.inner.borrow().as_ref() { ctrl.set_suspended(false); Ok(()) }
                else { self.remount(false) }
            }
            IslandAction::RemountFresh => self.remount(true),
            _ => Ok(()),
        }
    }

    /// Resets the island in place: clears persisted state, unmounts, and remounts when active.
    pub fn reset(&self) -> Result<(), JsValue> {
        let action = self.step(IslandCommand::Reset);
        if action == IslandAction::Noop { return Ok(()); }
        self.clear_storage();
        if let Some(ctrl) = self.inner.borrow_mut().take() { ctrl.clear_snapshot(); ctrl.unmount(); }
        if action == IslandAction::RemountFresh { self.remount(true)?; }
        Ok(())
    }

    /// Permanently tears down the island and clears its mount root.
    pub fn unmount(&self) {
        if self.step(IslandCommand::Unmount) == IslandAction::Unmount
            && let Some(ctrl) = self.inner.borrow_mut().take()
        { ctrl.unmount(); }
    }

    #[wasm_bindgen(getter)]
    pub fn mount_id(&self) -> String { self.mount_id.clone() }
    pub fn is_hydrated(&self) -> bool { self.inner.borrow().as_ref().is_some_and(WebAppController::is_hydrated) }
    pub fn hydration_mismatch_count(&self) -> usize { self.inner.borrow().as_ref().map_or(0, WebAppController::hydration_mismatch_count) }
}

/// Mounts (or hydrates) the named island `app` into `#mount_id` with typed `config`.
#[wasm_bindgen]
pub fn mount_island(app: &str, mount_id: &str, config: &str) -> Result<IslandController, JsValue> {
    let cfg = IslandConfig::parse(config);
    let ctrl = mount_for_slug(app, mount_id, &cfg, true, false)?;
    Ok(IslandController { slug: app.to_string(), mount_id: mount_id.to_string(), cfg, state: Cell::new(IslandState::Active), inner: RefCell::new(Some(ctrl)) })
}
