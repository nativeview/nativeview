#pragma once

#include <nv/windows/visual_tree.hpp>

#include <nv/host/detail/host_dispatch.hpp>
#include <nv/host/environment.hpp>
#include <nv/host/scrollbar.hpp>
#include <nv/host/session.hpp>
#include <nv/host/trackpad.hpp>

#include <array>
#include <cmath>
#include <cstdint>
#include <functional>
#include <atomic>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_set>

#if defined(_WIN32)
#include <nv/windows/text_measurer.hpp>
#endif

namespace nv::win {

struct WinHostConfig {
  uint32_t surface_id = 1u;
  float width = 640.0f;  // DIPs
  float height = 420.0f;
  float scale_factor = 1.0f;
  /// `NV_HOST_TOOLKIT_*` reported to the runtime: Win32 (HWND + Direct2D) by default, WinUI / Fabric
  /// when embedded in react-native-windows, headless where the portable model runs off Windows.
#if defined(_WIN32)
  uint32_t host_toolkit = NV_HOST_TOOLKIT_WIN32;
#else
  uint32_t host_toolkit = NV_HOST_TOOLKIT_HEADLESS;
#endif
};

/// Outcome of surface-level keyboard handling (`handle_key`).
struct KeyResult {
  bool handled = false;
  bool dispatched = false;
  bool changed = false;
  bool default_prevented = false;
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
  bool save_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash);
  bool boot_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash);
  bool boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id, uint64_t env_hash);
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

  /// Reports `config().host_toolkit` and every registered plugin's table to the runtime, which
  /// replays it to every app it attaches: controls choose their OS-native leaf only for declared
  /// tables. Runs at creation and after every plugin registration.
  void push_host_environment() const {
    (void)host::push_host_environment(*session_, config_.host_toolkit, tree_.components().table_keys());
  }
  /// Pushes deduplicated `NV_EVENT_WINDOW_DISPLAY_CORNERS` (`NV_SERVICE_WINDOW`) to the runtime.
  bool set_display_corners(NvDisplayCornerRadii corners) noexcept {
    return session_ && host::push_display_corners(*session_, corners, &last_display_corners_);
  }
  /// Pushes deduplicated `NV_EVENT_WINDOW_KEYBOARD_INSETS` (`NV_SERVICE_WINDOW`) to the runtime
  /// and scrolls the focused field into view when an overlaying touch keyboard grows.
  bool push_keyboard_insets(float height_dips, uint16_t animation_duration_ms, uint16_t flags) {
    const auto alive = alive_;
    const auto session = session_;
    if (!session) return false;
    const float h = (std::isfinite(height_dips) && height_dips > 0.0f) ? height_dips : 0.0f;
    uint16_t clean_flags = static_cast<uint16_t>(flags & 0x0007u);
    if (h <= 0.0f) clean_flags = static_cast<uint16_t>(clean_flags & ~static_cast<uint16_t>(NV_KEYBOARD_INSET_FLAG_VISIBLE));
    if (has_keyboard_insets_ && last_keyboard_height_ == h && last_keyboard_flags_ == clean_flags &&
        (animation_duration_ms == 0u || last_keyboard_duration_ == animation_duration_ms)) {
      return false;
    }
    uint8_t payload[8];
    uint32_t h_bits = 0u;
    std::memcpy(&h_bits, &h, 4u);
    for (int i = 0; i < 4; ++i) payload[i] = static_cast<uint8_t>((h_bits >> (8 * i)) & 0xFFu);
    payload[4] = static_cast<uint8_t>(animation_duration_ms & 0xFFu);
    payload[5] = static_cast<uint8_t>((animation_duration_ms >> 8u) & 0xFFu);
    payload[6] = static_cast<uint8_t>(clean_flags & 0xFFu);
    payload[7] = static_cast<uint8_t>((clean_flags >> 8u) & 0xFFu);
    if (session->push_host_event(NV_SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS,
                                 std::span<const uint8_t>(payload, sizeof(payload))) != NV_RUNTIME_OK) {
      return false;
    }
    if (!alive->load(std::memory_order_acquire)) return true;
    has_keyboard_insets_ = true;
    last_keyboard_height_ = h;
    last_keyboard_duration_ = animation_duration_ms;
    last_keyboard_flags_ = clean_flags;
    if ((clean_flags & NV_KEYBOARD_INSET_FLAG_VISIBLE) != 0u &&
        (clean_flags & NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE) == 0u && h > 0.5f && focused_ != 0u) {
      (void)reveal_above_keyboard(focused_, h);
      if (!alive->load(std::memory_order_acquire)) return true;
    }
    (void)pump();
    return true;
  }
