#include "NveGtkWindowManager.hpp"

#include <gtk/NveAppSceneGtk.hpp>

#include <utility>

namespace nve::gtk {

NveGtkWindowManager::~NveGtkWindowManager() {
  close_all();
}

gboolean NveGtkWindowManager::on_gtk_close_request(GtkWindow*, gpointer user_data) {
  auto* ctx = static_cast<GtkSignalCtx*>(user_data);
  if (ctx == nullptr || ctx->manager == nullptr) return FALSE;
  (void)ctx->manager->request_close(ctx->surface_id);
  return TRUE;
}

void NveGtkWindowManager::on_gtk_active_notify(
    GObject* object, GParamSpec*, gpointer user_data) {
  auto* ctx = static_cast<GtkSignalCtx*>(user_data);
  if (ctx == nullptr || ctx->manager == nullptr || !GTK_IS_WINDOW(object) ||
      gtk_window_is_active(GTK_WINDOW(object)) != FALSE) {
    return;
  }
  ctx->manager->handle_transient_deactivate(ctx->surface_id);
}

void NveGtkWindowManager::on_gtk_unmap(GtkWidget*, gpointer user_data) {
  auto* ctx = static_cast<GtkSignalCtx*>(user_data);
  if (ctx == nullptr || ctx->manager == nullptr) return;
  auto it = ctx->manager->entries_.find(ctx->surface_id);
  if (it != ctx->manager->entries_.end() && it->second.host != nullptr) {
    it->second.host->hibernate();
    it->second.hibernated = true;
  }
}

void NveGtkWindowManager::on_gtk_map(GtkWidget*, gpointer user_data) {
  auto* ctx = static_cast<GtkSignalCtx*>(user_data);
  if (ctx == nullptr || ctx->manager == nullptr) return;
  auto it = ctx->manager->entries_.find(ctx->surface_id);
  if (it != ctx->manager->entries_.end() && it->second.host != nullptr) {
    if (it->second.host->is_hibernated()) it->second.host->resume();
    it->second.hibernated = false;
  }
}

NveGtkHost* NveGtkWindowManager::open_window(
    const GtkWindowSpec& spec, GtkApplication* app, bool present, bool sync_wm) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 ||
      entries_.contains(spec.surface_id)) {
    return nullptr;
  }
  GtkWindow* parent_window = nullptr;
  if (spec.parent_surface_id != 0u) {
    auto pit = entries_.find(spec.parent_surface_id);
    if (pit == entries_.end()) return nullptr;
    parent_window = pit->second.window;
  }
  if (sync_wm) {
    const NveWmOpenDesc desc = nve::os_modules::build_wm_open_desc(
        spec, wm_.primary_window() == 0u, false, false, 0u, spec.preferred_edge);
    if (wm_.open_window(spec.surface_id, desc, spec.title) != NVE_WM_OK) return nullptr;
    wm_.drain_discard();
  }

  GtkApplication* effective_app = app != nullptr ? app : app_;
  GtkWindow* window = GTK_WINDOW(
      effective_app != nullptr ? gtk_application_window_new(effective_app) : gtk_window_new());
  gtk_window_set_title(window, spec.title.empty() ? "NVE GTK4 Window" : spec.title.c_str());
  gtk_window_set_default_size(window, spec.width, spec.height);
  if (spec.borderless_flyout) {
    const nve::hybrid::ScreenRect rect{
        static_cast<float>(spec.x), static_cast<float>(spec.y),
        static_cast<float>(spec.width), static_cast<float>(spec.height),
    };
    (void)nve::app_scene::GtkAppSceneHost::configure_flyout_window(
        window, rect, static_cast<nve::hybrid::FlyoutEdge>(spec.preferred_edge));
  }
  if (parent_window != nullptr) {
    gtk_window_set_transient_for(window, parent_window);
    if (spec.modal) gtk_window_set_modal(window, TRUE);
  }

  auto host = std::make_unique<NveGtkHost>(GtkHostConfig{
      .surface_id = spec.surface_id,
      .width = static_cast<float>(spec.width),
      .height = static_cast<float>(spec.height),
      .scale_factor = 1.0f,
  });
  host->attach_window_resize(window);
  GtkWidget* root_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
  gtk_widget_set_vexpand(host->host_widget(), TRUE);
  gtk_widget_set_hexpand(host->host_widget(), TRUE);
  gtk_box_append(GTK_BOX(root_box), host->host_widget());
  gtk_window_set_child(window, root_box);

  auto ctx = std::make_unique<GtkSignalCtx>(GtkSignalCtx{this, spec.surface_id});
  const gulong close_h = g_signal_connect(
      window, "close-request", os_modules::to_gcallback(&on_gtk_close_request), ctx.get());
  const gulong active_h = spec.transient_dismiss
      ? g_signal_connect(
            window, "notify::is-active", os_modules::to_gcallback(&on_gtk_active_notify), ctx.get())
      : 0u;
  const gulong unmap_h = spec.hibernate_on_dismiss
      ? g_signal_connect(window, "unmap", os_modules::to_gcallback(&on_gtk_unmap), ctx.get())
      : 0u;
  const gulong map_h = spec.hibernate_on_dismiss
      ? g_signal_connect(window, "map", os_modules::to_gcallback(&on_gtk_map), ctx.get())
      : 0u;

  NveGtkHost* raw_host = host.get();
  Entry entry{};
  entry.spec = spec;
  entry.spec.cascade_close = spec.cascade_close || spec.modal;
  entry.window = window;
  entry.root_box = root_box;
  entry.host = std::move(host);
  entry.signal_ctx = std::move(ctx);
  entry.close_handler = close_h;
  entry.active_handler = active_h;
  entry.unmap_handler = unmap_h;
  entry.map_handler = map_h;
  entries_.emplace(spec.surface_id, std::move(entry));
  if (present) gtk_window_present(window);
  return raw_host;
}

