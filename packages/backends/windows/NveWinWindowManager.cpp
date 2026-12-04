#include "NveWinWindowManager.hpp"

#include <utility>

namespace nve::win {

NveWinWindowManager::~NveWinWindowManager() {
  close_all();
}

bool NveWinWindowManager::register_entry(
    const WinManagedWindowSpec& spec, Entry&& entry, bool sync_wm) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 ||
      entries_.contains(spec.surface_id)) {
    return false;
  }
  if (sync_wm) {
    const NveWmOpenDesc desc = nve::host::build_wm_open_desc(
        spec, wm_.primary_window() == 0u, spec.tool_window, spec.always_on_top,
        spec.material, spec.preferred_edge);
    if (wm_.open_window(spec.surface_id, desc, spec.title) != NVE_WM_OK) return false;
    wm_.drain_discard();
  }
  entry.spec = spec;
  entry.spec.cascade_close = spec.cascade_close || spec.modal;
  entries_.emplace(spec.surface_id, std::move(entry));
  quit_posted_ = false;
  return true;
}

#if defined(_WIN32)
NveWinHostWindow* NveWinWindowManager::open_window(
    HINSTANCE instance, const WinManagedWindowSpec& spec, bool show_window_now, bool sync_wm) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 ||
      entries_.contains(spec.surface_id)) {
    return nullptr;
  }
  if (spec.parent_surface_id != 0u && !entries_.contains(spec.parent_surface_id)) return nullptr;
  WinHostWindowOptions opts{};
  opts.title = spec.title.empty() ? "NVE Windows Host Shell" : spec.title;
  opts.width = spec.width;
  opts.height = spec.height;
  opts.surface_id = spec.surface_id;
  opts.quit_on_destroy = false;
  opts.borderless_flyout = spec.borderless_flyout;
  opts.tool_window = spec.tool_window || spec.borderless_flyout;
  opts.always_on_top = spec.always_on_top || spec.borderless_flyout;
  opts.material = spec.material;
  auto win = std::make_unique<NveWinHostWindow>(opts, window_hooks_);
  if (!win->create(instance)) return nullptr;
  if (host_initializer_) host_initializer_(win->host());
  if (spec.x != 0 || spec.y != 0) win->set_bounds(spec.x, spec.y, spec.width, spec.height);
  win->set_on_close_request([this](uint32_t sid) { return request_close(sid); });
  if (spec.transient_dismiss) {
    win->set_on_deactivate([this](uint32_t sid) { handle_transient_deactivate(sid); });
  }
  NveWinHostWindow* raw = win.get();
  Entry entry{};
  entry.window = std::move(win);
  if (!register_entry(spec, std::move(entry), sync_wm)) return nullptr;
  if (show_window_now) raw->show(SW_SHOWDEFAULT);
  return raw;
}

NveWinHostWindow* NveWinWindowManager::window_for_surface(uint32_t surface_id) noexcept {
  auto it = entries_.find(surface_id);
  return it != entries_.end() ? it->second.window.get() : nullptr;
}

const NveWinHostWindow* NveWinWindowManager::window_for_surface(uint32_t surface_id) const noexcept {
  auto it = entries_.find(surface_id);
  return it != entries_.end() ? it->second.window.get() : nullptr;
}

int NveWinWindowManager::run_message_loop(WinMessageTranslator translator) {
  return NveWinHostWindow::run_message_loop(std::move(translator));
}
#endif

NveWinHost* NveWinWindowManager::open_headless_window(
    const WinManagedWindowSpec& spec, bool sync_wm) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 ||
      entries_.contains(spec.surface_id)) {
    return nullptr;
  }
  if (spec.parent_surface_id != 0u && !entries_.contains(spec.parent_surface_id)) return nullptr;
  auto host = NveWinHost::create(WinHostConfig{
      .surface_id = spec.surface_id,
      .width = static_cast<float>(spec.width),
      .height = static_cast<float>(spec.height),
  });
  if (!host) return nullptr;
  if (host_initializer_) host_initializer_(*host);
  NveWinHost* raw = host.get();
  Entry entry{};
  entry.headless_host = std::move(host);
  return register_entry(spec, std::move(entry), sync_wm) ? raw : nullptr;
}

