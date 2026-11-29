#include "NveGtkInternal.hpp"

#include <nve/host/drag_events.hpp>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <limits>
#include <utility>

namespace nve::gtk {

namespace {

std::atomic<uint32_t> g_next_host_id{1};

float positive_or(float v, float fallback) noexcept { return std::isfinite(v) && v > 0.0f ? v : fallback; }

/// Pending wake on the GLib main context; dropped silently once its host is gone.
struct WakeTicket {
  std::weak_ptr<std::atomic<bool>> alive;
  NveGtkHost* host;
};

gboolean run_wake(gpointer data) {
  auto* ticket = static_cast<WakeTicket*>(data);
  if (const auto alive = ticket->alive.lock(); alive && alive->load(std::memory_order_acquire)) {
    (void)ticket->host->pump();
  }
  return G_SOURCE_REMOVE;
}

void free_wake(gpointer data) { delete static_cast<WakeTicket*>(data); }

}  // namespace

NveGtkHost::NveGtkHost(GtkHostConfig config)
    : host_instance_id_(g_next_host_id.fetch_add(1u, std::memory_order_relaxed)), config_(config) {
  config_.surface_id = config_.surface_id != 0u ? config_.surface_id : 1u;
  config_.width = positive_or(config_.width, 640.0f);
  config_.height = positive_or(config_.height, 420.0f);
  config_.scale_factor = positive_or(config_.scale_factor, 1.0f);

  NveRuntimeConfig rc = host::RuntimeSession::default_config(config_.surface_id, config_.width, config_.height);
  rc.scale_factor = config_.scale_factor;
  std::string error;
  session_ = host::HostSession::create(rc, &error);
  if (!session_) g_error("nve-gtk-shell: %s", error.c_str());  // libnve_runtime is linked in: a bug

  root_widget_ = gtk_fixed_new();
  g_object_ref_sink(root_widget_);
  gtk_widget_set_hexpand(root_widget_, TRUE);
  gtk_widget_set_vexpand(root_widget_, TRUE);
  gtk_widget_add_css_class(root_widget_, "nve-root");

  viewport_widget_ = gtk_scrolled_window_new();
  g_object_ref_sink(viewport_widget_);
  GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(viewport_widget_);
  gtk_scrolled_window_set_policy(sw, GTK_POLICY_EXTERNAL, GTK_POLICY_EXTERNAL);
  gtk_scrolled_window_set_propagate_natural_width(sw, FALSE);
  gtk_scrolled_window_set_propagate_natural_height(sw, FALSE);
  gtk_scrolled_window_set_min_content_width(sw, 1);
  gtk_scrolled_window_set_min_content_height(sw, 1);
  gtk_scrolled_window_set_has_frame(sw, FALSE);
  gtk_widget_set_hexpand(viewport_widget_, TRUE);
  gtk_widget_set_vexpand(viewport_widget_, TRUE);
  gtk_scrolled_window_set_child(sw, root_widget_);

  top_layer_fixed_ = gtk_fixed_new();
  g_object_ref_sink(top_layer_fixed_);
  gtk_widget_set_hexpand(top_layer_fixed_, TRUE);
  gtk_widget_set_vexpand(top_layer_fixed_, TRUE);
  gtk_widget_set_visible(top_layer_fixed_, FALSE);

  overlay_wrapper_ = gtk_overlay_new();
  g_object_ref_sink(overlay_wrapper_);
  gtk_widget_set_hexpand(overlay_wrapper_, TRUE);
  gtk_widget_set_vexpand(overlay_wrapper_, TRUE);
  gtk_overlay_set_child(GTK_OVERLAY(overlay_wrapper_), viewport_widget_);
  gtk_overlay_add_overlay(GTK_OVERLAY(overlay_wrapper_), top_layer_fixed_);
  gtk_overlay_set_measure_overlay(GTK_OVERLAY(overlay_wrapper_), top_layer_fixed_, FALSE);

  key_controller_ = gtk_event_controller_key_new();
  gtk_event_controller_set_propagation_phase(key_controller_, GTK_PHASE_CAPTURE);
  g_signal_connect(key_controller_, "key-pressed", gtk_detail::to_gcallback(&NveGtkHost::on_key_pressed), this);
  g_signal_connect(key_controller_, "key-released", gtk_detail::to_gcallback(&NveGtkHost::on_key_released), this);
  gtk_widget_add_controller(overlay_wrapper_, key_controller_);

  css_provider_ = gtk_css_provider_new();
  display_ = gdk_display_get_default();
  if (display_ != nullptr) {
    g_object_ref(display_);
    gtk_style_context_add_provider_for_display(display_, GTK_STYLE_PROVIDER(css_provider_),
                                               GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
  }
  viewport_realize_handler_ =
      g_signal_connect(viewport_widget_, "realize", gtk_detail::to_gcallback(&NveGtkHost::on_viewport_realize), this);
  viewport_unrealize_handler_ = g_signal_connect(
      viewport_widget_, "unrealize", gtk_detail::to_gcallback(&NveGtkHost::on_viewport_unrealize), this);
  viewport_scale_handler_ = g_signal_connect(
      viewport_widget_, "notify::scale-factor", gtk_detail::to_gcallback(&NveGtkHost::on_scale_notify), this);
  tick_id_ = gtk_widget_add_tick_callback(overlay_wrapper_, &NveGtkHost::on_tick, this, nullptr);

  (void)session_->runtime().set_paragraph_measurer(&NveGtkHost::measure_trampoline, &NveGtkHost::hit_test_trampoline, this);
  install_wake_poster();
}

NveGtkHost::~NveGtkHost() {
  alive_->store(false, std::memory_order_release);
  session_->set_wake_poster({});
  session_->set_event_sink({});
  detach_window_resize();
  detach_surface_scale();
  if (viewport_widget_ != nullptr) {
    if (viewport_realize_handler_ != 0u) g_signal_handler_disconnect(viewport_widget_, viewport_realize_handler_);
    if (viewport_unrealize_handler_ != 0u) g_signal_handler_disconnect(viewport_widget_, viewport_unrealize_handler_);
    if (viewport_scale_handler_ != 0u) g_signal_handler_disconnect(viewport_widget_, viewport_scale_handler_);
    viewport_realize_handler_ = 0u;
    viewport_unrealize_handler_ = 0u;
    viewport_scale_handler_ = 0u;
  }
  if (key_controller_ != nullptr) {
    g_signal_handlers_disconnect_by_data(key_controller_, this);
    gtk_widget_remove_controller(overlay_wrapper_, key_controller_);
    key_controller_ = nullptr;
  }
  if (tick_id_ != 0u) gtk_widget_remove_tick_callback(overlay_wrapper_, tick_id_);
  syncing_ = true;
  clear_top_layer_scrims();
  top_layers_.clear();
  tree_.clear(adapter_);
  (void)session_->runtime().clear_paragraph_measurer();
  session_.reset();
  textures_.clear();
  if (display_ != nullptr) {
    gtk_style_context_remove_provider_for_display(display_, GTK_STYLE_PROVIDER(css_provider_));
    g_object_unref(display_);
  }
  g_object_unref(css_provider_);
  gtk_internal::unparent_children(top_layer_fixed_);
  gtk_overlay_remove_overlay(GTK_OVERLAY(overlay_wrapper_), top_layer_fixed_);
  gtk_overlay_set_child(GTK_OVERLAY(overlay_wrapper_), nullptr);
  g_object_unref(top_layer_fixed_);
  g_object_unref(overlay_wrapper_);
  gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(viewport_widget_), nullptr);
  g_object_unref(viewport_widget_);
  if (measure_layout_ != nullptr) g_object_unref(measure_layout_);
  gtk_internal::unparent_children(root_widget_);
  g_object_unref(root_widget_);
}

void NveGtkHost::install_wake_poster() {
  // Runtime wakes (paired frames, timers) arrive on any thread, also the owner thread in the
  // middle of `attach` / `restore_state`: always queue onto the GLib main context, never run
  // inline (`g_main_context_invoke` would, re-entering the session or running off-thread).
  std::weak_ptr<std::atomic<bool>> alive = alive_;
  session_->set_wake_poster([alive, this] {
    GSource* source = g_idle_source_new();
    g_source_set_priority(source, G_PRIORITY_DEFAULT);
    g_source_set_callback(source, &run_wake, new WakeTicket{alive, this}, &free_wake);
    g_source_attach(source, g_main_context_default());
    g_source_unref(source);
  });
}

// --- App sources -------------------------------------------------------------------------------

// Every source change starts a new `scene_epoch`: the next sync is a full pass that keeps views
// whose node still matches (focus survives a hot reload) and destroys the rest.

bool NveGtkHost::attach_interface(NveGetInterfaceFn get_interface) {
  if (!session_->attach(get_interface)) return false;
  (void)pump();
  return true;
}

bool NveGtkHost::load_dylib(std::string_view path, host::ModuleError* out_error, std::string* out_message) {
  if (!session_->load_module(path, out_error, out_message)) return false;
  (void)pump();
  return true;
}

bool NveGtkHost::reload_dylib(std::string_view path, host::ModuleError* out_error, std::string* out_message) {
  if (!session_->reload_module(path, out_error, out_message)) return false;
  (void)pump();
  return true;
}

bool NveGtkHost::connect_paired(std::string_view uri, std::string_view token, std::string* out_error) {
  if (!session_->pair(uri, token, out_error)) return false;
  (void)pump();
  return true;
}

void NveGtkHost::disconnect_paired() {
  session_->unpair();
  (void)pump();
}

bool NveGtkHost::is_paired() const noexcept { return session_->runtime().pair_is_connected(); }

bool NveGtkHost::submit_frame(std::span<const uint8_t> nve2) {
  if (session_->runtime().submit_nve2(nve2) != NVE_RUNTIME_OK) return false;
  (void)pump();
  return true;
}

// --- App state & dev loop ----------------------------------------------------------------------

bool NveGtkHost::save_state(std::string_view path, uint32_t schema_version) {
  return session_->save_state(path, schema_version);
}

bool NveGtkHost::restore_state(std::string_view path, uint32_t schema_version) {
  if (!session_->restore_state_file(path, schema_version)) return false;
  (void)pump();
  return true;
}

bool NveGtkHost::clear_state(std::string_view path) { return session_->clear_state_file(path); }

bool NveGtkHost::save_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) {
  return session_->save_frame0_file(path, app_build_id, env_hash);
}

