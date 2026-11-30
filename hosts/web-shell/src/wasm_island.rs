//! Island entrypoint (`mount_island`) and [`IslandController`] for `nve-web-shell` bundles.
//!
//! Matches the ES-module contract expected by `packages/modules/island/web/src/loader.rs`:
//! `mount_island(app, mountId, config)` returns a controller with `suspend()`, `resume()`,
//! `reset()`, and `unmount()`.

use std::cell::{Cell, RefCell};

use nve_abi::SurfaceId;
use wasm_bindgen::prelude::*;

use crate::session::WebAppSession;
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

/// Typed configuration parsed from the `config` string handed to [`mount_island`]
/// (`key=value&...`, e.g. `sync=wss://host/ws&room=demo&reset=1`). Never reads `window.location`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct IslandConfig {
    pub sync_url: Option<String>,
    pub room: Option<String>,
    pub token: Option<String>,
    pub reset: bool,
}

impl IslandConfig {
    pub(crate) fn parse(raw: &str) -> Self {
        let mut out = Self::default();
        for pair in raw.trim_start_matches('?').split('&') {
            let Some((k, v)) = pair.split_once('=') else {
                if pair == "reset" {
                    out.reset = true;
                }
                continue;
            };
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            match k.trim() {
                "sync" | "ws" => out.sync_url = Some(v.to_string()),
                "room" => out.room = Some(v.to_string()),
                "token" => out.token = Some(v.to_string()),
                "reset" => out.reset = v == "1" || v.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
        out
    }

    pub(crate) fn effective_ws_url(&self) -> Option<String> {
        let base = self.sync_url.as_deref()?;
        let mut url = base.to_string();
        let mut sep = if url.contains('?') { '&' } else { '?' };
        if let Some(ref room) = self.room {
            url.push(sep);
            url.push_str("room=");
            url.push_str(room);
            sep = '&';
        }
        if let Some(ref token) = self.token {
            url.push(sep);
            url.push_str("token=");
            url.push_str(token);
        }
        Some(url)
    }
}

fn schema_version_for_slug(slug: &str) -> u32 {
    match slug {
        "studio" | "kitchen-sink" => 1,
        _ => 1,
    }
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
    suspended: Cell<bool>,
    pending_reset: Cell<bool>,
    inner: RefCell<Option<WebAppController>>,
}

#[wasm_bindgen]
impl IslandController {
    /// Pauses event/async pumping and snapshot scheduling while keeping the live session and DOM
    /// intact (zero state loss, zero flash on resume).
    pub fn suspend(&self) {
        if self.suspended.replace(true) {
            return;
        }
        if let Some(ctrl) = self.inner.borrow().as_ref() {
            ctrl.set_suspended(true);
        }
    }

    /// Resumes a suspended island, applying any reset requested while paused.
    pub fn resume(&self) -> Result<(), JsValue> {
        if !self.suspended.replace(false) {
            return Ok(());
        }
        if self.pending_reset.replace(false) {
            if let Some(ctrl) = self.inner.borrow_mut().take() {
                ctrl.unmount();
            }
            let ctrl = mount_for_slug(&self.slug, &self.mount_id, &self.cfg, false, true)?;
            *self.inner.borrow_mut() = Some(ctrl);
            return Ok(());
        }
        if let Some(ctrl) = self.inner.borrow().as_ref() {
            ctrl.set_suspended(false);
        } else {
            let ctrl = mount_for_slug(&self.slug, &self.mount_id, &self.cfg, false, false)?;
            *self.inner.borrow_mut() = Some(ctrl);
        }
        Ok(())
    }

    /// Resets the island in place: clears its per-instance persisted state (even while suspended
    /// or without a live controller), unmounts, and mounts fresh when active.
    pub fn reset(&self) -> Result<(), JsValue> {
        let storage_key = format!("{}:{}", self.slug, self.mount_id);
        clear_persisted_snapshot(&storage_key, schema_version_for_slug(&self.slug));
        if let Some(ctrl) = self.inner.borrow_mut().take() {
            ctrl.clear_snapshot();
            ctrl.unmount();
        }
        if self.suspended.get() {
            self.pending_reset.set(true);
        } else {
            let ctrl = mount_for_slug(&self.slug, &self.mount_id, &self.cfg, false, true)?;
            *self.inner.borrow_mut() = Some(ctrl);
        }
        Ok(())
    }

    /// Permanently tears down the island and clears its mount root.
    pub fn unmount(&self) {
        self.suspended.set(true);
        self.pending_reset.set(false);
        if let Some(ctrl) = self.inner.borrow_mut().take() {
            ctrl.unmount();
        }
    }

    #[wasm_bindgen(getter)]
    pub fn mount_id(&self) -> String {
        self.mount_id.clone()
    }

    pub fn is_hydrated(&self) -> bool {
        self.inner
            .borrow()
            .as_ref()
            .is_some_and(WebAppController::is_hydrated)
    }

    pub fn hydration_mismatch_count(&self) -> usize {
        self.inner
            .borrow()
            .as_ref()
            .map_or(0, WebAppController::hydration_mismatch_count)
    }
}

/// Mounts (or hydrates) the named island `app` into `#mount_id` with typed `config`.
#[wasm_bindgen]
pub fn mount_island(
    app: &str,
    mount_id: &str,
    config: &str,
) -> Result<IslandController, JsValue> {
    let cfg = IslandConfig::parse(config);
    let ctrl = mount_for_slug(app, mount_id, &cfg, true, false)?;
    Ok(IslandController {
        slug: app.to_string(),
        mount_id: mount_id.to_string(),
        cfg,
        suspended: Cell::new(false),
        pending_reset: Cell::new(false),
        inner: RefCell::new(Some(ctrl)),
    })
}
