# Cross-Platform Multi-Surface App Scenes, Menu Bar, System Tray & Anchored Flyouts

> **Historical design record:** the Dioxus frontend (`nativeview-dioxus`, `DioxusSurface`, `rsx!`, `nativeview-*-dioxus`) referenced below was removed in M5 ([INV:zero-dioxus]); its current equivalents are `nativeview-view` (`ReactiveSurface`, `view!`), `nativeview-reactive` (`SharedAtom`), `nativeview-app` (`ReactiveMultiSurfaceApp`), and the `nativeview-*-view` crates.

> **Status:** Implemented (Slices 0–5 landed on `main`; promoted to ADR-015 in `docs/architecture.md`) — Target platforms: **macOS** (`macos-shell`, `apple-common`, `swiftui-kit`, `skia-shell`), **Windows** (`windows-shell`, `skia-shell`), **Linux** (`gtk-shell`, `qt-shell`, `skia-shell`), **Web** (`web-shell`: Browser Extension popup, Document PiP, PWA/Tab), **iOS / iPadOS / visionOS** (`ios-shell`, `swiftui-kit`), and **Android / Foldables / DeX / ChromeOS** (`android-shell`, `compose-kit`, `flutter-plugin`).
>
> **Landed commits on `main`:**
> - Design doc: `f173be2c1`
> - Slice 1 (`desktop-menu` v2): `55ca5284e`, `3c408d6c5`
> - Slice 0 (core multi-surface, `WindowManager` C ABI, `SharedAtom`, `app-scene` scaffold): `ca3bfa701`, `6263c9a3b`
> - Slice 5 (Web Extension/PiP/PWA, iOS/visionOS UIKit, Android, `nv pair` v1, `nv build` manifests): `e4787807c`, `72847118e`, `92f4466dc`
> - Slices 3 & 4 (Windows & Linux `app-scene` parity, single-source `WindowManagerHost`, Qt OS-unified `desktop-menu`): `0684ca85b`, `0569a6977`
> - Slice 2 (macOS `app-scene/apple`, `macos-shell`, `swiftui-kit`, `skia-shell` hibernation/multi-surface, promoted to `packages/modules/app-scene/example`): `a4ccb882b`
>
> **Note:** All 7 invariants in §8 (`[INV:...]`) are promoted into `docs/architecture.md` (ADR-015) and mechanically enforced (`GuardStrength::Enforced`) in `packages/tools/arch-invariants/tests/suite/app_scene_invariants.rs`.

---

## 0. TL;DR

A "macOS menu bar app" is not a macOS-specific app category — it is one deployment shape of **four platform-universal primitives**:

1. **Shared-module multi-surface runtime (`packages/core/engine` + `packages/core/runtime` + `packages/core/dioxus`)**: load an app `cdylib` **once per reload generation** (`NvAppModule` = `Arc<StagedDylib>`), run a **zero-GPU `SurfacePresentation::Headless` controller surface** (`SurfaceId(1)`) that stays alive at 0 visible windows/scenes, and share reactive state across surfaces via `SharedAtom<T>` + shared `Arc<QueryClient>` with zero polling.
2. **Single-source scene & window state machine (`packages/core/interop/src/window/`)**: unify `WindowHandleId` onto `SurfaceId(u32)`, add `Headless`, `AnchoredFlyout`, `FloatingPanel`, and `PictureInPicture` presentations, expose pure-Rust zero-alloc anchor clamping & toggle-close debounce policy via C ABI (`nv_wm_*`), and **delete 1,627 LOC** of duplicated `Nv{Mac,Win,Gtk,Qt}WindowManager` state machines (clearing all 5 `dup_functions/baseline.rs:33-37` rows).
3. **`packages/modules/desktop-menu` (`0x0017`, upgraded)**: fix 6 concrete defects across Apple/Win32/Linux-SNI, unify IDs to `surface_id: u32`, add multi-DPI `icon_frames`, optional live `title`, split left-click vs. right-click menu (`menu_on_left_click`), screen-space `TrayAnchorRect` (`get_tray_anchor_rect`), dynamic `tray_availability_changed` (retained event), and Linux `com.canonical.dbusmenu` export — strictly inside the 3 canonical OS cores (`[INV:os-module-single-source]`).
4. **New platform-universal Direct-FFI module `packages/modules/app-scene` (`0x001A`, `SLOT_APP_SCENE = 9`)**: app presence (`Standard` / `Accessory` / `Adaptive`), app icon/Dock/taskbar/extension badge (`set_app_badge`), declarative multi-surface scenes (`Primary`, `Secondary`, `FloatingPanel`, `PictureInPicture`, `AnchoredFlyout`, `Sheet`), display/work-area queries, intrinsic auto-sizing via existing `NV_IFACE_LAYOUT = 2` (`measure_surface`), and per-surface idle GPU hibernation (`[INV:gpu-context-loss-drop-order]`).

Zero new OS service IDs on `NV_IFACE_HOST = 5` (`[INV:no-legacy-os-service-ids]`), zero core/backend dependencies on modules (`[INV:module-and-host-boundaries]`), zero `[INV:backend-no-capability-names]` collisions (`app_scene` has 0 hits in `packages/backends/*`), and net **negative** host LOC across `macos-shell`, `windows-shell`, `gtk-shell`, and `qt-shell`.

---

## 1. Premise Check (Adversarial Audit Findings)

