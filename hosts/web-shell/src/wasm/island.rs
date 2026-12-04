//! Island entrypoint (`mount_island`) delegating lifecycle [`IslandState`] management to
//! [`nativeview_island_web::IslandController`].

use std::cell::Cell;

use nativeview_abi::SurfaceId;
use nativeview_backend_web_runtime::{MountMode, WebAppSession, clear_persisted_snapshot};
use nativeview_island::{IslandConfig, island_storage_key};
pub use nativeview_island_web::IslandController;
use nativeview_island_web::IslandMountHandle;
use wasm_bindgen::prelude::*;

use crate::app_sessions::{WebAppSessionExt, schema_version_for_slug};
use crate::wasm_shell::start_shell_surface;

thread_local! {
    static NEXT_ISLAND_SURFACE_ID: Cell<u32> = const { Cell::new(100) };
}

fn next_island_surface_id() -> SurfaceId {
    NEXT_ISLAND_SURFACE_ID.with(|cell| loop {
        let raw = cell.get();
        cell.set(raw.wrapping_add(1).max(100));
        if let Some(id) = SurfaceId::from_raw(raw) {
            return id;
        }
    })
}

fn mount_for_slug(
    slug: &str,
    mount_id: &str,
    cfg: &IslandConfig,
    hydrate: bool,
    force_reset: bool,
) -> Result<Box<dyn IslandMountHandle>, JsValue> {
    let sid = next_island_surface_id();
    let ws_url = cfg.effective_ws_url();
    let mode = MountMode::Embedded {
        snapshot_key: Some(island_storage_key(slug, Some(mount_id))),
        reset: force_reset || cfg.reset,
    };
    let ctrl = match slug {
        #[cfg(feature = "app-studio")]
        "studio" => start_shell_surface("StudioWorkspaceApp", sid, mount_id, ws_url, hydrate, mode, WebAppSession::new_studio_workspace, None)?,
        #[cfg(feature = "app-kitchen-sink")]
        "kitchen-sink" => start_shell_surface("KitchenSinkApp", sid, mount_id, ws_url, hydrate, mode, WebAppSession::new_kitchen_sink, None)?,
        other => return Err(JsValue::from_str(&format!("nativeview-web-shell bundle does not include island app '{other}'"))),
    };
    Ok(Box::new(ctrl))
}

fn clear_island_storage(slug: &str, mount_id: &str) {
    if let Some(ver) = schema_version_for_slug(slug) {
        clear_persisted_snapshot(&island_storage_key(slug, Some(mount_id)), ver);
    }
}

/// Mounts (or hydrates) the named island `app` into `#mount_id` with typed `config`.
#[wasm_bindgen]
pub fn mount_island(app: &str, mount_id: &str, config: &str) -> Result<IslandController, JsValue> {
    IslandController::mount(app, mount_id, config, Box::new(mount_for_slug), Box::new(clear_island_storage))
}
