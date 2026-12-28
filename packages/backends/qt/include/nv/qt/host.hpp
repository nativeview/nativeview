// The `libnv_runtime` surface behind both Qt hosts (`NvQtWidget`, `NvQtQuickItem`): one
// `HostSession` (in-process / `cdylib` with hot reload / paired app), UI-thread wakes, the
// `QFontMetrics` text measurer, app-state files, props, hot patches, and typed input dispatch.
// Each host derives from it and mirrors the scene in `sync_views`.
#pragma once

#include <nv/qt/paint.hpp>
#include <nv/qt/semantics.hpp>

#include <nv/host/core_resources.hpp>
#include <nv/host/detail/dispatch.hpp>
#include <nv/host/environment.hpp>
#include <nv/host/scrollbar.hpp>
#include <nv/host/session.hpp>
#include <nv/host/trackpad.hpp>
#include <nv/host/retained_tree.hpp>

#include <QPointF>

#include <array>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

class QKeyEvent;
class QNativeGestureEvent;
class QObject;
class QRectF;
class QScreen;
class QTimer;
class QWindow;

namespace nv::qt {

struct MappedQtKey {
  std::string key;
  std::string code;
  uint32_t flags = 0u;
  uint32_t key_code = 0u;
};

/// Exact port of `nativeview_abi::keyboard::keyboard_reveal_limit`: layout y a focused item's
/// bottom edge must stay above while a keyboard shows, or `NAN` when hidden/invalid.
[[nodiscard]] inline float keyboard_reveal_limit(float layout_height, float keyboard_height, bool visible,
                                                 bool os_adjusts_resize) noexcept {
  if (!visible || !std::isfinite(layout_height) || layout_height <= 0.0f) return NAN;
  const float covered =
      os_adjusts_resize ? 0.0f : ((std::isfinite(keyboard_height) && keyboard_height > 0.0f) ? keyboard_height : 0.0f);
  return std::max(0.0f, layout_height - covered - static_cast<float>(NV_KEYBOARD_REVEAL_MARGIN_PX));
}

/// Exact port of `nativeview_abi::reveal::reveal_delta`: minimal 1D scroll delta bringing
/// `[target_start, target_end]` into `[view_start, view_end]`.
[[nodiscard]] inline float reveal_delta(float target_start, float target_end, float view_start,
                                        float view_end) noexcept {
  if (!std::isfinite(target_start) || !std::isfinite(target_end) || !std::isfinite(view_start) ||
      !std::isfinite(view_end) || view_end <= view_start) {
    return 0.0f;
  }
  if (target_start < view_start) return target_start - view_start;
  if (target_end > view_end) return std::min(target_end - view_end, target_start - view_start);
  return 0.0f;
}

/// `NV_EVENT_FLAG_MOD_*` bits of Qt keyboard modifiers `mods`.
[[nodiscard]] uint32_t qt_modifier_flags(Qt::KeyboardModifiers mods) noexcept;
/// `Begin` / `Zoom` / `Rotate` / `EndNativeGesture`: the native gestures `QtHost` forwards.
[[nodiscard]] bool is_trackpad_gesture(const QNativeGestureEvent& event) noexcept;
[[nodiscard]] MappedQtKey map_qt_key(const QKeyEvent& event, bool composing = false);
[[nodiscard]] Qt::CursorShape qt_cursor_shape(uint8_t cursor) noexcept;

/// Resource ids a view last decoded (kept per `QtHost::resource_unchanged`).
struct AppliedResources {
  uint32_t box_shadows = 0u;
  uint32_t box_borders = 0u;
  uint32_t clip_path = 0u;
  uint32_t border_shape = 0u;
  uint32_t background_fill = 0u;
  uint32_t filter = 0u;
  uint32_t backdrop_filter = 0u;
  uint32_t mask_image = 0u;
  std::optional<QColor> background_fill_override;
  std::optional<host::BoxBorders> box_borders_decoded;
};

struct QtHostConfig {
  uint32_t surface_id = 1u;
  float width = 640.0f;
  float height = 420.0f;
  float scale_factor = 1.0f;
};

class QtHost {
 public:
  using EventCallback = host::HostSession::EventSink;
  /// Custom paragraph measurer (`para`, max width: `INFINITY` = unbounded).
  using TextMeasurer = std::function<NvIntrinsicSize(const NvTextParagraphView&, float)>;

