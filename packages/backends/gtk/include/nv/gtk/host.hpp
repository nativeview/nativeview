#pragma once

#include <cairo.h>
#include <gtk/gtk.h>

#include <nv/gtk/component.hpp>

#include <nv/host/core_resources.hpp>
#include <nv/host/detail/dispatch.hpp>
#include <nv/host/environment.hpp>
#include <nv/host/scrollbar.hpp>
#include <nv/host/session.hpp>
#include <nv/host/trackpad.hpp>
#include <nv/host/retained_tree.hpp>
#include <nv/host/sticky.hpp>
#include <nv/host/platform/glib_helpers.hpp>

#include <array>
#include <atomic>
#include <cstdint>
#include <functional>
#include <list>
#include <memory>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace nv::gtk {

struct GtkNodeView;
struct GtkScrimSlot;
enum class WidgetKind : uint32_t;

/// Accessibility semantics applied to one node's widget (from `nv.accessibility`,
/// `nv.interaction`, node kind, and `GtkNativeViewComponent` plugins).
struct GtkNodeSemantics {
  GtkAccessibleRole role = GTK_ACCESSIBLE_ROLE_GENERIC;
  std::string label;
  std::string hint;
  std::string key_shortcuts;
  std::string value_text;
  std::string placeholder;
  uint8_t level = 0u;
  std::optional<uint8_t> checked;
  std::optional<uint8_t> selected;
  std::optional<uint8_t> current;
  std::optional<uint8_t> expanded;
  std::optional<uint8_t> pressed;
  float value_now = NAN;
  float value_min = NAN;
  float value_max = NAN;
  bool disabled = false;
  bool hidden = false;
  bool secure = false;
  bool multiline = false;
  bool read_only = false;
  bool required = false;
  bool modal = false;
  std::optional<uint8_t> live;
  bool invalid = false;
  bool busy = false;
  bool multiselectable = false;
  std::optional<uint8_t> orientation;
  std::optional<uint8_t> autocomplete;
  std::string controls;
  std::string labelled_by;
  std::string described_by;
  std::string active_descendant;
  uint32_t pos_in_set = 0u;
  uint32_t set_size = 0u;

  friend bool operator==(const GtkNodeSemantics& a, const GtkNodeSemantics& b) noexcept;
};

struct GtkHostConfig {
  uint32_t surface_id = 1u;
  float width = 640.0f;
  float height = 420.0f;
  float scale_factor = 1.0f;
};

/// Exact port of `nativeview_abi::keyboard::keyboard_reveal_limit`: layout y a focused widget's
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

/// Native GTK4 host: one `libnv_runtime` surface (`HostSession`) mirrored into retained GTK
/// widgets by `RetainedTree` (O(changed) per frame). View → `GtkFixed` (subclass supporting
/// `GtkPaintComponent` via `GtkWidgetClass::snapshot`), Text → `GtkLabel`, Scroll →
/// `GtkScrolledWindow`, plus opt-in
/// `GtkNativeViewComponent` plugins. Scoped CSS for visuals and inherited typography, GTK
/// accessible roles/properties/states, Pango text measurement fed to layout, press / focus /
/// scroll / table events, live resize, and hot-reload / paired / app-state lifecycles.
class NvGtkHost {
 public:
  using EventCallback = host::HostSession::EventSink;

  explicit NvGtkHost(GtkHostConfig config = {});
  ~NvGtkHost();
  NvGtkHost(const NvGtkHost&) = delete;
  NvGtkHost& operator=(const NvGtkHost&) = delete;

