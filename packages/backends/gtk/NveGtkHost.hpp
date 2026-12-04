#pragma once

#include <cairo.h>
#include <gtk/gtk.h>

#include "NveGtkComponent.hpp"

#include <nve/host/core_resources.hpp>
#include <nve/host/host_session.hpp>
#include <nve/host/retained_tree.hpp>
#include <nve/host/urls.hpp>
#include <nve/host/glib_helpers.hpp>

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
#include <vector>

namespace nve::gtk {

struct GtkNodeView;
struct GtkScrimSlot;
enum class WidgetKind : uint32_t;

/// Accessibility & text-input semantics applied to one node's widget (from `nve.accessibility`,
/// `nve.text_input`, `nve.interaction`, and the node kind).
struct GtkNodeSemantics {
  GtkAccessibleRole role = GTK_ACCESSIBLE_ROLE_GENERIC;
  std::string label;
  std::string hint;
  std::string value_text;
  std::string placeholder;
  uint8_t level = 0u;
  std::optional<uint8_t> checked;
  std::optional<uint8_t> selected;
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

  friend bool operator==(const GtkNodeSemantics& a, const GtkNodeSemantics& b) noexcept;
};

/// Bounded-LRU `GdkTexture` cache for `nve.res.image_src` resources: `data:image/...;base64,`,
/// `file://` / absolute-path URLs, and inline encoded image bytes (keyed by content hash).
class GtkTextureLruCache {
 public:
  explicit GtkTextureLruCache(size_t max_entries = 64u);
  ~GtkTextureLruCache();
  GtkTextureLruCache(const GtkTextureLruCache&) = delete;
  GtkTextureLruCache& operator=(const GtkTextureLruCache&) = delete;

  /// Borrowed texture (owned by the cache), decoded on a miss; `nullptr` when undecodable.
  GdkTexture* get(const host::ImageSource& src);

  void clear();
  [[nodiscard]] size_t size() const noexcept { return size_; }
  [[nodiscard]] uint64_t hits() const noexcept { return hits_; }
  [[nodiscard]] uint64_t misses() const noexcept { return misses_; }

 private:
  static void evict_texture(uintptr_t handle, void* ctx) noexcept;
  void* cache_ = nullptr;  // owned `NveImageCache*`
  size_t max_entries_;
  size_t size_ = 0u;
  uint64_t hits_ = 0u;
  uint64_t misses_ = 0u;
};

struct GtkHostConfig {
  uint32_t surface_id = 1u;
  float width = 640.0f;
  float height = 420.0f;
  float scale_factor = 1.0f;
};

/// Native GTK4 host: one `libnve_runtime` surface (`HostSession`) mirrored into retained GTK
/// widgets by `RetainedTree` (O(changed) per frame). View → `GtkFixed` (subclass supporting
/// `GtkPaintComponent` via `GtkWidgetClass::snapshot`), Text → `GtkLabel`, Image → `GtkPicture`
/// (LRU `GdkTexture`s), TextInput → `GtkEntry` / `GtkTextView`, Scroll → `GtkScrolledWindow`,
/// Link → `GtkFixed` (link role, opens `href`), plus opt-in `GtkNativeViewComponent` plugins.
/// Scoped CSS for visuals and inherited typography, GTK accessible roles/properties/states, Pango
/// text measurement fed to layout, press / text / submit / focus / scroll events, live resize, and
/// hot-reload / paired / app-state lifecycles.
class NveGtkHost {
 public:
  using EventCallback = host::HostSession::EventSink;

  explicit NveGtkHost(GtkHostConfig config = {});
  ~NveGtkHost();
  NveGtkHost(const NveGtkHost&) = delete;
  NveGtkHost& operator=(const NveGtkHost&) = delete;