| Premise | Verdict | Architectural Consequence |
| :--- | :--- | :--- |
| "Name the module `packages/modules/window` or `desktop-window`" | **Rejected.** `window` collides with `[INV:backend-no-capability-names]` (111 hits in `packages/backends/*`), and `desktop-window` falsely excludes iPadOS Stage Manager (`UIWindowScene`, `UIPopoverPresentationController`), visionOS ornaments/spatial panels, Android DeX/foldables/PiP/sheets, and Web Document PiP / extension popups. | Name the module **`packages/modules/app-scene`** (`0` backend collisions; matches Apple `UIScene`/SwiftUI `Scene`, Android multi-window `Activity` scenes, Web PiP/popups, and Desktop windows/flyouts). |
| "Extend `desktop-menu` with windows, popovers, and app presence" | **Rejected.** Conflates OS menu/tray widgets (which work in single-window/embedded hosts) with multi-surface scene hosting and bloats `desktop-menu`'s C/ObjC cores (already 1,328 LOC Apple + 2,358 LOC Win32). | Keep `desktop-menu` (`0x0017`) strictly for native menus & status-bar items, and `app-scene` (`0x001A`) for multi-surface scenes, presence, badges, displays, and anchored flyouts. Zero Rust crate coupling between them (they communicate via opaque `status_item_id: u32` + POD `ScreenRect`). |
| "App code computes `(x, y)` from tray bounds and calls `setPosition(x, y)`" | **Broken on Wayland & fragile on macOS/Win32/iPadOS.** Wayland forbids global coordinates (`Activate(x, y)` is often `(0, 0)`); Windows overflow-tray icons fail `Shell_NotifyIconGetRect`; macOS auto-hide/notch/multi-display rects go stale unless read at click time; iPadOS `UIPopoverPresentationController` anchors to a view rect, not global screen coords. | Anchor semantically via `FlyoutAnchorKind::StatusItem` / `SurfaceRect` / `ScreenRect` + opaque `anchor_id` + optional `fallback_rect: ScreenRect`. Each host resolves the live OS anchor natively and clamps via one shared Rust geometry helper. |
| "Opening a second window just spawns another `HotAppInstance` / `SurfaceRuntime`" | **Broken in live code today.** Both `SurfaceRuntime::load_app_module_shared` (`app_files.rs:211`) and `HotAppInstance::load` (`loader.rs:81`) call `StagedDylib::load()` *per surface*, isolating `static`s and allocators across windows. | Introduce **`NvAppModule`** (`Arc<StagedDylib>`) in `packages/core/engine` + `libnv_runtime`: load once per reload generation, mount N `SurfaceRuntime`s against the same dylib, and execute Tier-2 hot-reload as one atomic module transaction. |
| "Use one multi-root `VirtualDom` with `<Window>` portals" | **Rejected.** Breaks 1:1 `VirtualDom <-> NodeStore <-> DirectHostHandle <-> SurfaceToken`, couples unrelated surface render cadences under one VDOM lock, and prevents independent flyout mount/unmount/hibernation. | Keep 1 `DioxusSurface` (`VirtualDom`) per `SurfaceId`, sharing domain state inside the single loaded `NvAppModule` via **`SharedAtom<T>`** + shared **`Arc<QueryClient>`** that wake sibling surfaces via `WakeBridge`. |
| "A 0-window menu bar app can destroy `SurfaceId(1)` until the user clicks the tray" | **Deadlock.** If zero `NvAppHandle`s exist, no app code is alive to receive `tray_activated`. | Introduce **`SurfacePresentation::Headless`**: `SurfaceId(1)` stays mounted with 0 OS windows and 0 GPU allocations, owns status items & background tasks, and toggles visible scenes `SurfaceId(2..N)` on demand. Needs **zero** new `NvSurfaceApi` vtables. |
| "Keep `WindowHandleId` separate from `SurfaceId`" | **Redundant indirection.** `WindowManager` already enforces 1:1 `SurfaceId <-> Window` (`SurfaceAlreadyHasWindow`), and all 4 native hosts (`Nv{Mac,Win,Gtk,Qt}WindowManager`) already key windows by `uint32_t surfaceId`. | Key all scenes/windows/flyouts directly by **`surface_id: u32`** everywhere (`WindowManager`, `app-scene`, host maps). Delete `WindowHandleId` indirection and delete the 4 duplicated host C++/ObjC++ window managers (−1,627 LOC). |
| "Use `NSPopover` on macOS" | **Fragile for modern menu bar apps.** Breaks over full-screen Spaces, clips near the notch/auto-hide menu bar, fights Skia Metal / custom corner radii, and leaks first-responder focus. | Default to a borderless **`NSPanel`** (`NSWindowStyleMaskNonactivatingPanel`, `FullScreenAuxiliary \| CanJoinAllSpaces \| Transient`, `NSPopUpMenuWindowLevel`, `NSVisualEffectView`) for `FlyoutChrome::FloatingPanel`, with `FlyoutChrome::AttachedPopover` opt-in for classic chevron popovers (`NSPopover` on macOS / `UIPopoverPresentationController` on iPadOS). |

---

## 2. Proposed ADR-013: Cross-Platform Multi-Surface App Scenes, Anchored Flyouts & Status-Bar Apps

- **Decision:**
  1. **Shared-module multi-surface execution:** `packages/core/engine` and `packages/core/runtime` separate module loading (`NvAppModule` = `Arc<StagedDylib>`, loaded once per generation) from surface instantiation (`SurfaceRuntime` per `SurfaceId`), with atomic module-level Tier-2 hot-reload across all live surfaces. `SurfacePresentation::Headless` hosts a non-rendered controller surface (`SurfaceId(1)`) with zero GPU allocation so resident/accessory apps stay alive with 0 visible windows. `packages/core/dioxus` provides `SharedAtom<T>` (plus shared `Arc<QueryClient>`) for zero-polling reactive sync across sibling `VirtualDom`s via `WakeBridge`.
  2. **Single-source scene & window policy:** `packages/core/interop/src/window` becomes the sole owner of scene/window-graph, modal-blocking, cascade-close, close-veto, flyout anchor clamping, and toggle-close debounce policy, keyed directly by `SurfaceId(u32)` and exposed to native hosts over a thin C ABI (`nv_wm_*`) in `libnv_runtime`. The four duplicated C++/ObjC++ `Nv{Mac,Win,Gtk,Qt}WindowManager` state machines and `skia-shell`'s `#[cfg(test)]`-only `WindowServiceBackend` are deleted.
  3. **Decoupled Direct-FFI capability pair:**
     - `packages/modules/desktop-menu` (`interface_id = 0x0017`, `SLOT_DESKTOP_MENU = 7`) owns native menus and OS status-bar/tray items (`title`, multi-DPI `icon_frames`, split `menu_on_left_click`, accurate screen-space `TrayAnchorRect`, dynamic `tray_availability_changed`, and Linux `com.canonical.dbusmenu`) strictly inside its 3 canonical OS cores (`apple/`, `windows/`, `linux/`).
     - `packages/modules/app-scene` (`interface_id = 0x001A`, `SLOT_APP_SCENE = 9`) owns `AppPresence` (`Standard` / `Accessory` / `Adaptive`), `set_app_badge`, declarative multi-surface scenes (`Primary`, `Secondary`, `FloatingPanel`, `PictureInPicture`, `AnchoredFlyout`, `Sheet`), display/work-area queries, and `measure_surface`-driven intrinsic flyout resizing across desktop, mobile, tablet, spatial, and web platforms.
  4. **Zero-idle hibernation & honest platform adaptation:** Closing/hiding a flyout or panel stops its `FrameClock` / VSync ticks and releases its GPU swapchain / Skia caches (`WindowPresenter::Hardware -> Vacant`, `evict_gpu_caches()`, `discard_render_target()`, `QQuickWindow::releaseResources()`). Platforms without a system tray (Web tabs/PWAs, iOS, Android, GNOME without AppIndicator) report `has_system_tray = false` / `tray_availability_changed(false)` and mount the app's declared fallback primary scene; browser extensions mount the flyout scene directly in `action.default_popup`; iPadOS/visionOS/Android DeX use native multi-window scenes, popovers, ornaments, sheets, and PiP.
  5. **Asynchronous OS realization:** `app_scene.open_surface(spec)` validates synchronously, reserves and returns `surface_id: u32` immediately via `WindowManager`, and enqueues OS window/scene creation onto the host's main-loop next turn to eliminate Win32/AppKit/UIKit/`winit` re-entrancy deadlocks.

---

## 3. Core Multi-Surface Runtime, State Sharing & Manifest Design

### 3.1 `NvAppModule` & Atomic Multi-Surface Hot-Reload

Current `NvRuntimeApi` (`packages/core/abi/src/runtime/vtable.rs`) loads a dylib per `NvRuntimeHandle`. Add module-level slots to `NvRuntimeApi`:

- `rt_module_load(path_utf8, path_len) -> NvModuleHandle` (stages & `dlopen`s once, ref-counted via `Arc<StagedDylib>`).
- `rt_module_from_interface(get_iface_fn) -> NvModuleHandle` (static-LTO / in-process path).
- `rt_attach_module(rt_handle, module_handle, route_key_utf8, route_key_len, props_bytes, props_len) -> i32`.
- `rt_module_reload(module_handle, new_path_utf8, new_path_len) -> i32`:
  1. Snapshot every attached `SurfaceRuntime` (and shared module state via `NvDevApi::snapshot_state`).
  2. Stage & `dlopen` Gen `N+1` **once**.
  3. Recreate Gen `N+1` `NvAppHandle`s for every attached `SurfaceId` (including `Headless` controller) with incremented `reload_gen` `SurfaceToken`s and restore snapshots.
  4. Deactivate Gen `N` `DirectSurfaceBinding`s (retained events in `DirectEventHub` auto-replay displays, presence, and tray availability to Gen `N+1`).
  5. Destroy Gen `N` handles and drop the old `Arc<StagedDylib>`.
  6. **Host windows, scenes, & tray icons survive untouched** across hot-reload.

### 3.2 `SurfacePresentation` & Single-Source `WindowManager` (`packages/core/interop/src/window/`)

Extend `packages/core/interop/src/window/mod.rs` and replace `WindowHandleId` with `SurfaceId`:

