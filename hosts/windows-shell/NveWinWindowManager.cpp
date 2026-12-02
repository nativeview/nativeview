#include "NveWinWindowManager.hpp"

#include <nve/app_scene/app_scene_shell_bridge.hpp>
#include <nve/host/clock.hpp>

#include <algorithm>
#include <cmath>
#include <utility>

namespace nve::win {

NveWinWindowManager::~NveWinWindowManager() { close_all(); }

NveWmOpenDesc NveWinWindowManager::build_open_desc(const WinManagedWindowSpec& spec, bool is_first_primary) noexcept {
  return nve::app_scene::build_wm_open_desc(spec, is_first_primary, spec.tool_window, spec.always_on_top, spec.material, 0u);
}

bool NveWinWindowManager::register_entry(const WinManagedWindowSpec& spec, Entry&& entry) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 || entries_.contains(spec.surface_id)) return false;
  if (wm_.open_window(spec.surface_id, build_open_desc(spec, wm_.primary_window() == 0u), spec.title) != NVE_WM_OK) return false;
  entry.spec = spec;
  entry.spec.cascade_close = spec.cascade_close || spec.modal;
  entries_.emplace(spec.surface_id, std::move(entry));
  quit_posted_ = false;
  return true;
}

#if defined(_WIN32)
NveWinHostWindow* NveWinWindowManager::open_window(HINSTANCE instance, const WinManagedWindowSpec& spec, bool show_window_now) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 || entries_.contains(spec.surface_id)) return nullptr;
  if (spec.parent_surface_id != 0u && !entries_.contains(spec.parent_surface_id)) return nullptr;
  WinHostWindowOptions opts{};
  opts.title = spec.title; opts.width = spec.width; opts.height = spec.height; opts.surface_id = spec.surface_id;
  opts.quit_on_destroy = false; opts.borderless_flyout = spec.borderless_flyout;
  opts.tool_window = spec.tool_window || spec.borderless_flyout;
  opts.always_on_top = spec.always_on_top || spec.borderless_flyout;
  opts.material = spec.material;
  auto win = std::make_unique<NveWinHostWindow>(opts);
  if (!win->create(instance)) return nullptr;
  if (spec.x != 0 || spec.y != 0) win->set_bounds(spec.x, spec.y, spec.width, spec.height);
  win->set_on_close_request([this](uint32_t sid) { return request_close(sid); });
  if (spec.transient_dismiss) {
    win->set_on_deactivate([this](uint32_t sid) {
      nve::app_scene::handle_transient_deactivate(
          entries_, toggle_debounce_, sid, [this](uint32_t id) { return hibernate_window(id); },
          [this](uint32_t id) { return close_window(id); }, on_flyout_dismissed_);
    });
  }
  NveWinHostWindow* raw = win.get();
  Entry entry{};
  entry.window = std::move(win);
  if (!register_entry(spec, std::move(entry))) return nullptr;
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

int NveWinWindowManager::run_message_loop(nve::desktop_menu::WinDesktopMenuHost* menu) {
  MSG msg{};
  while (::GetMessageW(&msg, nullptr, 0, 0) > 0) {
    if (menu != nullptr && msg.hwnd != nullptr) {
      HWND root = ::GetAncestor(msg.hwnd, GA_ROOT);
      if (HACCEL accel = menu->accelerator_table_for_hwnd(root != nullptr ? root : msg.hwnd);
          accel != nullptr && ::TranslateAcceleratorW(root != nullptr ? root : msg.hwnd, accel, &msg)) {
        continue;
      }
    }
    ::TranslateMessage(&msg);
    ::DispatchMessageW(&msg);
  }
  return static_cast<int>(msg.wParam);
}
#endif

NveWinHost* NveWinWindowManager::open_headless_window(const WinManagedWindowSpec& spec) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 || entries_.contains(spec.surface_id)) return nullptr;
  if (spec.parent_surface_id != 0u && !entries_.contains(spec.parent_surface_id)) return nullptr;
  auto host = NveWinHost::create(WinHostConfig{.surface_id = spec.surface_id,
                                               .width = static_cast<float>(spec.width),
                                               .height = static_cast<float>(spec.height)});
  if (!host) return nullptr;
  NveWinHost* raw = host.get();
  Entry entry{};
  entry.headless_host = std::move(host);
  return register_entry(spec, std::move(entry)) ? raw : nullptr;
}

