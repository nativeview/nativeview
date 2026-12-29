//! Renderer-agnostic declarative GPU external-texture table (`GpuSurface`), dual-publishing
//! [`GpuSurfaceFrameHub`], and [`cpu_rgba_lease`] helper.
//!
//! `GpuSurfaceFrameHub` always updates its local [`ExternalFrameHub`] (for in-process Skia,
//! headless renderers, and unit tests) and, when a native host registers the `GpuSurface`
//! Direct-FFI service ([`crate::spec::NvModGpuSurfaceHostOps`]) or one is explicitly bound,
//! forwards GPU handles via zero-alloc [`DirectGpuSurfaceClient::publish_gpu_frame`] with
//! automatic fallback to [`DirectGpuSurfaceClient::publish_cpu_frame`] when the host does not
//! support that GPU backing.

use core::fmt;
use core::mem::size_of;
use std::sync::{Arc, OnceLock, RwLock};

use nativeview_abi::{
    LocalAsyncTable, NvDirectHostEnv, SurfaceToken, NV_DIRECT_ABI_VERSION,
};
use nativeview_resources::external_frame::{
    ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, ExternalTextureId,
    FrameBackingKind, FramePixelFormat, FrameWakeFn, LatestFrameSlot,
};
use nativeview_store::NvTable;

use crate::spec::{
    CpuFrameDescriptor, DirectGpuSurfaceClient, GpuFrameDescriptor, GpuSurfaceBackingKind,
    GpuSurfaceCapabilities, GpuSurfacePixelFormat,
};

mod forward;

use self::forward::forward_lease_to_client;
pub use self::forward::cpu_rgba_lease;
#[cfg(feature = "view")]
pub use self::forward::{gpu_surface_view, GpuSurfaceModifier};

/// High-bit namespace tag isolating `GpuSurface` [`ExternalTextureId`]s from video/camera IDs.
pub const GPU_SURFACE_TEXTURE_TAG: u64 = 0x4750_5500_0000_0000;

/// Exact C-ABI POD size in bytes of [`GpuSurfaceCapabilities`].
pub const GPU_SURFACE_CAPABILITIES_REPR_C_LEN: usize = 8;

/// Exact C-ABI POD size in bytes of [`CpuFrameDescriptor`].
pub const CPU_FRAME_DESCRIPTOR_REPR_C_LEN: usize = 32;

/// Exact C-ABI POD size in bytes of [`GpuFrameDescriptor`].
pub const GPU_FRAME_DESCRIPTOR_REPR_C_LEN: usize = 48;

const _: () = {
    assert!(size_of::<GpuSurfaceCapabilities>() == GPU_SURFACE_CAPABILITIES_REPR_C_LEN);
    assert!(size_of::<CpuFrameDescriptor>() == CPU_FRAME_DESCRIPTOR_REPR_C_LEN);
    assert!(size_of::<GpuFrameDescriptor>() == GPU_FRAME_DESCRIPTOR_REPR_C_LEN);

    assert!(GpuSurfaceBackingKind::CpuBuffer as u8 == FrameBackingKind::CpuBuffer as u8);
    assert!(GpuSurfaceBackingKind::Iosurface as u8 == FrameBackingKind::Iosurface as u8);
    assert!(
        GpuSurfaceBackingKind::AndroidHardwareBuffer as u8
            == FrameBackingKind::AndroidHardwareBuffer as u8
    );
    assert!(
        GpuSurfaceBackingKind::D3d11SharedHandle as u8
            == FrameBackingKind::D3d11SharedHandle as u8
    );
    assert!(GpuSurfaceBackingKind::DmaBuf as u8 == FrameBackingKind::DmaBuf as u8);

    assert!(GpuSurfacePixelFormat::Bgra8 as u8 == FramePixelFormat::Bgra8 as u8);
    assert!(GpuSurfacePixelFormat::Rgba8 as u8 == FramePixelFormat::Rgba8 as u8);
};