- Add `SurfacePresentation::Headless` (controller surface: zero OS window, zero GPU swapchain, never counts toward "visible scene count" for `Adaptive` presence or close-all termination).
- Add `SurfacePresentation::PictureInPicture { parent: Option<SurfaceId>, descriptor: WindowDescriptor }`.
- Replace `SurfacePresentation::UtilityPanel` with `SurfacePresentation::FloatingPanel { parent: Option<SurfaceId>, always_on_top: bool, follow_active_space: bool, descriptor: WindowDescriptor }`.
- Replace `SurfacePresentation::Popover { anchor_surface, anchor_rect, descriptor }` with:
  - `SurfacePresentation::AnchoredFlyout { anchor: FlyoutAnchor, sizing: FlyoutSizing, preferred_edge: FlyoutEdge, chrome: FlyoutChrome, dismiss: DismissPolicy, material: SurfaceMaterial, descriptor: WindowDescriptor }`
  - Where `FlyoutAnchor` is `StatusItem { item_id: u32, fallback_rect: Option<WindowRect> } | SurfaceRect { surface_id: SurfaceId, rect: WindowRect } | ScreenRect(WindowRect)`.
- Delete unused `SurfaceRecord::presentation` in `SurfaceOrchestrator` (`packages/core/interop/src/surface/orchestrator.rs:178-179`) so `WindowManager` is the single source of truth.
- Add pure-Rust, zero-alloc **`compute_flyout_rect`** (`anchor_rect`, `content_size`, `display_work_area`, `preferred_edge`, `bar_edge`, `clamp_margin`) + **`ToggleDebounce`** (tracks `dismissed_at_ns` + anchor rect to kill the Win32 `WM_ACTIVATE` / macOS global-monitor reopen race across all hosts).
- Expose `WindowManager` via a thin C ABI (`nv_wm_*` in `libnv_runtime`) consumed by `packages/core/host-cxx` (`WindowManagerHost`), allowing deletion of all 4 host `Nv{Mac,Win,Gtk,Qt}WindowManager` state machines.

### 3.3 Cross-Surface Reactive State (`packages/core/dioxus`)

Because `dioxus_signals::Signal<T>` is bound to a single `VirtualDom` runtime:

- Add `SharedAtom<T: Send + Sync + 'static>` in `packages/core/dioxus/src/shared_atom.rs`:
  - Stores `RwLock<(u64, T)>` + subscriber list `(SurfaceId, Weak<dyn Fn() + Send + Sync>, Arc<AtomicU64>)`.
  - `use_shared_atom(&ATOM)` in any surface's component subscribes once on mount with that surface's `WakeBridge` + local `Signal<u64>`, unsubscribing on drop.
  - `ATOM.set(...)` / `ATOM.with_mut(...)` increments the atomic generation and calls every subscribed surface's `WakeBridge` (0 polling, O(subscribers), never touches another surface's `VirtualDom` lock).
- `QueryClient` (`packages/framework/query`): already `Send + Sync` and sans-I/O; sharing one `Arc<QueryClient>` across sibling `DioxusSurface`s requires only registering each surface's `WakeBridge` as a cache observer.

### 3.4 Build-Time App Manifest (`nativeview.toml`) vs. Runtime Presence

Calling `[NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory]` in `main()` after launch causes a visible ~200 ms Dock icon bounce on macOS. Therefore:

- **Build-time manifest (`nativeview.toml` `[app_scene]`):**
  ```toml
  [app_scene]
  presence = "adaptive"        # "standard" | "accessory" | "adaptive"
  supports_multi_scene = true  # iPadOS UIApplicationSupportsMultipleScenes / Android resizeableActivity
  ```
  - macOS bundler emits `<key>LSUIElement</key><true/>` in `Info.plist` for `"accessory"` and `"adaptive"`.
  - iPadOS / visionOS bundler emits `UIApplicationSupportsMultipleScenes = true` in `Info.plist`.
  - Android bundler emits `android:resizeableActivity="true"` + `android:supportsPictureInPicture="true"` when requested.
  - Browser extension bundler emits `action.default_popup = "popup.html"` in `manifest.json`.
  - All 5 desktop shells (`macos-shell`, `windows-shell`, `gtk-shell`, `qt-shell`, `skia-shell`) accept `--presence <standard|accessory|adaptive>` for fast dev iteration without bundling.
- **Runtime API:** `app_scene.set_app_presence(policy)` handles dynamic transitions (e.g., `Adaptive` switching macOS from `Accessory` → `Regular` when Settings opens and back when closed, or dev runs without `Info.plist`).

### 3.5 `nv pair` Scope (Explicit v1 Boundary)

`NvWireHeader` (`packages/core/wire-core/src/frame.rs:180`) currently carries no `surface_id`, and `PairHostRegistration` (`pair_host.rs:550`) does not register `desktop-menu` yet.

- **v1:** Register `desktop-menu` and `app-scene` in `PairHostRegistration` for single-surface (`SurfaceId::ROOT`) RPC tunneling so paired clients can test status items, menus, badges, and presence.
- **Follow-up:** Multi-surface pairing requires prefixing `NvWireKind::{SceneKeyframe, CommandDelta, EventBatch}` payloads with `surface_id: u32` (explicitly tracked, never faked).

---

## 4. Direct-FFI Specifications (`nativeview-codegen` Validated)

Both specs conform strictly to `packages/core/hybrid-spec/src/frontend/` rules:

- Unit `#[repr(u8)]` enums only (no payload variants); no tuples; `u32` IDs (JS 53-bit safe, `[INV:codegen-53bit]`-clean); `#[repr(C)] #[nv_hybrid_struct(size = N)]` with exact natural-aligned `#[offset(K)]` for every POD struct; every `impl = "host"` method returns `Result<T, NvModStatus>` (using `Result<Option<T>, NvModStatus>` for `OkNone` fast path).

### 4.1 Upgraded `packages/modules/desktop-menu/spec/desktop_menu.nv.rs` (`interface_id = 0x0017`)

Key changes over current v1 spec:

- Unifies `window_id: u64` → `surface_id: u32` (zero redundant ID types, JS 53-bit clean).
- Expands `DesktopMenuCapabilities` to 8-byte POD (`has_tray_title`, `has_tray_anchor_rect`, `has_tray_split_clicks`).
- Adds `BarEdge` enum + 28-byte POD `TrayAnchorRect` (`x, y, width, height, scale_factor, display_id, bar_edge, is_exact`).
- Adds `TrayIconFrame` (`width, height, scale_x100, rgba`) for multi-DPI icons (`1x`/`2x` Retina on macOS, `16/20/24/32px` on Win32, multi-pixmap `IconPixmap` on Linux SNI) + optional live `title: String`, `accessible_label: String`, `visible: bool`, and **`menu_on_left_click: bool`** (fixes the macOS click-suppression bug).
- Adds `update_tray_icon`, `get_tray_anchor_rect(tray_id) -> Result<Option<TrayAnchorRect>, NvModStatus>`, and `#[event(retained)] fn tray_availability_changed(&self, available: bool)`.
- Replaces raw `(x, y)` in `tray_activated` with `anchor: TrayAnchorRect`.