bool NveGtkHost::boot_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) {
  if (!session_->boot_frame0_file(path, app_build_id, env_hash)) return false;
  focused_node_id_ = 0u;
  pending_blur_id_ = 0u;
  pending_compose_end_id_ = 0u;
  (void)pump();
  return true;
}

bool NveGtkHost::boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id, uint64_t env_hash) {
  if (!session_->boot_frame0_bytes(envelope, app_build_id, env_hash)) return false;
  focused_node_id_ = 0u;
  pending_blur_id_ = 0u;
  pending_compose_end_id_ = 0u;
  (void)pump();
  return true;
}

bool NveGtkHost::apply_props(std::span<const NveMapEntry> props) {
  const bool ok = session_->set_props(props);
  sync_views();
  return ok;
}

bool NveGtkHost::apply_hot_patch(std::span<const uint8_t> patch) {
  const bool changed = session_->apply_hot_patch(patch);
  sync_views();
  return changed;
}

void NveGtkHost::set_event_callback(EventCallback callback) { session_->set_event_sink(std::move(callback)); }

size_t NveGtkHost::pump() {
  if (syncing_) return 0u;  // re-entrant wake from a widget signal raised during sync
  const auto alive = alive_;  // the event sink may destroy this host during the pump
  (void)session_->pump();
  if (!alive->load(std::memory_order_acquire)) return 0u;
  const size_t before = static_cast<size_t>(reconcile_update_count_);
  sync_views();
  return static_cast<size_t>(reconcile_update_count_) - before;
}

