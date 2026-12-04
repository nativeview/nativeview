//! RAII 8-module [`nativeview_abi::DirectHostRegistry`] registration (`PairHostRegistration`)
//! forwarding host capability calls from `nv pair` apps to the paired remote device.

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_app_scene::spec::wire::WireAppSceneClient;
use nativeview_app_scene::{box_app_scene_host_ops, NvModAppSceneHostOps};
use nativeview_clipboard::spec::wire::WireClipboardClient;
use nativeview_clipboard::{box_clipboard_host_ops, NvModClipboardHostOps};
use nativeview_desktop_menu::spec::wire::WireDesktopMenuClient;
use nativeview_desktop_menu::{box_desktop_menu_host_ops, NvModDesktopMenuHostOps};
use nativeview_filesystem::spec::wire::WireFilesystemClient;
use nativeview_filesystem::{box_filesystem_host_ops, NvModFilesystemHostOps};
use nativeview_haptics::spec::wire::WireHapticsClient;
use nativeview_haptics::{box_haptics_host_ops, NvModHapticsHostOps};
use nativeview_linking::spec::wire::WireLinkingClient;
use nativeview_linking::{box_linking_host_ops, NvModLinkingHostOps};
use nativeview_secure_store::spec::wire::WireSecureStoreClient;
use nativeview_secure_store::{box_secure_store_host_ops, NvModSecureStoreHostOps};
use nativeview_system_env::spec::wire::WireSystemEnvClient;
use nativeview_system_env::{box_system_env_host_ops, NvModSystemEnvHostOps};

use crate::pair_host::PairByteTransport;

/// RAII owner of all 8 OS capability `OwnedHostOps` tables backed by a [`PairByteTransport`]
/// (single-surface v1 tunneling including `desktop-menu` `0x0017` and `app-scene` `0x001A`).
///
/// Calling [`Self::register_global`] installs them into [`nativeview_abi::DirectHostRegistry::global`]
/// for the lifetime of the pairing session; dropping [`PairHostRegistration`] shuts down the
/// transport and unregisters all 8 ops tables cleanly.
pub struct PairHostRegistration {
    transport: PairByteTransport,
    app_scene: OwnedHostOps<NvModAppSceneHostOps>,
    clipboard: OwnedHostOps<NvModClipboardHostOps>,
    desktop_menu: OwnedHostOps<NvModDesktopMenuHostOps>,
    filesystem: OwnedHostOps<NvModFilesystemHostOps>,
    secure_store: OwnedHostOps<NvModSecureStoreHostOps>,
    linking: OwnedHostOps<NvModLinkingHostOps>,
    system_env: OwnedHostOps<NvModSystemEnvHostOps>,
    haptics: OwnedHostOps<NvModHapticsHostOps>,
}

impl PairHostRegistration {
    /// Boxes all 8 generated `Wire<Mod>Client<PairByteTransport>` tables without modifying
    /// `DirectHostRegistry::global` (call [`Self::register_global`] for production `nv pair`).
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

    /// Registers all 8 wire-backed host ops tables into [`nativeview_abi::DirectHostRegistry::global`].
    /// Returns any failed `(module_name, status_code)` entries so callers can log or abort.
    pub fn register_global(&self) -> Result<(), Vec<(&'static str, i32)>> {
        let mut errs = Vec::new();
        let mut check = |name: &'static str, status: nativeview_abi::NvModStatus| {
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

    pub fn app_scene_ops(&self) -> &OwnedHostOps<NvModAppSceneHostOps> {
        &self.app_scene
    }

    pub fn clipboard_ops(&self) -> &OwnedHostOps<NvModClipboardHostOps> {
        &self.clipboard
    }

    pub fn desktop_menu_ops(&self) -> &OwnedHostOps<NvModDesktopMenuHostOps> {
        &self.desktop_menu
    }

    pub fn filesystem_ops(&self) -> &OwnedHostOps<NvModFilesystemHostOps> {
        &self.filesystem
    }

    pub fn secure_store_ops(&self) -> &OwnedHostOps<NvModSecureStoreHostOps> {
        &self.secure_store
    }

    pub fn linking_ops(&self) -> &OwnedHostOps<NvModLinkingHostOps> {
        &self.linking
    }

    pub fn system_env_ops(&self) -> &OwnedHostOps<NvModSystemEnvHostOps> {
        &self.system_env
    }

    pub fn haptics_ops(&self) -> &OwnedHostOps<NvModHapticsHostOps> {
        &self.haptics
    }
}

impl Drop for PairHostRegistration {
    fn drop(&mut self) {
        self.transport.shutdown();
    }
}