```rust
#![nv_hybrid_namespace(name = "desktop_menu")]

#[repr(u8)]
#[nv_hybrid_enum]
pub enum MenuItemKind {
    Action = 1,
    Submenu = 2,
    Separator = 3,
    Checkbox = 4,
    Radio = 5,
    Predefined = 6,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum PredefinedMenuRole {
    None = 0,
    About = 1,
    Hide = 2,
    HideOthers = 3,
    ShowAll = 4,
    Quit = 5,
    Undo = 6,
    Redo = 7,
    Cut = 8,
    Copy = 9,
    Paste = 10,
    SelectAll = 11,
    Minimize = 12,
    Zoom = 13,
    FullScreen = 14,
    CloseWindow = 15,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum MenuEventSource {
    AppMenuBar = 1,
    WindowMenuBar = 2,
    ContextMenu = 3,
    TrayMenu = 4,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum TrayTrigger {
    LeftClick = 1,
    DoubleClick = 2,
    RightClick = 3,
    MiddleClick = 4,
}

/// Screen edge hosting the OS menu bar / taskbar / panel where a status item lives.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum BarEdge {
    Unknown = 0,
    Top = 1,
    Bottom = 2,
    Left = 3,
    Right = 4,
}

/// 8-byte C-ABI POD capability advertisement (zero heap allocation).
#[repr(C)]
#[nv_hybrid_struct(size = 8)]
pub struct DesktopMenuCapabilities {
    #[offset(0)]
    pub has_app_menu_bar: bool,
    #[offset(1)]
    pub has_window_menu_bar: bool,
    #[offset(2)]
    pub has_native_context_menu: bool,
    #[offset(3)]
    pub has_system_tray: bool,
    #[offset(4)]
    pub has_tray_title: bool,
    #[offset(5)]
    pub has_tray_anchor_rect: bool,
    #[offset(6)]
    pub has_tray_split_clicks: bool,
    #[offset(7)]
    pub reserved: u8,
}

/// 28-byte POD anchor rect in top-left logical screen coordinates (`is_exact == false` on Wayland).
#[repr(C)]
#[nv_hybrid_struct(size = 28)]
pub struct TrayAnchorRect {
    #[offset(0)]
    pub x: f32,
    #[offset(4)]
    pub y: f32,
    #[offset(8)]
    pub width: f32,
    #[offset(12)]
    pub height: f32,
    #[offset(16)]
    pub scale_factor: f32,
    #[offset(20)]
    pub display_id: u32,
    #[offset(24)]
    pub bar_edge: BarEdge,
    #[offset(25)]
    pub is_exact: bool,
    #[offset(26)]
    pub reserved0: u8,
    #[offset(27)]
    pub reserved1: u8,
}

#[nv_hybrid_struct]
pub struct MenuItemSpec {
    pub id: u32,
    pub parent_id: u32,
    pub kind: MenuItemKind,
    pub role: PredefinedMenuRole,
    pub label: String,
    pub accelerator: String,
    pub enabled: bool,
    pub checked: bool,
    pub radio_group: u16,
}

#[nv_hybrid_struct]
pub struct MenuItemPatch {
    pub item_id: u32,
    pub label: Option<String>,
    pub enabled: Option<bool>,
    pub checked: Option<bool>,
}

#[nv_hybrid_struct]
pub struct ContextMenuRequest {
    pub request_id: u64,
    /// Target surface ID (`0` = anchor at current pointer / active status window).
    pub surface_id: u32,
    pub x: f32,
    pub y: f32,
    pub items: Vec<MenuItemSpec>,
}

/// One rasterized icon representation (up to 4 frames per status item, <= 256x256 RGBA8 each).
#[nv_hybrid_struct]
pub struct TrayIconFrame {
    pub width: u32,
    pub height: u32,
    /// Display scale * 100 (e.g. `100` = 1x, `200` = 2x Retina; `0` = auto).
    pub scale_x100: u16,
    pub rgba: Vec<u8>,
}

/// System tray / menu-bar status item descriptor.
#[nv_hybrid_struct]
pub struct TrayIconSpec {
    pub tray_id: u32,
    /// Optional short live text next to the icon (macOS `button.title`, Linux `X-Ayatana-Label`).
    pub title: String,
    pub tooltip: String,
    pub accessible_label: String,
    pub icon_frames: Vec<TrayIconFrame>,
    /// Monochrome template mask (adapts to light/dark/vibrancy bars on macOS).
    pub is_template: bool,
    pub visible: bool,
    /// `false` (default for flyout apps): left-click emits `tray_activated`, right-click opens `menu_items`.
    /// `true`: left-click opens `menu_items` directly as a classic menu-only status item.
    pub menu_on_left_click: bool,
    pub menu_items: Vec<MenuItemSpec>,
}

/// Fast O(1) incremental patch for live tray text / tooltip / visibility without rebuilding menus.
#[nv_hybrid_struct]
pub struct TrayIconPatch {
    pub tray_id: u32,
    pub title: Option<String>,
    pub tooltip: Option<String>,
    pub visible: Option<bool>,
}

#[nv_hybrid_module(
    name = "DesktopMenu",
    binding = "direct",
    impl = "host",
    interface_id = 0x0017
)]
pub trait DesktopMenuSpec {
    fn capabilities(&self) -> Result<DesktopMenuCapabilities, NvModStatus>;
    fn set_app_menu(&self, items: Vec<MenuItemSpec>) -> Result<(), NvModStatus>;
    fn set_window_menu(&self, surface_id: u32, items: Vec<MenuItemSpec>) -> Result<(), NvModStatus>;
    fn update_item(&self, patch: MenuItemPatch) -> Result<(), NvModStatus>;
    fn show_context_menu(&self, req: ContextMenuRequest) -> Result<(), NvModStatus>;
    fn set_tray_icon(&self, spec: TrayIconSpec) -> Result<(), NvModStatus>;
    fn update_tray_icon(&self, patch: TrayIconPatch) -> Result<(), NvModStatus>;
    fn remove_tray_icon(&self, tray_id: u32) -> Result<(), NvModStatus>;
    fn get_tray_anchor_rect(&self, tray_id: u32) -> Result<Option<TrayAnchorRect>, NvModStatus>;

    #[event]
    fn menu_action(&self, source: MenuEventSource, surface_id: u32, item_id: u32);
    #[event]
    fn context_menu_closed(&self, request_id: u64);
    #[event]
    fn tray_activated(&self, tray_id: u32, trigger: TrayTrigger, anchor: TrayAnchorRect);
    /// Dynamic tray availability (tracks Linux `StatusNotifierWatcher` appearance/vanishing).
    #[event(retained)]
    fn tray_availability_changed(&self, available: bool);
}
```

---

### 4.2 New Platform-Universal `packages/modules/app-scene/spec/app_scene.nv.rs` (`interface_id = 0x001A`)

- Scaffolded via `nv new module app-scene --spec direct` with `[package.metadata.nativeview] swift_target = "NativeViewAppSceneApple"`, `SLOT_APP_SCENE = 9`.
- Zero `[INV:backend-no-capability-names]` hits in `packages/backends/*`.