#if defined(_WIN32)
  /// Queries DWM corner preference, maximized/fullscreen state, and client-in-window bounds on
  /// `hwnd`, then pushes masked display corner radii to the runtime.
  bool sync_window_display_corners(HWND hwnd) noexcept;
#endif
  /// Registers a `WinPaintComponent` or `WinNativeViewComponent` plugin.
  bool register_paint_component(std::unique_ptr<WinPaintComponent> component);
  bool register_native_view_component(std::unique_ptr<WinNativeViewComponent> component);
  bool register_component(std::unique_ptr<WinPaintComponent> component) {
    return register_paint_component(std::move(component));
  }
  bool register_component(std::unique_ptr<WinNativeViewComponent> component) {
    return register_native_view_component(std::move(component));
  }
  bool register_component(WinComponentBundle bundle) {
    return register_win_component_bundle(*this, std::move(bundle));
  }
  bool register_component(std::vector<WinComponentBundle> bundles) {
    return host::register_component_bundles(*this, std::move(bundles));
  }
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
  /// Dispatches custom event `name` with payload `data` (e.g. `nv.native_component` events) and re-syncs views.
  bool dispatch_custom(uint32_t node_id, std::string_view name, std::span<const uint8_t> data = {},
                       uint32_t flags = NV_EVENT_FLAG_NO_BUBBLE);
  /// One untargeted OS pointer sample at surface `(x, y)` through the core pointer stage
  /// (`HostSession::dispatch_pointer_raw`): the core runs the top-layer press, hit testing, W3C
  /// capture, `:hover` / `:active`, `Press` and the gesture arena (tap vs touch scroll drag vs
  /// long press). `pointer_id` is 1 for the mouse, the `WM_POINTER` id for touch / pen. Returns
  /// the `NV_POINTER_OUTCOME_*` bits.
  uint32_t pointer(NvInteractionEvent kind, float x, float y, uint32_t pointer_id = 1u,
                   uint8_t pointer_type = NV_POINTER_TYPE_MOUSE, uint8_t button = 0u, uint16_t buttons = 0u,
                   const NvPointerExt* ext = nullptr, uint64_t timestamp_us = 0u);
  /// Node a primary press at `(x, y)` focuses: the nearest non-disabled focusable
  /// ancestor-or-self, 0 to blur, or `nullopt` when an `Interaction.keep_focus_on_press` node is met
  /// first (focus, a native edit control's included, stays where it is).
  [[nodiscard]] std::optional<uint32_t> focus_target(float x, float y) const;
  /// True when `node_id` or any of its ancestors is disabled.
  [[nodiscard]] bool is_node_disabled(uint32_t node_id) const noexcept;
  /// Scrolls ancestor scroll container(s) minimally so `node_id` is inside each viewport.
  bool scroll_into_view(uint32_t node_id);
  /// Scrolls vertical ancestors of `node_id` so it clears an overlaying keyboard of height
  /// `keyboard_height_dips` (plus 8 DIP margin), leaving horizontal scroll offsets untouched.
  bool reveal_above_keyboard(uint32_t node_id, float keyboard_height_dips);
  /// Scrolls the innermost scroll container under `(x, y)` that can still move by `(dx, dy)`
  /// (chaining outwards at its edges); `true` when one moved.
  bool wheel_at(float x, float y, float dx, float dy, uint64_t timestamp_us = 0u);
  /// One Ctrl+wheel step at surface `(x, y)` as a raw `Magnify` sample (`host::TrackpadPinch`):
  /// Windows delivers a Precision Touchpad pinch to windows without DirectManipulation as
  /// Ctrl+`WM_MOUSEWHEEL`. `notches` is in `WHEEL_DELTA` units (positive zooms in); the first step
  /// of a burst begins the pinch, [`end_wheel_pinch`] ends it. Returns `NV_POINTER_OUTCOME_*`.
  uint32_t wheel_pinch(float x, float y, float notches, uint32_t flags = 0u, uint64_t timestamp_us = 0u);
  /// Ends the Ctrl+wheel pinch in progress at its last point (`Cancelled` on blur); `0` when none is.
  /// While views sync it resets the burst without reporting it.
  uint32_t end_wheel_pinch(bool cancelled = false, uint64_t timestamp_us = 0u);
  /// `NV_CURSOR_KIND_*` at `(x, y)`: the nearest explicit cursor, `POINTER` over links, else `AUTO`.
  [[nodiscard]] uint8_t cursor_at(float x, float y) const;
  /// Dispatches one arbitrary table event carrying inline `words` payload and re-syncs views.
  bool dispatch_table_event(uint64_t table, uint32_t node_id, uint32_t event_id,
                            std::array<uint32_t, 6> words = {}, uint32_t flags = 0u) {
    if (syncing_) return false;
    const auto alive = alive_;
    const bool changed = session_->dispatch_table_event(table, node_id, event_id, flags, words);
    if (alive->load(std::memory_order_acquire)) sync_views();
    return changed;
  }
  friend struct host::HostDispatchAccess;

  /// Dispatches one arbitrary table event and returns delivery success (`NV_RUNTIME_OK`), even when
  /// the handler records the event without mutating the scene.
  bool dispatch_table_event_ok(uint64_t table, uint32_t node_id, uint32_t event_id,
                               std::array<uint32_t, 6> words = {}, uint32_t flags = 0u) {
    return host::HostDispatchAccess::dispatch_ok(*this, table, node_id, event_id, flags, words);
  }
  /// Dispatches one arbitrary table event carrying validated UTF-8 `text` and re-syncs views.
  bool dispatch_table_event_text(uint64_t table, uint32_t node_id, uint32_t event_id, std::string_view text,
                                 uint32_t flags = 0u, std::array<uint32_t, 6> words = {});
  bool dispatch_focus(uint32_t node_id, bool focused);
  [[nodiscard]] std::shared_ptr<std::atomic<bool>> alive_token() const noexcept { return alive_; }
  bool dispatch_key(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code = {},
                    uint32_t flags = 0u, uint32_t key_code = 0u);
  bool dispatch_key_ex(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code = {},
                       uint32_t flags = 0u, uint32_t key_code = 0u, uint32_t* out_disposition = nullptr);
  bool dispatch_paste_ex(uint32_t node_id, std::optional<std::string_view> text,
                         std::optional<std::string_view> html = std::nullopt,
                         std::span<const host::PasteFileSpan> files = {}, bool truncated = false, uint32_t flags = 0u,
                         uint32_t* out_disposition = nullptr);
  /// Moves logical focus to `node_id` (0 clears focus), emitting `Blur`/`Focus` transitions.
  bool set_focused_node(uint32_t node_id);
  /// Advances focus in tab order (positive `tab_index` ascending, then scene DFS; modal-scoped).
  uint32_t step_tab_focus(bool reverse);
  /// Surface-level key dispatch with Tab/Shift+Tab focus traversal and Enter/Space activation.
  KeyResult handle_key(bool pressed, std::string_view key, std::string_view code = {}, uint32_t flags = 0u,
                       uint32_t key_code = 0u);
  /// Scrolls `node_id` to the absolute offset (runtime-clamped) and reports it to the app.
  bool dispatch_scroll(uint32_t node_id, float offset_x, float offset_y);
  /// Dispatches a speculative `NV_SCROLL_EVENT_PREPARE` content rect without mutating scroll offset.
  bool dispatch_scroll_prepare(uint32_t node_id, float x, float y, float width, float height) {
    if (syncing_ || node_id == 0u || !std::isfinite(x) || !std::isfinite(y) || !std::isfinite(width) ||
        !std::isfinite(height) || width < 0.0f || height < 0.0f) {
      return false;
    }
    const WinNodeVisual* node = tree_.find(node_id);
    if (node == nullptr || !node->scrollable() || !node->wants(NV_SCROLL_EVENT_PREPARE) ||
        is_node_disabled(node_id)) {
      return false;
    }
    const auto alive = alive_;
    const bool ok = session_->dispatch_ok(session_->events().scroll_prepare(node_id, x, y, width, height));
    if (alive->load(std::memory_order_acquire)) sync_views();
    return ok;
  }
  /// Snaps paging container `node_id` to its nearest page and dispatches `NV_SCROLL_EVENT_SNAP` when subscribed.
  bool settle_scroll_snap(uint32_t node_id);
  /// Settles any pending wheel-triggered paging snap container; returns `true` when one snapped or emitted.
  bool settle_pending_scroll_snap();
  /// Node id awaiting a debounced wheel paging snap (`0` when none).
  [[nodiscard]] uint32_t pending_scroll_snap_node() const noexcept { return pending_snap_node_; }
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
  [[nodiscard]] uint32_t focused_node() const noexcept { return focused_; }
  [[nodiscard]] bool has_open_modal_overlay() const noexcept;
  /// Runs top-layer light-dismiss / modal-barrier press at surface `(x, y)`; returns `true` when a
  /// modal overlay swallows the press.
  bool press_top_layer(float x, float y, uint32_t hit_id = 0u);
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
  /// Resets transient input/drag/snap state after a source or Frame-0 swap.
  void reset_input_state() noexcept;
  void source_changed();
  void sync_views();
  void drain_pending_scrolls() {
    if (draining_pending_scrolls_ || pending_scrolls_.empty()) return;
    draining_pending_scrolls_ = true;
    const auto alive = alive_;
    for (int drain = 0; drain < host::PendingScrollQueue::kMaxDrains; ++drain) {
      if (pending_scrolls_.empty()) break;
      pending_scrolls_.take_into(pending_scroll_scratch_);
      for (size_t i = 0u, n = pending_scroll_scratch_.size(); i < n; ++i) {
        const host::PendingScroll s = pending_scroll_scratch_[i];
        const WinNodeVisual* v = tree_.find(s.node_id);
        if (v == nullptr || !v->scrollable() || is_node_disabled(s.node_id)) continue;
        (void)dispatch_scroll(s.node_id, s.x, s.y);
        if (!alive->load(std::memory_order_acquire)) return;
      }
      if (!alive->load(std::memory_order_acquire)) return;
    }
    if (!alive->load(std::memory_order_acquire)) return;
    pending_scrolls_.clear();
    draining_pending_scrolls_ = false;
  }
  void notify_if_changed(uint64_t before);
  /// Shows `node` scrolled to `(x, y)` and reports it (`Scroll` to subscribers).
  bool scrolled(const WinNodeVisual& node, float x, float y);
  /// After the outermost sync: the shared `host::settle_overlay_focus` (opener restore, modal trap,
  /// blur out of a closed modal).
  void settle_overlay_focus();
  uint32_t step_tab_focus_inner(bool reverse, bool* modal_trapped);
  [[nodiscard]] uint32_t key_target(uint32_t start_id, NvInteractionEvent kind) const noexcept;

  WinHostConfig config_;
