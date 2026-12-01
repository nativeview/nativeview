#include "NveDesktopMenuWin.hpp"
#include "NveDesktopMenuWinHelpers.hpp"

#include <algorithm>
#include <cmath>
#include <utility>

namespace nve::desktop_menu {
namespace {

using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::MenuEventSource;
using nve::hybrid::MenuItemKind;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;
using nve::hybrid::TrayIconSpec;
using nve::hybrid::TrayTrigger;
using namespace win_detail;

}  // namespace

WinDesktopMenuHost::WinDesktopMenuHost(NveDirectEventSink event_sink)
    : sink_guard_(std::make_shared<SinkGuard>(event_sink)) {}

WinDesktopMenuHost::~WinDesktopMenuHost() {
  shutdown();
}

void WinDesktopMenuHost::shutdown() noexcept {
  sink_guard_->invalidate();
#ifdef _WIN32
  std::vector<std::pair<HWND, HMENU>> menus_to_destroy;
  std::vector<HACCEL> accels_to_destroy;
  std::vector<std::tuple<uint32_t, HWND, HICON>> trays_to_destroy;
  {
    std::lock_guard<std::mutex> lock(mu_);
    shutting_down_ = true;
    pending_context_menus_.clear();
    for (auto& [_, w] : windows_) {
      if (w.hmenu) {
        menus_to_destroy.emplace_back(w.hwnd, w.hmenu);
        w.hmenu = nullptr;
      }
      if (w.haccel) {
        accels_to_destroy.push_back(w.haccel);
        w.haccel = nullptr;
      }
      w.submenus.clear();
    }
    for (auto& [tray_id, t] : trays_) {
      trays_to_destroy.emplace_back(tray_id, t.hwnd, t.hicon);
      t.hicon = nullptr;
    }
    trays_.clear();
  }
  for (const auto& [hwnd, hmenu] : menus_to_destroy) {
    if (hwnd) {
      ::SetMenu(hwnd, nullptr);
      ::DrawMenuBar(hwnd);
    }
    ::DestroyMenu(hmenu);
  }
  for (HACCEL haccel : accels_to_destroy) {
    ::DestroyAcceleratorTable(haccel);
  }
  for (const auto& [tray_id, hwnd, hicon] : trays_to_destroy) {
    if (hwnd) {
      NOTIFYICONDATAW nid{};
      nid.cbSize = sizeof(NOTIFYICONDATAW);
      nid.hWnd = hwnd;
      nid.uID = tray_id;
      (void)::Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    if (hicon) ::DestroyIcon(hicon);
  }
#else
  std::lock_guard<std::mutex> lock(mu_);
  shutting_down_ = true;
  pending_context_menus_.clear();
  trays_.clear();
#endif
}

void WinDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  sink_guard_->set_sink(sink);
}

void WinDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  sink_guard_->set_target_surface(token);
}

#ifdef _WIN32
HWND WinDesktopMenuHost::find_ui_hwnd_locked(uint64_t preferred_window_id) const noexcept {
  if (preferred_window_id != 0u) {
    if (const auto it = windows_.find(preferred_window_id);
        it != windows_.end() && it->second.hwnd != nullptr) {
      return it->second.hwnd;
    }
  }
  for (const auto& [_, w] : windows_) {
    if (w.hwnd != nullptr) return w.hwnd;
  }
  return nullptr;
}

void WinDesktopMenuHost::bind_window_hwnd(uint64_t window_id, HWND hwnd) {
  HMENU attach_menu = nullptr;
  {
    std::lock_guard<std::mutex> lock(mu_);
    auto& win = windows_[window_id];
    win.hwnd = hwnd;
    if (hwnd && win.hmenu) attach_menu = win.hmenu;
  }
  if (hwnd && attach_menu) {
    ::SetMenu(hwnd, attach_menu);
    ::DrawMenuBar(hwnd);
  }
}