```rust
#![nv_hybrid_namespace(name = "app_scene")]

/// Process presence in OS app switchers, Dock, taskbar, and 0-window lifetime.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum AppPresence {
    /// Normal foreground app (Dock/taskbar/app-switcher entry; standard primary scene).
    Standard = 1,
    /// Resident background/status-bar app (no Dock/taskbar icon; stays alive at 0 visible scenes).
    Accessory = 2,
    /// Starts as Accessory; promotes to Standard while any Primary/Secondary scene is open,
    /// and returns to Accessory once only Headless/AnchoredFlyout scenes remain.
    Adaptive = 3,
}

/// Semantic role of a host-managed scene/surface across desktop, mobile, tablet, spatial, and web.
#[repr(u8)]
#[nv_hybrid_enum]
pub enum SurfaceRole {
    /// Main app window / root mobile scene.
    Primary = 1,
    /// Independent secondary window / iPadOS Stage Manager scene / Android adjacent activity / Web popup.
    Secondary = 2,
    /// Floating HUD / Spotlight-like utility panel / visionOS floating panel.
    FloatingPanel = 3,
    /// Always-on-top Picture-in-Picture scene (Web Document PiP, iOS/Android PiP, desktop floating PiP).
    PictureInPicture = 4,
    /// Anchored popover/flyout (desktop tray popover, iPadOS popover, visionOS ornament, Web extension popup).
    AnchoredFlyout = 5,
    /// Parent-owned modal sheet (macOS sheet, iOS UISheetPresentationController, Android bottom sheet).
    Sheet = 6,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum FlyoutAnchorKind {
    None = 0,
    /// Opaque `tray_id` / extension action item resolved host-side against `DesktopMenu` or browser action.
    StatusItem = 1,
    /// Logical rect inside an existing parent `surface_id` (desktop, iPadOS popover, Web).
    SurfaceRect = 2,
    /// Top-left logical screen rect (best-effort on Wayland).
    ScreenRect = 3,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum FlyoutEdge {
    Auto = 0,
    Top = 1,
    Bottom = 2,
    Left = 3,
    Right = 4,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum FlyoutChrome {
    /// Borderless floating panel (macOS `NSPanel` / Win32 DWM-rounded `WS_POPUP` / GTK/Qt frameless).
    FloatingPanel = 1,
    /// Native OS popover with chevron/arrow where available (`NSPopover`, iPadOS `UIPopoverPresentationController`).
    AttachedPopover = 2,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum FlyoutSizing {
    /// Fixed logical bounds from `initial_bounds`.
    Fixed = 1,
    /// Auto-sized via `NV_IFACE_LAYOUT` (`measure_surface`) clamped to `[min_size, max_size]` and display work area.
    Intrinsic = 2,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum DismissPolicy {
    /// Manual close only (pinned panel / regular window / non-dismissible sheet).
    Manual = 0,
    /// Dismiss on outside click/tap, focus loss, or unconsumed `Escape`/Back (`[INV:close-request-single-path]`).
    Transient = 1,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum SurfaceMaterial {
    Opaque = 0,
    Transparent = 1,
    /// OS popover/flyout translucency (`NSVisualEffectMaterialPopover` / UIKit blur / Win11 Acrylic / compositor blur).
    PopoverVibrancy = 2,
    /// OS window/panel backdrop (`NSVisualEffectMaterialSidebar` / Win11 Mica / visionOS glass).
    WindowBackdrop = 3,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum SceneState {
    Normal = 0,
    Minimized = 1,
    Maximized = 2,
    Fullscreen = 3,
    /// Hibernated (hidden, FrameClock paused, GPU swapchain evicted).
    Hibernated = 4,
}

#[repr(u8)]
#[nv_hybrid_enum]
pub enum SurfaceLifecycleKind {
    Opened = 1,
    Shown = 2,
    Hibernated = 3,
    CloseRequested = 4,
    Closed = 5,
    Focused = 6,
    Blurred = 7,
    DismissedOutside = 8,
    DismissedEscape = 9,
}

/// 12-byte C-ABI POD capability advertisement (zero heap allocation).
#[repr(C)]
#[nv_hybrid_struct(size = 12)]
pub struct AppSceneCapabilities {
    #[offset(0)]
    pub supports_multi_surface: bool,
    #[offset(1)]
    pub supports_accessory_mode: bool,
    #[offset(2)]
    pub supports_anchored_flyout: bool,
    #[offset(3)]
    pub supports_status_item_anchor: bool,
    #[offset(4)]
    pub supports_global_positioning: bool,
    #[offset(5)]
    pub supports_sheet: bool,
    #[offset(6)]
    pub supports_pip: bool,
    #[offset(7)]
    pub supports_backdrop_material: bool,
    #[offset(8)]
    pub supports_app_badge: bool,
    #[offset(9)]
    pub reserved0: u8,
    #[offset(10)]
    pub reserved1: u8,
    #[offset(11)]
    pub reserved2: u8,
}

/// 16-byte POD logical rectangle.
#[repr(C)]
#[nv_hybrid_struct(size = 16)]
pub struct ScreenRect {
    #[offset(0)]
    pub x: f32,
    #[offset(4)]
    pub y: f32,
    #[offset(8)]
    pub width: f32,
    #[offset(12)]
    pub height: f32,
}

/// 8-byte POD 2D logical size.
#[repr(C)]
#[nv_hybrid_struct(size = 8)]
pub struct Size2f {
    #[offset(0)]
    pub width: f32,
    #[offset(4)]
    pub height: f32,
}

/// 44-byte POD monitor / display work-area snapshot.
#[repr(C)]
#[nv_hybrid_struct(size = 44)]
pub struct DisplayInfo {
    #[offset(0)]
    pub display_id: u32,
    #[offset(4)]
    pub bounds_x: f32,
    #[offset(8)]
    pub bounds_y: f32,
    #[offset(12)]
    pub bounds_width: f32,
    #[offset(16)]
    pub bounds_height: f32,
    #[offset(20)]
    pub work_x: f32,
    #[offset(24)]
    pub work_y: f32,
    #[offset(28)]
    pub work_width: f32,
    #[offset(32)]
    pub work_height: f32,
    #[offset(36)]
    pub scale_factor: f32,
    #[offset(40)]
    pub is_primary: bool,
    #[offset(41)]
    pub reserved0: u8,
    #[offset(42)]
    pub reserved1: u8,
    #[offset(43)]
    pub reserved2: u8,
}

/// 24-byte POD geometry update payload.
#[repr(C)]
#[nv_hybrid_struct(size = 24)]
pub struct SurfaceBoundsUpdate {
    #[offset(0)]
    pub surface_id: u32,
    #[offset(4)]
    pub x: f32,
    #[offset(8)]
    pub y: f32,
    #[offset(12)]
    pub width: f32,
    #[offset(16)]
    pub height: f32,
    #[offset(20)]
    pub scale_factor: f32,
}

/// Declarative scene/surface open or toggle request.
#[nv_hybrid_struct]
pub struct SurfaceOpenSpec {
    /// Stable logical key (e.g. `"popover"`, `"settings"`, `"player_pip"`). With `singleton == true`,
    /// `open_surface` focuses/shows the existing surface instead of spawning a duplicate.
    pub surface_key: String,
    pub singleton: bool,
    pub role: SurfaceRole,
    pub title: String,
    /// Optional binary initial props forwarded to the new surface via `NvComponentApi::set_props`.
    pub initial_props: Vec<u8>,
    pub initial_bounds: ScreenRect,
    pub min_size: Option<Size2f>,
    pub max_size: Option<Size2f>,
    /// Bitflags matching `nativeview_interop::window::WindowFlags` (`RESIZABLE`, `DECORATED`, `ALWAYS_ON_TOP`, `MODAL`, ...).
    pub flags: u32,
    /// Parent `surface_id` for `Secondary` / `Sheet` / `SurfaceRect` anchor (`0` = none).
    pub parent_surface_id: u32,
    pub anchor_kind: FlyoutAnchorKind,
    /// `tray_id` when `anchor_kind == StatusItem`, else `0`.
    pub anchor_id: u32,
    pub anchor_rect: Option<ScreenRect>,
    pub preferred_edge: FlyoutEdge,
    pub chrome: FlyoutChrome,
    pub sizing: FlyoutSizing,
    pub dismiss: DismissPolicy,
    pub material: SurfaceMaterial,
    /// When `true`, dismissing/closing hides & hibernates GPU/FrameClock instead of destroying VDOM state.
    pub hibernate_on_dismiss: bool,
    /// Join all Spaces / show over full-screen apps where supported (macOS `FullScreenAuxiliary`).
    pub follow_active_space: bool,
}

/// Re-anchor a visible flyout without closing it (e.g. status item moved or DPI changed).
#[nv_hybrid_struct]
pub struct FlyoutReanchorSpec {
    pub surface_id: u32,
    pub anchor_kind: FlyoutAnchorKind,
    pub anchor_id: u32,
    pub anchor_rect: Option<ScreenRect>,
    pub preferred_edge: FlyoutEdge,
}

#[nv_hybrid_module(
    name = "AppScene",
    binding = "direct",
    impl = "host",
    interface_id = 0x001A
)]
pub trait AppSceneSpec {
    fn capabilities(&self) -> Result<AppSceneCapabilities, NvModStatus>;
    fn set_app_presence(&self, presence: AppPresence) -> Result<(), NvModStatus>;
    /// Updates the platform app badge (macOS Dock, Win taskbar, Linux launcher, iOS/iPadOS Home Screen, Web extension icon).
    fn set_app_badge(&self, label: Option<String>) -> Result<(), NvModStatus>;
    fn request_app_quit(&self) -> Result<(), NvModStatus>;

    /// Validates, allocates/reuses `surface_id` synchronously via `WindowManager`, and queues OS realization.
    fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<u32, NvModStatus>;
    /// Atomically toggles a singleton flyout/panel/window (respecting `ToggleDebounce` on status-item clicks).
    /// Returns `Some(surface_id)` if opened/shown, `None` (`OkNone`) if closed/hibernated or debounced.
    fn toggle_surface(&self, spec: SurfaceOpenSpec) -> Result<Option<u32>, NvModStatus>;
    /// Closes or hibernates `surface_id` (`force == true` skips close veto).
    fn close_surface(&self, surface_id: u32, force: bool) -> Result<(), NvModStatus>;
    fn focus_surface(&self, surface_id: u32) -> Result<(), NvModStatus>;
    fn set_surface_title(&self, surface_id: u32, title: String) -> Result<(), NvModStatus>;
    fn set_surface_bounds(&self, surface_id: u32, bounds: ScreenRect) -> Result<(), NvModStatus>;
    fn set_surface_state(&self, surface_id: u32, state: SceneState) -> Result<(), NvModStatus>;
    fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), NvModStatus>;
    fn respond_close_request(&self, surface_id: u32, allow: bool) -> Result<(), NvModStatus>;

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, NvModStatus>;

    #[event]
    fn surface_lifecycle(&self, surface_id: u32, kind: SurfaceLifecycleKind);
    #[event]
    fn surface_bounds_changed(&self, update: SurfaceBoundsUpdate);
    #[event]
    fn surface_state_changed(&self, surface_id: u32, state: SceneState);
    #[event(retained)]
    fn displays_changed(&self, displays: Vec<DisplayInfo>);
    #[event(retained)]
    fn presence_changed(&self, presence: AppPresence);
}
```

