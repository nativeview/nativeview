//! RAII 8-module [`nve_abi::DirectHostRegistry`] registration (`PairHostRegistration`)
//! forwarding host capability calls from `nve pair` apps to the paired remote device.

use std::sync::Arc;

use nve_abi::OwnedHostOps;
use nve_app_scene::generated::wire::WireAppSceneClient;
use nve_app_scene::{box_app_scene_host_ops, NveModAppSceneHostOps};
use nve_clipboard::generated::wire::WireClipboardClient;
use nve_clipboard::{box_clipboard_host_ops, NveModClipboardHostOps};
use nve_desktop_menu::generated::wire::WireDesktopMenuClient;
use nve_desktop_menu::{box_desktop_menu_host_ops, NveModDesktopMenuHostOps};
use nve_filesystem::generated::wire::WireFilesystemClient;
use nve_filesystem::{box_filesystem_host_ops, NveModFilesystemHostOps};
use nve_haptics::generated::wire::WireHapticsClient;
use nve_haptics::{box_haptics_host_ops, NveModHapticsHostOps};
use nve_linking::generated::wire::WireLinkingClient;
use nve_linking::{box_linking_host_ops, NveModLinkingHostOps};
use nve_secure_store::generated::wire::WireSecureStoreClient;
use nve_secure_store::{box_secure_store_host_ops, NveModSecureStoreHostOps};
use nve_system_env::generated::wire::WireSystemEnvClient;
use nve_system_env::{box_system_env_host_ops, NveModSystemEnvHostOps};

use crate::pair_host::PairByteTransport;

/// RAII owner of all 8 OS capability `OwnedHostOps` tables backed by a [`PairByteTransport`]
/// (single-surface v1 tunneling including `desktop-menu` `0x0017` and `app-scene` `0x001A`).
///
/// Calling [`Self::register_global`] installs them into [`nve_abi::DirectHostRegistry::global`]
/// for the lifetime of the pairing session; dropping [`PairHostRegistration`] shuts down the
/// transport and unregisters all 8 ops tables cleanly.
pub struct PairHostRegistration {
    transport: PairByteTransport,
    app_scene: OwnedHostOps<NveModAppSceneHostOps>,
    clipboard: OwnedHostOps<NveModClipboardHostOps>,
    desktop_menu: OwnedHostOps<NveModDesktopMenuHostOps>,
    filesystem: OwnedHostOps<NveModFilesystemHostOps>,
    secure_store: OwnedHostOps<NveModSecureStoreHostOps>,
    linking: OwnedHostOps<NveModLinkingHostOps>,
    system_env: OwnedHostOps<NveModSystemEnvHostOps>,
    haptics: OwnedHostOps<NveModHapticsHostOps>,
}

impl PairHostRegistration {
    /// Boxes all 8 generated `Wire<Mod>Client<PairByteTransport>` tables without modifying
    /// `DirectHostRegistry::global` (call [`Self::register_global`] for production `nve pair`).
    pub fn new(transport: PairByteTransport) -> Self {
        Self {
            app_scene: box_app_scene_host_ops(Arc::new(WireAppSceneClient::new(transport.clone()))),
            clipboard: box_clipboard_host_ops(Arc::new(WireClipboardClient::new(
                transport.clone(),
            ))),
            desktop_menu: box_desktop_menu_host_ops(Arc::new(WireDesktopMenuClient::new(
                transport.clone(),
            ))),
            filesystem: box_filesystem_host_ops(Arc::new(WireFilesystemClient::new(
                transport.clone(),
            ))),
            secure_store: box_secure_store_host_ops(Arc::new(WireSecureStoreClient::new(
                transport.clone(),
            ))),
            linking: box_linking_host_ops(Arc::new(WireLinkingClient::new(transport.clone()))),
            system_env: box_system_env_host_ops(Arc::new(WireSystemEnvClient::new(
                transport.clone(),
            ))),
            haptics: box_haptics_host_ops(Arc::new(WireHapticsClient::new(transport.clone()))),
            transport,
        }
    }

    /// Registers all 8 wire-backed host ops tables into [`nve_abi::DirectHostRegistry::global`].
    /// Returns any failed `(module_name, status_code)` entries so callers can log or abort.
    pub fn register_global(&self) -> Result<(), Vec<(&'static str, i32)>> {
        let mut errs = Vec::new();
        let mut check = |name: &'static str, status: nve_abi::NveModStatus| {
            if !status.is_ok() {
                errs.push((name, status as i32));
            }
        };
        check("app-scene", self.app_scene.register_global());
        check("clipboard", self.clipboard.register_global());
        check("desktop-menu", self.desktop_menu.register_global());
        check("filesystem", self.filesystem.register_global());
        check("secure-store", self.secure_store.register_global());
        check("linking", self.linking.register_global());
        check("system-env", self.system_env.register_global());
        check("haptics", self.haptics.register_global());
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs)
        }
    }

    pub fn transport(&self) -> &PairByteTransport {
        &self.transport
    }

    pub fn app_scene_ops(&self) -> &OwnedHostOps<NveModAppSceneHostOps> {
        &self.app_scene
    }

    pub fn clipboard_ops(&self) -> &OwnedHostOps<NveModClipboardHostOps> {
        &self.clipboard
    }

    pub fn desktop_menu_ops(&self) -> &OwnedHostOps<NveModDesktopMenuHostOps> {
        &self.desktop_menu
    }

    pub fn filesystem_ops(&self) -> &OwnedHostOps<NveModFilesystemHostOps> {
        &self.filesystem
    }

    pub fn secure_store_ops(&self) -> &OwnedHostOps<NveModSecureStoreHostOps> {
        &self.secure_store
    }

    pub fn linking_ops(&self) -> &OwnedHostOps<NveModLinkingHostOps> {
        &self.linking
    }

    pub fn system_env_ops(&self) -> &OwnedHostOps<NveModSystemEnvHostOps> {
        &self.system_env
    }

    pub fn haptics_ops(&self) -> &OwnedHostOps<NveModHapticsHostOps> {
        &self.haptics
    }
}

impl Drop for PairHostRegistration {
    fn drop(&mut self) {
        self.transport.shutdown();
    }
}