  // --- App sources --------------------------------------------------------------------------
  bool attach_interface(NveGetInterfaceFn get_interface);
  bool load_dylib(std::string_view path, host::ModuleError* out_error = nullptr, std::string* out_message = nullptr);
  /// Hot-swaps the app `cdylib`, carrying `NveDevApi` state across the reload.
  bool reload_dylib(std::string_view path, host::ModuleError* out_error = nullptr, std::string* out_message = nullptr);
  /// Attaches this surface to a shared ref-counted `NveModuleHandle` (`AppModule`).
  bool attach_shared_module(NveModuleHandle module, std::string_view surface_key = {},
                            std::span<const uint8_t> props_bytes = {}, host::ModuleError* out_error = nullptr,
                            std::string* out_message = nullptr);
  /// Idle hibernation: removes the frame tick callback and drops cached textures.
  void hibernate() noexcept;
  /// Resumes the frame tick callback after hibernation.
  void resume() noexcept;
  [[nodiscard]] bool is_hibernated() const noexcept { return tick_id_ == 0u; }
  /// Thin-client mode against an `nve dev` server (`nve://`, `quic://`, `wt://`, `ws(s)://`).
  bool connect_paired(std::string_view uri, std::string_view token, std::string* out_error = nullptr);
  void disconnect_paired();
  [[nodiscard]] bool is_paired() const noexcept;
  /// Applies one `NVE2` frame directly (C++ apps without an `nve_get_interface` module).
  bool submit_frame(std::span<const uint8_t> nve2);

  // --- Component plugins (zero-overhead 128-slot dispatch) ----------------------------------
  bool register_paint_component(std::unique_ptr<GtkPaintComponent> component);
  bool register_native_view_component(std::unique_ptr<GtkNativeViewComponent> component);
  bool register_component(std::unique_ptr<GtkPaintComponent> component) {
    return register_paint_component(std::move(component));
  }
  bool register_component(std::unique_ptr<GtkNativeViewComponent> component) {
    return register_native_view_component(std::move(component));
  }
  [[nodiscard]] const GtkComponentRegistry& components() const noexcept { return components_; }

  // --- App state & dev loop -----------------------------------------------------------------
  /// App-state files are the runtime's crash-atomic, checksummed `StateFile`.
  bool save_state(std::string_view path, uint32_t schema_version);
  bool restore_state(std::string_view path, uint32_t schema_version);
  /// Deletes the state file (cold start, `--reset-state`).
  bool clear_state(std::string_view path);
  /// ABI v6 zero-unsafe `Frame0File` (`frame0.nve2`) capture and instant boot.
  bool save_frame0_file(std::string_view path, uint64_t app_build_id = 0u, uint64_t env_hash = 0u);
  bool boot_frame0_file(std::string_view path, uint64_t app_build_id = 0u, uint64_t env_hash = 0u);
  bool boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id = 0u, uint64_t env_hash = 0u);
  bool apply_props(std::span<const NveMapEntry> props);
  bool apply_hot_patch(std::span<const uint8_t> patch);
  void set_event_callback(EventCallback callback);

  /// Ticks the runtime and mirrors the scene into widgets; returns the views created/updated.
  size_t pump();

  // --- Input --------------------------------------------------------------------------------
  bool simulate_press(uint32_t node_id, float x = 0.0f, float y = 0.0f);
  bool dispatch_custom(uint32_t node_id, std::string_view name, uint32_t flags = NVE_EVENT_FLAG_NO_BUBBLE);
  bool dispatch_text_change(uint32_t node_id, std::string_view text);
  bool dispatch_composition(uint32_t node_id, NveTextInputEvent kind, std::string_view text);
  bool dispatch_key(uint32_t node_id, NveInteractionEvent kind, std::string_view key, std::string_view code = {},
                    uint32_t flags = 0u, uint32_t key_code = 0u);
  /// Processes a GDK key press/release (`GtkEventControllerKey` entry point; also callable in tests).
  bool handle_gdk_key(bool pressed, guint keyval, guint keycode, GdkModifierType state);
  /// Moves focus to `node_id` (`0` blurs), syncing GTK focus and dispatching Blur/Focus events.
  bool set_focused_node(uint32_t node_id);
  /// The entry / text view `view` changed: a user edit dispatches `TextChange`, and an
  /// in-process app's transformed or rejected answer is written back (`dispatch_controlled_edit`).
  /// May destroy `view` (and this host).
  void edit_text(GtkNodeView& view);
  void on_widget_focus_change(GtkNodeView& view, bool focused);
  bool dispatch_submit(uint32_t node_id, std::string_view text);
  bool dispatch_focus(uint32_t node_id, bool focused);
  bool dispatch_scroll(uint32_t node_id, float offset_x, float offset_y, float content_width, float content_height);
  bool dispatch_external_drag(uint32_t node_id, NveDragDropEvent kind, float x, float y, uint32_t session_id,
                              uint8_t drop_effect, std::span<const std::string> file_paths, std::string_view text = {});
  bool simulate_external_file_drop(uint32_t node_id, std::span<const std::string> file_paths, float x = 0.0f,
                                   float y = 0.0f);
  [[nodiscard]] uint32_t next_drag_session_id() noexcept { return ++drag_session_seq_; }

