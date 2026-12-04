//! Reusable `wasm32` island lifecycle controller ([`IslandController`]) over [`IslandState`].

use std::cell::{Cell, RefCell};

use nativeview_island::{IslandAction, IslandCommand, IslandConfig, IslandState};
use wasm_bindgen::prelude::*;

/// Host-supplied surface controller operations driven by [`IslandController`].
pub trait IslandMountHandle {
    fn set_suspended(&self, paused: bool);
    fn clear_snapshot(&self);
    fn unmount(&self);
    fn is_hydrated(&self) -> bool;
    fn hydration_mismatch_count(&self) -> usize;
}

/// Callback mounting or remounting an island surface `(slug, mount_id, cfg, hydrate, force_reset)`.
pub type MountIslandFn =
    Box<dyn Fn(&str, &str, &IslandConfig, bool, bool) -> Result<Box<dyn IslandMountHandle>, JsValue>>;

/// Callback clearing persisted snapshot state for `(slug, mount_id)`.
pub type ClearIslandStorageFn = Box<dyn Fn(&str, &str)>;

/// Lifecycle controller returned by `mount_island(app, mountId, config)` to the host page's
/// island loader (`packages/modules/island/web/src/loader.rs`).
#[wasm_bindgen]
pub struct IslandController {
    slug: String,
    mount_id: String,
    cfg: IslandConfig,
    state: Cell<IslandState>,
    inner: RefCell<Option<Box<dyn IslandMountHandle>>>,
    mount_fn: MountIslandFn,
    clear_storage_fn: ClearIslandStorageFn,
}

impl IslandController {
    /// Mounts an island with `mount_fn` and returns its managed [`IslandController`].
    pub fn mount(
        slug: &str,
        mount_id: &str,
        config: &str,
        mount_fn: MountIslandFn,
        clear_storage_fn: ClearIslandStorageFn,
    ) -> Result<Self, JsValue> {
        let cfg = IslandConfig::parse(config);
        let handle = mount_fn(slug, mount_id, &cfg, true, false)?;
        Ok(Self {
            slug: slug.to_owned(),
            mount_id: mount_id.to_owned(),
            cfg,
            state: Cell::new(IslandState::Active),
            inner: RefCell::new(Some(handle)),
            mount_fn,
            clear_storage_fn,
        })
    }

    fn step(&self, cmd: IslandCommand) -> IslandAction {
        let mut st = self.state.get();
        let act = st.transition(cmd);
        self.state.set(st);
        act
    }

    fn remount(&self, force_reset: bool) -> Result<(), JsValue> {
        if let Some(ctrl) = self.inner.borrow_mut().take() {
            ctrl.unmount();
        }
        let next = (self.mount_fn)(&self.slug, &self.mount_id, &self.cfg, false, force_reset)?;
        *self.inner.borrow_mut() = Some(next);
        Ok(())
    }
}

#[wasm_bindgen]
impl IslandController {
    pub fn suspend(&self) {
        if self.step(IslandCommand::Suspend) == IslandAction::SuspendLive
            && let Some(ctrl) = self.inner.borrow().as_ref()
        {
            ctrl.set_suspended(true);
        }
    }

    pub fn resume(&self) -> Result<(), JsValue> {
        match self.step(IslandCommand::Resume) {
            IslandAction::ResumeLive => {
                if let Some(ctrl) = self.inner.borrow().as_ref() {
                    ctrl.set_suspended(false);
                    Ok(())
                } else {
                    self.remount(false)
                }
            }
            IslandAction::RemountFresh => self.remount(true),
            _ => Ok(()),
        }
    }

    pub fn reset(&self) -> Result<(), JsValue> {
        let action = self.step(IslandCommand::Reset);
        if action == IslandAction::Noop {
            return Ok(());
        }
        (self.clear_storage_fn)(&self.slug, &self.mount_id);
        if let Some(ctrl) = self.inner.borrow_mut().take() {
            ctrl.clear_snapshot();
            ctrl.unmount();
        }
        if action == IslandAction::RemountFresh {
            self.remount(true)?;
        }
        Ok(())
    }

    pub fn unmount(&self) {
        if self.step(IslandCommand::Unmount) == IslandAction::Unmount
            && let Some(ctrl) = self.inner.borrow_mut().take()
        {
            ctrl.unmount();
        }
    }

    #[wasm_bindgen(getter)]
    pub fn mount_id(&self) -> String {
        self.mount_id.clone()
    }

    pub fn is_hydrated(&self) -> bool {
        self.inner.borrow().as_ref().is_some_and(|c| c.is_hydrated())
    }

    pub fn hydration_mismatch_count(&self) -> usize {
        self.inner
            .borrow()
            .as_ref()
            .map_or(0, |c| c.hydration_mismatch_count())
    }
}