NveWinHost* NveWinWindowManager::open_headless_controller(uint32_t surface_id, bool sync_wm) {
  if (!begin_headless_controller_wm(surface_id, sync_wm)) return nullptr;
  auto host = NveWinHost::create(WinHostConfig{.surface_id = surface_id, .width = 1.0f, .height = 1.0f});
  if (!host) {
    if (sync_wm) rollback_wm_open(surface_id);
    return nullptr;
  }
  if (host_initializer_) host_initializer_(*host);
  NveWinHost* raw = host.get();
  Entry entry{};
  entry.spec.surface_id = surface_id;
  entry.spec.title = "controller";
  entry.spec.width = 1;
  entry.spec.height = 1;
  entry.headless_controller = true;
  entry.headless_host = std::move(host);
  entries_.emplace(surface_id, std::move(entry));
  return raw;
}

nve::host::HostSession* NveWinWindowManager::session_for_entry(Entry& e) noexcept {
#if defined(_WIN32)
  if (e.window != nullptr) return &e.window->host().session();
#endif
  return e.headless_host != nullptr ? &e.headless_host->session() : nullptr;
}

void NveWinWindowManager::native_hibernate(Entry& e) {
#if defined(_WIN32)
  if (e.window != nullptr) e.window->hibernate();
#else
  (void)e;
#endif
}

void NveWinWindowManager::native_show(Entry& e) {
#if defined(_WIN32)
  if (e.window != nullptr) e.window->show(SW_SHOW);
#else
  (void)e;
#endif
}

void NveWinWindowManager::native_focus(Entry& e) {
#if defined(_WIN32)
  if (e.window != nullptr) e.window->focus();
#else
  (void)e;
#endif
}

bool NveWinWindowManager::native_set_title(Entry& e, std::string_view title) {
  e.spec.title.assign(title.data(), title.size());
#if defined(_WIN32)
  if (e.window != nullptr) e.window->set_title(e.spec.title);
#endif
  return true;
}

NveWinHost* NveWinWindowManager::host_for_surface(uint32_t surface_id) noexcept {
  return const_cast<NveWinHost*>(std::as_const(*this).host_for_surface(surface_id));
}

const NveWinHost* NveWinWindowManager::host_for_surface(uint32_t surface_id) const noexcept {
  auto it = entries_.find(surface_id);
  if (it == entries_.end()) return nullptr;
#if defined(_WIN32)
  if (it->second.window != nullptr) return &it->second.window->host();
#endif
  return it->second.headless_host.get();
}

bool NveWinWindowManager::set_bounds(
    uint32_t surface_id, int x, int y, int width, int height, bool sync_wm) {
  return nve::host::set_bounds_managed(
      wm_, entries_, surface_id, x, y, width, height, sync_wm, [x, y, width, height](Entry& e) {
#if defined(_WIN32)
        if (e.window != nullptr) e.window->set_bounds(x, y, width, height);
#else
        (void)x;
        (void)y;
#endif
        if (e.headless_host != nullptr) {
          e.headless_host->set_surface_size(
              static_cast<float>(width), static_cast<float>(height), 1.0f);
        }
      });
}

void NveWinWindowManager::teardown_closed_ids(
    const std::vector<uint32_t>& closed_ids, bool notify_closed) {
  std::vector<uint32_t> removed;
  removed.reserve(closed_ids.size());
  for (uint32_t sid : closed_ids) {
    auto it = entries_.find(sid);
    if (it == entries_.end()) continue;
#if defined(_WIN32)
    if (it->second.window != nullptr) {
      it->second.window->set_on_close_request({});
      it->second.window->set_on_deactivate({});
      if (it->second.window->host().is_paired()) it->second.window->host().disconnect_paired();
    }
#endif
    entries_.erase(it);
    removed.push_back(sid);
  }
  if (notify_closed && on_window_closed_) {
    for (uint32_t sid : removed) on_window_closed_(sid);
  }
  if (entries_.empty() && wm_.should_exit_on_last_window_closed()) {
    quit_posted_ = true;
    if (on_all_closed_) on_all_closed_();
#if defined(_WIN32)
    ::PostQuitMessage(0);
#endif
  }
}

}  // namespace nve::win