### 4.3 Shared `nv_policy!` Constants (`APP_SCENE_POLICY`)

Generated once across C/C++/Swift/Java/Kotlin/Dart/TS (`packages/tools/cli/src/policy_registry.rs`), zero hand-copied constants in hosts:

- `FLYOUT_SCREEN_MARGIN_PX = 8` (minimum gap from display work-area edges)
- `FLYOUT_ANCHOR_GAP_PX = 6` (vertical/horizontal offset from status bar / anchor rect)
- `TRAY_TOGGLE_DEBOUNCE_MS = 200` (suppresses Win32 `WM_ACTIVATE` / macOS global-monitor dismiss+reopen bounce)
- `MAX_TRAY_ICON_FRAMES = 4`, `MAX_TRAY_ICON_DIM_PX = 256`
- `MAX_SURFACE_KEY_BYTES = 128`, `MAX_WINDOW_TITLE_BYTES = 16_384`

---

## 5. Per-Platform Architecture & OS Edge-Case Matrix

All policy (`WindowManager`, `compute_flyout_rect`, `ToggleDebounce`, `measure_surface` → resize orchestration) lives in Rust (`nativeview-interop` + `libnv_runtime`) and thin C++ helpers in `packages/core/host-cxx`, keeping every host within `[INV:host-prod-loc-ratchet]`.

| Platform / Host | `AppPresence` & Badge | `StatusItem` (`desktop-menu`) | `AnchoredFlyout` / `Sheet` / `FloatingPanel` / `PiP` | Idle Hibernation | Key Platform Traps Handled |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **macOS** (`macos-shell`, `apple-common`, `swiftui-kit`) | `LSUIElement=YES` (manifest) + runtime `NSApp.activationPolicy` toggle; `NSApp.dockTile.badgeLabel`. | Canonical `nv_desktop_menu_apple_core.m`: `btn.title`, multi-rep `NSImage`, keep `btn.target`/`action` active when `menu_on_left_click == false` and pop `NSMenu` manually on right-click. Top-left logical screen `TrayAnchorRect`. | Flyout: borderless **`NSPanel`** (`NonactivatingPanel`, `NSPopUpMenuWindowLevel`, `CanJoinAllSpaces \| FullScreenAuxiliary`, `NSVisualEffectView`), auto-sized via `measure_surface`, dismiss on `windowDidResignKey:` + global click monitor ignoring `statusItem.button.window`. Opt-in `AttachedPopover` (`NSPopover`). Sheet: `beginSheet:`. | Hide panel, pause wakes, `trim_all_image_caches(Background)`. | Zero-bounce launch via `LSUIElement`; notch/auto-hide re-reads button frame at click time; `show_context_menu` resolves `surface_id` (no `[NSApp keyWindow]` crash at 0 windows). |
| **Windows** (`windows-shell`) | Hidden `HWND_MESSAGE` keeps loop alive when resident; `WS_EX_TOOLWINDOW` omits flyout from taskbar; `ITaskbarList3::SetOverlayIcon` badge. | Canonical `nv_desktop_menu_win_core.c`: `NOTIFYICON_VERSION_4`, `RegisterWindowMessageW(L"TaskbarCreated")`, `Shell_NotifyIconGetRect` + `GetDpiForMonitor` + `SHAppBarMessage(ABM_GETTASKBARPOS)`, closest `SM_CXSMICON` frame. | Flyout: borderless `WS_POPUP` + `WS_EX_TOOLWINDOW \| WS_EX_TOPMOST`, `DWMWCP_ROUND`. For vibrancy/backdrop: `IDCompositionDevice` + `ID2D1DeviceContext` premultiplied alpha + `DWMWA_SYSTEMBACKDROP_TYPE` (Acrylic/Mica). Dismiss on `WM_ACTIVATE(WA_INACTIVE)`. | `discard_render_target()` releases D2D/DXGI VRAM on hide; recreate lazily on show. | `ToggleDebounce` (200 ms + `PtInRect`) kills `WA_INACTIVE` → `WM_LBUTTONUP` reopen race; overflow-chevron `Shell_NotifyIconGetRect` fallback; PMv2 DPI conversion before `SetWindowPos`. |
| **Linux** (`gtk-shell`, `qt-shell`) | GTK: `g_application_hold()` / `release()`. Qt: `setQuitOnLastWindowClosed(false)`. Launcher badge via `com.canonical.Unity.LauncherEntry` where available. | Canonical `nv_desktop_menu_linux_sni_core.c` (pure GIO): `com.canonical.dbusmenu` (`Menu`), `X-Ayatana-Label`, multi-size `IconPixmap`, watcher re-register, retained `tray_availability_changed`. (`qt-shell` routes macOS/Win onto canonical Apple/Win32 cores.) | GTK Wayland: optional `gtk4-layer-shell` (`LAYER_OVERLAY`) on wlroots/KDE; honest compositor-placed utility window on GNOME. X11: SNI `(x, y)` clamped. Qt: `Qt::Tool \| FramelessWindowHint \| WindowStaysOnTopHint`, translucent bg, `WindowDeactivate` dismiss. | GTK: remove `gtk_widget_add_tick_callback` + drop textures. Qt Quick: `QQuickWindow::releaseResources()`. | GNOME without AppIndicator emits `tray_availability_changed(false)` → auto-fallback to `Primary`; `ItemIsMenu = FALSE` keeps left-click `Activate` alive alongside `dbusmenu`. |
| **Cross-Platform GPU** (`skia-shell`) | `DesktopWindowHost` guards `windows.is_empty() -> event_loop.exit()`. macOS `winit` `with_activation_policy(Accessory)` + Apple OS core for `Adaptive`. | Canonical OS cores compiled via `cc` (`NativeDesktopMenu`). Forward real `SurfaceToken` in `show_context_menu`. | `winit` undecorated transparent always-on-top window + thin `raw-window-handle` OS polish (`NSPanel`/Spaces/vibrancy on macOS, `WS_EX_TOOLWINDOW`/DWM on Win32, X11/Wayland on Linux). Dismiss on `WindowEvent::Focused(false)`. | Per-window `handle_suspended`: pause `vsync_pacer`, `trim_gpu_memory(Background)`, `WindowPresenter::Hardware -> Vacant` (`evict_gpu_caches()`, `[INV:gpu-context-loss-drop-order]`), `ControlFlow::Wait`. | Single `NvAppModule` fixes per-window `StagedDylib` isolation; hibernating `Hardware -> Vacant` eliminates ~30–80 MB idle GPU RSS per flyout. |
| **Web** (`web-shell`) | Extension: background service worker + `chrome.action.setBadgeText`. Web/PWA: `supports_accessory_mode = false`, `navigator.setAppBadge` where supported. | `WebDesktopMenu` reports `has_system_tray = false` on Web/PWA; Extension adapter maps `title`/badge to `chrome.action`. | Extension: mounts flyout in `action.default_popup` (`popup.html`), auto-sized up to 800×600 via `measure_surface`. `PictureInPicture`: **Document PiP** (`documentPictureInPicture.requestWindow`). `Secondary`: `window.open` / `WebMultiWindowHost`. Web/PWA fallback: `Primary` in viewport or DOM `[popover]` via `DocumentHost`. | Wake-driven (0 rAF idle); snapshot flush on `visibilitychange` / `pagehide`. | Never fakes OS tray icons on regular tabs; honest popup-blocker & Document PiP capability reporting. |
| **iOS / iPadOS / visionOS** (`ios-shell`, `swiftui-kit`) | `supports_accessory_mode = false`; `UNUserNotificationCenter.setBadgeCount` (`supports_app_badge = true`). | `has_system_tray = false` (`has_app_menu_bar = true` on iPadOS where `UIMenuBuilder` is active). | `Secondary`: `UIApplication.requestSceneSessionActivation` (iPadOS Stage Manager / visionOS, `supports_multi_surface = true` on pad/vision, `false` on phone). `AnchoredFlyout(SurfaceRect)`: `UIPopoverPresentationController` (iPadOS) / ornament (visionOS) / `Sheet` fallback (phone). `Sheet`: `UISheetPresentationController`. `PictureInPicture`: `AVPictureInPictureController`. | Standard `UIScene` background/disconnect lifecycle. | Phone apps get automatic `Sheet` / `Primary` adaptation without branching on OS names—just capability flags. |
| **Android / Tablets / DeX / ChromeOS** (`android-shell`, `compose-kit`, `flutter-plugin`) | `supports_accessory_mode = false`; notification badge / shortcut count. | `has_system_tray = false`. | `Secondary`: `FLAG_ACTIVITY_LAUNCH_ADJACENT \| FLAG_ACTIVITY_NEW_TASK` (tablets/foldables/DeX/ChromeOS). `Sheet`: native modal bottom sheet. `PictureInPicture`: `Activity.enterPictureInPictureMode`. `list_displays`: `DisplayManager.getDisplays()`. | Standard `Activity` `onStop` surface teardown. | Honest `supports_multi_surface` check via `isInMultiWindowMode` / large-screen / desktop-mode heuristics; never emulates desktop tray icons. |

