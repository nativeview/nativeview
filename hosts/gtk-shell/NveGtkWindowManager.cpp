#include "NveGtkWindowManager.hpp"

#include <gtk/NveAppSceneGtk.hpp>
#include <nve/app_scene/app_scene_shell_bridge.hpp>
#include <nve/host/clock.hpp>

#include <algorithm>
#include <cmath>
#include <utility>

namespace nve::gtk {

NveGtkWindowManager::~NveGtkWindowManager() {
  close_all();
  if (app_ != nullptr && app_held_) { g_application_release(G_APPLICATION(app_)); app_held_ = false; }
}

void NveGtkWindowManager::set_application(GtkApplication* app) noexcept {
  if (app_ == app) return;
  if (app_ != nullptr && app_held_) { g_application_release(G_APPLICATION(app_)); app_held_ = false; }
  app_ = app;
  update_application_hold();
}

void NveGtkWindowManager::set_presence(uint8_t presence) noexcept {
  presence_ = presence;
  (void)wm_.set_presence(presence);
  update_application_hold();
}

void NveGtkWindowManager::update_application_hold() noexcept {
  if (app_ == nullptr) return;
  const bool want_hold = (presence_ == 2u || presence_ == 3u);
  if (want_hold && !app_held_) { g_application_hold(G_APPLICATION(app_)); app_held_ = true; }
  else if (!want_hold && app_held_) { g_application_release(G_APPLICATION(app_)); app_held_ = false; }
}

NveWmOpenDesc NveGtkWindowManager::build_open_desc(const GtkWindowSpec& spec, bool is_first_primary) noexcept {
  return nve::app_scene::build_wm_open_desc(spec, is_first_primary, false, false, 0u, spec.preferred_edge);
}

gboolean NveGtkWindowManager::on_gtk_close_request(GtkWindow*, gpointer user_data) {
  auto* ctx = static_cast<SignalCtx*>(user_data);
  if (ctx == nullptr || ctx->manager == nullptr) return FALSE;
  (void)ctx->manager->request_close(ctx->surface_id);
  return TRUE;
}

void NveGtkWindowManager::on_gtk_active_notify(GObject* object, GParamSpec*, gpointer user_data) {
  auto* ctx = static_cast<SignalCtx*>(user_data);
  if (ctx == nullptr || ctx->manager == nullptr || !GTK_IS_WINDOW(object) ||
      gtk_window_is_active(GTK_WINDOW(object)) != FALSE) return;
  auto* mgr = ctx->manager;
  nve::app_scene::handle_transient_deactivate(
      mgr->entries_, mgr->toggle_debounce_, ctx->surface_id,
      [mgr](uint32_t id) { return mgr->hibernate_window(id); },
      [mgr](uint32_t id) { return mgr->close_window(id); }, mgr->on_flyout_dismissed_);
}

void NveGtkWindowManager::on_gtk_unmap(GtkWidget*, gpointer user_data) {
  auto* ctx = static_cast<SignalCtx*>(user_data);
  if (ctx == nullptr || ctx->manager == nullptr) return;
  if (auto it = ctx->manager->entries_.find(ctx->surface_id);
      it != ctx->manager->entries_.end() && it->second.spec.hibernate_on_dismiss && it->second.host != nullptr) {
    it->second.host->hibernate();
  }
}

NveGtkHost* NveGtkWindowManager::open_window(const GtkWindowSpec& spec, GtkApplication* app, bool present) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 || entries_.contains(spec.surface_id)) return nullptr;
  GtkWindow* parent_window = nullptr;
  if (spec.parent_surface_id != 0u) {
    auto pit = entries_.find(spec.parent_surface_id);
    if (pit == entries_.end()) return nullptr;
    parent_window = pit->second.window;
  }
  if (wm_.open_window(spec.surface_id, build_open_desc(spec, wm_.primary_window() == 0u), spec.title) != NVE_WM_OK) return nullptr;

  GtkApplication* effective_app = app != nullptr ? app : app_;
  GtkWindow* window = GTK_WINDOW(effective_app != nullptr ? gtk_application_window_new(effective_app) : gtk_window_new());
  gtk_window_set_title(window, spec.title.empty() ? "NVE GTK4 Window" : spec.title.c_str());
  gtk_window_set_default_size(window, spec.width, spec.height);
  if (spec.borderless_flyout) {
    (void)nve::app_scene::GtkAppSceneHost::configure_flyout_window(
        window, nve::hybrid::ScreenRect{static_cast<float>(spec.x), static_cast<float>(spec.y),
                                        static_cast<float>(spec.width), static_cast<float>(spec.height)},
        static_cast<nve::hybrid::FlyoutEdge>(spec.preferred_edge));
  }
  if (parent_window != nullptr) {
    gtk_window_set_transient_for(window, parent_window);
    if (spec.modal) gtk_window_set_modal(window, TRUE);
  }

  auto host = std::make_unique<NveGtkHost>(GtkHostConfig{
      .surface_id = spec.surface_id, .width = static_cast<float>(spec.width),
      .height = static_cast<float>(spec.height), .scale_factor = 1.0f});
  host->attach_window_resize(window);
  GtkWidget* root_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
  gtk_widget_set_vexpand(host->host_widget(), TRUE);
  gtk_widget_set_hexpand(host->host_widget(), TRUE);
  gtk_box_append(GTK_BOX(root_box), host->host_widget());
  gtk_window_set_child(window, root_box);

  auto ctx = std::make_unique<SignalCtx>(SignalCtx{this, spec.surface_id});
  const gulong close_h = g_signal_connect(window, "close-request", os_modules::to_gcallback(&on_gtk_close_request), ctx.get());
  const gulong active_h = spec.transient_dismiss
      ? g_signal_connect(window, "notify::is-active", os_modules::to_gcallback(&on_gtk_active_notify), ctx.get()) : 0u;
  const gulong unmap_h = spec.hibernate_on_dismiss
      ? g_signal_connect(window, "unmap", os_modules::to_gcallback(&on_gtk_unmap), ctx.get()) : 0u;

  NveGtkHost* raw_host = host.get();
  Entry entry{spec, false, false, window, root_box, std::move(host), std::move(ctx), close_h, active_h, unmap_h};
  entry.spec.cascade_close = spec.cascade_close || spec.modal;
  entries_.emplace(spec.surface_id, std::move(entry));
  if (present) gtk_window_present(window);
  return raw_host;
}