void NveGtkHost::sync_views() {
  if (syncing_) return;
  syncing_ = true;
  std::vector<NveScrollOffset> published_scrolls;
  {
    auto guard = session_->runtime().acquire_scene();
    if (guard) {
      canvas_.bind(guard->reader());
      scene_ = &*guard;
      (void)tree_.sync(guard->reader(), tables_, adapter_);
      const auto offs = guard->reader().scroll_offsets();
      published_scrolls.assign(offs.begin(), offs.end());
      scene_ = nullptr;
    }
  }
  update_scroll_extents();
  const auto apply_adj = [](GtkNodeView& v, GtkAdjustment* adj, float target) {
    if (std::isnan(target) || adj == nullptr) return;
    const double upper = std::max(0.0, gtk_adjustment_get_upper(adj) - gtk_adjustment_get_page_size(adj));
    const double clamped = std::clamp(static_cast<double>(target), 0.0, upper);
    const bool prev = std::exchange(v.scrolling_programmatically, true);
    gtk_adjustment_set_value(adj, clamped);
    v.scrolling_programmatically = prev;
  };
  for (GtkNodeView* v : pending_scroll_requests_) {
    if (v == nullptr || !v->request_pending || v->kind != WidgetKind::Scrolled) continue;
    v->request_pending = false;
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    apply_adj(*v, gtk_scrolled_window_get_hadjustment(sw), v->pending_requested_x);
    apply_adj(*v, gtk_scrolled_window_get_vadjustment(sw), v->pending_requested_y);
  }
  pending_scroll_requests_.clear();
  for (const NveScrollOffset& off : published_scrolls) {
    GtkNodeView* const* found = tree_.find(off.node_id);
    GtkNodeView* v = found != nullptr ? *found : nullptr;
    if (v == nullptr || v->kind != WidgetKind::Scrolled) continue;
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(sw);
    GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(sw);
    if (hadj != nullptr && std::abs(gtk_adjustment_get_value(hadj) - static_cast<double>(off.x)) > 0.5) {
      apply_adj(*v, hadj, off.x);
    }
    if (vadj != nullptr && std::abs(gtk_adjustment_get_value(vadj) - static_cast<double>(off.y)) > 0.5) {
      apply_adj(*v, vadj, off.y);
    }
  }
  sync_aria_relations();
  flush_css();
  syncing_ = false;
  const uint32_t end_compose = std::exchange(pending_compose_end_id_, 0u);
  const uint32_t blur_id = std::exchange(pending_blur_id_, 0u);
  if (end_compose != 0u || blur_id != 0u) {
    const auto alive = alive_;
    if (end_compose != 0u) {
      (void)dispatch_composition(end_compose, NVE_TEXT_INPUT_EVENT_COMPOSITION_END, {});
      if (!alive->load(std::memory_order_acquire)) return;
    }
    if (blur_id != 0u) (void)dispatch_focus(blur_id, false);
  }
}