---

## 6. Portable App Authoring Ergonomics (Consumer Call Site)

One identical Rust app runs as a macOS menu-bar popover, Windows tray flyout, Linux SNI popover, Chrome extension popup, Web PWA, iPadOS Stage Manager / iOS app, and Android / DeX app:

```rust
static SYNC_STATE: SharedAtom<SyncSnapshot> = SharedAtom::new(SyncSnapshot::idle);

pub struct SyncApp;

impl DioxusMultiSurfaceApp for SyncApp {
    fn mount_surface(ctx: SurfaceMountCtx) -> Element {
        match ctx.surface_key() {
            // SurfaceId(1) on desktop accessory hosts: zero GPU, stays alive at 0 visible scenes
            "controller" => rsx! { AppController {} },
            "popover"    => rsx! { SyncPopoverView {} },
            "settings"   => rsx! { SettingsView {} },
            _            => rsx! { SyncPopoverView {} },
        }
    }
}

#[component]
fn AppController() -> Element {
    let menu = use_desktop_menu();
    let scene = use_app_scene();
    let state = use_shared_atom(&SYNC_STATE);

    // On Web/iOS/Android/GNOME-without-AppIndicator, mount the primary view directly.
    use_effect(move || {
        if !menu.capabilities().has_system_tray {
            let _ = scene.open_surface(SurfaceOpenSpec::primary("popover", "Sync", 420.0, 560.0));
            return;
        }
        let _ = scene.set_app_presence(AppPresence::Adaptive);
        let _ = menu.set_tray_icon(TrayIconSpec {
            tray_id: 1,
            title: state.read().short_status(),
            tooltip: "Sync".into(),
            accessible_label: "Sync status".into(),
            icon_frames: baked_tray_icons(),
            is_template: true,
            visible: true,
            menu_on_left_click: false, // Left-click -> flyout, Right-click -> native menu
            menu_items: vec![settings_item(), separator(), quit_item()],
        });
    });

    use_tray_events(move |ev| match ev {
        TrayEvent::Activated { tray_id: 1, trigger: TrayTrigger::LeftClick, anchor } => {
            let _ = scene.toggle_surface(SurfaceOpenSpec::status_flyout(
                "popover", 1, anchor, Size2f::new(340.0, 480.0),
            ));
        }
        TrayEvent::MenuAction { item_id: ID_SETTINGS, .. } => {
            let _ = scene.open_surface(SurfaceOpenSpec::secondary_singleton("settings", "Settings", 680.0, 480.0));
        }
        TrayEvent::MenuAction { item_id: ID_QUIT, .. } => {
            let _ = scene.request_app_quit();
        }
        TrayEvent::AvailabilityChanged(false) => {
            let _ = scene.open_surface(SurfaceOpenSpec::primary("popover", "Sync", 420.0, 560.0));
        }
        _ => {}
    });

    rsx! {}
}
```

---

## 7. Companion Capabilities (Explicitly Separate Opt-In Modules)

Never bundle these into `desktop-menu` or `app-scene` (`[INV:module-and-host-boundaries]`):

- **`packages/modules/global-shortcut`** (future): `RegisterEventHotKey` (macOS) / `RegisterHotKey` (Win32) / `org.freedesktop.portal.GlobalShortcuts` (Linux).
- **`packages/modules/autostart`** (future): `SMAppService` (macOS 13+) / WinRT `StartupTask` + Run key (Win32) / XDG `~/.config/autostart` + Background Portal (Linux).
- **`packages/modules/notifications`** (reintroduced per `BACKLOG.md` when backed by real OS APIs).

---

## 8. Proposed Mechanical Invariants (`[INV:...]`)

Register each guard in `packages/tools/arch-invariants` in the slice that lands it:

