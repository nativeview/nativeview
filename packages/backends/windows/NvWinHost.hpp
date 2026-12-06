#pragma once

#include "NvWinVisualTree.hpp"

#include <nv/host/host_session.hpp>

#include <cstdint>
#include <functional>
#include <atomic>
#include <memory>
#include <span>
#include <string>
#include <string_view>

#if defined(_WIN32)
#include "NvWinTextMeasurer.hpp"
#endif

namespace nv::win {

struct WinHostConfig {
  uint32_t surface_id = 1u;
  float width = 640.0f;  // DIPs
  float height = 420.0f;
  float scale_factor = 1.0f;
};

/// Outcome of a primary-button release at a surface point.
struct PressResult {
  uint32_t node_id = 0u;  // the pressed node (0: nothing pressable there)
  bool dispatched = false;
  bool changed = false;   // the press re-rendered the scene
};

/// Outcome of surface-level keyboard handling (`handle_key`).
struct KeyResult {
  bool handled = false;
  bool dispatched = false;
  bool changed = false;
  uint32_t focused_node = 0u;  // active focused node after handling (e.g. Tab traversal)
};

/// One `libnv_runtime` surface (`HostSession`) mirrored into the portable `NvWinVisualTree`:
/// app sources (in-process, `cdylib` with state-preserving hot reload, paired `nv dev`), app-state
/// files, props / hot patches, and surface-level input (press / link, wheel scroll, hover, cursor,
/// text, focus). The Win32 window (`NvWinHostWindow`), headless screenshots, the window manager,
/// and the react-native-windows component all drive this class; on Windows it installs the
/// DirectWrite measurer into the runtime's layout. Single-threaded: call it on the UI thread and
/// marshal wakes there (`set_wake_poster`).
class NvWinHost {
 public:
  using EventCallback = host::HostSession::EventSink;
  using ChangeCallback = std::function<void()>;
  using SceneSyncCallback = std::function<void(const host::RuntimeSceneGuard&)>;

  /// A surface over the linked `libnv_runtime` (plus, on Windows, the DirectWrite measurer);
  /// `nullptr` with `error` set when the runtime or DirectWrite is unavailable.
  [[nodiscard]] static std::unique_ptr<NvWinHost> create(WinHostConfig config = {}, std::string* error = nullptr);
  ~NvWinHost();
  NvWinHost(const NvWinHost&) = delete;
  NvWinHost& operator=(const NvWinHost&) = delete;

  // --- App sources --------------------------------------------------------------------------
  bool attach_interface(NvGetInterfaceFn get_interface);
  bool load_dylib(std::string_view path, host::ModuleError* out_error = nullptr, std::string* out_message = nullptr);
  /// Hot-swaps the app `cdylib`, carrying `NvDevApi` state across the reload.
  bool reload_dylib(std::string_view path, host::ModuleError* out_error = nullptr, std::string* out_message = nullptr);
  /// Attaches this surface to a shared ref-counted `NvModuleHandle` (`AppModule`).
  bool attach_shared_module(NvModuleHandle module, std::string_view surface_key = {},
                            std::span<const uint8_t> props_bytes = {}, host::ModuleError* out_error = nullptr,
                            std::string* out_message = nullptr);
  /// Thin-client mode against an `nv dev` server (`nv://`, `quic://`, `wt://`, `ws(s)://`).
  bool connect_paired(std::string_view uri, std::string_view token, std::string* out_error = nullptr);
  void disconnect_paired();
  [[nodiscard]] bool is_paired() const noexcept;
  /// Applies one `NV02` frame directly (C++ apps without an `nv_get_interface` module).
  bool submit_frame(std::span<const uint8_t> nv02);

  // --- App state & dev loop -----------------------------------------------------------------
  /// App-state files are the runtime's crash-atomic, checksummed `StateFile`.
  bool save_state(std::string_view path, uint32_t schema_version);
  bool restore_state(std::string_view path, uint32_t schema_version);
  /// Deletes the state file (cold start, `--reset-state`).
  bool clear_state(std::string_view path);
  /// ABI v6 Frame-0 persistence & instant cold-start boot (`frame0.nv02`).
  bool save_frame0_file(std::string_view path, uint64_t app_build_id = 0u, uint64_t env_hash = 0u);
  bool boot_frame0_file(std::string_view path, uint64_t app_build_id = 0u, uint64_t env_hash = 0u);
  bool boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id = 0u, uint64_t env_hash = 0u);
  bool apply_props(std::span<const NvMapEntry> props);
  bool apply_hot_patch(std::span<const uint8_t> patch);
  void set_event_callback(EventCallback callback);
  /// Runtime wakes (paired frames, timers, scroll) arrive on ANY thread: `poster` must hop to the
  /// UI thread and call `pump()` there. `{}` removes it.
  void set_wake_poster(host::HostSession::WakePoster poster);
  /// Called on the UI thread whenever the visual tree changed (repaint, resync overlays).
  void set_on_change(ChangeCallback callback) { on_change_ = std::move(callback); }
  /// Called on the UI thread while `sync_views` holds a live `RuntimeSceneGuard` (UIA sync).
  void set_on_scene_sync(SceneSyncCallback callback) { on_scene_sync_ = std::move(callback); }
  /// Called on the UI thread after every `sync_views` pass, even when the scene did not change.
  void set_on_post_sync(ChangeCallback callback) { on_post_sync_ = std::move(callback); }