// --- Input -------------------------------------------------------------------------------------

bool NveGtkHost::dispatch(const NveEvent& ev) {
  if (syncing_) return false;
  const auto alive = alive_;  // the event sink may destroy this host during the dispatch
  const bool changed = session_->dispatch(ev);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NveGtkHost::dispatch_text(uint32_t node_id, NveTextInputEvent kind, std::string_view text) {
  if (syncing_) return false;
  const auto alive = alive_;  // the event sink may destroy this host during the dispatch
  const bool changed = session_->dispatch_text(node_id, kind, text);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NveGtkHost::simulate_press(uint32_t node_id, float x, float y) {
  return dispatch(session_->events().press(node_id, x, y));
}

bool NveGtkHost::dispatch_custom(uint32_t node_id, std::string_view name, uint32_t flags) {
  if (syncing_ || node_id == 0u || name.empty()) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_custom(node_id, name, {}, flags);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NveGtkHost::dispatch_text_change(uint32_t node_id, std::string_view text) {
  return dispatch_text(node_id, NVE_TEXT_INPUT_EVENT_CHANGE, text);
}

bool NveGtkHost::dispatch_composition(uint32_t node_id, NveTextInputEvent kind, std::string_view text) {
  return dispatch_text(node_id, kind, text);
}

bool NveGtkHost::dispatch_key(uint32_t node_id, NveInteractionEvent kind, std::string_view key, std::string_view code,
                              uint32_t flags, uint32_t key_code) {
  if (syncing_) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_key(node_id, kind, key, code, flags, key_code);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NveGtkHost::dispatch_submit(uint32_t node_id, std::string_view text) {
  return dispatch_text(node_id, NVE_TEXT_INPUT_EVENT_SUBMIT, text);
}

bool NveGtkHost::dispatch_focus(uint32_t node_id, bool focused) {
  return dispatch(session_->events().focus(node_id, focused));
}

bool NveGtkHost::dispatch_scroll(uint32_t node_id, float offset_x, float offset_y, float content_width,
                                 float content_height) {
  // Adjustments GTK clamps while sync resizes content are not user scrolls: the runtime clamps
  // its own offsets, and mutating it mid-sync would race the scene being applied.
  if (syncing_) return false;
  // Keep the runtime's scroll offset (hit testing, programmatic scroll clamping) in step with GTK.
  (void)session_->runtime().scroll_to(node_id, offset_x, offset_y);
  return dispatch(session_->events().scroll(node_id, offset_x, offset_y, content_width, content_height));
}

bool NveGtkHost::dispatch_external_drag(uint32_t node_id, NveDragDropEvent kind, float x, float y, uint32_t session_id,
                                        uint8_t drop_effect, std::span<const std::string> file_paths,
                                        std::string_view text) {
  if (syncing_ || node_id == 0u) return false;
  const uint64_t ts = host::EventFactory::now_us();
  const auto alive = alive_;
  bool ok = false;
  if (host::drag_event_forbids_payload_bytes(kind) || (file_paths.empty() && text.empty())) {
    const uint32_t count =
        !file_paths.empty()
            ? static_cast<uint32_t>(std::min<size_t>(file_paths.size(), size_t{NVE_DRAG_MAX_FILES}))
            : (!text.empty() ? 1u : 0u);
    const NveEvent ev =
        host::make_external_drag_event(config_.surface_id, node_id, ts, kind, x, y, session_id, drop_effect, count);
    ok = session_->dispatch_ok(ev);
  } else {
    host::OwnedEvents evs;
    if (!host::push_external_drag_event(evs, config_.surface_id, node_id, ts, kind, x, y, session_id, drop_effect,
                                        file_paths, text)) {
      return false;
    }
    ok = session_->dispatch_ok(evs.batch());
  }
  if (!alive->load(std::memory_order_acquire)) return ok;
  sync_views();
  return ok;
}

bool NveGtkHost::simulate_external_file_drop(uint32_t node_id, std::span<const std::string> file_paths, float x,
                                             float y) {
  GtkNodeView* const* found = tree_.find(node_id);
  if (found == nullptr || *found == nullptr) return false;
  const GtkNodeView& v = **found;
  if (v.sem.disabled || !host::drag_accepts_external_drop(v.drag_accept, v.drag_events, !file_paths.empty(), false,
                                                          !file_paths.empty())) {
    return false;
  }
  const uint32_t sid = next_drag_session_id();
  const uint8_t eff = host::effective_drop_effect(v.drop_effect);
  const auto alive = alive_;
  (void)dispatch_external_drag(node_id, NVE_DRAG_DROP_EVENT_DRAG_ENTER, x, y, sid, eff, file_paths);
  if (!alive->load(std::memory_order_acquire)) return true;
  (void)dispatch_external_drag(node_id, NVE_DRAG_DROP_EVENT_DRAG_OVER, x, y, sid, eff, {});
  if (!alive->load(std::memory_order_acquire)) return true;
  (void)dispatch_external_drag(node_id, NVE_DRAG_DROP_EVENT_DROP, x, y, sid, eff, file_paths);
  return true;
}

// --- Surface -----------------------------------------------------------------------------------

void NveGtkHost::set_surface_size(float width, float height, float scale_factor) {
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return;
  config_.width = width;
  config_.height = height;
  config_.scale_factor = positive_or(scale_factor, config_.scale_factor);
  resize_active_scrims();
  (void)session_->runtime().set_viewport(config_.width, config_.height, config_.scale_factor);
  (void)pump();
}

double NveGtkHost::query_widget_scale(GtkWidget* widget) noexcept {
  if (widget == nullptr) return 1.0;
#if GTK_CHECK_VERSION(4, 12, 0)
  if (GtkNative* native = gtk_widget_get_native(widget); native != nullptr) {
    if (GdkSurface* surface = gtk_native_get_surface(native); surface != nullptr) {
      const double s = gdk_surface_get_scale(surface);
      if (std::isfinite(s) && s > 0.0) return s;
    }
  }
#endif
  return static_cast<double>(std::max(1, gtk_widget_get_scale_factor(widget)));
}

void NveGtkHost::attach_surface_scale() {
  detach_surface_scale();
#if GTK_CHECK_VERSION(4, 12, 0)
  if (viewport_widget_ == nullptr) return;
  GtkNative* native = gtk_widget_get_native(viewport_widget_);
  if (native == nullptr) return;
  GdkSurface* surface = gtk_native_get_surface(native);
  if (surface == nullptr) return;
  observed_surface_ = GDK_SURFACE(g_object_ref(surface));
  surface_scale_handler_ = g_signal_connect(
      observed_surface_, "notify::scale", gtk_detail::to_gcallback(&NveGtkHost::on_scale_notify), this);
#endif
}

void NveGtkHost::detach_surface_scale() {
  if (observed_surface_ != nullptr) {
    if (surface_scale_handler_ != 0u) {
      g_signal_handler_disconnect(observed_surface_, surface_scale_handler_);
      surface_scale_handler_ = 0u;
    }
    g_object_unref(observed_surface_);
    observed_surface_ = nullptr;
  }
}

void NveGtkHost::sync_surface_size_from_widget() {
  const int w = gtk_widget_get_width(overlay_wrapper_);
  const int h = gtk_widget_get_height(overlay_wrapper_);
  const double scale = query_widget_scale(overlay_wrapper_);
  if (w <= 0 || h <= 0 || (w == observed_w_ && h == observed_h_ && std::abs(scale - observed_scale_) <= 1e-4)) return;
  observed_w_ = w;
  observed_h_ = h;
  observed_scale_ = scale;
  set_surface_size(static_cast<float>(w), static_cast<float>(h), static_cast<float>(scale));
}

void NveGtkHost::attach_window_resize(GtkWindow* window) {
  detach_window_resize();
  if (window == nullptr) return;
  window_binding_.window = window;
  const GCallback notify = gtk_detail::to_gcallback(&NveGtkHost::on_window_size_notify);
  window_binding_.width_handler = g_signal_connect(window, "notify::default-width", notify, this);
  window_binding_.height_handler = g_signal_connect(window, "notify::default-height", notify, this);
  window_binding_.destroy_handler =
      g_signal_connect(window, "destroy", gtk_detail::to_gcallback(&NveGtkHost::on_window_destroy), this);
}

void NveGtkHost::detach_window_resize() {
  if (window_binding_.window == nullptr) return;
  g_signal_handler_disconnect(window_binding_.window, window_binding_.width_handler);
  g_signal_handler_disconnect(window_binding_.window, window_binding_.height_handler);
  g_signal_handler_disconnect(window_binding_.window, window_binding_.destroy_handler);
  window_binding_ = WindowBinding{};
}

std::span<const uint8_t> NveGtkHost::scene_resource(uint32_t id, host::Key64 kind) const noexcept {
  if (scene_ == nullptr || id == 0u) return {};
  const auto res = scene_->resource(id);
  return res && res->kind == kind ? res->bytes : std::span<const uint8_t>{};
}

void NveGtkHost::measure_trampoline(void* ctx, const NveTextParagraphView* para, float max_width,
                                    float* out_width, float* out_height) {
  if (para == nullptr) return;
  const NveIntrinsicSize size = static_cast<const NveGtkHost*>(ctx)->measure_paragraph(*para, max_width);
  *out_width = size.width;
  *out_height = size.height;
}

uint32_t NveGtkHost::hit_test_trampoline(void* ctx, const NveTextParagraphView* para, float box_width, float x,
                                         float y) {
  if (para == nullptr) return 0u;
  return static_cast<const NveGtkHost*>(ctx)->hit_test_paragraph(*para, box_width, x, y);
}

PangoAttrList* NveGtkHost::build_paragraph_attrs(PangoContext* ctx, const NveTextParagraphView& para,
                                                 bool for_paint) const {
  const PangoFontDescription* base = ctx != nullptr ? pango_context_get_font_description(ctx) : nullptr;
  const auto make_desc = [&](const NveTextRun& run) {
    PangoFontDescription* d =
        base != nullptr ? pango_font_description_copy(base) : pango_font_description_from_string("Sans");
    const float fs = positive_or(run.font_size, 16.0f);
    pango_font_description_set_absolute_size(d, static_cast<double>(fs) * PANGO_SCALE);
    pango_font_description_set_weight(d, static_cast<PangoWeight>(std::clamp<int>(run.font_weight, 100, 1000)));
    pango_font_description_set_style(d, run.font_style == NVE_FONT_STYLE_ITALIC    ? PANGO_STYLE_ITALIC
                                        : run.font_style == NVE_FONT_STYLE_OBLIQUE ? PANGO_STYLE_OBLIQUE
                                                                                   : PANGO_STYLE_NORMAL);
    const std::string_view fam_sv = host::run_font_family_view(para, run);
    if (const std::string family = gtk_internal::font_family_list(fam_sv); !family.empty()) {
      pango_font_description_set_family(d, family.c_str());
    }
    return d;
  };
  const auto pango_channel = [](uint32_t c) -> guint16 { return static_cast<guint16>(c * 257u); };

  PangoAttrList* attrs = pango_attr_list_new();
  const uint32_t run_count = para.runs != nullptr ? para.run_count : 0u;
  for (uint32_t i = 0u; i < run_count; ++i) {
    const NveTextRun& run = para.runs[i];
    const guint start = run.text_off;
    const guint end = run.text_off + run.text_len;
    if (end > para.text.len || run.text_len == 0u) continue;
    const float fs = positive_or(run.font_size, 16.0f);
    if (for_paint || i > 0u) {
      PangoFontDescription* rd = make_desc(run);
      PangoAttribute* fd_attr = pango_attr_font_desc_new(rd);
      fd_attr->start_index = start;
      fd_attr->end_index = end;
      pango_attr_list_insert(attrs, fd_attr);
      pango_font_description_free(rd);
    }
    if (const double lh = host::line_height_points(run.line_height_unit, run.line_height, fs); lh > 0.0) {
      PangoAttribute* lh_attr = pango_attr_line_height_new_absolute(
          static_cast<int>(std::min(lh * PANGO_SCALE, static_cast<double>(std::numeric_limits<int>::max()))));
      lh_attr->start_index = start;
      lh_attr->end_index = end;
      pango_attr_list_insert(attrs, lh_attr);
    }
    if (run.letter_spacing != 0.0f && std::isfinite(run.letter_spacing)) {
      PangoAttribute* ls_attr = pango_attr_letter_spacing_new(static_cast<int>(
          std::clamp(static_cast<double>(run.letter_spacing) * PANGO_SCALE, -1e6, 1e6)));
      ls_attr->start_index = start;
      ls_attr->end_index = end;
      pango_attr_list_insert(attrs, ls_attr);
    }
    if (for_paint) {
      const bool hidden = (run.run_flags & NVE_TEXT_RUN_FLAG_HIDDEN) != 0u;
      const uint32_t fg = hidden ? 0u : run.color;
      PangoAttribute* fg_attr = pango_attr_foreground_new(
          pango_channel(fg & 0xFFu), pango_channel((fg >> 8u) & 0xFFu), pango_channel((fg >> 16u) & 0xFFu));
      fg_attr->start_index = start;
      fg_attr->end_index = end;
      pango_attr_list_insert(attrs, fg_attr);
      const uint32_t fg_a = (fg >> 24u) & 0xFFu;
      if (hidden || fg_a < 255u) {
        // Pango foreground alpha is 1..65535 (0 is treated as opaque by Pango <1.50; 1 is invisible).
        PangoAttribute* fa_attr = pango_attr_foreground_alpha_new(hidden ? guint16{1} : std::max<guint16>(1, pango_channel(fg_a)));
        fa_attr->start_index = start;
        fa_attr->end_index = end;
        pango_attr_list_insert(attrs, fa_attr);
      }
      if (!hidden && (run.background >> 24u) != 0u) {
        const uint32_t bg = run.background;
        PangoAttribute* bg_attr = pango_attr_background_new(
            pango_channel(bg & 0xFFu), pango_channel((bg >> 8u) & 0xFFu), pango_channel((bg >> 16u) & 0xFFu));
        bg_attr->start_index = start;
        bg_attr->end_index = end;
        pango_attr_list_insert(attrs, bg_attr);
        const uint32_t bg_a = (bg >> 24u) & 0xFFu;
        if (bg_a < 255u) {
          PangoAttribute* ba_attr = pango_attr_background_alpha_new(std::max<guint16>(1, pango_channel(bg_a)));
          ba_attr->start_index = start;
          ba_attr->end_index = end;
          pango_attr_list_insert(attrs, ba_attr);
        }
      }
      if ((run.text_decoration & NVE_TEXT_DECORATION_UNDERLINE) != 0u) {
        PangoAttribute* ul = pango_attr_underline_new(PANGO_UNDERLINE_SINGLE);
        ul->start_index = start;
        ul->end_index = end;
        pango_attr_list_insert(attrs, ul);
      }
      if ((run.text_decoration & NVE_TEXT_DECORATION_LINE_THROUGH) != 0u) {
        PangoAttribute* st = pango_attr_strikethrough_new(TRUE);
        st->start_index = start;
        st->end_index = end;
        pango_attr_list_insert(attrs, st);
      }
    }
  }
  return attrs;
}

bool NveGtkHost::configure_measure_layout(const NveTextParagraphView& para, float max_width) const {
  const std::string_view text = host::str_view(para.text);
  if (text.empty()) return false;
  if (measure_layout_ == nullptr) measure_layout_ = gtk_widget_create_pango_layout(root_widget_, nullptr);
  PangoLayout* layout = measure_layout_;
  PangoContext* ctx = pango_layout_get_context(layout);
  const PangoFontDescription* base = ctx != nullptr ? pango_context_get_font_description(ctx) : nullptr;
  const NveTextRun fallback_run = host::make_text_run(0u, static_cast<uint32_t>(text.size()), 16.0f, 400u);
  const NveTextRun& first = (para.run_count > 0u && para.runs != nullptr) ? para.runs[0] : fallback_run;
  PangoFontDescription* root_desc =
      base != nullptr ? pango_font_description_copy(base) : pango_font_description_from_string("Sans");
  pango_font_description_set_absolute_size(root_desc, static_cast<double>(positive_or(first.font_size, 16.0f)) * PANGO_SCALE);
  pango_font_description_set_weight(root_desc, static_cast<PangoWeight>(std::clamp<int>(first.font_weight, 100, 1000)));
  pango_font_description_set_style(root_desc, first.font_style == NVE_FONT_STYLE_ITALIC    ? PANGO_STYLE_ITALIC
                                              : first.font_style == NVE_FONT_STYLE_OBLIQUE ? PANGO_STYLE_OBLIQUE
                                                                                           : PANGO_STYLE_NORMAL);
  if (const std::string family = gtk_internal::font_family_list(host::run_font_family_view(para, first)); !family.empty()) {
    pango_font_description_set_family(root_desc, family.c_str());
  }
  pango_layout_set_font_description(layout, root_desc);
  pango_font_description_free(root_desc);

  PangoAttrList* attrs = build_paragraph_attrs(ctx, para, false);
  pango_layout_set_attributes(layout, attrs);
  pango_attr_list_unref(attrs);
  pango_layout_set_text(layout, text.data(),
                        static_cast<int>(std::min<size_t>(text.size(), std::numeric_limits<int>::max())));

  // Wrapping, lines, and ellipsizing mirror `gtk_label_set_wrap` / `_lines` / `_ellipsize`.
  // `max_width == 0` (min-content) yields the longest unbreakable run of the wrap mode.
  const host::TextWrap wrap = host::text_wrap(para.white_space, para.word_break, para.overflow_wrap);
  const bool wraps = wrap != host::TextWrap::None && std::isfinite(max_width) && max_width >= 0.0f;
  pango_layout_set_width(layout, wraps ? static_cast<int>(std::min(static_cast<double>(max_width) * PANGO_SCALE,
                                                                   static_cast<double>(std::numeric_limits<int>::max())))
                                       : -1);
  pango_layout_set_wrap(layout, gtk_internal::pango_wrap(max_width == 0.0f ? host::min_content_wrap(wrap) : wrap));
  const bool limited = para.max_lines > 0u;
  pango_layout_set_ellipsize(layout, limited ? PANGO_ELLIPSIZE_END : PANGO_ELLIPSIZE_NONE);
  pango_layout_set_height(
      layout, limited ? -static_cast<int>(std::min<uint32_t>(para.max_lines, std::numeric_limits<int>::max())) : -1);
  pango_layout_set_alignment(layout, para.text_align == NVE_TEXT_ALIGN_CENTER ? PANGO_ALIGN_CENTER
                                     : (para.text_align == NVE_TEXT_ALIGN_RIGHT || para.text_align == NVE_TEXT_ALIGN_END)
                                         ? PANGO_ALIGN_RIGHT
                                         : PANGO_ALIGN_LEFT);
  pango_layout_set_justify(layout, para.text_align == NVE_TEXT_ALIGN_JUSTIFY ? TRUE : FALSE);
  return true;
}

NveIntrinsicSize NveGtkHost::measure_paragraph(const NveTextParagraphView& para, float max_width) const {
  if (!configure_measure_layout(para, max_width)) return NveIntrinsicSize{0.0f, 0.0f};
  PangoRectangle logical{};
  pango_layout_get_pixel_extents(measure_layout_, nullptr, &logical);
  return NveIntrinsicSize{static_cast<float>(std::max(0, logical.width)), static_cast<float>(std::max(0, logical.height))};
}

uint32_t NveGtkHost::hit_test_paragraph(const NveTextParagraphView& para, float box_width, float x, float y) const {
  if (para.runs == nullptr || para.run_count == 0u || !std::isfinite(x) || !std::isfinite(y) || x < 0.0f || y < 0.0f) {
    return 0u;
  }
  const float width = std::isfinite(box_width) && box_width > 0.0f ? box_width : std::numeric_limits<float>::infinity();
  if (!configure_measure_layout(para, width)) return 0u;
  int byte_idx = 0;
  int trailing = 0;
  if (!pango_layout_xy_to_index(measure_layout_, static_cast<int>(std::floor(x * PANGO_SCALE)),
                                static_cast<int>(std::floor(y * PANGO_SCALE)), &byte_idx, &trailing)) {
    return 0u;  // outside ink / trailing whitespace
  }
  if (byte_idx < 0) return 0u;
  const uint32_t off = static_cast<uint32_t>(byte_idx);
  for (uint32_t i = 0u; i < para.run_count; ++i) {
    const NveTextRun& run = para.runs[i];
    if (off >= run.text_off && off < run.text_off + run.text_len) {
      return (run.run_flags & NVE_TEXT_RUN_FLAG_HIDDEN) != 0u ? 0u : run.node_id;
    }
  }
  return 0u;
}

GtkWidget* NveGtkHost::widget_for_node_id(uint32_t node_id) const noexcept {
  if (host::node_index(node_id) == host::kRootIndex) return root_widget_;
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr ? (*v)->widget : nullptr;
}

bool NveGtkHost::has_drop_target_for_node_id(uint32_t node_id) const noexcept {
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr && (*v)->drop_target != nullptr;
}

gboolean NveGtkHost::on_tick(GtkWidget*, GdkFrameClock*, gpointer user_data) {
  static_cast<NveGtkHost*>(user_data)->sync_surface_size_from_widget();
  return G_SOURCE_CONTINUE;
}

void NveGtkHost::on_viewport_realize(GtkWidget*, gpointer user_data) {
  auto* host = static_cast<NveGtkHost*>(user_data);
  host->attach_surface_scale();
  host->sync_surface_size_from_widget();
}

void NveGtkHost::on_viewport_unrealize(GtkWidget*, gpointer user_data) {
  static_cast<NveGtkHost*>(user_data)->detach_surface_scale();
}

void NveGtkHost::on_scale_notify(GObject*, GParamSpec*, gpointer user_data) {
  static_cast<NveGtkHost*>(user_data)->sync_surface_size_from_widget();
}

void NveGtkHost::on_window_size_notify(GObject* object, GParamSpec*, gpointer user_data) {
  auto* host = static_cast<NveGtkHost*>(user_data);
  int w = 0;
  int h = 0;
  gtk_window_get_default_size(GTK_WINDOW(object), &w, &h);
  if (w > 0 && h > 0) {
    const double scale =
        query_widget_scale(host->viewport_widget_ != nullptr ? host->viewport_widget_ : GTK_WIDGET(object));
    host->observed_w_ = w;
    host->observed_h_ = h;
    host->observed_scale_ = scale;
    host->set_surface_size(static_cast<float>(w), static_cast<float>(h), static_cast<float>(scale));
  } else {
    host->sync_surface_size_from_widget();
  }
}

void NveGtkHost::on_window_destroy(GtkWidget*, gpointer user_data) {
  static_cast<NveGtkHost*>(user_data)->window_binding_ = WindowBinding{};
}

}  // namespace nve::gtk