  // --- App sources --------------------------------------------------------------------------
  bool attach_interface(NvGetInterfaceFn get_interface);
  bool load_dylib(std::string_view path, host::ModuleError* out_error = nullptr, std::string* out_message = nullptr);
  /// Hot-swaps the app `cdylib`, carrying `NvDevApi` state across the reload.
  bool reload_dylib(std::string_view path, host::ModuleError* out_error = nullptr, std::string* out_message = nullptr);
  /// Attaches this surface to a shared ref-counted `NvModuleHandle` (`AppModule`).
  bool attach_shared_module(NvModuleHandle module, std::string_view surface_key = {},
                            std::span<const uint8_t> props_bytes = {}, host::ModuleError* out_error = nullptr,
                            std::string* out_message = nullptr);
  /// Idle hibernation: removes the frame tick callback and drops cached textures.
  void hibernate() noexcept;
  /// Broadcasts OS memory pressure (`NV_MEMORY_PRESSURE_*`) to the runtime hub and component caches.
  void notify_memory_pressure(NvMemoryPressureLevel level) noexcept;
  /// Resumes the frame tick callback after hibernation.
  void resume() noexcept;
  [[nodiscard]] bool is_hibernated() const noexcept { return hibernated_; }
  [[nodiscard]] bool has_frame_tick_callback() const noexcept { return tick_id_ != 0u; }
  [[nodiscard]] bool has_deferred_tick_timer() const noexcept { return tick_timer_id_ != 0u; }
  /// Thin-client mode against an `nv dev` server (`nv://`, `quic://`, `wt://`, `ws(s)://`).
  bool connect_paired(std::string_view uri, std::string_view token, std::string* out_error = nullptr);
  void disconnect_paired();
  [[nodiscard]] bool is_paired() const noexcept;
  /// Applies one `NV02` frame directly (C++ apps without an `nv_get_interface` module).
  bool submit_frame(std::span<const uint8_t> nv02);

  // --- Component plugins (zero-overhead 128-slot dispatch) ----------------------------------
  bool register_paint_component(std::unique_ptr<GtkPaintComponent> component);
  bool register_native_view_component(std::unique_ptr<GtkNativeViewComponent> component);
  bool register_component(std::unique_ptr<GtkPaintComponent> component) {
    return register_paint_component(std::move(component));
  }
  bool register_component(std::unique_ptr<GtkNativeViewComponent> component) {
    return register_native_view_component(std::move(component));
  }
  bool register_component(std::vector<std::unique_ptr<GtkNativeViewComponent>> components) {
    bool ok = false;
    for (auto& c : components) {
      if (c) ok = register_native_view_component(std::move(c)) || ok;
    }
    return ok;
  }
  [[nodiscard]] const GtkComponentRegistry& components() const noexcept { return components_; }