  // --- Surface ------------------------------------------------------------------------------
  void set_surface_size(float width, float height, float scale_factor = 0.0f);
  void sync_surface_size_from_widget();
  void attach_window_resize(GtkWindow* window);
  /// Pango measurement of an attributed paragraph (`NveTextParagraphView`) with per-run font
  /// family, size, weight, style, letter spacing, and line height, plus paragraph `white-space` and
  /// `max_lines`; also the runtime's paragraph measurer. `max_width` is INFINITY when
  /// unconstrained (`0` measures min-content).
  [[nodiscard]] NveIntrinsicSize measure_paragraph(const NveTextParagraphView& para,
                                                   float max_width = std::numeric_limits<float>::infinity()) const;
  /// Pango hit-test of an attributed paragraph at paragraph-local `(x, y)` inside `box_width`;
  /// returns the hit run's `NodeId`, or `0` on miss / trailing whitespace / `HIDDEN` run.
  [[nodiscard]] uint32_t hit_test_paragraph(const NveTextParagraphView& para, float box_width, float x, float y) const;

  // --- Introspection ------------------------------------------------------------------------
  [[nodiscard]] std::optional<GtkNodeSemantics> accessibility_info_for_node_id(uint32_t node_id) const;
  [[nodiscard]] std::vector<GtkWidget*> accessible_relation_targets(uint32_t node_id,
                                                                    GtkAccessibleRelation rel) const;
  [[nodiscard]] GtkWidget* widget_for_node_id(uint32_t node_id) const noexcept;
  [[nodiscard]] bool has_drop_target_for_node_id(uint32_t node_id) const noexcept;
  [[nodiscard]] GtkIMContext* im_context_for_node_id(uint32_t node_id) const noexcept;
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
  [[nodiscard]] size_t view_count() const noexcept { return tree_.size(); }
  [[nodiscard]] uint32_t surface_id() const noexcept { return config_.surface_id; }
  [[nodiscard]] uint32_t host_instance_id() const noexcept { return host_instance_id_; }
  [[nodiscard]] bool is_loaded() const noexcept { return session_->has_app(); }
  /// The runtime's message for the last failed call on this thread.
  [[nodiscard]] std::string last_error() const { return session_->last_error(); }
  [[nodiscard]] uint64_t reconcile_update_count() const noexcept { return reconcile_update_count_; }
  /// Geometry-only `Adapter::move`s (position, size, scroll extents) since creation.
  [[nodiscard]] uint64_t reconcile_move_count() const noexcept { return reconcile_move_count_; }
  [[nodiscard]] const GtkTextureLruCache& texture_cache() const noexcept { return textures_; }
  /// Paints any active `GtkPaintComponent` on `node_id` into `cr` (`width x height`).
  [[nodiscard]] bool paint_node_to_cairo(uint32_t node_id, cairo_t* cr, double width, double height,
                                         host::PaintLayer layer = host::PaintLayer::BeforeBorders) const;
  /// Redraws scheduled for a node's `GtkPaintComponent`s.
  [[nodiscard]] uint64_t component_redraw_count_for_node_id(uint32_t node_id) const noexcept;
  [[nodiscard]] const std::string& active_css() const noexcept { return active_css_; }
  [[nodiscard]] host::HostSession& session() noexcept { return *session_; }