#if defined(_WIN32)
  DirectWriteTextMeasurer measurer_;
#endif
  std::shared_ptr<host::HostSession> session_;
  host::LeafMeasurerBinder leaf_measurers_;
  NvWinVisualTree tree_;
  ChangeCallback on_change_;
  SceneSyncCallback on_scene_sync_;
  ChangeCallback on_post_sync_;
  uint32_t focused_ = 0u;  // logical keyboard / UIA focus target
  host::OverlayFocusRestore modal_focus_;
  bool settling_focus_ = false;  // `settle_overlay_focus` re-entrancy guard
  uint32_t active_drop_node_ = 0u;
  uint32_t drag_session_seq_ = 0u;
  uint32_t active_drag_session_ = 0u;
  uint32_t pending_snap_node_ = 0u;
  uint32_t drag_snap_node_ = 0u;
  std::vector<uint32_t> drag_snap_candidates_;
  std::unordered_set<uint32_t> yielded_native_pointers_;
  std::vector<std::string> active_drag_files_;
  std::string active_drag_text_;
  host::TrackpadPinch wheel_pinch_;  // the Ctrl+wheel pinch burst in progress
  host::PendingScrollQueue pending_scrolls_;
  std::vector<host::PendingScroll> pending_scroll_scratch_;
  uint64_t last_notified_revision_ = 0u;
  uint64_t sync_post_count_ = 0u;
  NvDisplayCornerRadii last_display_corners_{};
  bool has_keyboard_insets_ = false;
  float last_keyboard_height_ = 0.0f;
  uint16_t last_keyboard_duration_ = 0u;
  uint16_t last_keyboard_flags_ = 0u;
  bool draining_pending_scrolls_ = false;
  bool syncing_ = false;
  /// False once destruction began: a pump / dispatch whose event sink destroyed the host stops
  /// before touching it again.
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
};