  virtual ~QtHost();
  QtHost(const QtHost&) = delete;
  QtHost& operator=(const QtHost&) = delete;

  // --- App sources --------------------------------------------------------------------------
  bool attach_interface(NvGetInterfaceFn get_interface);
  bool attach_shared_module(NvModuleHandle module, std::string_view entry = {},
                            std::span<const uint8_t> init_payload = {},
                            host::ModuleError* out_error = nullptr, std::string* out_message = nullptr);
  bool load_dylib(std::string_view path, host::ModuleError* out_error = nullptr, std::string* out_message = nullptr);
  /// Hot-swaps the app `cdylib`, carrying `NvDevApi` state across the reload (views are kept).
  bool reload_dylib(std::string_view path, host::ModuleError* out_error = nullptr, std::string* out_message = nullptr);
  /// Thin-client mode against an `nv dev` server (`nv://`, `quic://`, `wt://`, `ws(s)://`).
  bool connect_paired(std::string_view uri, std::string_view token, std::string* out_error = nullptr);
  void disconnect_paired();
  [[nodiscard]] bool is_paired() const noexcept;
  /// Applies one `NV02` frame directly (C++ apps without an `nv_get_interface` module).
  bool submit_frame(std::span<const uint8_t> nv02);

  // --- Component plugins (shared by Qt Widgets & Qt Quick) ----------------------------------
  bool register_paint_component(std::unique_ptr<QtPaintComponent> component);
  virtual bool register_widget_native_component(std::unique_ptr<QtWidgetNativeViewComponent>) { return false; }
  virtual bool register_quick_native_component(std::unique_ptr<QtQuickNativeViewComponent>) { return false; }
  bool register_component(std::unique_ptr<QtPaintComponent> component) {
    return register_paint_component(std::move(component));
  }
  bool register_component(std::unique_ptr<QtWidgetNativeViewComponent> component) {
    return register_widget_native_component(std::move(component));
  }
  bool register_component(std::unique_ptr<QtQuickNativeViewComponent> component) {
    return register_quick_native_component(std::move(component));
  }
  bool register_component(QtNativeComponentBundle bundle) {
    bool ok = false;
    if (bundle.widget) ok = register_widget_native_component(std::move(bundle.widget)) || ok;
    if (bundle.quick) ok = register_quick_native_component(std::move(bundle.quick)) || ok;
    return ok;
  }
  bool register_component(std::vector<QtNativeComponentBundle> bundles) {
    return host::register_component_bundles(*this, std::move(bundles));
  }
  [[nodiscard]] const QtPaintRegistry& paint_components() const noexcept { return paint_components_; }
  [[nodiscard]] QtPaintRegistry& paint_components() noexcept { return paint_components_; }
  void prune_paint_resources() noexcept { paint_components_.prune_resources(); }
  /// Reports the Qt toolkit and every registered plugin's table (paint and native) to the runtime,
  /// which replays it to every app it attaches: controls choose their OS-native leaf only for
  /// declared tables. Runs at session start and after every plugin registration.
  void push_host_environment() const {
    (void)host::push_host_environment(*session_, NV_HOST_TOOLKIT_QT, native_table_keys(paint_components_.table_keys()));
  }
  /// Pushes deduplicated `NV_EVENT_WINDOW_DISPLAY_CORNERS` (`NV_SERVICE_WINDOW`) to the runtime.
  bool set_display_corners(NvDisplayCornerRadii corners) noexcept {
    return session_ && host::push_display_corners(*session_, corners, &last_display_corners_);
  }
  /// Computes platform floating-window display corner radii masked to `surface_in_win` inside `win`.
  bool sync_window_display_corners(const QWindow* win, const QRectF& surface_in_win) noexcept;
  /// Pushes deduplicated `NV_EVENT_WINDOW_KEYBOARD_INSETS` (`NV_SERVICE_WINDOW`) and scrolls
  /// nearest scrollable ancestor (`QScrollArea` / Quick scroller / `Flickable`) to keep the
  /// focused item above an overlaying keyboard, restoring cleanly on dismiss.
  bool push_keyboard_insets(float height_dp, uint16_t animation_duration_ms = 0u,
                            uint16_t flags = NV_KEYBOARD_INSET_FLAG_VISIBLE);
  /// Reveals the currently focused widget/item above the active overlaying keyboard.
  bool reveal_focused_above_keyboard();
  /// Restores any scroll offsets shifted by keyboard reveal.
  void restore_keyboard_scroll_reveals();
  [[nodiscard]] bool keyboard_visible() const noexcept {
    return (last_keyboard_flags_ & NV_KEYBOARD_INSET_FLAG_VISIBLE) != 0u && last_keyboard_height_ > 0.5f;
  }
  [[nodiscard]] float last_keyboard_height() const noexcept { return last_keyboard_height_; }
  [[nodiscard]] bool keyboard_os_adjusts_resize() const noexcept {
    return (last_keyboard_flags_ & NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE) != 0u;
  }
  /// Broadcasts OS memory pressure (`NV_MEMORY_PRESSURE_*`) to the runtime hub and component caches.
  void notify_memory_pressure(NvMemoryPressureLevel level) noexcept {
    if (session_) (void)session_->notify_memory_pressure(level);
    paint_components_.notify_memory_pressure(level);
  }
  /// Invalidates every live time-varying `QtPaintComponent` node; returns `true` if any remain live.
  bool tick_live_paint() noexcept;
  [[nodiscard]] bool has_live_paint_timer() const noexcept;
  [[nodiscard]] bool has_tick_timer() const noexcept;
  [[nodiscard]] int tick_timer_interval_ms() const noexcept;