NveGtkHost* NveGtkWindowManager::open_headless_controller(uint32_t surface_id, bool sync_wm) {
  if (!begin_headless_controller_wm(surface_id, sync_wm)) return nullptr;
  auto host = std::make_unique<NveGtkHost>(GtkHostConfig{
      .surface_id = surface_id, .width = 1.0f, .height = 1.0f, .scale_factor = 1.0f});
  host->hibernate();
  NveGtkHost* raw = host.get();
  Entry entry{};
  entry.spec.surface_id = surface_id;
  entry.spec.title = "controller";
  entry.spec.width = 1;
  entry.spec.height = 1;
  entry.headless_controller = true;
  entry.host = std::move(host);
  entries_.emplace(surface_id, std::move(entry));
  return raw;
}

void NveGtkWindowManager::native_hibernate(Entry& e) {
  if (e.window != nullptr) gtk_widget_set_visible(GTK_WIDGET(e.window), FALSE);
  if (e.host != nullptr) e.host->hibernate();
}

void NveGtkWindowManager::native_show(Entry& e) {
  if (e.host != nullptr) e.host->resume();
  if (e.window != nullptr) gtk_window_present(e.window);
}

void NveGtkWindowManager::native_focus(Entry& e) {
  if (e.window != nullptr && gtk_widget_get_visible(GTK_WIDGET(e.window))) {
    gtk_window_present(e.window);
  }
}

bool NveGtkWindowManager::native_set_title(Entry& e, std::string_view title) {
  if (e.window == nullptr) return false;
  e.spec.title.assign(title.data(), title.size());
  gtk_window_set_title(e.window, e.spec.title.c_str());
  return true;
}

GtkWindow* NveGtkWindowManager::window_for_surface(uint32_t sid) const noexcept {
  auto it = entries_.find(sid);
  return it != entries_.end() ? it->second.window : nullptr;
}

GtkWidget* NveGtkWindowManager::root_box_for_surface(uint32_t sid) const noexcept {
  auto it = entries_.find(sid);
  return it != entries_.end() ? it->second.root_box : nullptr;
}

NveGtkHost* NveGtkWindowManager::host_for_surface(uint32_t sid) noexcept {
  auto it = entries_.find(sid);
  return it != entries_.end() ? it->second.host.get() : nullptr;
}

const NveGtkHost* NveGtkWindowManager::host_for_surface(uint32_t sid) const noexcept {
  auto it = entries_.find(sid);
  return it != entries_.end() ? it->second.host.get() : nullptr;
}

bool NveGtkWindowManager::set_bounds(
    uint32_t surface_id, int x, int y, int width, int height, bool sync_wm) {
  auto it = entries_.find(surface_id);
  if (it == entries_.end() || it->second.window == nullptr) return false;
  return nve::os_modules::set_bounds_managed(
      wm_, entries_, surface_id, x, y, width, height, sync_wm, [x, y, width, height](Entry& e) {
        gtk_window_set_default_size(e.window, width, height);
        if (e.spec.borderless_flyout) {
          const nve::hybrid::ScreenRect rect{static_cast<float>(x), static_cast<float>(y),
                                             static_cast<float>(width), static_cast<float>(height)};
          (void)nve::app_scene::GtkAppSceneHost::update_flyout_position(
              e.window, rect, static_cast<nve::hybrid::FlyoutEdge>(e.spec.preferred_edge));
        }
        if (e.host != nullptr) {
          e.host->set_surface_size(static_cast<float>(width), static_cast<float>(height), 1.0f);
        }
      });
}

bool NveGtkWindowManager::set_bounds(uint32_t surface_id, int width, int height) {
  auto it = entries_.find(surface_id);
  if (it == entries_.end()) return false;
  return set_bounds(surface_id, it->second.spec.x, it->second.spec.y, width, height, true);
}

void NveGtkWindowManager::teardown_closed_ids(
    const std::vector<uint32_t>& closed_ids, bool notify_closed) {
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
      if (it->second.map_handler != 0u) g_signal_handler_disconnect(win, it->second.map_handler);
      gtk_window_set_child(win, nullptr);
    }
    it->second.host.reset();
    if (win != nullptr) gtk_window_destroy(win);
    entries_.erase(it);
    removed.push_back(sid);
  }
  if (notify_closed && on_window_closed_) {
    for (uint32_t sid : removed) on_window_closed_(sid);
  }
  if (entries_.empty() && wm_.should_exit_on_last_window_closed() && on_all_closed_) {
    on_all_closed_();
  }
}

}  // namespace nve::gtk