  // --- App state & dev loop -----------------------------------------------------------------
  /// App-state files are the runtime's crash-atomic, checksummed `StateFile`.
  bool save_state(std::string_view path, uint32_t schema_version);
  bool restore_state(std::string_view path, uint32_t schema_version);
  /// Deletes the state file (cold start, `--reset-state`).
  bool clear_state(std::string_view path);
  /// ABI v6 zero-unsafe `Frame0File` (`frame0.nv02`) capture and instant boot.
  bool save_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash);
  bool boot_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash);
  bool boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id, uint64_t env_hash);
  bool apply_props(std::span<const NvMapEntry> props);
  bool apply_hot_patch(std::span<const uint8_t> patch);
  void set_event_callback(EventCallback callback);

  /// Ticks the runtime and mirrors the scene into widgets; returns the views created/updated.
  size_t pump();

  // --- Input --------------------------------------------------------------------------------
  bool simulate_press(uint32_t node_id, float x = 0.0f, float y = 0.0f);
  /// Dispatches custom event `name` with payload `data` (e.g. `nv.native_component` events) and re-syncs views.
  bool dispatch_custom(uint32_t node_id, std::string_view name, std::span<const uint8_t> data = {},
                       uint32_t flags = NV_EVENT_FLAG_NO_BUBBLE);
  /// Dispatches one arbitrary table event carrying inline `words` payload and re-syncs views.
  bool dispatch_table_event(uint64_t table, uint32_t node_id, uint32_t event_id,
                            std::array<uint32_t, 6> words = {}, uint32_t flags = 0u) {
    if (syncing_) return false;
    const auto alive = alive_;
    const bool changed = session_->dispatch_table_event(table, node_id, event_id, flags, words);
    if (!alive->load(std::memory_order_acquire)) return changed;
    sync_views();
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
  bool dispatch_key(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code = {},
                    uint32_t flags = 0u, uint32_t key_code = 0u);
  bool dispatch_key_ex(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code = {},
                       uint32_t flags = 0u, uint32_t key_code = 0u, uint32_t* out_disposition = nullptr);
  bool dispatch_paste_ex(uint32_t node_id, std::optional<std::string_view> text,
                         std::optional<std::string_view> html = std::nullopt,
                         std::span<const host::PasteFileSpan> files = {}, bool truncated = false, uint32_t flags = 0u,
                         uint32_t* out_disposition = nullptr);
  bool handle_paste_shortcut(uint32_t flags);
  /// Processes a GDK key press/release (`GtkEventControllerKey` entry point; also callable in tests).
  bool handle_gdk_key(bool pressed, guint keyval, guint keycode, GdkModifierType state);
  /// Forwards a key from a native text-input widget's capture `GtkEventControllerKey` (skipping
  /// events already dispatched by `overlay_wrapper_`'s capture controller); returns `true` iff
  /// `pressed && !composing && key_default_prevented(disp)`.
  bool dispatch_native_text_key(uint32_t node_id, bool pressed, guint keyval, guint keycode,
                                GdkModifierType state, bool composing, GdkEvent* current_event);
  /// Moves focus to `node_id` (`0` blurs), syncing GTK focus and dispatching Blur/Focus events.
  bool set_focused_node(uint32_t node_id);
  void on_widget_focus_change(GtkNodeView& view, bool focused);
  bool dispatch_focus(uint32_t node_id, bool focused);
  /// Queues a callback to run immediately after the current `sync_views` pass releases its guard.
  void defer_post_sync(std::function<void()> fn);
  /// Lets a `GtkNativeViewComponent` enrich a mounted node's `GtkNodeSemantics` and re-apply a11y.
  void update_native_semantics(uint32_t node_id, const std::function<void(GtkNodeSemantics&)>& fn);
  [[nodiscard]] bool is_syncing() const noexcept { return syncing_; }
  [[nodiscard]] bool is_root_disabled() const noexcept { return root_disabled_; }
  [[nodiscard]] bool is_subtree_disabled(const GtkNodeView* view) const noexcept;
  [[nodiscard]] std::shared_ptr<std::atomic<bool>> alive_token() const noexcept { return alive_; }
  bool dispatch_scroll(uint32_t node_id, float offset_x, float offset_y, float content_width, float content_height);
  bool dispatch_scroll_snap(uint32_t node_id, float offset_x, float offset_y, float content_width, float content_height,
                            uint32_t item_index_plus_one = 0u);
  bool dispatch_scroll_prepare(uint32_t node_id, float x, float y, float width, float height);
  void settle_scroll_snap(uint32_t node_id);
  bool dispatch_external_drag(uint32_t node_id, NvDragDropEvent kind, float x, float y, uint32_t session_id,
                              uint8_t drop_effect, std::span<const std::string> file_paths, std::string_view text = {});
  bool simulate_external_file_drop(uint32_t node_id, std::span<const std::string> file_paths, float x = 0.0f,
                                   float y = 0.0f);
  [[nodiscard]] uint32_t next_drag_session_id() noexcept { return ++drag_session_seq_; }

  // --- Surface ------------------------------------------------------------------------------
  void set_surface_size(float width, float height, float scale_factor = 0.0f);
  void sync_surface_size_from_widget();
  void attach_window_resize(GtkWindow* window);
  /// Pushes deduplicated `NV_EVENT_WINDOW_DISPLAY_CORNERS` (`NV_SERVICE_WINDOW`) to the runtime.
  bool set_display_corners(NvDisplayCornerRadii corners) noexcept {
    return session_ && host::push_display_corners(*session_, corners, &last_display_corners_);
  }
  /// Reads the enclosing `GtkWindow` state and pushes masked display corner radii.
  bool sync_window_display_corners() noexcept;
  /// Pushes deduplicated `NV_EVENT_WINDOW_KEYBOARD_INSETS` (`NV_SERVICE_WINDOW`) and scrolls
  /// ancestor `GtkScrolledWindow`s so the focused widget stays above an overlaying keyboard,
  /// restoring cleanly on dismiss.
  bool push_keyboard_insets(float height_px, uint16_t animation_duration_ms = 0u,
                            uint16_t flags = NV_KEYBOARD_INSET_FLAG_VISIBLE);
  /// Reveals the currently focused widget above the active overlaying keyboard (no-op if hidden).
  bool reveal_focused_above_keyboard();
  /// Restores any `GtkScrolledWindow` offsets shifted by keyboard reveal.
  void restore_keyboard_scroll_reveals();
  /// Pango measurement of an attributed paragraph (`NvTextParagraphView`) with per-run font
  /// family, size, weight, style, letter spacing, and line height, plus paragraph `white-space` and
  /// `max_lines`; also the runtime's paragraph measurer. `max_width` is INFINITY when
  /// unconstrained (`0` measures min-content).
  [[nodiscard]] NvIntrinsicSize measure_paragraph(const NvTextParagraphView& para,
                                                   float max_width = std::numeric_limits<float>::infinity()) const;
  /// Pango hit-test of an attributed paragraph at paragraph-local `(x, y)` inside `box_width`;
  /// returns the hit run's `NodeId`, or `0` on miss / trailing whitespace / `HIDDEN` run.
  [[nodiscard]] uint32_t hit_test_paragraph(const NvTextParagraphView& para, float box_width, float x, float y) const;

  // --- Introspection ------------------------------------------------------------------------
  [[nodiscard]] std::optional<GtkNodeSemantics> accessibility_info_for_node_id(uint32_t node_id) const;
  [[nodiscard]] std::vector<GtkWidget*> accessible_relation_targets(uint32_t node_id,
                                                                    GtkAccessibleRelation rel) const;
  [[nodiscard]] GtkWidget* widget_for_node_id(uint32_t node_id) const noexcept;
  /// Packed `NodeId` owning `widget` or its nearest node-view ancestor (`0` when none).
  [[nodiscard]] uint32_t node_id_for_widget(GtkWidget* widget) const noexcept;
  /// Feeds one press-drag-release menu scrub sample to `HostSession::dispatch_pointer_scrub`.
  uint32_t dispatch_pointer_scrub(NvInteractionEvent kind, float x, float y, uint32_t pointer_id,
                                  uint8_t pointer_type, uint32_t node);
  [[nodiscard]] bool has_drop_target_for_node_id(uint32_t node_id) const noexcept;
  [[nodiscard]] bool is_composing_node(uint32_t node_id) const noexcept;
  [[nodiscard]] uint32_t focused_node_id() const noexcept { return focused_node_id_; }
  [[nodiscard]] uint64_t live_announcement_count() const noexcept { return live_announcement_count_; }
  [[nodiscard]] const std::string& last_live_announcement() const noexcept { return last_live_announcement_; }
  [[nodiscard]] GtkWidget* root_widget() const noexcept { return root_widget_; }
  [[nodiscard]] GtkWidget* host_widget() const noexcept { return overlay_wrapper_; }
  [[nodiscard]] GtkWidget* viewport_widget() const noexcept { return viewport_widget_; }
  [[nodiscard]] GtkWidget* overlay_layer_widget() const noexcept { return top_layer_fixed_; }
  [[nodiscard]] bool has_open_modal_overlay() const noexcept { return tree_.top_layer().topmost_modal() != 0u; }
  [[nodiscard]] size_t top_layer_count() const noexcept { return tree_.top_layer().overlays().size(); }
  [[nodiscard]] bool is_background_inert() const noexcept { return background_inert_; }
  /// Color the `index`-th active scrim paints (`nullopt`: none, or an input-blocking scrim without
  /// `BACKDROP_SCRIM`).
  [[nodiscard]] std::optional<host::ScrimColor> scrim_color(size_t index) const noexcept;
  /// Primary pointer DOWN at host-widget `(x, y)` (the capture-phase gesture; also callable in
  /// tests): light-dismisses per `host::TopLayerPolicy::press_outcome`; `true` when a modal
  /// swallows the press.
  bool press_top_layer(float x, float y);
  /// `true` when the painted widget/node at host-widget `(x, y)` (or an ancestor) is a native
  /// component owning primary pointer handling directly.
  [[nodiscard]] bool owns_native_pointer_at(float x, float y) const noexcept;
  /// Dispatches one untargeted OS pointer sample (`RAW_POINTER`) and syncs views; returns
  /// `NV_POINTER_OUTCOME_*` bits (`CLAIMED | CONSUMED | MODAL_BARRIER` stops GTK propagation).
  uint32_t dispatch_raw_pointer(NvInteractionEvent kind, float x, float y, uint32_t pointer_id, uint8_t pointer_type,
                                uint8_t button, uint16_t buttons, const NvPointerExt* ext, uint64_t timestamp_us);
  /// Dispatches one GDK touchpad pinch event (`GDK_TOUCHPAD_PINCH`) at host-widget `(x, y)` as raw
  /// `Magnify` / `Rotate` samples (`host::TrackpadPinch`) and syncs views; returns
  /// `NV_POINTER_OUTCOME_*` bits.
  uint32_t dispatch_touchpad_pinch(GdkEvent* ev, float x, float y);
  /// Cancels the touchpad pinch in progress at its last focal point (the viewport unrealized, or a
  /// new pinch began without the old one's end); resets it quietly while views sync.
  uint32_t cancel_touchpad_pinch();
  /// Consumes whether the immediately preceding raw pointer release already targeted a node.
  bool consume_raw_pointer_release() noexcept;
  void clear_raw_pointer_release_if(uint64_t gen) noexcept;
  uint32_t touch_id_for(GdkEventSequence* seq, bool create);
  void erase_touch_id(GdkEventSequence* seq);
  [[nodiscard]] size_t view_count() const noexcept { return tree_.size(); }
  [[nodiscard]] uint32_t surface_id() const noexcept { return config_.surface_id; }
  [[nodiscard]] uint32_t host_instance_id() const noexcept { return host_instance_id_; }
  [[nodiscard]] bool is_loaded() const noexcept { return session_->has_app(); }
  /// The runtime's message for the last failed call on this thread.
  [[nodiscard]] std::string last_error() const { return session_->last_error(); }
  [[nodiscard]] uint64_t reconcile_update_count() const noexcept { return reconcile_update_count_; }
  /// Geometry-only `Adapter::move`s (position, size, scroll extents) since creation.
  [[nodiscard]] uint64_t reconcile_move_count() const noexcept { return reconcile_move_count_; }
  /// Paints any active `GtkPaintComponent` on `node_id` into `cr` (`width x height`).
  [[nodiscard]] bool paint_node_to_cairo(uint32_t node_id, cairo_t* cr, double width, double height,
                                         host::PaintLayer layer = host::PaintLayer::BeforeBorders) const;
  /// Redraws scheduled for a node's `GtkPaintComponent`s.
  [[nodiscard]] uint64_t component_redraw_count_for_node_id(uint32_t node_id) const noexcept;
  /// Invalidates every live time-varying `GtkPaintComponent` node; returns `true` if any remain live.
  bool tick_live_paint() noexcept;
  [[nodiscard]] bool has_live_paint_timer() const noexcept { return live_paint_timer_id_ != 0u; }
  [[nodiscard]] const std::string& active_css() const noexcept { return active_css_; }
  [[nodiscard]] host::HostSession& session() noexcept { return *session_; }

  /// `RetainedTree` adapter (Reconciler.cpp).
  struct Adapter : host::ComponentBatchAdapterBase<Adapter, GtkNodeView*, GtkWidget*, GtkNativeSyncContext> {
    NvGtkHost* host = nullptr;
    explicit Adapter(NvGtkHost* h = nullptr) noexcept : host(h) {}
    GtkComponentRegistry& paint_registry() const noexcept { return host->components_; }
    GtkComponentRegistry& native_registry() const noexcept { return host->components_; }
    const host::RuntimeSceneGuard* active_scene() const noexcept { return host->scene_; }
    void invalidate_paint_node(uint32_t nid) noexcept { host->invalidate_node_paint(nid); }
    GtkNativeSyncContext sync_ctx() const noexcept { return GtkNativeSyncContext{host->root_widget_, host}; }
    static GtkWidget** native_slot(GtkNodeView* view) noexcept;
    uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables, uint32_t index) const noexcept;
    Handle adopt_mounted(uint32_t id, uint8_t primary_slot, GtkWidget* widget, GtkNativeViewComponent* native);
    GtkWidget* detach_unmounted(uint32_t id, Handle& view);
    void release_unmounted(GtkWidget*& widget) noexcept;
    void sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables, Handle& view,
                          uint32_t index);
    Handle create(const host::NodeData& node);
    void update(Handle& view, const host::NodeData& node);
    void move(Handle& view, const host::NodeGeometry& node);
    void update_root(const host::NodeData& node);
    void destroy(uint32_t id, Handle& view);
    void set_children(const host::NodeGeometry& parent, Handle* parent_view, std::span<Handle* const> kids);
    void set_top_layers(std::span<const host::TopLayerEntry<Handle>> entries);
  };

 private:
  friend struct Adapter;
  friend struct GtkNodeView;

  struct WindowBinding {
    GtkWindow* window = nullptr;
    gulong width_handler = 0u;
    gulong height_handler = 0u;
    gulong maximized_handler = 0u;
    gulong fullscreen_handler = 0u;
    gulong decorated_handler = 0u;
    gulong destroy_handler = 0u;
  };

  bool dispatch(const NvEvent& ev);
  void install_wake_poster();
  void sync_views();
  void drain_pending_scrolls();
  void sync_tick_pacing() noexcept;
  void cancel_tick_pacing() noexcept;
  void update_live_paint_timer() noexcept;
  static gboolean on_live_paint_tick(gpointer user_data) noexcept;
  static gboolean on_tick_timeout(gpointer user_data) noexcept;
  void apply_semantics(GtkNodeView& view, const host::NodeData& node);
  bool update_box_borders(GtkNodeView& view, const host::NodeData& node);
  void apply_css(GtkNodeView& view, const host::NodeData& node);
  void invalidate_node_paint(uint32_t node_id) noexcept;
  void apply_chrome(GtkNodeView& view, const host::NodeData& node);
  /// Position and size from `node`'s geometry; marks the enclosing scroll view's extents dirty.
  void apply_geometry(GtkNodeView& view, const host::NodeGeometry& node);
  /// Queues the scroll view owning content `container` (if any) for `update_scroll_extents`.
  void mark_scroll_extents(GtkWidget* container);
  void update_scroll(GtkNodeView& view, const host::NodeData& node);
  void update_press(GtkNodeView& view, const host::NodeData& node);
  void update_drag_drop(GtkNodeView& view, const host::NodeData& node);
  void update_scroll_extents();
  void sync_aria_relations();
  void announce_live_region(GtkWidget* widget, const GtkNodeSemantics& before, const GtkNodeSemantics& after,
                            bool initial);
  [[nodiscard]] bool step_tab_focus(bool reverse);
  [[nodiscard]] uint32_t find_key_target(uint32_t start_id, NvInteractionEvent kind) const noexcept;
  // Top layer (TopLayer.cpp).
  void install_top_layer_press();
  /// After a plugin registration: full resync and a fresh `push_host_environment` (always `true`).
  bool components_changed();
  /// Reports the GTK toolkit and every registered plugin's table to the runtime, which replays it to
  /// every app it attaches: controls choose their OS-native leaf only for declared tables.
  void push_host_environment() const;
  void report_gesture_settings();
  [[nodiscard]] GtkScrimSlot& scrim_slot(size_t index);
  void set_overlay_inert(GtkNodeView& view, bool inert);
  void set_background_inert(bool inert);
  /// After the outermost sync: the shared `host::settle_overlay_focus` (opener restore, modal trap,
  /// blur out of a closed modal).
  void settle_overlay_focus();
  void clear_top_layer_scrims();
  void resize_active_scrims();
  void set_css_rule(uint32_t node_id, std::string_view rule);
  void flush_css();
  void detach_window_resize();
  void attach_window_corner_signals(GtkWindow* window);
  void attach_surface_scale();
  void detach_surface_scale();
  [[nodiscard]] static double query_widget_scale(GtkWidget* widget) noexcept;
  [[nodiscard]] std::string scoped_class(uint32_t node_id) const;

  static gboolean on_key_pressed(GtkEventControllerKey* ctrl, guint keyval, guint keycode, GdkModifierType state,
                                 gpointer user_data);
  static void on_key_released(GtkEventControllerKey* ctrl, guint keyval, guint keycode, GdkModifierType state,
                              gpointer user_data);
  static gboolean on_key_pressed_bubble(GtkEventControllerKey*, guint, guint, GdkModifierType, gpointer user_data);
  static void on_key_released_bubble(GtkEventControllerKey*, guint, guint, GdkModifierType, gpointer user_data);
  static gboolean on_tick(GtkWidget* widget, GdkFrameClock* clock, gpointer user_data);
  static void on_viewport_realize(GtkWidget* widget, gpointer user_data);
  static void on_viewport_unrealize(GtkWidget* widget, gpointer user_data);
  static void on_scale_notify(GObject* object, GParamSpec* pspec, gpointer user_data);
  static void on_surface_layout(GdkSurface* surface, int width, int height, gpointer user_data);
  static void on_window_size_notify(GObject* object, GParamSpec* pspec, gpointer user_data);
  static void on_window_state_notify(GObject* object, GParamSpec* pspec, gpointer user_data);
  static void on_window_destroy(GtkWidget* widget, gpointer user_data);