NveWinHost* NveWinWindowManager::open_headless_controller(uint32_t surface_id) {
  if (surface_id == 0u || entries_.contains(surface_id)) return nullptr;
  NveWmOpenDesc desc{};
  desc.presentation_kind = NVE_WM_PRES_HEADLESS;
  if (wm_.open_window(surface_id, desc, "controller") != NVE_WM_OK) return nullptr;
  auto host = NveWinHost::create(WinHostConfig{.surface_id = surface_id, .width = 1.0f, .height = 1.0f});
  if (!host) { std::vector<uint32_t> tmp; (void)wm_.close_window(surface_id, tmp); return nullptr; }
  NveWinHost* raw = host.get();
  Entry entry{};
  entry.spec.surface_id = surface_id; entry.spec.title = "controller"; entry.spec.width = 1; entry.spec.height = 1;
  entry.headless_controller = true; entry.headless_host = std::move(host);
  entries_.emplace(surface_id, std::move(entry));
  return raw;
}

bool NveWinWindowManager::hibernate_window(uint32_t surface_id) {
  return nve::app_scene::hibernate_managed_entry(wm_, entries_, surface_id, [](Entry& e) {
#if defined(_WIN32)
    if (e.window != nullptr) e.window->hibernate();
#else
    (void)e;
#endif
  });
}

bool NveWinWindowManager::show_window(uint32_t surface_id, std::optional<NveWmRect> bounds) {
  return nve::app_scene::show_managed_entry(
      wm_, entries_, surface_id, bounds,
      [this, surface_id](NveWmRect b) {
        (void)set_bounds(surface_id, static_cast<int>(std::lround(b.x)), static_cast<int>(std::lround(b.y)),
                         std::max(1, static_cast<int>(std::lround(b.width))),
                         std::max(1, static_cast<int>(std::lround(b.height))));
      },
      [](Entry& e) {
#if defined(_WIN32)
        if (e.window != nullptr) e.window->show(SW_SHOW);
#else
        (void)e;
#endif
      });
}

bool NveWinWindowManager::measure_and_resize_flyout(uint32_t surface_id, NveWmRect work_area) {
  auto it = entries_.find(surface_id);
  NveWinHost* host = host_for_surface(surface_id);
  if (it == entries_.end() || host == nullptr) return false;
  const auto [w, h] = nve::app_scene::measure_intrinsic_flyout_px(host->session(), it->second.spec, work_area);
  return set_bounds(surface_id, it->second.spec.x, it->second.spec.y, w, h);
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

bool NveWinWindowManager::focus_window(uint32_t surface_id) {
  auto it = entries_.find(surface_id);
  if (it == entries_.end() || wm_.focus_window(surface_id) != NVE_WM_OK) return false;
#if defined(_WIN32)
  if (it->second.window != nullptr) it->second.window->focus();
#endif
  return true;
}

bool NveWinWindowManager::set_title(uint32_t surface_id, std::string_view title) {
  auto it = entries_.find(surface_id);
  if (it == entries_.end() || wm_.set_title(surface_id, title) != NVE_WM_OK) return false;
  it->second.spec.title.assign(title.data(), title.size());
#if defined(_WIN32)
  if (it->second.window != nullptr) it->second.window->set_title(it->second.spec.title);
#endif
  return true;
}

bool NveWinWindowManager::set_bounds(uint32_t surface_id, int x, int y, int width, int height) {
  auto it = entries_.find(surface_id);
  if (it == entries_.end() || width <= 0 || height <= 0) return false;
  const NveWmRect rect{static_cast<float>(x), static_cast<float>(y), static_cast<float>(width), static_cast<float>(height)};
  if (wm_.set_bounds(surface_id, rect, 1.0f) != NVE_WM_OK) return false;
  it->second.spec.x = x; it->second.spec.y = y; it->second.spec.width = width; it->second.spec.height = height;
#if defined(_WIN32)
  if (it->second.window != nullptr) it->second.window->set_bounds(x, y, width, height);
#endif
  if (it->second.headless_host != nullptr) {
    it->second.headless_host->set_surface_size(static_cast<float>(width), static_cast<float>(height), 1.0f);
  }
  return true;
}

void NveWinWindowManager::teardown_closed_ids(const std::vector<uint32_t>& closed_ids) {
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
  if (on_window_closed_) { for (uint32_t sid : removed) on_window_closed_(sid); }
  if (entries_.empty() && wm_.should_exit_on_last_window_closed()) {
    quit_posted_ = true;
    if (on_all_closed_) on_all_closed_();
#if defined(_WIN32)
    ::PostQuitMessage(0);
#endif
  }
}

bool NveWinWindowManager::request_close(uint32_t surface_id) {
  return wm_.request_close_and_teardown(surface_id, should_close_, [this](const auto& ids) { teardown_closed_ids(ids); });
}

bool NveWinWindowManager::close_window(uint32_t surface_id) {
  return wm_.close_and_teardown(surface_id, [this](const auto& ids) { teardown_closed_ids(ids); });
}

void NveWinWindowManager::close_all() {
  nve::host::close_all_surfaces(entries_, [this](uint32_t sid) { return close_window(sid); });
}

}  // namespace nve::win