  // --- App state & dev loop -----------------------------------------------------------------
  /// App-state files (`state.nv`, written atomically by the runtime).
  bool save_state(std::string_view path, uint32_t schema_version);
  bool restore_state(std::string_view path, uint32_t schema_version);
  /// Deletes the state file (`--reset-state`); `true` when it is gone (also when it never existed).
  bool clear_state(std::string_view path);
  /// ABI v6 zero-unsafe `Frame0File` (`frame0.nv02`) capture and instant boot.
  bool save_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash);
  bool boot_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash);
  bool boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id, uint64_t env_hash);
  [[nodiscard]] std::string last_error() const { return session_->last_error(); }
  bool apply_props(std::span<const NvMapEntry> props);
  bool apply_hot_patch(std::span<const uint8_t> patch);
  void set_event_callback(EventCallback callback);
  /// Replaces the `QTextLayout` paragraph measurer (`{}` restores it); the next pump relayouts.
  void set_paragraph_measurer(TextMeasurer measurer);

  /// Ticks the runtime and mirrors the scene; returns the views created or updated.
  size_t pump();

  // --- Input --------------------------------------------------------------------------------
  bool dispatch(const NvEvent& ev);
  bool dispatch(NvEventBatch batch);
  bool simulate_press(uint32_t node_id, float x = 0.0f, float y = 0.0f);
  /// Feeds one sample of the pointer that opened a menu, and still holds it, to the core scrub
  /// state machine (`HostSession::dispatch_pointer_scrub`), re-syncing views.
  uint32_t dispatch_pointer_scrub(NvInteractionEvent kind, float x, float y, uint32_t pointer_id, uint8_t pointer_type,
                                  uint32_t node);
  /// One untargeted OS pointer sample through the core pointer stage
  /// (`HostSession::dispatch_pointer_raw`), re-syncing views; returns `NV_POINTER_OUTCOME_*`.
  uint32_t dispatch_pointer_raw(NvInteractionEvent kind, float x, float y, uint32_t pointer_id, uint8_t pointer_type,
                                uint8_t button = 0u, uint16_t buttons = 0u, uint64_t timestamp_us = 0u);
  /// One OS trackpad gesture event (`Begin` / `Zoom` / `Rotate` / `EndNativeGesture`) at host point
  /// `pos` as raw `Magnify` / `Rotate` samples (`host::TrackpadPinch`), re-syncing views; returns
  /// `NV_POINTER_OUTCOME_*`.
  uint32_t dispatch_native_gesture(const QNativeGestureEvent& event, QPointF pos);
  /// Cancels the native gesture stream in progress at its last focal point (focus loss, window
  /// deactivation, or a `Begin` without the previous stream's `End`); resets it quietly while syncing.
  uint32_t cancel_native_gesture();
  /// Routes a wheel delta starting at `node_id` through the core scroll chain (`apply_scroll_chain`),
  /// re-syncing views; returns `true` when any container consumed the delta.
  bool dispatch_wheel(uint32_t node_id, float dx, float dy, uint32_t flags = 0u, uint64_t timestamp_us = 0u);
  /// Dispatches custom event `name` with payload `data` (e.g. `nv.native_component` events) and re-syncs views.
  bool dispatch_custom(uint32_t node_id, std::string_view name, std::span<const uint8_t> data = {},
                       uint32_t flags = NV_EVENT_FLAG_NO_BUBBLE);
  /// Dispatches one arbitrary table event carrying inline `words` payload and re-syncs views.
  bool dispatch_table_event(uint64_t table, uint32_t node_id, uint32_t event_id,
                            std::array<uint32_t, 6> words = {}, uint32_t flags = 0u) {
    if (syncing_) return false;
    const auto alive = alive_;
    const bool changed = session_->dispatch_table_event(table, node_id, event_id, flags, words);
    if (alive->load(std::memory_order_acquire)) (void)sync();
    return changed;
  }
  /// Dispatches one arbitrary table event and returns delivery success (`NV_RUNTIME_OK`), even when
  /// the handler records the event without mutating the scene.
  bool dispatch_table_event_ok(uint64_t table, uint32_t node_id, uint32_t event_id,
                               std::array<uint32_t, 6> words = {}, uint32_t flags = 0u) {
    if (syncing_) return false;
    const auto alive = alive_;
    const bool ok = session_->dispatch_table_event_ok(table, node_id, event_id, flags, words);
    if (alive->load(std::memory_order_acquire)) (void)sync();
    return ok;
  }
  /// Dispatches one arbitrary table event carrying validated UTF-8 `text` and re-syncs views.
  bool dispatch_table_event_text(uint64_t table, uint32_t node_id, uint32_t event_id, std::string_view text,
                                 uint32_t flags = 0u, std::array<uint32_t, 6> words = {});
  bool dispatch_focus(uint32_t node_id, bool focused);
  bool dispatch_key(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code = {},
                    uint32_t flags = 0u, uint32_t key_code = 0u);
  bool dispatch_key_ex(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code = {},
                       uint32_t flags = 0u, uint32_t key_code = 0u, uint32_t* out_disposition = nullptr);
  bool dispatch_paste_ex(uint32_t node_id, std::optional<std::string_view> text,
                         std::optional<std::string_view> html = std::nullopt,
                         std::span<const host::PasteFileSpan> files = {}, bool truncated = false, uint32_t flags = 0u,
                         uint32_t* out_disposition = nullptr);
  /// Generic hooks for `NativeViewComponent` / `QtPaintComponent` plugins (zero plugin-specific knowledge in core).
  void request_node_paint(uint32_t node_id) noexcept { invalidate_node_paint(node_id); }
  virtual void update_native_semantics(uint32_t node_id, const std::function<void(NodeSemantics&)>& fn) {
    (void)node_id;
    (void)fn;
  }
  virtual void forward_native_hover(uint32_t node_id, NvInteractionEvent kind, QPointF pos) {
    (void)node_id;
    (void)kind;
    (void)pos;
  }
  virtual void forward_native_focus(uint32_t node_id, bool focused) {
    (void)node_id;
    (void)focused;
  }
  /// Consumes whether the immediately preceding raw pointer release already targeted a node.
  virtual bool consume_raw_pointer_release() noexcept { return false; }
  virtual bool forward_native_key(uint32_t node_id, NvInteractionEvent kind, const QKeyEvent& event, bool composing) {
    (void)node_id;
    (void)kind;
    (void)event;
    (void)composing;
    return false;
  }
  [[nodiscard]] bool is_syncing() const noexcept { return syncing_; }
  [[nodiscard]] std::shared_ptr<std::atomic<bool>> alive_token() const noexcept { return alive_; }
  /// Moves the runtime's scroll offset of `node_id` to the native one, then dispatches Scroll.
  bool dispatch_scroll(uint32_t node_id, float offset_x, float offset_y, float content_width, float content_height);
  /// Dispatches `NV_SCROLL_EVENT_SNAP` for `node_id` after a scroll snap settles.
  bool dispatch_scroll_snap(uint32_t node_id, float offset_x, float offset_y, float content_width,
                            float content_height, uint32_t item_index_plus_one = 0u) {
    return dispatch(
        session_->events().scroll_snap(node_id, offset_x, offset_y, content_width, content_height, item_index_plus_one));
  }
  /// Dispatches a speculative `NV_SCROLL_EVENT_PREPARE` content rect without mutating scroll offset.
  bool dispatch_scroll_prepare(uint32_t node_id, float x, float y, float width, float height) {
    if (syncing_ || node_id == 0u || !std::isfinite(x) || !std::isfinite(y) || !std::isfinite(width) ||
        !std::isfinite(height) || width < 0.0f || height < 0.0f || !wants_scroll_prepare(node_id)) {
      return false;
    }
    const auto alive = alive_;
    const bool ok = session_->dispatch_ok(session_->events().scroll_prepare(node_id, x, y, width, height));
    if (alive->load(std::memory_order_acquire)) (void)sync();
    return ok;
  }
  /// `NV_INTERACTION_EVENT_POINTER_*` at a node-local point.
  bool dispatch_pointer(uint32_t node_id, NvInteractionEvent kind, float x, float y);
  /// External OS drag-and-drop event (`DragEnter`, `DragOver`, `DragLeave`, `Drop`).
  bool dispatch_external_drag(uint32_t node_id, NvDragDropEvent kind, float x, float y, uint32_t session_id,
                              uint8_t drop_effect, std::span<const std::string> file_paths, std::string_view text = {});
  /// Activation of a pressable node: dispatches Press when subscribed.
  bool activate(uint32_t node_id, bool wants_press, float x, float y);
  /// Scrolls the runtime offset of `node_id` by a delta (clamped to its content); the new offset,
  /// `nullopt` when the node is not a scroll container.
  std::optional<QPointF> scroll_by(uint32_t node_id, float dx, float dy);
  /// Sets the runtime offset of `node_id` (hit testing, clamping) without dispatching Scroll.
  std::optional<QPointF> set_scroll_offset(uint32_t node_id, float x, float y);

  // --- Surface ------------------------------------------------------------------------------
  void set_surface_size(float width, float height, float scale_factor = 0.0f);
  /// Recreates the surface under another id (the running app is dropped).
  void set_surface_id(uint32_t surface_id);

  // --- Introspection ------------------------------------------------------------------------
  [[nodiscard]] bool is_loaded() const noexcept { return session_->has_app(); }
  [[nodiscard]] uint32_t surface_id() const noexcept { return config_.surface_id; }
  [[nodiscard]] const QtHostConfig& config() const noexcept { return config_; }
  [[nodiscard]] host::HostSession& session() noexcept { return *session_; }
  [[nodiscard]] host::RuntimeSession* runtime_session() noexcept { return session_ ? &session_->runtime() : nullptr; }
  [[nodiscard]] host::LeafMeasurerBinder& leaf_measurers() noexcept { return leaf_measurers_; }
  [[nodiscard]] const host::RuntimeSceneGuard* active_scene() const noexcept { return scene_; }

 protected:
  QtHost(QObject* ui, QtHostConfig config);

  /// Derived destructors call this first: stops wakes and drops every view while `this` is whole.
  void shutdown() noexcept;
  /// Drops every view (shutdown, surface recreation).
  virtual void clear_views() = 0;
  /// Mirrors `scene` (held for the call) through the host's `RetainedTree`; returns the views
  /// created or updated.
  virtual size_t sync_views(const host::RuntimeSceneGuard& scene) = 0;
  /// Runs after each sync with the scene released (may dispatch / pump again).
  virtual void after_sync() {}
  /// Runs right after `boot_frame0_*` replaces the scene so hosts clear stale focus/input state.
  virtual void on_frame0_booted() {}
  /// Called by `push_keyboard_insets` / `reveal_focused_above_keyboard` to scroll focused item above IME.
  virtual bool on_keyboard_reveal_requested(float keyboard_height_dp, bool os_adjusts_resize) {
    (void)keyboard_height_dp;
    (void)os_adjusts_resize;
    return false;
  }
  /// Called on keyboard dismiss to restore scroll offsets shifted by `on_keyboard_reveal_requested`.
  virtual void on_keyboard_reveal_restore() {}
  /// `keys` plus the derived host's native-view plugin tables (`ComponentRegistry::table_keys`).
  [[nodiscard]] virtual std::vector<uint64_t> native_table_keys(std::vector<uint64_t> keys) const { return keys; }
  /// Forces the derived host's `RetainedTree` to run a full pass after plugin registration.
  virtual void force_resync() noexcept {}
  /// Drains native plugins whose decoded resource state invalidated cached leaf measurements.
  [[nodiscard]] virtual bool drain_native_leaf_measure_dirty() noexcept { return false; }
  /// Marks `node_id` for repaint after a `QtPaintComponent` invalidates it during `prepare_batch`.
  virtual void invalidate_node_paint(uint32_t node_id) noexcept { (void)node_id; }
  /// Screen currently displaying this host (nullptr falls back to `QGuiApplication::primaryScreen`).
  [[nodiscard]] virtual QScreen* host_screen() const noexcept { return nullptr; }
  /// `true` when `node_id` is an enabled scroll container subscribed to `NV_SCROLL_EVENT_PREPARE`.
  [[nodiscard]] virtual bool wants_scroll_prepare(uint32_t node_id) const noexcept {
    (void)node_id;
    return false;
  }
  /// `true` when `node_id` is still mounted and eligible for a pending-scroll drain.
  [[nodiscard]] virtual bool has_scroll_node(uint32_t node_id) const noexcept {
    (void)node_id;
    return true;
  }
  void clear_pending_scrolls() noexcept { pending_scrolls_.clear(); }
  void erase_pending_scroll(uint32_t node_id) { pending_scrolls_.erase(node_id); }
  [[nodiscard]] bool has_pending_scroll(uint32_t node_id) const noexcept { return pending_scrolls_.contains(node_id); }
  void set_on_surface_recreated(std::function<void()> cb) { on_surface_recreated_ = std::move(cb); }

  using ResourceUnchangedFn = bool (*)(const void*, const host::SceneReader&, uint32_t, uint32_t) noexcept;

  /// Binds component plugins and reconciles `tree` against `scene`, routing `resource_unchanged` to it.
  template <class Adapter>
  size_t sync_tree(const host::SceneReader& scene, host::RetainedTree<Adapter>& tree, Adapter& adapter) {
    struct Reset {
      QtHost* self;
      const void* prev_tree;
      ResourceUnchangedFn prev_fn;
      ~Reset() noexcept {
        self->active_tree_ = prev_tree;
        self->resource_unchanged_fn_ = prev_fn;
      }
    } reset{this, active_tree_, resource_unchanged_fn_};
    active_tree_ = &tree;
    resource_unchanged_fn_ = [](const void* t, const host::SceneReader& s, uint32_t id, uint32_t applied) noexcept {
      return static_cast<const host::RetainedTree<Adapter>*>(t)->resource_unchanged(s, id, applied);
    };
    return tree.sync(scene, tables_, adapter);
  }

  /// Bound core tables of the active scene (valid during `sync_views`).
  [[nodiscard]] const host::SceneTables& scene_tables() const noexcept { return tables_; }
  /// Payload of published resource `id` of `kind` (empty when absent); valid only in `sync_views`.
  [[nodiscard]] std::span<const uint8_t> scene_resource(uint32_t id, host::Key64 kind) const noexcept;
  [[nodiscard]] bool syncing() const noexcept { return syncing_; }
  /// In `sync_views`: whether a view may keep what it decoded from resource `applied` now that
  /// its node reads `id` (same id, incremental sync, bytes not redefined this frame).
  [[nodiscard]] bool resource_unchanged(uint32_t id, uint32_t applied) const noexcept;
  /// Resolves `node`'s core content into `paint` (in `sync_views`): leaf text; updates
  /// `node_id`/`primary_slot`/`active_paint`; `true` when the node's painted state changed and
  /// requires repaint.
  bool resolve_content(NodePaint& paint, AppliedResources& applied, const host::NodeData& node);
  /// Updates `target` in place from `node`'s box visuals; core resources (`box_shadows`,
  /// `clip_path`, `border_shape`, `background_fill`) are re-decoded/copied only when changed
  /// (zero heap allocation on unchanged resources). Returns `true` iff `target` changed.
  bool resolve_visual(BoxVisual& target, const host::NodeData& node, AppliedResources& applied) const;
  /// Mirrors the current scene without ticking.
  size_t sync();

 private:
  /// Runs `dispatch` on the session and syncs; its default result while a sync runs.
  template <class Dispatch>
  auto dispatch_synced(Dispatch dispatch) -> decltype(dispatch(std::declval<host::HostSession &>())) {
    if (syncing_) return {};
    const auto alive = alive_;
    const auto result = dispatch(*session_);
    if (alive->load(std::memory_order_acquire)) (void)sync();
    return result;
  }
  void create_session();
  void clear_timers() noexcept;
  void drain_pending_scrolls() {
    if (draining_pending_scrolls_ || pending_scrolls_.empty()) return;
    draining_pending_scrolls_ = true;
    const auto alive = alive_;
    for (int drain = 0; drain < host::PendingScrollQueue::kMaxDrains && !pending_scrolls_.empty(); ++drain) {
      pending_scrolls_.take_into(pending_scroll_scratch_);
      for (const host::PendingScroll& s : pending_scroll_scratch_) {
        if (!alive->load(std::memory_order_acquire)) return;
        if (!has_scroll_node(s.node_id)) continue;
        (void)dispatch_scroll(s.node_id, s.x, s.y, s.content_width, s.content_height);
      }
    }
    if (!alive->load(std::memory_order_acquire)) return;
    pending_scrolls_.clear();
    draining_pending_scrolls_ = false;
  }
  void update_live_paint_timer();
  void sync_tick_timer();
  void stop_tick_timer() noexcept;
  [[nodiscard]] int frame_interval_ms() const noexcept;
  static void measure_trampoline(void* ctx, const NvTextParagraphView* para, float max_width,
                                 float* out_width, float* out_height);
  static uint32_t hit_test_trampoline(void* ctx, const NvTextParagraphView* para, float box_width, float x, float y);
  static void layout_placeholders_trampoline(void*, const NvTextParagraphView* para, float max_width,
                                             NvPlaceholderLayout* out_places, uint32_t out_cap,
                                             uint32_t* out_count, float* out_width, float* out_height) {
    if (para != nullptr) layout_paragraph_placeholders(*para, max_width, out_places, out_cap, out_count, out_width, out_height);
  }

  QObject* ui_;
  QtHostConfig config_;
  std::unique_ptr<host::HostSession> session_;
  EventCallback sink_;
  TextMeasurer measurer_;
  const host::RuntimeSceneGuard* scene_ = nullptr;  // set during `sync_views`
  const void* active_tree_ = nullptr;
  ResourceUnchangedFn resource_unchanged_fn_ = nullptr;
  host::SceneTables tables_;
  QtPaintRegistry paint_components_;
  host::LeafMeasurerBinder leaf_measurers_;
  QTimer* live_paint_timer_ = nullptr;
  QTimer* tick_timer_ = nullptr;
  QObject* motion_filter_ = nullptr;
  host::TrackpadPinch native_pinch_;  // the native gesture stream in progress
  host::PendingScrollQueue pending_scrolls_;
  std::vector<host::PendingScroll> pending_scroll_scratch_;
  bool draining_pending_scrolls_ = false;
  bool syncing_ = false;
  NvDisplayCornerRadii last_display_corners_{};
  bool has_keyboard_insets_ = false;
  float last_keyboard_height_ = 0.0f;
  uint16_t last_keyboard_duration_ = 0u;
  uint16_t last_keyboard_flags_ = 0u;
  std::function<void()> on_surface_recreated_;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
};

}  // namespace nv::qt