#if GLIB_CHECK_VERSION(2, 64, 0)
  static void on_low_memory_warning(GMemoryMonitor* monitor, GMemoryMonitorWarningLevel level,
                                    gpointer user_data);
#endif
  static void measure_trampoline(void* ctx, const NvTextParagraphView* para, float max_width,
                                 float* out_width, float* out_height);
  static uint32_t hit_test_trampoline(void* ctx, const NvTextParagraphView* para, float box_width, float x, float y);
  static void layout_placeholders_trampoline(void* ctx, const NvTextParagraphView* para, float max_width,
                                             NvPlaceholderLayout* out_places, uint32_t out_cap,
                                             uint32_t* out_count, float* out_width, float* out_height);
  void layout_paragraph_placeholders(const NvTextParagraphView& para, float max_width,
                                     NvPlaceholderLayout* out_places, uint32_t out_cap,
                                     uint32_t* out_count, float* out_width, float* out_height) const;
  /// Configures `measure_layout_` for `para` at `max_width` (`false` when empty).
  [[nodiscard]] bool configure_measure_layout(const NvTextParagraphView& para, float max_width) const;
  /// Builds a `PangoAttrList` for `para` (`for_paint`: includes colors, backgrounds, decorations,
  /// and `HIDDEN` transparency). Caller owns the returned list via `pango_attr_list_unref`.
  [[nodiscard]] PangoAttrList* build_paragraph_attrs(
      PangoContext* ctx, const NvTextParagraphView& para, bool for_paint) const;
  /// Payload of published resource `id` of `kind` (empty when absent); valid only while
  /// `sync_views` holds the scene.
  [[nodiscard]] std::span<const uint8_t> scene_resource(uint32_t id, host::Key64 kind) const noexcept;
  /// During `sync_views`: whether `v` may keep what it decoded from resource `applied` now that
  /// its node reads `id` (same id, synced view, incremental sync, bytes not redefined this frame).
  [[nodiscard]] bool resource_unchanged(const GtkNodeView& v, uint32_t id, uint32_t applied) const noexcept;

  uint32_t host_instance_id_;
  GtkHostConfig config_;
  std::unique_ptr<host::HostSession> session_;
  host::SceneTables tables_;
  GtkComponentRegistry components_;
  host::LeafMeasurerBinder leaf_measurers_;
  const host::RuntimeSceneGuard* scene_ = nullptr;  // set during `sync_views`
 public:
  void sync_sticky_for_scrolled_widget(GtkNodeView& v);

 private:
  void update_sticky_for_scroller(uint32_t scroller_id, float sx, float sy);
  void refresh_sticky(GtkNodeView& v, uint32_t index);
  void schedule_restack(GtkWidget* p);
  void restack_parent(GtkWidget* p);
  void restack_parent_with_scene(GtkWidget* p, const host::SceneReader* scene);
  void sync_stacking_rank(GtkNodeView& v, uint32_t index);
  void sync_ordered_container(uint32_t idx, bool& flag, bool& known);
  void set_promoted_host(GtkNodeView& v, uint32_t next_host);
  void forget_stacking_node(uint32_t nid, GtkNodeView* v);
  [[nodiscard]] const GtkNodeView* logical_parent_of(const GtkNodeView* v) const noexcept;
  void sort_stacked_views(std::vector<GtkNodeView*>& kids, const host::SceneReader* scene) const;
  void reconcile_stacking_promotions(const host::SceneReader& scene);
  host::RetainedTree<Adapter> tree_;
  Adapter adapter_{this};
  host::StickyScrollIndex sticky_index_;
  std::unordered_set<uint32_t> promoted_nodes_;
  std::unordered_map<uint32_t, std::vector<uint32_t>> promoted_by_host_;
  std::unordered_set<uint32_t> stacking_candidates_;
  std::vector<uint32_t> stacking_candidates_scratch_;
  std::unordered_set<uint32_t> comp_anim_sc_nodes_;
  std::unordered_set<GtkWidget*> pending_restack_;
  bool any_stacking_dirty_in_sync_ = false;
  bool root_ordered_container_ = false, root_ordered_known_ = false;
  std::vector<GtkNodeView*> dirty_scroll_extents_;  // each once (`GtkNodeView::extents_dirty`)
  std::vector<GtkNodeView*> pending_scroll_requests_;
  host::PendingScrollQueue pending_scrolls_;
  std::vector<host::PendingScroll> pending_scroll_scratch_;
  bool draining_pending_scrolls_ = false;
  std::unordered_map<uint32_t, std::string> css_rules_;
  std::string css_scratch_;
  std::string active_css_;
  bool css_dirty_ = false;
  bool syncing_ = false;
  bool root_disabled_ = false;
  uint64_t reconcile_update_count_ = 0u;
  uint64_t reconcile_move_count_ = 0u;

  GtkWidget* overlay_wrapper_ = nullptr;
  GtkWidget* viewport_widget_ = nullptr;
  GtkWidget* top_layer_fixed_ = nullptr;
  GtkWidget* root_widget_ = nullptr;
  std::vector<std::unique_ptr<GtkScrimSlot>> scrim_pool_;
  size_t active_scrim_count_ = 0u;
  host::TrackpadPinch touchpad_pinch_;  // the GDK touchpad pinch stream in progress
  GtkEventController* press_gesture_ = nullptr;  // capture-phase raw pointer & top-layer controller on `overlay_wrapper_`
  bool raw_pointer_handled_release_ = false;
  uint64_t raw_release_gen_ = 0u;
  std::unordered_map<GdkEventSequence*, uint32_t> touch_ids_;
  std::unordered_set<uint32_t> yielded_native_pointers_;
  uint32_t next_touch_id_ = 2u;
  host::OverlayFocusRestore modal_focus_;
  bool background_inert_ = false;
  bool settling_focus_ = false;  // `settle_overlay_focus` re-entrancy guard
  struct CaptureKeyToken {
    const GdkEvent* event = nullptr;
    uint32_t time = 0u;
    guint keyval = 0u;
    guint keycode = 0u;
    GdkModifierType state{};
    bool pressed = false;
  };
  GtkEventController* key_controller_ = nullptr;
  GtkEventController* key_bubble_controller_ = nullptr;
  CaptureKeyToken last_capture_key_{};
  /// Reused by every `measure_text` (created on first use from `root_widget_`'s Pango context).
  mutable PangoLayout* measure_layout_ = nullptr;
  GdkDisplay* display_ = nullptr;
  GtkCssProvider* css_provider_ = nullptr;
  guint tick_id_ = 0u;
  guint tick_timer_id_ = 0u;
  bool hibernated_ = false;
  bool in_frame_tick_ = false;
  guint live_paint_timer_id_ = 0u;
  guint live_paint_interval_ms_ = 0u;
  uint32_t focused_node_id_ = 0u;
  uint32_t pending_blur_id_ = 0u;
  std::vector<uint8_t> focusable_facts_;
  std::vector<std::function<void()>> post_sync_actions_;
  uint32_t drag_session_seq_ = 0u;
  bool relations_dirty_ = false;
  uint64_t live_announcement_count_ = 0u;
  std::string last_live_announcement_;
  int observed_w_ = 0;
  int observed_h_ = 0;
  double observed_scale_ = 0.0;
  gulong viewport_realize_handler_ = 0u;
  gulong viewport_unrealize_handler_ = 0u;
  gulong viewport_scale_handler_ = 0u;
  GdkSurface* observed_surface_ = nullptr;
#if GLIB_CHECK_VERSION(2, 64, 0)
  GMemoryMonitor* memory_monitor_ = nullptr;
  gulong memory_monitor_handler_ = 0u;
#endif
  gulong surface_scale_handler_ = 0u;
  gulong surface_layout_handler_ = 0u;
  gulong surface_state_handler_ = 0u;
  WindowBinding window_binding_;
  NvDisplayCornerRadii last_display_corners_{};
  struct SavedKeyboardScroll {
    uint32_t scroller_id = 0u;
    double saved_y = 0.0;
    double last_revealed_y = 0.0;
  };
  bool has_keyboard_insets_ = false;
  float last_keyboard_height_ = 0.0f;
  uint16_t last_keyboard_duration_ = 0u;
  uint16_t last_keyboard_flags_ = 0u;
  std::vector<SavedKeyboardScroll> saved_keyboard_scrolls_;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
};

}  // namespace nv::gtk