  /// `RetainedTree` adapter (NveGtkReconciler.cpp).
  struct Adapter {
    using Handle = GtkNodeView*;
    NveGtkHost* host = nullptr;
    void begin_sync(const host::SceneReader& scene, bool incremental);
    void finish_sync() {}
    uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables, uint32_t index) const noexcept;
    bool recreates_on_tag_change(uint32_t old_tag, uint32_t new_tag) const noexcept;
    bool handles_slot_batch(uint8_t primary_slot) const noexcept;
    void mount_batch(const host::SceneReader& scene, const host::SceneTables& tables, uint8_t primary_slot,
                     std::span<host::MountItem<Handle>> items);
    void unmount_batch(uint8_t primary_slot, std::span<host::UnmountItem<Handle>> items);
    void sync_node_chrome(const host::SceneReader& scene, const host::SceneTables& tables, Handle& view,
                          uint32_t index);
    bool wants_table_prepare(uint8_t slot) const noexcept;
    void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables,
                       const host::TableReader& table, std::span<const uint32_t> dirty_owners,
                       std::span<const uint32_t> detached_owners,
                       std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder);
    bool wants_table_sync(uint8_t slot) const noexcept;
    void sync_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                    std::span<const host::SyncItem<Handle>> items, std::span<const uint32_t> detached_owners);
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
    gulong destroy_handler = 0u;
  };

  bool dispatch(const NveEvent& ev);
  bool dispatch_text(uint32_t node_id, NveTextInputEvent kind, std::string_view text);
  void install_wake_poster();
  void sync_views();
  void apply_semantics(GtkNodeView& view, const host::NodeData& node);
  void apply_css(GtkNodeView& view, const host::NodeData& node);
  void update_image(GtkNodeView& view, const host::NodeData& node);
  void invalidate_node_paint(uint32_t node_id) noexcept;
  void apply_chrome(GtkNodeView& view, const host::NodeData& node);
  /// Position and size from `node`'s geometry; marks the enclosing scroll view's extents dirty.
  void apply_geometry(GtkNodeView& view, const host::NodeGeometry& node);
  /// Queues the scroll view owning content `container` (if any) for `update_scroll_extents`.
  void mark_scroll_extents(GtkWidget* container);
  void update_scroll(GtkNodeView& view, const host::NodeData& node);
  void update_text_input(GtkNodeView& view, const host::NodeData& node);
  void update_press(GtkNodeView& view, const host::NodeData& node);
  void update_drag_drop(GtkNodeView& view, const host::NodeData& node);
  void update_scroll_extents();
  void sync_aria_relations();
  void announce_live_region(GtkWidget* widget, const GtkNodeSemantics& before, const GtkNodeSemantics& after,
                            bool initial);
  void attach_im_context(GtkNodeView& view);
  void detach_im_context(GtkNodeView& view);
  void on_im_preedit_start(GtkNodeView& view);
  void on_im_preedit_changed(GtkNodeView& view);
  void on_im_preedit_end(GtkNodeView& view);
  void on_im_commit(GtkNodeView& view, const char* text);
  void flush_pending_preedit_end(uint32_t node_id);
  [[nodiscard]] bool step_tab_focus(bool reverse);
  [[nodiscard]] uint32_t find_key_target(uint32_t start_id, NveInteractionEvent kind) const noexcept;
  // Top layer (NveGtkTopLayer.cpp).
  void install_top_layer_press();
  [[nodiscard]] GtkScrimSlot& scrim_slot(size_t index);
  void set_overlay_inert(GtkNodeView& view, bool inert);
  void set_background_inert(bool inert);
  /// After the outermost sync: the shared `host::settle_overlay_focus` (opener restore, modal trap,
  /// blur out of a closed modal).
  void settle_overlay_focus();
  void clear_top_layer_scrims();
  void resize_active_scrims();
  void set_css_rule(uint32_t node_id, std::string rule);
  void flush_css();
  void detach_window_resize();
  void attach_surface_scale();
  void detach_surface_scale();
  [[nodiscard]] static double query_widget_scale(GtkWidget* widget) noexcept;
  [[nodiscard]] std::string scoped_class(uint32_t node_id) const;

  static void on_im_preedit_start_cb(GtkIMContext* im, gpointer user_data);
  static void on_im_preedit_changed_cb(GtkIMContext* im, gpointer user_data);
  static void on_im_preedit_end_cb(GtkIMContext* im, gpointer user_data);
  static void on_im_commit_cb(GtkIMContext* im, const char* text, gpointer user_data);
  static void on_input_realize_cb(GtkWidget* widget, gpointer user_data);
  static gboolean on_key_pressed(GtkEventControllerKey* ctrl, guint keyval, guint keycode, GdkModifierType state,
                                 gpointer user_data);
  static void on_key_released(GtkEventControllerKey* ctrl, guint keyval, guint keycode, GdkModifierType state,
                              gpointer user_data);
  static gboolean on_tick(GtkWidget* widget, GdkFrameClock* clock, gpointer user_data);
  static void on_viewport_realize(GtkWidget* widget, gpointer user_data);
  static void on_viewport_unrealize(GtkWidget* widget, gpointer user_data);
  static void on_scale_notify(GObject* object, GParamSpec* pspec, gpointer user_data);
  static void on_window_size_notify(GObject* object, GParamSpec* pspec, gpointer user_data);
  static void on_window_destroy(GtkWidget* widget, gpointer user_data);
  static void measure_trampoline(void* ctx, const NveTextParagraphView* para, float max_width,
                                 float* out_width, float* out_height);
  static uint32_t hit_test_trampoline(void* ctx, const NveTextParagraphView* para, float box_width, float x, float y);
  /// Configures `measure_layout_` for `para` at `max_width` (`false` when empty).
  [[nodiscard]] bool configure_measure_layout(const NveTextParagraphView& para, float max_width) const;
  /// Builds a `PangoAttrList` for `para` (`for_paint`: includes colors, backgrounds, decorations,
  /// and `HIDDEN` transparency). Caller owns the returned list via `pango_attr_list_unref`.
  [[nodiscard]] PangoAttrList* build_paragraph_attrs(PangoContext* ctx, const NveTextParagraphView& para,
                                                     bool for_paint) const;
  /// Payload of published resource `id` of `kind` (empty when absent); valid only while
  /// `sync_views` holds the scene.
  [[nodiscard]] std::span<const uint8_t> scene_resource(uint32_t id, host::Key64 kind) const noexcept;

  uint32_t host_instance_id_;
  GtkHostConfig config_;
  std::unique_ptr<host::HostSession> session_;
  host::SceneTables tables_;
  GtkComponentRegistry components_;
  const host::RuntimeSceneGuard* scene_ = nullptr;  // set during `sync_views`
  host::RetainedTree<Adapter> tree_;
  Adapter adapter_{this};
  GtkTextureLruCache textures_{64u};
  std::vector<GtkNodeView*> dirty_scroll_extents_;  // each once (`GtkNodeView::extents_dirty`)
  std::vector<GtkNodeView*> pending_scroll_requests_;
  std::unordered_map<uint32_t, std::string> css_rules_;
  std::string active_css_;
  bool css_dirty_ = false;
  bool syncing_ = false;
  uint64_t reconcile_update_count_ = 0u;
  uint64_t reconcile_move_count_ = 0u;

  GtkWidget* overlay_wrapper_ = nullptr;
  GtkWidget* viewport_widget_ = nullptr;
  GtkWidget* top_layer_fixed_ = nullptr;
  GtkWidget* root_widget_ = nullptr;
  std::vector<std::unique_ptr<GtkScrimSlot>> scrim_pool_;
  size_t active_scrim_count_ = 0u;
  GtkEventController* press_gesture_ = nullptr;  // capture-phase primary pointer down on `overlay_wrapper_`
  host::OverlayFocusRestore modal_focus_;
  bool background_inert_ = false;
  bool settling_focus_ = false;  // `settle_overlay_focus` re-entrancy guard
  GtkEventController* key_controller_ = nullptr;
  /// Reused by every `measure_text` (created on first use from `root_widget_`'s Pango context).
  mutable PangoLayout* measure_layout_ = nullptr;
  GdkDisplay* display_ = nullptr;
  GtkCssProvider* css_provider_ = nullptr;
  guint tick_id_ = 0u;
  uint32_t focused_node_id_ = 0u;
  uint32_t pending_blur_id_ = 0u;
  uint32_t pending_compose_end_id_ = 0u;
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
  gulong surface_scale_handler_ = 0u;
  WindowBinding window_binding_;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
};

}  // namespace nve::gtk