void WinDesktopMenuHost::unbind_window_hwnd(uint64_t window_id) {
  HWND detach_hwnd = nullptr;
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (auto it = windows_.find(window_id); it != windows_.end()) {
      if (it->second.hwnd && it->second.hmenu) detach_hwnd = it->second.hwnd;
      it->second.hwnd = nullptr;
    }
  }
  if (detach_hwnd) {
    ::SetMenu(detach_hwnd, nullptr);
    ::DrawMenuBar(detach_hwnd);
  }
}

HACCEL WinDesktopMenuHost::accelerator_table(uint64_t window_id) const noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  const auto it = windows_.find(window_id);
  return it != windows_.end() ? it->second.haccel : nullptr;
}

HACCEL WinDesktopMenuHost::accelerator_table_for_hwnd(HWND hwnd) const noexcept {
  if (hwnd == nullptr) return nullptr;
  std::lock_guard<std::mutex> lock(mu_);
  for (const auto& [_, w] : windows_) {
    if (w.hwnd == hwnd) return w.haccel;
  }
  return nullptr;
}

bool WinDesktopMenuHost::handle_window_message(uint64_t window_id, HWND hwnd, UINT msg, WPARAM wp,
                                               LPARAM lp) {
  if (msg == kWmNveMenuInvoke) {
    auto* fn = reinterpret_cast<std::function<void()>*>(lp);
    if (fn != nullptr) (*fn)();
    return true;
  }
  if (msg == WM_COMMAND) {
    // Ignore child control notifications (`lParam != 0`); only handle menu/accelerator commands
    // whose 16-bit ID belongs to this window's menu table.
    if (lp != 0) return false;
    const uint16_t cmd_id = static_cast<uint16_t>(LOWORD(wp));
    if (cmd_id == 0u) return false;
    const auto resolved = resolve_window_command_id(window_id, cmd_id);
    if (!resolved.has_value()) return false;
    return dispatch_command(window_id, *resolved, MenuEventSource::WindowMenuBar);
  }
  if (msg == kWmNveShowContextMenu) {
    const auto pending = take_pending_context_menu(static_cast<uint64_t>(wp));
    if (!pending.has_value()) return true;
    const UINT dpi = ::GetDpiForWindow(hwnd);
    const float scale = dpi > 0u ? static_cast<float>(dpi) / 96.0f : 1.0f;
    POINT pt{static_cast<LONG>(std::lround(pending->req.x * scale)),
             static_cast<LONG>(std::lround(pending->req.y * scale))};
    ::ClientToScreen(hwnd, &pt);
    if (const auto chosen = track_ephemeral_popup(hwnd, pending->req.items, pt); chosen.has_value()) {
      (void)dispatch_command(pending->req.windowId, *chosen, MenuEventSource::ContextMenu,
                             pending->surface);
    }
    notify_context_menu_closed(pending->req.requestId, pending->surface);
    return true;
  }
  if (msg == kWmNveTrayCallback) {
    const uint32_t tray_id = static_cast<uint32_t>(wp);
    const UINT mouse_msg = static_cast<UINT>(LOWORD(lp));
    POINT pt{};
    ::GetCursorPos(&pt);
    if (mouse_msg == WM_LBUTTONUP) {
      return dispatch_tray_event(tray_id, TrayTrigger::LeftClick, static_cast<float>(pt.x), static_cast<float>(pt.y));
    }
    if (mouse_msg == WM_LBUTTONDBLCLK) {
      return dispatch_tray_event(tray_id, TrayTrigger::DoubleClick, static_cast<float>(pt.x), static_cast<float>(pt.y));
    }
    if (mouse_msg == WM_RBUTTONUP || mouse_msg == WM_CONTEXTMENU) {
      std::vector<MenuItemSpec> items_copy;
      {
        std::lock_guard<std::mutex> lock(mu_);
        if (auto it = trays_.find(tray_id); it != trays_.end()) items_copy = it->second.spec.menuItems;
      }
      if (!items_copy.empty()) {
        bool opened = false;
        const auto chosen = track_ephemeral_popup(hwnd, items_copy, pt, &opened);
        if (chosen.has_value()) (void)dispatch_command(tray_id, *chosen, MenuEventSource::TrayMenu);
        if (opened) return true;
      }
      return dispatch_tray_event(tray_id, TrayTrigger::RightClick, static_cast<float>(pt.x), static_cast<float>(pt.y));
    }
  }
  return false;
}
#endif