NveGtkHost* NveGtkWindowManager::open_headless_controller(uint32_t surface_id) {
  if (surface_id == 0u || entries_.contains(surface_id)) return nullptr;
  NveWmOpenDesc desc{};
  desc.presentation_kind = NVE_WM_PRES_HEADLESS;
  if (wm_.open_window(surface_id, desc, "controller") != NVE_WM_OK) return nullptr;
  auto host = std::make_unique<NveGtkHost>(GtkHostConfig{.surface_id = surface_id, .width = 1.0f, .height = 1.0f, .scale_factor = 1.0f});
  host->hibernate();
  NveGtkHost* raw = host.get();
  Entry entry{};
  entry.spec.surface_id = surface_id; entry.spec.title = "controller"; entry.spec.width = 1; entry.spec.height = 1;
  entry.headless_controller = true; entry.host = std::move(host);
  entries_.emplace(surface_id, std::move(entry));
  return raw;
}

bool NveGtkWindowManager::hibernate_window(uint32_t surface_id) {
  return nve::app_scene::hibernate_managed_entry(wm_, entries_, surface_id, [](Entry& e) {
    if (e.window != nullptr) gtk_widget_set_visible(GTK_WIDGET(e.window), FALSE);
    if (e.host != nullptr) e.host->hibernate();
  });
}

bool NveGtkWindowManager::show_window(uint32_t surface_id, std::optional<NveWmRect> bounds) {
  return nve::app_scene::show_managed_entry(
      wm_, entries_, surface_id, bounds,
      [this, surface_id](NveWmRect b) {
        (void)set_bounds(surface_id, std::max(1, static_cast<int>(std::lround(b.width))),
                         std::max(1, static_cast<int>(std::lround(b.height))));
      },
      [](Entry& e) {
        if (e.host != nullptr) e.host->resume();
        if (e.window != nullptr) gtk_window_present(e.window);
      });
}

bool NveGtkWindowManager::measure_and_resize_flyout(uint32_t surface_id, NveWmRect work_area) {
  auto it = entries_.find(surface_id);
  if (it == entries_.end() || it->second.host == nullptr) return false;
  const auto [w, h] = nve::app_scene::measure_intrinsic_flyout_px(it->second.host->session(), it->second.spec, work_area);
  return set_bounds(surface_id, w, h);
}