  /// Registers a `WinPaintComponent` or `WinNativeViewComponent` plugin.
  bool register_paint_component(std::unique_ptr<WinPaintComponent> component);
  bool register_native_view_component(std::unique_ptr<WinNativeViewComponent> component);
  bool register_component(std::unique_ptr<WinPaintComponent> component) {
    return register_paint_component(std::move(component));
  }
  bool register_component(std::unique_ptr<WinNativeViewComponent> component) {
    return register_native_view_component(std::move(component));
  }
  bool register_component(WinComponentBundle bundle) { return tree_.register_component(std::move(bundle)); }
  void prune_paint_resources() noexcept { tree_.prune_paint_resources(); }
  /// Broadcasts OS memory pressure (`NV_MEMORY_PRESSURE_*`) to the runtime hub and visual tree.
  void notify_memory_pressure(NvMemoryPressureLevel level) noexcept {
    if (session_) (void)session_->notify_memory_pressure(level);
    tree_.notify_memory_pressure(level);
  }
  [[nodiscard]] bool has_live_paint() const noexcept { return tree_.has_live_paint(); }
  bool tick_live_paint();

  /// Ticks the runtime and mirrors the scene; returns the views created or updated.
  size_t pump();

  // --- Input (surface DIPs) -----------------------------------------------------------------
  bool simulate_press(uint32_t node_id, float x = 0.0f, float y = 0.0f);
  bool dispatch_custom(uint32_t node_id, std::string_view name, uint32_t flags = NV_EVENT_FLAG_NO_BUBBLE);
  /// Primary button went down at `(x, y)` (the window captures the pointer); returns the press
  /// target there (0: none).
  uint32_t pointer_down(float x, float y);
  /// Primary button released at `(x, y)`: presses the target only when it is the one the button
  /// went down on (a drag off a button cancels), else reports nothing.
  PressResult pointer_up(float x, float y);
  /// `pointer_down` + `pointer_up` at one point (a tap).
  PressResult press_at(float x, float y);
  /// Press target at `(x, y)`: the nearest ancestor-or-self of the topmost node that takes
  /// presses or is an openable link; 0 when none, or when any node on its ancestor chain is
  /// disabled (a disabled container disables its contents).
  [[nodiscard]] uint32_t press_target(float x, float y) const;
  /// Focus target at `(x, y)`: the nearest non-disabled focusable ancestor-or-self, or 0.
  [[nodiscard]] uint32_t focus_target(float x, float y) const;
  /// True when `node_id` or any of its ancestors is disabled.
  [[nodiscard]] bool is_node_disabled(uint32_t node_id) const noexcept;
  /// Scrolls ancestor scroll container(s) minimally so `node_id` is inside each viewport.
  bool scroll_into_view(uint32_t node_id);
  /// Scrolls the innermost scroll container under `(x, y)` that can still move by `(dx, dy)`
  /// (chaining outwards at its edges); `true` when one moved.
  bool wheel_at(float x, float y, float dx, float dy);
  /// Pointer moved to `(x, y)`: `PointerLeave` / `PointerEnter` on hover-target changes and
  /// `PointerMove` to subscribers.
  void pointer_move(float x, float y);
  void pointer_leave();
  /// `NV_CURSOR_KIND_*` at `(x, y)`: the nearest explicit cursor, `POINTER` over links, else `AUTO`.
  [[nodiscard]] uint8_t cursor_at(float x, float y) const;
  /// Dispatches one arbitrary table event carrying validated UTF-8 `text` and re-syncs views.
  bool dispatch_table_event_text(uint64_t table, uint32_t node_id, uint32_t event_id, std::string_view text,
                                 uint32_t flags = 0u);
  bool dispatch_focus(uint32_t node_id, bool focused);
  [[nodiscard]] std::shared_ptr<std::atomic<bool>> alive_token() const noexcept { return alive_; }
  bool dispatch_key(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code = {},
                    uint32_t flags = 0u, uint32_t key_code = 0u);
  /// Moves logical focus to `node_id` (0 clears focus), emitting `Blur`/`Focus` transitions.
  bool set_focused_node(uint32_t node_id);
  /// Advances focus in tab order (positive `tab_index` ascending, then scene DFS; modal-scoped).
  uint32_t step_tab_focus(bool reverse);
  /// Surface-level key dispatch with Tab/Shift+Tab focus traversal and Enter/Space activation.
  KeyResult handle_key(bool pressed, std::string_view key, std::string_view code = {}, uint32_t flags = 0u,
                       uint32_t key_code = 0u);
  /// Scrolls `node_id` to the absolute offset (runtime-clamped) and reports it to the app.
  bool dispatch_scroll(uint32_t node_id, float offset_x, float offset_y);
  /// Nearest non-disabled drop target at surface `(x, y)` accepting the advertised OS payload.
  [[nodiscard]] uint32_t drop_target(float x, float y, bool has_files, bool has_text, bool has_uris,
                                     uint8_t* out_effect = nullptr) const;
  /// External OS drag entry points (`IDropTarget` delegates here; portable & testable on all OSes).
  uint8_t external_drag_enter(float x, float y, std::span<const std::string> file_paths, std::string_view text = {});
  uint8_t external_drag_over(float x, float y);
  void external_drag_leave();
  /// Dispatches an external drop at `(x, y)` and returns the matched `NV_DROP_EFFECT_*`
  /// (`NV_DROP_EFFECT_NONE` when rejected or dispatch failed).
  uint8_t external_drop(float x, float y, std::span<const std::string> file_paths, std::string_view text = {});