DesktopMenuCapabilities WinDesktopMenuHost::capabilities(NveSurfaceToken) {
  return DesktopMenuCapabilities{
      .hasAppMenuBar = false,
      .hasWindowMenuBar = true,
      .hasNativeContextMenu = true,
      .hasSystemTray = true,
  };
}

void WinDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Windows uses per-window menu bars (set_window_menu)");
}

void WinDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint64_t windowId,
                                       const std::vector<MenuItemSpec>& items) {
  validate_menu_items(items);
  auto work = [&] {
    std::unordered_map<uint32_t, uint16_t> item_to_cmd;
    std::unordered_map<uint16_t, uint32_t> cmd_to_item;
    build_command_id_maps(items, item_to_cmd, cmd_to_item);
    auto accels = build_accel_entries(items, item_to_cmd);
#ifdef _WIN32
    BuiltHMenu built = build_hmenu(items, item_to_cmd, false);
    HACCEL next_accel = build_haccel(accels);
    HWND target_hwnd = nullptr;
    HMENU new_menu = built.root;
    HMENU prev_menu = nullptr;
    HACCEL prev_accel = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (shutting_down_) {
        prev_menu = built.root;
        prev_accel = next_accel;
        new_menu = nullptr;
      } else {
        auto& win = windows_[windowId];
        win.items = items;
        win.item_to_cmd = std::move(item_to_cmd);
        win.cmd_to_item = std::move(cmd_to_item);
        win.accels = std::move(accels);
        prev_menu = win.hmenu;
        prev_accel = win.haccel;
        win.hmenu = built.root;
        win.haccel = next_accel;
        win.submenus.clear();
        for (const auto& [sid, loc] : built.submenus) {
          win.submenus.emplace(sid, SubmenuLocation{loc.first, loc.second});
        }
        target_hwnd = win.hwnd;
      }
    }
    if (target_hwnd != nullptr && new_menu != nullptr) {
      ::SetMenu(target_hwnd, new_menu);
      ::DrawMenuBar(target_hwnd);
    }
    if (prev_menu) ::DestroyMenu(prev_menu);
    if (prev_accel) ::DestroyAcceleratorTable(prev_accel);
#else
    std::lock_guard<std::mutex> lock(mu_);
    auto& win = windows_[windowId];
    win.items = items;
    win.item_to_cmd = std::move(item_to_cmd);
    win.cmd_to_item = std::move(cmd_to_item);
    win.accels = std::move(accels);
#endif
  };
#ifdef _WIN32
  HWND ui_hwnd = nullptr;
  {
    std::lock_guard<std::mutex> lock(mu_);
    ui_hwnd = find_ui_hwnd_locked(windowId);
  }
  run_on_win_ui_thread(ui_hwnd, work);
#else
  work();
#endif
}

void WinDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  validate_menu_item_patch(patch);
  auto work = [&] {
#ifdef _WIN32
    std::vector<HWND> redraw_hwnds;
#endif
    bool found = false;
    {
      std::lock_guard<std::mutex> lock(mu_);
      for (auto& [_, win] : windows_) {
        bool win_mutated = false;
        for (auto& item : win.items) {
          if (item.id != patch.itemId) continue;
          apply_patch_to_item(item, patch);
#ifdef _WIN32
          if (win.hmenu) {
            if (item.kind == MenuItemKind::Submenu) {
              if (const auto sit = win.submenus.find(item.id); sit != win.submenus.end()) {
                patch_hmenu_submenu(sit->second.parent, sit->second.position, item, patch);
              }
            } else if (const auto cit = win.item_to_cmd.find(item.id); cit != win.item_to_cmd.end()) {
              patch_hmenu_leaf(win.hmenu, cit->second, item, patch);
            }
            win_mutated = true;
          }
#endif
          found = true;
        }
#ifdef _WIN32
        if (win_mutated && win.hwnd != nullptr) redraw_hwnds.push_back(win.hwnd);
#else
        (void)win_mutated;
#endif
      }
      for (auto& [_, tray] : trays_) {
        for (auto& item : tray.spec.menuItems) {
          if (item.id != patch.itemId) continue;
          apply_patch_to_item(item, patch);
          found = true;
        }
      }
    }
#ifdef _WIN32
    for (HWND hwnd : redraw_hwnds) {
      ::DrawMenuBar(hwnd);
    }
#endif
    if (!found) {
      throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "menu item id not found");
    }
  };
#ifdef _WIN32
  HWND ui_hwnd = nullptr;
  {
    std::lock_guard<std::mutex> lock(mu_);
    ui_hwnd = find_ui_hwnd_locked(0u);
  }
  run_on_win_ui_thread(ui_hwnd, work);
#else
  work();
#endif
}

void WinDesktopMenuHost::showContextMenu(NveSurfaceToken surface, const ContextMenuRequest& req) {
  validate_context_menu_request(req);
#ifdef _WIN32
  HWND target_hwnd = nullptr;
  {
    std::lock_guard<std::mutex> lock(mu_);
    target_hwnd = find_ui_hwnd_locked(req.windowId);
    if (target_hwnd != nullptr) {
      pending_context_menus_.push_back(PendingContextMenu{surface, req});
    }
  }
  if (target_hwnd == nullptr) {
    (void)sink_guard_->emit_context_menu_closed(req.requestId, surface);
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "no bound Win32 HWND for context menu");
  }
  if (!::PostMessageW(target_hwnd, kWmNveShowContextMenu, static_cast<WPARAM>(req.requestId), 0)) {
    {
      std::lock_guard<std::mutex> lock(mu_);
      for (auto it = pending_context_menus_.begin(); it != pending_context_menus_.end(); ++it) {
        if (it->req.requestId == req.requestId) {
          pending_context_menus_.erase(it);
          break;
        }
      }
    }
    (void)sink_guard_->emit_context_menu_closed(req.requestId, surface);
    throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "PostMessageW failed for context menu");
  }
#else
  std::lock_guard<std::mutex> lock(mu_);
  pending_context_menus_.push_back(PendingContextMenu{surface, req});
#endif
}

void WinDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  auto work = [&] {
#ifdef _WIN32
    bool existed = false;
    HWND hwnd = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (shutting_down_) {
        throw nve::host::DirectError(NVE_MOD_CANCELLED, "WinDesktopMenuHost shutting down");
      }
      const auto existing_it = trays_.find(spec.trayId);
      existed = existing_it != trays_.end();
      hwnd = (existed && existing_it->second.hwnd != nullptr)
                 ? existing_it->second.hwnd
                 : find_ui_hwnd_locked(0u);
    }
    if (hwnd == nullptr) {
      throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "no bound Win32 HWND for tray icon");
    }
    HICON next_icon = create_hicon_rgba(spec.iconWidth, spec.iconHeight, spec.iconRgba);
    NOTIFYICONDATAW nid{};
    nid.cbSize = sizeof(NOTIFYICONDATAW);
    nid.hWnd = hwnd;
    nid.uID = spec.trayId;
    nid.uFlags = NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = kWmNveTrayCallback;
    if (next_icon) {
      nid.uFlags |= NIF_ICON;
      nid.hIcon = next_icon;
    }
    const std::wstring wtip = nve::host::utf8_to_wstring_lossy(spec.tooltip);
    const size_t copy_n = std::min<size_t>(wtip.size(), 127u);
    std::memcpy(nid.szTip, wtip.data(), copy_n * sizeof(wchar_t));
    nid.szTip[copy_n] = L'\0';
    if (!::Shell_NotifyIconW(existed ? NIM_MODIFY : NIM_ADD, &nid)) {
      if (next_icon) ::DestroyIcon(next_icon);
      throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Shell_NotifyIconW failed");
    }
    HICON old_icon = nullptr;
    bool rollback_shutdown = false;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (shutting_down_) {
        rollback_shutdown = true;
      } else {
        auto& tray = trays_[spec.trayId];
        tray.spec = spec;
        tray.hwnd = hwnd;
        old_icon = tray.hicon;
        tray.hicon = next_icon;
      }
    }
    if (rollback_shutdown) {
      NOTIFYICONDATAW del{};
      del.cbSize = sizeof(NOTIFYICONDATAW);
      del.hWnd = hwnd;
      del.uID = spec.trayId;
      (void)::Shell_NotifyIconW(NIM_DELETE, &del);
      if (next_icon) ::DestroyIcon(next_icon);
    } else if (old_icon) {
      ::DestroyIcon(old_icon);
    }