/// Maps a non-zero `surface_id` to its namespaced [`ExternalTextureId`] (`0` -> `NONE`).
#[must_use]
#[inline]
pub const fn gpu_surface_texture_id(surface_id: u32) -> ExternalTextureId {
    if surface_id == 0 {
        ExternalTextureId::NONE
    } else {
        ExternalTextureId::new(GPU_SURFACE_TEXTURE_TAG | (surface_id as u64))
    }
}

nativeview_store::word_newtype! {
    /// Zero-cost `#[repr(transparent)]` GPU external-texture surface identifier (`0` = unbound).
    pub struct GpuSurfaceId(pub u32);
}

impl GpuSurfaceId {
    /// Unbound sentinel (`0`).
    pub const NONE: Self = Self(0);

    /// Returns the underlying `u32` surface identifier.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the underlying `u32` surface identifier.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Returns `true` when unbound (`0`).
    #[must_use]
    #[inline(always)]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Encodes the surface identifier into its `NvTable` word representation.
    #[inline(always)]
    pub const fn to_word(self) -> u32 {
        self.0
    }
}

impl fmt::Display for GpuSurfaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Declarative `NvTable` row (`"nv.gpu_surface"`) binding a UI node directly to a live
/// GPU external-texture surface without touching `Image` or `ImageCache`.
#[derive(NvTable)]
#[nv_table(
    name = "nv.gpu_surface",
    storage = "sparse",
    flags = "publish",
    priority = 120
)]
pub struct GpuSurface {
    /// Non-zero producer surface identifier mapped via [`gpu_surface_texture_id`].
    #[effect(realize, paint)]
    #[default(GpuSurfaceId::NONE)]
    pub surface_id: GpuSurfaceId,
    /// Monotonic frame revision incremented on publish to trigger repaint when needed.
    #[effect(paint)]
    #[default(0u32)]
    pub frame_rev: u32,
}

struct BoundDirectHost {
    client: DirectGpuSurfaceClient,
    caps: Option<GpuSurfaceCapabilities>,
}

impl BoundDirectHost {
    fn new(client: DirectGpuSurfaceClient) -> Self {
        let caps = client.capabilities().ok();
        Self { client, caps }
    }
}

/// Shared lock-free hub holding the latest [`ExternalFrameLease`] per `surface_id` and
/// optionally dual-publishing frames to a native host Direct-FFI `GpuSurface` service (`0x0020`).
pub struct GpuSurfaceFrameHub {
    inner: ExternalFrameHub,
    direct_host: RwLock<Option<Arc<BoundDirectHost>>>,
    surface_token: RwLock<SurfaceToken>,
    tracked_surfaces: RwLock<Vec<u32>>,
}

impl fmt::Debug for GpuSurfaceFrameHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let has_direct_host = self
            .direct_host
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        f.debug_struct("GpuSurfaceFrameHub")
            .field("inner", &self.inner)
            .field("has_bound_direct_host", &has_direct_host)
            .finish()
    }
}