  // --- Surface ------------------------------------------------------------------------------
  void set_surface_size(float width, float height, float scale_factor = 0.0f);
  [[nodiscard]] const WinHostConfig& config() const noexcept { return config_; }

  // --- Introspection ------------------------------------------------------------------------
  [[nodiscard]] const NvWinVisualTree& visual_tree() const noexcept { return tree_; }
  [[nodiscard]] NvWinVisualTree& visual_tree() noexcept { return tree_; }
  /// Surface area to repaint since the last call (`NvWinVisualTree::take_damage`).
  [[nodiscard]] Rect take_damage() noexcept { return tree_.take_damage(); }
  [[nodiscard]] size_t view_count() const noexcept { return tree_.size(); }
  [[nodiscard]] uint32_t surface_id() const noexcept { return config_.surface_id; }
  [[nodiscard]] bool is_loaded() const noexcept { return session_->has_app(); }
  /// The runtime's message for the last failed call on this thread.
  [[nodiscard]] std::string last_error() const { return session_->last_error(); }
  [[nodiscard]] uint32_t hovered_node() const noexcept { return hovered_; }
  [[nodiscard]] uint32_t focused_node() const noexcept { return focused_; }
  [[nodiscard]] bool has_open_modal_overlay() const noexcept;
  [[nodiscard]] uint32_t active_drop_node() const noexcept { return active_drop_node_; }
  [[nodiscard]] host::HostSession& session() noexcept { return *session_; }
#if defined(_WIN32)
  [[nodiscard]] const DirectWriteTextMeasurer& text_measurer() const noexcept { return measurer_; }
#endif

 private:
  NvWinHost(WinHostConfig config, std::unique_ptr<host::HostSession> session);
  bool dispatch(const NvEvent& ev);
  /// The app source changed (a new `scene_epoch`): the next sync is a full
  /// pass keeping views whose node still matches.
  void source_changed();
  void sync_views();
  void notify_if_changed(uint64_t before);
  /// Shows `node` scrolled to `(x, y)` and reports it (`Scroll` to subscribers).
  bool scrolled(const WinNodeVisual& node, float x, float y);
  /// `kind` at surface `(x, y)` to `node`, in its local coordinates.
  bool dispatch_pointer(uint32_t node, NvInteractionEvent kind, float x, float y);
  /// Primary pointer DOWN light dismiss (`host::TopLayerPolicy::press_outcome`); `true` when the
  /// press is swallowed (a modal barrier, or this host died in the `close` handler).
  bool press_top_layer(float x, float y);
  /// After the outermost sync: the shared `host::settle_overlay_focus` (opener restore, modal trap,
  /// blur out of a closed modal).
  void settle_overlay_focus();
  uint32_t step_tab_focus_inner(bool reverse, bool* modal_trapped);
  [[nodiscard]] uint32_t key_target(uint32_t start_id, NvInteractionEvent kind) const noexcept;

  WinHostConfig config_;
#if defined(_WIN32)
  DirectWriteTextMeasurer measurer_;
#endif
  std::unique_ptr<host::HostSession> session_;
  NvWinVisualTree tree_;
  ChangeCallback on_change_;
  SceneSyncCallback on_scene_sync_;
  ChangeCallback on_post_sync_;
  uint32_t hovered_ = 0u;
  uint32_t pressed_ = 0u;  // `pointer_down` target
  uint32_t focused_ = 0u;  // logical keyboard / UIA focus target
  host::OverlayFocusRestore modal_focus_;
  bool settling_focus_ = false;  // `settle_overlay_focus` re-entrancy guard
  uint32_t active_drop_node_ = 0u;
  uint32_t drag_session_seq_ = 0u;
  uint32_t active_drag_session_ = 0u;
  std::vector<std::string> active_drag_files_;
  std::string active_drag_text_;
  bool syncing_ = false;
  /// False once destruction began: a pump / dispatch whose event sink destroyed the host stops
  /// before touching it again.
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
};

}  // namespace nv::win