#else
    std::lock_guard<std::mutex> lock(mu_);
    auto& tray = trays_[spec.trayId];
    tray.spec = spec;
#endif
  };
#ifdef _WIN32
  HWND ui_hwnd = nullptr;
  {
    std::lock_guard<std::mutex> lock(mu_);
    ui_hwnd = find_ui_hwnd_locked(0u);
  }
  run_on_win_ui_thread(ui_hwnd, work);
#else
  work();
#endif
}

void WinDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  validate_tray_id(trayId);
  auto work = [&] {
#ifdef _WIN32
    HWND hwnd = nullptr;
    HICON hicon = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = trays_.find(trayId);
      if (it == trays_.end()) {
        throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
      }
      hwnd = it->second.hwnd;
      hicon = it->second.hicon;
      trays_.erase(it);
    }
    if (hwnd) {
      NOTIFYICONDATAW nid{};
      nid.cbSize = sizeof(NOTIFYICONDATAW);
      nid.hWnd = hwnd;
      nid.uID = trayId;
      (void)::Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    if (hicon) ::DestroyIcon(hicon);
#else
    std::lock_guard<std::mutex> lock(mu_);
    const auto it = trays_.find(trayId);
    if (it == trays_.end()) {
      throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
    }
    trays_.erase(it);
#endif
  };
#ifdef _WIN32
  HWND ui_hwnd = nullptr;
  {
    std::lock_guard<std::mutex> lock(mu_);
    ui_hwnd = find_ui_hwnd_locked(0u);
  }
  run_on_win_ui_thread(ui_hwnd, work);
#else
  work();
#endif
}

std::optional<uint32_t> WinDesktopMenuHost::resolve_window_command_id(uint64_t window_id,
                                                                      uint16_t cmd_id) const {
  std::lock_guard<std::mutex> lock(mu_);
  const auto wit = windows_.find(window_id);
  if (wit == windows_.end()) return std::nullopt;
  const auto cit = wit->second.cmd_to_item.find(cmd_id);
  if (cit == wit->second.cmd_to_item.end()) return std::nullopt;
  return cit->second;
}

std::optional<uint16_t> WinDesktopMenuHost::command_id_for_item(uint64_t window_id,
                                                                uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(mu_);
  const auto wit = windows_.find(window_id);
  if (wit == windows_.end()) return std::nullopt;
  const auto iit = wit->second.item_to_cmd.find(item_id);
  if (iit == wit->second.item_to_cmd.end()) return std::nullopt;
  return iit->second;
}