1. **`[INV:multi-surface-shared-dylib]`**: Opening N surfaces for one app path stages and `dlopen`s the `cdylib` **once per reload generation** (`staged_loads == 1`); Tier-2 reload swaps all live surfaces atomically and preserves host status items & scenes.
2. **`[INV:window-manager-single-source]`**: Scene/window lifecycle, modal-blocking, cascade-close, and close-veto policy lives solely in `packages/core/interop/src/window/`; zero `Nv*WindowManager` state-machine duplicates in `hosts/{macos,windows,gtk,qt}-shell` (deletes all 5 `dup_functions/baseline.rs:33-37` entries).
3. **`[INV:tray-popover-coord-contract]`**: `desktop-menu` reports top-left logical screen `TrayAnchorRect` (never status-bar-window-local coords), and `menu_on_left_click = false` with non-empty `menu_items` still delivers `TrayTrigger::LeftClick` while opening the native menu on `RightClick`.
4. **`[INV:accessory-zero-window-lifecycle]`**: Under `AppPresence::Accessory`/`Adaptive` with an active `Headless` controller surface, closing the last visible scene or dismissing a flyout does not exit the event loop or destroy `SurfaceId(1)`, and `Headless` allocates zero GPU swapchains/Skia contexts.
5. **`[INV:flyout-hibernation-drop-order]`**: Hiding/hibernating a flyout pauses its `FrameClock`/VSync and drops GPU swapchains/caches strictly before window/device teardown (`WindowPresenter::Hardware -> Vacant` + `evict_gpu_caches()`), keeping `[INV:gpu-context-loss-drop-order]` intact.
6. **`[INV:popover-dismiss-deterministic]`**: `compute_flyout_rect` and `ToggleDebounce` run in 0 heap allocations (`CountingAlloc`), clamp cleanly across negative-origin/multi-monitor/mixed-DPI work areas, and route `Escape`/Back through `[INV:close-request-single-path]` before dismissing the flyout.
7. **`[INV:cross-surface-reactive-wake]`**: Mutating `SharedAtom<T>` from `SurfaceId(A)` wakes subscribed `SurfaceId(B)` via `WakeBridge` with O(subscribers) work, 0 polling timers, and 0 cross-VDOM lock hazards.

---

## 9. Phased Vertical-Slice Execution Plan

| Slice | Scope & Deliverables | Honest Verification & Benchmarks |
| :--- | :--- | :--- |
| **Slice 0 — Core Multi-Surface Foundation & `app-scene` Scaffold** | `NvAppModule` (`Arc<StagedDylib>`) in `nativeview-engine` + `libnv_runtime` (`rt_module_load`, `rt_attach_module`, atomic `rt_module_reload`). Unify `WindowManager` onto `SurfaceId(u32)`, add `Headless` / `AnchoredFlyout` / `FloatingPanel` / `PictureInPicture`, `compute_flyout_rect`, `ToggleDebounce`, and `nv_wm_*` C ABI. Add `SharedAtom<T>` in `nativeview-dioxus`. Scaffold `packages/modules/app-scene` (`0x001A`, `SLOT_APP_SCENE = 9`) + `APP_SCENE_POLICY` (`nv_policy!`). | `nv codegen abi --check`, `nativeview-arch-invariants`, shared-dylib static-pointer parity test + atomic multi-surface reload test, `CountingAlloc` 0-alloc geometry & `SharedAtom` wake tests, `proptest` multi-monitor/negative-origin/DPI clamp fuzzing, Criterion benches. |
| **Slice 1 — `desktop-menu` v2 Hardening (Apple, Win32, Linux SNI)** | Land upgraded `desktop_menu.nv.rs` (`surface_id: u32`, `title`, `icon_frames`, `menu_on_left_click`, `TrayAnchorRect`, `update_tray_icon`, `get_tray_anchor_rect`, `tray_availability_changed`). Fix all 6 live defects across `nv_desktop_menu_apple_core.m`, `nv_desktop_menu_win_core.c` (`NOTIFYICON_VERSION_4`, `TaskbarCreated`, `Shell_NotifyIconGetRect`), `nv_desktop_menu_linux_sni_core.c` (`com.canonical.dbusmenu`, `X-Ayatana-Label`, watcher re-register), and `NativeDesktopMenu::show_context_menu`. | Real macOS AppKit ASan/UBSan `NSStatusItem` left/right split & screen-rect ctest; Win32 MSVC `/W4 /WX` tests on `samuel-pc`; Linux D-Bus `dbusmenu` + SNI integration tests; `os_unification_invariants` green. |
| **Slice 2 — macOS Full Vertical Slice (`macos-shell`, `skia-shell`, `swiftui-kit`) + Example Menu Bar App** | Delete `NvMacWindowManager` state-machine duplication (wire `nv_wm_*` via `host-cxx`). Implement `AppPresence`, `Headless` controller, `NSPanel` + `NSVisualEffectView` flyout with `measure_surface` auto-sizing, global-click dismiss + `ToggleDebounce`, `set_app_badge`, and `skia-shell` `winit` `ActivationPolicy` + `Hardware -> Vacant` hibernation (deleting `#[cfg(test)]`-only `WindowServiceBackend`). Ship a real dogfoodable menu-bar example app (`packages/modules/app-scene/example`). | Live macOS `macos-shell` + `skia-shell` + `swiftui-kit` integration tests (0-window resident boot, left-click flyout auto-size, right-click native menu, `Escape` inner-dialog vs flyout close, secondary Settings window `Adaptive` Dock toggle, idle GPU eviction RSS check, atomic hot-reload keeping tray alive). |
| **Slice 3 — Windows Full Parity (`windows-shell` + `skia-shell` Win32)** | Delete `NvWinWindowManager` duplication; wire `nv_wm_*` + `AppScene` in `windows-shell` & `skia-shell`. Implement `HWND_MESSAGE` residency, `WS_POPUP \| WS_EX_TOOLWINDOW` DWM-rounded flyout (`IDCompositionDevice` Acrylic/Mica), `Shell_NotifyIconGetRect` + overflow fallback, `WA_INACTIVE` `ToggleDebounce`, and `discard_render_target()` hibernation. | Live MSVC `/W4 /WX` + Win32 host tests on `samuel-pc` (PMv2 DPI, taskbar edge clamp, `WA_INACTIVE` toggle-close debounce, D3D12 Skia hibernation + `[INV:gpu-context-loss-drop-order]`). |
| **Slice 4 — Linux (`gtk-shell`, `qt-shell`, `skia-shell`) & `qt-shell` OS Unification** | Delete `NvGtkWindowManager` & `NvQtWindowManager` duplication (removing all 5 `dup_functions/baseline.rs:33-37` rows). Implement `g_application_hold` / `setQuitOnLastWindowClosed(false)`, `gtk4-layer-shell` (wlroots/KDE) + GNOME Wayland honest utility fallback, X11 SNI clamping, GTK tick-callback removal & Qt `releaseResources()` hibernation, and route `qt-shell` macOS/Win tray onto canonical OS cores. | Linux GTK4 + Qt6 + Skia headless/Xvfb/Wayland CI suites, `dup_functions` baseline removal verified, `[INV:desktop-zero-gtk3-muda-tray-icon]` & `[INV:host-prod-loc-ratchet]` strictly lower. |
| **Slice 5 — Web (Extension Popup + Document PiP + PWA Fallback), Mobile (`ios-shell` / `android-shell`) & `nv pair` v1** | Implement `packages/modules/app-scene/web/` (Extension `action.default_popup` intrinsic sizing, Document PiP, Web/PWA `fallback_primary` / DOM `[popover]` via `DocumentHost`), Apple UIKit/iPadOS/visionOS (`UIWindowScene`, `UIPopoverPresentationController`, `UISheetPresentationController`, `setBadgeCount`) & Android (`FLAG_ACTIVITY_LAUNCH_ADJACENT`, bottom sheet, PiP, `DisplayManager`) leaves. Wire `desktop-menu` + `app-scene` into `PairHostRegistration` (single-surface v1) and add `[app_scene]` manifest emission to `nv build`. | Chromium CDP E2E (extension popup intrinsic resize + Document PiP + Web fallback when `has_system_tray == false`), iOS/iPadOS XCTest + Android Robolectric/JVM suites, `nv pair` RPC roundtrip test, `check-all.sh` full green. |