GtkWindow* NveGtkWindowManager::window_for_surface(uint32_t sid) const noexcept { auto it = entries_.find(sid); return it != entries_.end() ? it->second.window : nullptr; }
GtkWidget* NveGtkWindowManager::root_box_for_surface(uint32_t sid) const noexcept { auto it = entries_.find(sid); return it != entries_.end() ? it->second.root_box : nullptr; }
NveGtkHost* NveGtkWindowManager::host_for_surface(uint32_t sid) noexcept { auto it = entries_.find(sid); return it != entries_.end() ? it->second.host.get() : nullptr; }
const NveGtkHost* NveGtkWindowManager::host_for_surface(uint32_t sid) const noexcept { auto it = entries_.find(sid); return it != entries_.end() ? it->second.host.get() : nullptr; }

bool NveGtkWindowManager::focus_window(uint32_t surface_id) {
  auto it = entries_.find(surface_id);
  if (it == entries_.end() || wm_.focus_window(surface_id) != NVE_WM_OK) return false;
  if (it->second.window != nullptr && gtk_widget_get_visible(GTK_WIDGET(it->second.window))) gtk_window_present(it->second.window);
  return true;
}

bool NveGtkWindowManager::set_title(uint32_t surface_id, std::string_view title) {
  auto it = entries_.find(surface_id);
  if (it == entries_.end() || it->second.window == nullptr || wm_.set_title(surface_id, title) != NVE_WM_OK) return false;
  it->second.spec.title.assign(title.data(), title.size());
  gtk_window_set_title(it->second.window, it->second.spec.title.c_str());
  return true;
}

bool NveGtkWindowManager::set_bounds(uint32_t surface_id, int width, int height) {
  auto it = entries_.find(surface_id);
  if (it == entries_.end() || it->second.window == nullptr || width <= 0 || height <= 0) return false;
  const NveWmRect rect{static_cast<float>(it->second.spec.x), static_cast<float>(it->second.spec.y),
                       static_cast<float>(width), static_cast<float>(height)};
  if (wm_.set_bounds(surface_id, rect, 1.0f) != NVE_WM_OK) return false;
  it->second.spec.width = width; it->second.spec.height = height;
  gtk_window_set_default_size(it->second.window, width, height);
  if (it->second.host != nullptr) it->second.host->set_surface_size(static_cast<float>(width), static_cast<float>(height), 1.0f);
  return true;
}

void NveGtkWindowManager::teardown_closed_ids(const std::vector<uint32_t>& closed_ids) {
  std::vector<uint32_t> removed;
  removed.reserve(closed_ids.size());
  for (uint32_t sid : closed_ids) {
    auto it = entries_.find(sid);
    if (it == entries_.end()) continue;
    GtkWindow* win = it->second.window;
    if (win != nullptr) {
      if (it->second.close_handler != 0u) g_signal_handler_disconnect(win, it->second.close_handler);
      if (it->second.active_handler != 0u) g_signal_handler_disconnect(win, it->second.active_handler);
      if (it->second.unmap_handler != 0u) g_signal_handler_disconnect(win, it->second.unmap_handler);
      gtk_window_set_child(win, nullptr);
    }
    it->second.host.reset();
    if (win != nullptr) gtk_window_destroy(win);
    entries_.erase(it);
    removed.push_back(sid);
  }
  if (on_window_closed_) { for (uint32_t sid : removed) on_window_closed_(sid); }
  if (entries_.empty() && wm_.should_exit_on_last_window_closed() && on_all_closed_) on_all_closed_();
}

bool NveGtkWindowManager::request_close(uint32_t surface_id) {
  return wm_.request_close_and_teardown(surface_id, should_close_, [this](const auto& ids) { teardown_closed_ids(ids); });
}

bool NveGtkWindowManager::close_window(uint32_t surface_id) {
  return wm_.close_and_teardown(surface_id, [this](const auto& ids) { teardown_closed_ids(ids); });
}

void NveGtkWindowManager::close_all() {
  nve::host::close_all_surfaces(entries_, [this](uint32_t sid) { return close_window(sid); });
}

}  // namespace nve::gtk