bool WinDesktopMenuHost::dispatch_command(uint64_t window_id, uint32_t item_id, MenuEventSource source,
                                          NveSurfaceToken surface_override) {
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (source == MenuEventSource::WindowMenuBar) {
      const auto wit = windows_.find(window_id);
      if (wit == windows_.end()) return false;
#ifdef _WIN32
      if (!toggle_menu_item_vec(wit->second.items, item_id, &wit->second.item_to_cmd, wit->second.hmenu))
        return false;
#else
      if (!toggle_menu_item_vec(wit->second.items, item_id, &wit->second.item_to_cmd, nullptr))
        return false;
#endif
    } else if (source == MenuEventSource::TrayMenu) {
      bool matched = false;
      if (auto tit = trays_.find(static_cast<uint32_t>(window_id)); tit != trays_.end()) {
        matched = toggle_menu_item_vec(tit->second.spec.menuItems, item_id, nullptr, nullptr);
      } else {
        for (auto& [_, tray] : trays_) {
          if (toggle_menu_item_vec(tray.spec.menuItems, item_id, nullptr, nullptr)) {
            matched = true;
            break;
          }
        }
      }
      if (!matched) return false;
    }
  }
  const uint64_t emit_window_id = (source == MenuEventSource::TrayMenu) ? 0u : window_id;
  return sink_guard_->emit_menu_action(source, emit_window_id, item_id, surface_override);
}

bool WinDesktopMenuHost::dispatch_tray_event(uint32_t tray_id, TrayTrigger trigger, float x, float y) {
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (trays_.find(tray_id) == trays_.end()) return false;
  }
  return sink_guard_->emit_tray_activated(tray_id, trigger, x, y);
}

std::optional<ContextMenuRequest> WinDesktopMenuHost::pop_pending_context_menu() {
  std::lock_guard<std::mutex> lock(mu_);
  if (pending_context_menus_.empty()) return std::nullopt;
  auto req = std::move(pending_context_menus_.front().req);
  pending_context_menus_.pop_front();
  return req;
}

std::optional<PendingContextMenu> WinDesktopMenuHost::take_pending_context_menu(uint64_t request_id) {
  std::lock_guard<std::mutex> lock(mu_);
  for (auto it = pending_context_menus_.begin(); it != pending_context_menus_.end(); ++it) {
    if (it->req.requestId == request_id) {
      auto out = std::move(*it);
      pending_context_menus_.erase(it);
      return out;
    }
  }
  return std::nullopt;
}

void WinDesktopMenuHost::notify_context_menu_closed(uint64_t request_id, NveSurfaceToken surface_override) {
  (void)sink_guard_->emit_context_menu_closed(request_id, surface_override);
}

std::optional<MenuItemSpec> WinDesktopMenuHost::find_item(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(mu_);
  for (const auto& [_, win] : windows_)
    for (const auto& item : win.items)
      if (item.id == item_id) return item;
  for (const auto& [_, tray] : trays_)
    for (const auto& item : tray.spec.menuItems)
      if (item.id == item_id) return item;
  return std::nullopt;
}

std::optional<MenuItemSpec> WinDesktopMenuHost::find_window_item(uint64_t window_id, uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(mu_);
  const auto it = windows_.find(window_id);
  if (it == windows_.end()) return std::nullopt;
  for (const auto& item : it->second.items)
    if (item.id == item_id) return item;
  return std::nullopt;
}

std::optional<MenuItemSpec> WinDesktopMenuHost::find_tray_item(uint32_t tray_id, uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(mu_);
  const auto it = trays_.find(tray_id);
  if (it == trays_.end()) return std::nullopt;
  for (const auto& item : it->second.spec.menuItems)
    if (item.id == item_id) return item;
  return std::nullopt;
}

std::vector<WinAccelEntry> WinDesktopMenuHost::accelerator_entries(uint64_t window_id) const {
  std::lock_guard<std::mutex> lock(mu_);
  const auto it = windows_.find(window_id);
  return it != windows_.end() ? it->second.accels : std::vector<WinAccelEntry>{};
}

size_t WinDesktopMenuHost::tray_count() const {
  std::lock_guard<std::mutex> lock(mu_);
  return trays_.size();
}

}  // namespace nve::desktop_menu