/// Queued Windows accessibility action stamped with its originating `(scene_epoch, store_epoch)`
/// so asynchronous COM -> UI-thread dispatch drops stale actions after a scene replacement.
struct WinA11yAction {
  uint32_t node_id = 0u;
  uint32_t scene_epoch = 0u;
  uint32_t store_epoch = 0u;
  WinA11yActionKind kind = WinA11yActionKind::Unknown;
  float x = 0.0f;
  float y = 0.0f;
  double numeric_value = 0.0;
  size_t anchor_char = 0u;
  size_t focus_char = 0u;
  std::string text;
};

/// Returns `true` iff queued `action` still belongs to the live scene on `host` (matching both the
/// mirrored `visual_tree().scene_epoch()` and the runtime's currently published `scene_epoch`, with
/// a non-zero `store_epoch` and optional provider-level confirmation).
template <class ProviderCheck>
[[nodiscard]] inline bool is_a11y_action_live(NvWinHost& host, const WinA11yAction& action,
                                              ProviderCheck&& provider_epoch_live) noexcept {
  if (action.node_id == 0u || action.store_epoch == 0u) return false;
  const std::optional<uint32_t> tree_epoch = host.visual_tree().scene_epoch();
  if (!tree_epoch.has_value() || *tree_epoch != action.scene_epoch) return false;
  if (auto live = host.session().runtime().acquire_scene();
      !live.has_value() || live->reader().scene_epoch() != action.scene_epoch) {
    return false;
  }
  return provider_epoch_live(action.scene_epoch, action.store_epoch);
}

/// Drains a snapshot `batch` of queued accessibility actions, re-checking `is_alive()` and
/// `is_a11y_action_live(...)` before EACH item so an earlier item that replaces the scene (bumping
/// `scene_epoch` / `store_epoch`) causes all later stale-epoch items in the same batch to drop.
template <class AliveFn, class ProviderCheck, class ExecuteFn>
inline size_t drain_a11y_action_batch(NvWinHost& host, std::span<const WinA11yAction> batch,
                                      AliveFn&& is_alive, ProviderCheck&& provider_epoch_live,
                                      ExecuteFn&& execute) {
  size_t executed = 0u;
  for (const WinA11yAction& action : batch) {
    if (!is_alive()) break;
    if (!is_a11y_action_live(host, action, provider_epoch_live)) continue;
    execute(action);
    ++executed;
  }
  return executed;
}

}  // namespace nv::win