impl Default for GpuSurfaceFrameHub {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuSurfaceFrameHub {
    /// Returns the process-wide shared hub for desktop and native-shell hosts.
    #[must_use]
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<GpuSurfaceFrameHub>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self::new())))
    }

    /// Creates a new isolated [`GpuSurfaceFrameHub`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: ExternalFrameHub::new(),
            direct_host: RwLock::new(None),
            surface_token: RwLock::new(SurfaceToken::NULL),
            tracked_surfaces: RwLock::new(Vec::new()),
        }
    }

    /// Creates a new [`GpuSurfaceFrameHub`] invoking `waker` whenever a new frame is published.
    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        Self {
            inner: ExternalFrameHub::with_waker(waker),
            direct_host: RwLock::new(None),
            surface_token: RwLock::new(SurfaceToken::NULL),
            tracked_surfaces: RwLock::new(Vec::new()),
        }
    }

    /// Creates a new isolated [`GpuSurfaceFrameHub`] bound to an explicit Direct-FFI host client.
    #[must_use]
    pub fn with_direct_client(client: DirectGpuSurfaceClient) -> Self {
        let hub = Self::new();
        hub.bind_direct_client(Some(client));
        hub
    }

    /// Binds or clears an explicit [`DirectGpuSurfaceClient`] for Direct-FFI frame forwarding.
    ///
    /// When `None` is bound, [`Self::publish_surface`] and [`Self::remove_surface`] still resolve
    /// any host service registered in `DirectHostRegistry::global()`.
    pub fn bind_direct_client(&self, client: Option<DirectGpuSurfaceClient>) {
        // Query capabilities and drop any previous host outside the lock to prevent re-entrancy deadlocks.
        let next = client.map(|c| Arc::new(BoundDirectHost::new(c)));
        let prev = {
            let mut guard = self.direct_host.write().unwrap_or_else(|e| e.into_inner());
            core::mem::replace(&mut *guard, next)
        };
        drop(prev);
    }

    /// Updates the [`SurfaceToken`] used when resolving the global Direct-FFI `GpuSurface` host.
    pub fn bind_surface_token(&self, surface: SurfaceToken) {
        let mut guard = self.surface_token.write().unwrap_or_else(|e| e.into_inner());
        *guard = surface.canonicalize();
    }

    /// Safely binds or clears a host-provided [`NvDirectHostEnv`] (e.g. received in
    /// `NvApp::bind_direct_host`) without requiring `unsafe` in `unsafe_code = "deny"` app crates.
    ///
    /// When `Some(env)` is supplied, updates the hub's [`SurfaceToken`] from `env.surface` and
    /// resolves the host's `GpuSurface` Direct-FFI ops table (`0x0020`) if present and valid.
    /// Passing `None` clears both the bound Direct-FFI client and the stored [`SurfaceToken`].
    pub fn bind_direct_host_env(&self, env: Option<NvDirectHostEnv>) {
        match env {
            Some(env) => {
                self.bind_surface_token(env.surface);
                let client = if env.abi_version == NV_DIRECT_ABI_VERSION
                    && (env.struct_size as usize) >= size_of::<NvDirectHostEnv>()
                {
                    let local_async = Arc::new(LocalAsyncTable::new());
                    // SAFETY: `env`'s ABI version and struct size were validated above, and
                    // `DirectGpuSurfaceClient::from_env` resolves and validates the non-null,
                    // aligned, full-sized `NvModGpuSurfaceHostOps` table through `env.resolve_ops`.
                    // The host keeps the resolved ops table live until `bind_direct_host(None)`
                    // invokes `bind_direct_host_env(None)` to clear the bound client.
                    unsafe { DirectGpuSurfaceClient::from_env(env, local_async) }
                } else {
                    None
                };
                self.bind_direct_client(client);
            }
            None => {
                self.bind_surface_token(SurfaceToken::NULL);
                self.bind_direct_client(None);
            }
        }
    }

    /// Queries the mounted Direct-FFI host's [`GpuSurfaceCapabilities`], if a host is available.
    #[must_use]
    pub fn host_capabilities(&self) -> Option<GpuSurfaceCapabilities> {
        let bound = self
            .direct_host
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(bound) = bound {
            return bound.caps.or_else(|| bound.client.capabilities().ok());
        }
        let surface = *self.surface_token.read().unwrap_or_else(|e| e.into_inner());
        DirectGpuSurfaceClient::for_surface(surface).and_then(|c| c.capabilities().ok())
    }

    /// Returns the underlying [`ExternalFrameHub`].
    #[inline]
    pub fn inner(&self) -> &ExternalFrameHub {
        &self.inner
    }

    /// Replaces or clears the optional wake callback fired on frame publish.
    pub fn bind_waker(&self, waker: Option<FrameWakeFn>) {
        self.inner.bind_waker(waker);
    }

    /// Returns or creates the [`LatestFrameSlot`] for `surface_id` (`None` when `surface_id == 0`).
    #[must_use]
    pub fn surface_slot(&self, surface_id: u32) -> Option<Arc<LatestFrameSlot>> {
        self.inner
            .get_or_create_slot(gpu_surface_texture_id(surface_id))
    }

    /// Publishes the latest rendered GPU or CPU [`ExternalFrameLease`] for `surface_id`.
    ///
    /// Always updates the local [`ExternalFrameHub`] AND forwards to the mounted Direct-FFI
    /// host service (if any). On GPU-backed leases, invokes zero-alloc `publish_gpu_frame` and
    /// gracefully falls back to `publish_cpu_frame` if the host does not support that GPU backing.
    pub fn publish_surface(&self, surface_id: u32, lease: ExternalFrameLease) -> bool {
        let texture_id = gpu_surface_texture_id(surface_id);
        if !texture_id.is_valid() {
            return false;
        }
        self.track_surface(surface_id);
        self.forward_publish_to_host(surface_id, &lease);
        self.inner.publish(texture_id, lease)
    }

    /// Acquires the most recently published [`ExternalFrameLease`] for `surface_id`.
    #[must_use]
    pub fn acquire_latest_surface(&self, surface_id: u32) -> Option<ExternalFrameLease> {
        self.inner
            .acquire_latest(gpu_surface_texture_id(surface_id))
    }

    /// Removes `surface_id`'s slot, forwards removal to any mounted Direct-FFI host, and drops
    /// any retained frame lease.
    pub fn remove_surface(&self, surface_id: u32) -> bool {
        let texture_id = gpu_surface_texture_id(surface_id);
        if !texture_id.is_valid() {
            return false;
        }
        self.untrack_surface(surface_id);
        let removed = self.inner.remove(texture_id);
        self.forward_remove_to_host(surface_id);
        removed
    }

    /// Clears all buffered GPU surface frame slots in the local hub and removes them from any
    /// mounted Direct-FFI host.
    pub fn clear(&self) {
        let ids: Vec<u32> = {
            let mut guard = self
                .tracked_surfaces
                .write()
                .unwrap_or_else(|e| e.into_inner());
            core::mem::take(&mut *guard)
        };
        self.inner.clear();
        for id in ids {
            self.forward_remove_to_host(id);
        }
    }

    #[inline]
    fn track_surface(&self, surface_id: u32) {
        if self
            .tracked_surfaces
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&surface_id)
        {
            return;
        }
        let mut guard = self
            .tracked_surfaces
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if !guard.contains(&surface_id) {
            guard.push(surface_id);
        }
    }

    fn untrack_surface(&self, surface_id: u32) {
        let mut guard = self
            .tracked_surfaces
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|&id| id == surface_id) {
            guard.swap_remove(pos);
        }
    }

    fn forward_publish_to_host(&self, surface_id: u32, lease: &ExternalFrameLease) {
        let bound = self
            .direct_host
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(bound) = bound {
            forward_lease_to_client(&bound.client, bound.caps, surface_id, lease);
            return;
        }
        let surface = *self.surface_token.read().unwrap_or_else(|e| e.into_inner());
        if let Some(client) = DirectGpuSurfaceClient::for_surface(surface) {
            let caps = client.capabilities().ok();
            forward_lease_to_client(&client, caps, surface_id, lease);
        }
    }

    fn forward_remove_to_host(&self, surface_id: u32) {
        let bound = self
            .direct_host
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(bound) = bound {
            let _ = bound.client.remove_surface(surface_id);
            return;
        }
        let surface = *self.surface_token.read().unwrap_or_else(|e| e.into_inner());
        if let Some(client) = DirectGpuSurfaceClient::for_surface(surface) {
            let _ = client.remove_surface(surface_id);
        }
    }
}

impl ExternalFrameSource for GpuSurfaceFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.inner.acquire_latest(id)
    }
}
