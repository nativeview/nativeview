#include "NveDesktopMenuWin.hpp"

#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <functional>

#include <nve/desktop_menu/desktop_menu_common.hpp>

#ifdef _WIN32
#include <shellapi.h>
#endif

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

constexpr uint8_t kVirtKey = 0x01u;
constexpr uint8_t kVirtShift = 0x04u;
constexpr uint8_t kVirtControl = 0x08u;
constexpr uint8_t kVirtAlt = 0x10u;

uint16_t vk_from_key_upper(const std::string& k) noexcept {
  if (k.size() == 1) {
    const unsigned char c = static_cast<unsigned char>(k[0]);
    if ((c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9')) return static_cast<uint16_t>(c);
    switch (c) {
      case '+': return 0xBBu;  // VK_OEM_PLUS
      case '-': return 0xBDu;  // VK_OEM_MINUS
      case '=': return 0xBBu;  // VK_OEM_PLUS
      case ',': return 0xBCu;  // VK_OEM_COMMA
      case '.': return 0xBEu;  // VK_OEM_PERIOD
      case '/': return 0xBFu;  // VK_OEM_2
      case ';': return 0xBAu;  // VK_OEM_1
      case '[': return 0xDBu;  // VK_OEM_4
      case '\\': return 0xDCu;  // VK_OEM_5
      case ']': return 0xDDu;  // VK_OEM_6
      case '\'': return 0xDEu;  // VK_OEM_7
      case '`': return 0xC0u;  // VK_OEM_3
      default: return 0u;
    }
  }
  if (k == "ENTER") return 0x0Du;
  if (k == "ESCAPE") return 0x1Bu;
  if (k == "TAB") return 0x09u;
  if (k == "SPACE") return 0x20u;
  if (k == "BACKSPACE") return 0x08u;
  if (k == "DELETE") return 0x2Eu;
  if (k == "INSERT") return 0x2Du;
  if (k == "HOME") return 0x24u;
  if (k == "END") return 0x23u;
  if (k == "PAGEUP") return 0x21u;
  if (k == "PAGEDOWN") return 0x22u;
  if (k == "UP" || k == "ARROWUP") return 0x26u;
  if (k == "DOWN" || k == "ARROWDOWN") return 0x28u;
  if (k == "LEFT" || k == "ARROWLEFT") return 0x25u;
  if (k == "RIGHT" || k == "ARROWRIGHT") return 0x27u;
  if (k.size() >= 2 && k[0] == 'F') {
    const int fn = std::atoi(k.c_str() + 1);
    if (fn >= 1 && fn <= 24) return static_cast<uint16_t>(0x70u + static_cast<unsigned>(fn - 1));
  }
  return 0u;
}

void build_command_id_maps(const std::vector<MenuItemSpec>& items,
                           std::unordered_map<uint32_t, uint16_t>& item_to_cmd,
                           std::unordered_map<uint16_t, uint32_t>& cmd_to_item) {
  item_to_cmd.clear();
  cmd_to_item.clear();
  item_to_cmd.reserve(items.size());
  cmd_to_item.reserve(items.size());
  // Dense 16-bit Win32 command IDs (`1..=2048`) support arbitrary 32-bit `item.id` without
  // `LOWORD(wParam)` truncation.
  uint16_t next_cmd = 1u;
  for (const auto& item : items) {
    if (item.kind == MenuItemKind::Separator || item.kind == MenuItemKind::Submenu) continue;
    const uint16_t cmd = next_cmd++;
    item_to_cmd.emplace(item.id, cmd);
    cmd_to_item.emplace(cmd, item.id);
  }
}

std::vector<WinAccelEntry> build_accel_entries(
    const std::vector<MenuItemSpec>& items,
    const std::unordered_map<uint32_t, uint16_t>& item_to_cmd) {
  std::vector<WinAccelEntry> out;
  for (const auto& item : items) {
    if (item.accelerator.empty() || item.id == 0u) continue;
    const auto cit = item_to_cmd.find(item.id);
    if (cit == item_to_cmd.end()) continue;
    const auto parsed = parse_accelerator(item.accelerator);
    if (!parsed.has_value()) continue;
    const uint16_t vk = vk_from_key_upper(parsed->key_upper);
    if (vk == 0u) continue;
    uint8_t flags = kVirtKey;
    if (parsed->ctrl || parsed->cmd_or_ctrl) flags |= kVirtControl;
    if (parsed->shift) flags |= kVirtShift;
    if (parsed->alt) flags |= kVirtAlt;
    out.push_back(WinAccelEntry{flags, vk, cit->second});
  }
  return out;
}

void apply_patch_to_item(MenuItemSpec& item, const MenuItemPatch& patch) {
  if (patch.label.has_value()) item.label = *patch.label;
  if (patch.enabled.has_value()) item.enabled = *patch.enabled;
  if (patch.checked.has_value()) item.checked = *patch.checked;
}

#ifdef _WIN32
template <typename Fn>
void run_on_win_ui_thread(HWND hwnd, Fn&& fn) {
  if (hwnd != nullptr && ::IsWindow(hwnd)) {
    const DWORD ui_tid = ::GetWindowThreadProcessId(hwnd, nullptr);
    if (ui_tid != 0u && ui_tid != ::GetCurrentThreadId()) {
      std::exception_ptr ex;
      std::function<void()> task = [&] {
        try {
          fn();
        } catch (...) {
          ex = std::current_exception();
        }
      };
      (void)::SendMessageW(hwnd, kWmNveMenuInvoke, 0, reinterpret_cast<LPARAM>(&task));
      if (ex) std::rethrow_exception(ex);
      return;
    }
  }
  fn();
}

std::wstring utf8_to_wide(std::string_view sv) {
  if (sv.empty()) return {};
  const int needed = ::MultiByteToWideChar(CP_UTF8, 0, sv.data(), static_cast<int>(sv.size()), nullptr, 0);
  if (needed <= 0) return {};
  std::wstring out(static_cast<size_t>(needed), L'\0');
  (void)::MultiByteToWideChar(CP_UTF8, 0, sv.data(), static_cast<int>(sv.size()), out.data(), needed);
  return out;
}

std::wstring format_win32_label(const MenuItemSpec& item) {
  std::string raw = item.label.empty() && item.kind == MenuItemKind::Predefined
                        ? predefined_role_default_label(item.role)
                        : item.label;
  std::string text = escape_mnemonic_ampersand(raw);
  if (!item.accelerator.empty()) {
    if (const auto parsed = parse_accelerator(item.accelerator); parsed.has_value()) {
      text.push_back('\t');
      text.append(format_accelerator_non_macos(*parsed));
    }
  }
  return utf8_to_wide(text);
}

struct BuiltHMenu {
  HMENU root = nullptr;
  std::unordered_map<uint32_t, std::tuple<HMENU, UINT, HMENU>> submenus;
};

BuiltHMenu build_hmenu(const std::vector<MenuItemSpec>& items,
                       const std::unordered_map<uint32_t, uint16_t>& item_to_cmd, bool popup) {
  BuiltHMenu out{};
  out.root = popup ? ::CreatePopupMenu() : ::CreateMenu();
  if (!out.root) return out;
  std::unordered_map<uint32_t, HMENU> parents;
  parents.emplace(0u, out.root);
  for (const auto& item : items) {
    const auto pit = parents.find(item.parentId);
    if (pit == parents.end()) {
      ::DestroyMenu(out.root);
      out.root = nullptr;
      out.submenus.clear();
      return out;
    }
    HMENU parent = pit->second;
    if (item.kind == MenuItemKind::Separator) {
      ::AppendMenuW(parent, MF_SEPARATOR, 0, nullptr);
    } else if (item.kind == MenuItemKind::Submenu) {
      HMENU sub = ::CreatePopupMenu();
      if (!sub) {
        ::DestroyMenu(out.root);
        out.root = nullptr;
        out.submenus.clear();
        return out;
      }
      const int raw_count = ::GetMenuItemCount(parent);
      const UINT pos = raw_count > 0 ? static_cast<UINT>(raw_count) : 0u;
      const std::wstring label = utf8_to_wide(escape_mnemonic_ampersand(item.label));
      UINT flags = MF_POPUP | MF_STRING | (item.enabled ? MF_ENABLED : MF_GRAYED);
      ::AppendMenuW(parent, flags, reinterpret_cast<UINT_PTR>(sub), label.c_str());
      parents.emplace(item.id, sub);
      out.submenus.emplace(item.id, std::make_tuple(parent, pos, sub));
    } else {
      const auto cit = item_to_cmd.find(item.id);
      if (cit == item_to_cmd.end()) continue;
      const std::wstring label = format_win32_label(item);
      UINT flags = MF_STRING | (item.enabled ? MF_ENABLED : MF_GRAYED);
      if ((item.kind == MenuItemKind::Checkbox || item.kind == MenuItemKind::Radio) && item.checked) {
        flags |= MF_CHECKED;
      }
      ::AppendMenuW(parent, flags, static_cast<UINT_PTR>(cit->second), label.c_str());
    }
  }
  return out;
}

HACCEL build_haccel(const std::vector<WinAccelEntry>& entries) {
  if (entries.empty()) return nullptr;
  std::vector<ACCEL> native;
  native.reserve(entries.size());
  for (const auto& e : entries) {
    ACCEL a{};
    a.fVirt = e.virt_flags;
    a.key = e.vk_code;
    a.cmd = e.cmd_id;
    native.push_back(a);
  }
  return ::CreateAcceleratorTableW(native.data(), static_cast<int>(native.size()));
}

HICON create_hicon_rgba(uint32_t w, uint32_t h, const std::vector<uint8_t>& rgba) {
  if (rgba.empty() || w == 0u || h == 0u) return nullptr;
  BITMAPINFOHEADER bmi{};
  bmi.biSize = sizeof(BITMAPINFOHEADER);
  bmi.biWidth = static_cast<LONG>(w);
  bmi.biHeight = -static_cast<LONG>(h);
  bmi.biPlanes = 1;
  bmi.biBitCount = 32;
  bmi.biCompression = BI_RGB;
  void* bits = nullptr;
  HBITMAP color = ::CreateDIBSection(nullptr, reinterpret_cast<const BITMAPINFO*>(&bmi), DIB_RGB_COLORS, &bits, nullptr, 0);
  if (!color || !bits) {
    if (color) ::DeleteObject(color);
    return nullptr;
  }
  auto* dst = static_cast<uint8_t*>(bits);
  for (size_t i = 0; i + 3 < rgba.size(); i += 4) {
    dst[i + 0] = rgba[i + 2];
    dst[i + 1] = rgba[i + 1];
    dst[i + 2] = rgba[i + 0];
    dst[i + 3] = rgba[i + 3];
  }
  HBITMAP mask = ::CreateBitmap(static_cast<int>(w), static_cast<int>(h), 1, 1, nullptr);
  ICONINFO info{};
  info.fIcon = TRUE;
  info.hbmMask = mask;
  info.hbmColor = color;
  HICON icon = ::CreateIconIndirect(&info);
  ::DeleteObject(color);
  if (mask) ::DeleteObject(mask);
  return icon;
}
#endif

}  // namespace

WinDesktopMenuHost::WinDesktopMenuHost(NveDirectEventSink event_sink)
    : sink_guard_(std::make_shared<SinkGuard>(event_sink)) {}

WinDesktopMenuHost::~WinDesktopMenuHost() {
  shutdown();
}

void WinDesktopMenuHost::shutdown() noexcept {
  sink_guard_->invalidate();
  std::lock_guard<std::mutex> lock(mu_);
  pending_context_menus_.clear();
#ifdef _WIN32
  for (auto& [_, w] : windows_) {
    if (w.hwnd && w.hmenu) {
      ::SetMenu(w.hwnd, nullptr);
      ::DrawMenuBar(w.hwnd);
    }
    if (w.hmenu) {
      ::DestroyMenu(w.hmenu);
      w.hmenu = nullptr;
    }
    if (w.haccel) {
      ::DestroyAcceleratorTable(w.haccel);
      w.haccel = nullptr;
    }
    w.submenus.clear();
  }
  for (auto& [tray_id, t] : trays_) {
    if (t.hwnd) {
      NOTIFYICONDATAW nid{};
      nid.cbSize = sizeof(NOTIFYICONDATAW);
      nid.hWnd = t.hwnd;
      nid.uID = tray_id;
      (void)::Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    if (t.hicon) {
      ::DestroyIcon(t.hicon);
      t.hicon = nullptr;
    }
  }
#endif
  trays_.clear();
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
  std::lock_guard<std::mutex> lock(mu_);
  auto& win = windows_[window_id];
  win.hwnd = hwnd;
  if (hwnd && win.hmenu) {
    ::SetMenu(hwnd, win.hmenu);
    ::DrawMenuBar(hwnd);
  }
}

void WinDesktopMenuHost::unbind_window_hwnd(uint64_t window_id) {
  std::lock_guard<std::mutex> lock(mu_);
  if (auto it = windows_.find(window_id); it != windows_.end()) {
    if (it->second.hwnd && it->second.hmenu) {
      ::SetMenu(it->second.hwnd, nullptr);
      ::DrawMenuBar(it->second.hwnd);
    }
    it->second.hwnd = nullptr;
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
    const auto req = pop_pending_context_menu();
    if (!req.has_value()) return true;
    std::unordered_map<uint32_t, uint16_t> item_to_cmd;
    std::unordered_map<uint16_t, uint32_t> cmd_to_item;
    build_command_id_maps(req->items, item_to_cmd, cmd_to_item);
    BuiltHMenu built = build_hmenu(req->items, item_to_cmd, true);
    if (built.root) {
      const UINT dpi = ::GetDpiForWindow(hwnd);
      const float scale = dpi > 0u ? static_cast<float>(dpi) / 96.0f : 1.0f;
      POINT pt{static_cast<LONG>(std::lround(req->x * scale)),
               static_cast<LONG>(std::lround(req->y * scale))};
      ::ClientToScreen(hwnd, &pt);
      ::SetForegroundWindow(hwnd);
      const BOOL cmd = ::TrackPopupMenuEx(built.root, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                                          pt.x, pt.y, hwnd, nullptr);
      (void)::PostMessageW(hwnd, WM_NULL, 0, 0);
      ::DestroyMenu(built.root);
      if (cmd > 0) {
        if (const auto it = cmd_to_item.find(static_cast<uint16_t>(cmd)); it != cmd_to_item.end()) {
          (void)dispatch_command(req->windowId, it->second, MenuEventSource::ContextMenu);
        }
      }
    }
    notify_context_menu_closed(req->requestId);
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
        if (auto it = trays_.find(tray_id); it != trays_.end()) {
          items_copy = it->second.spec.menuItems;
        }
      }
      if (!items_copy.empty()) {
        std::unordered_map<uint32_t, uint16_t> item_to_cmd;
        std::unordered_map<uint16_t, uint32_t> cmd_to_item;
        build_command_id_maps(items_copy, item_to_cmd, cmd_to_item);
        // Ephemeral popup HMENU copy eliminates UAF if setTrayIcon/removeTrayIcon runs while menu is open.
        BuiltHMenu built = build_hmenu(items_copy, item_to_cmd, true);
        if (built.root) {
          ::SetForegroundWindow(hwnd);
          const BOOL cmd = ::TrackPopupMenuEx(built.root, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                                              pt.x, pt.y, hwnd, nullptr);
          (void)::PostMessageW(hwnd, WM_NULL, 0, 0);
          ::DestroyMenu(built.root);
          if (cmd > 0) {
            if (const auto it = cmd_to_item.find(static_cast<uint16_t>(cmd)); it != cmd_to_item.end()) {
              (void)dispatch_command(tray_id, it->second, MenuEventSource::TrayMenu);
            }
          }
          return true;
        }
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
    std::lock_guard<std::mutex> lock(mu_);
    auto& win = windows_[windowId];
    win.items = items;
    win.item_to_cmd = std::move(item_to_cmd);
    win.cmd_to_item = std::move(cmd_to_item);
    win.accels = std::move(accels);
#ifdef _WIN32
    BuiltHMenu built = build_hmenu(win.items, win.item_to_cmd, false);
    HACCEL next_accel = build_haccel(win.accels);
    HMENU prev_menu = win.hmenu;
    HACCEL prev_accel = win.haccel;
    win.hmenu = built.root;
    win.haccel = next_accel;
    win.submenus.clear();
    for (const auto& [sid, tup] : built.submenus) {
      win.submenus.emplace(sid, SubmenuLocation{std::get<0>(tup), std::get<1>(tup), std::get<2>(tup)});
    }
    if (win.hwnd) {
      ::SetMenu(win.hwnd, win.hmenu);
      ::DrawMenuBar(win.hwnd);
    }
    if (prev_menu) ::DestroyMenu(prev_menu);
    if (prev_accel) ::DestroyAcceleratorTable(prev_accel);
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
    std::lock_guard<std::mutex> lock(mu_);
    bool found = false;
    for (auto& [_, win] : windows_) {
      for (auto& item : win.items) {
        if (item.id != patch.itemId) continue;
        apply_patch_to_item(item, patch);
#ifdef _WIN32
        if (win.hmenu) {
          if (item.kind == MenuItemKind::Submenu) {
            if (const auto sit = win.submenus.find(item.id); sit != win.submenus.end()) {
              const std::wstring wlbl = utf8_to_wide(escape_mnemonic_ampersand(item.label));
              const UINT flags = MF_BYPOSITION | MF_POPUP | MF_STRING |
                                 (item.enabled ? MF_ENABLED : MF_GRAYED);
              (void)::ModifyMenuW(sit->second.parent, sit->second.position, flags,
                                  reinterpret_cast<UINT_PTR>(sit->second.submenu), wlbl.c_str());
            }
          } else if (const auto cit = win.item_to_cmd.find(item.id); cit != win.item_to_cmd.end()) {
            const UINT cmd = cit->second;
            if (patch.label.has_value()) {
              const std::wstring wlbl = format_win32_label(item);
              UINT flags = MF_BYCOMMAND | MF_STRING | (item.enabled ? MF_ENABLED : MF_GRAYED) |
                           (item.checked ? MF_CHECKED : MF_UNCHECKED);
              (void)::ModifyMenuW(win.hmenu, cmd, flags, cmd, wlbl.c_str());
            }
            if (patch.enabled.has_value()) {
              (void)::EnableMenuItem(win.hmenu, cmd, MF_BYCOMMAND | (*patch.enabled ? MF_ENABLED : MF_GRAYED));
            }
            if (patch.checked.has_value()) {
              (void)::CheckMenuItem(win.hmenu, cmd, MF_BYCOMMAND | (*patch.checked ? MF_CHECKED : MF_UNCHECKED));
            }
          }
          if (win.hwnd) ::DrawMenuBar(win.hwnd);
        }
#endif
        found = true;
      }
    }
    for (auto& [_, tray] : trays_) {
      for (auto& item : tray.spec.menuItems) {
        if (item.id != patch.itemId) continue;
        apply_patch_to_item(item, patch);
        found = true;
      }
    }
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
    if (target_hwnd == nullptr) {
      (void)sink_guard_->emit_context_menu_closed(req.requestId, surface);
      throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "no bound Win32 HWND for context menu");
    }
    pending_context_menus_.push_back(req);
  }
  if (!::PostMessageW(target_hwnd, kWmNveShowContextMenu, static_cast<WPARAM>(req.requestId), 0)) {
    {
      std::lock_guard<std::mutex> lock(mu_);
      for (auto it = pending_context_menus_.begin(); it != pending_context_menus_.end(); ++it) {
        if (it->requestId == req.requestId) {
          pending_context_menus_.erase(it);
          break;
        }
      }
    }
    (void)sink_guard_->emit_context_menu_closed(req.requestId, surface);
    throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "PostMessageW failed for context menu");
  }
#else
  (void)surface;
  std::lock_guard<std::mutex> lock(mu_);
  pending_context_menus_.push_back(req);
#endif
}

void WinDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  auto work = [&] {
    std::lock_guard<std::mutex> lock(mu_);
    const auto existing_it = trays_.find(spec.trayId);
    const bool existed = existing_it != trays_.end();
#ifdef _WIN32
    HWND hwnd = (existed && existing_it->second.hwnd != nullptr)
                    ? existing_it->second.hwnd
                    : find_ui_hwnd_locked(0u);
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
    const std::wstring wtip = utf8_to_wide(spec.tooltip);
    const size_t copy_n = std::min<size_t>(wtip.size(), 127u);
    std::memcpy(nid.szTip, wtip.data(), copy_n * sizeof(wchar_t));
    nid.szTip[copy_n] = L'\0';
    if (!::Shell_NotifyIconW(existed ? NIM_MODIFY : NIM_ADD, &nid)) {
      if (next_icon) ::DestroyIcon(next_icon);
      throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Shell_NotifyIconW failed");
    }
    auto& tray = trays_[spec.trayId];
    tray.spec = spec;
    tray.hwnd = hwnd;
    if (tray.hicon) ::DestroyIcon(tray.hicon);
    tray.hicon = next_icon;
#else
    (void)existed;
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
    std::lock_guard<std::mutex> lock(mu_);
    const auto it = trays_.find(trayId);
    if (it == trays_.end()) {
      throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "tray_id not found");
    }
#ifdef _WIN32
    if (it->second.hwnd) {
      NOTIFYICONDATAW nid{};
      nid.cbSize = sizeof(NOTIFYICONDATAW);
      nid.hWnd = it->second.hwnd;
      nid.uID = trayId;
      (void)::Shell_NotifyIconW(NIM_DELETE, &nid);
    }
    if (it->second.hicon) ::DestroyIcon(it->second.hicon);
#endif
    trays_.erase(it);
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

bool WinDesktopMenuHost::dispatch_command(uint64_t window_id, uint32_t item_id, MenuEventSource source) {
  auto toggle_vec = [item_id](std::vector<MenuItemSpec>& items,
                              const std::unordered_map<uint32_t, uint16_t>* item_to_cmd,
#ifdef _WIN32
                              HMENU hmenu
#else
                              void*
#endif
  ) {
    for (auto& item : items) {
      if (item.id != item_id) continue;
      if (item.kind == MenuItemKind::Checkbox) {
        item.checked = !item.checked;
#ifdef _WIN32
        if (hmenu && item_to_cmd) {
          if (const auto cit = item_to_cmd->find(item.id); cit != item_to_cmd->end()) {
            (void)::CheckMenuItem(hmenu, cit->second,
                                  MF_BYCOMMAND | (item.checked ? MF_CHECKED : MF_UNCHECKED));
          }
        }
#else
        (void)item_to_cmd;
#endif
      } else if (item.kind == MenuItemKind::Radio) {
        const uint32_t parent_id = item.parentId;
        const uint16_t group = item.radioGroup;
        for (auto& sib : items) {
          if (sib.kind == MenuItemKind::Radio && sib.parentId == parent_id &&
              (group == 0u ? sib.id == item_id : sib.radioGroup == group)) {
            sib.checked = (sib.id == item_id);
#ifdef _WIN32
            if (hmenu && item_to_cmd) {
              if (const auto cit = item_to_cmd->find(sib.id); cit != item_to_cmd->end()) {
                (void)::CheckMenuItem(hmenu, cit->second,
                                      MF_BYCOMMAND | (sib.checked ? MF_CHECKED : MF_UNCHECKED));
              }
            }
#endif
          }
        }
      }
      return true;
    }
    return false;
  };

  {
    std::lock_guard<std::mutex> lock(mu_);
    if (source == MenuEventSource::WindowMenuBar) {
      const auto wit = windows_.find(window_id);
      if (wit == windows_.end()) return false;
#ifdef _WIN32
      if (!toggle_vec(wit->second.items, &wit->second.item_to_cmd, wit->second.hmenu)) return false;
#else
      if (!toggle_vec(wit->second.items, &wit->second.item_to_cmd, nullptr)) return false;
#endif
    } else if (source == MenuEventSource::TrayMenu) {
      bool matched = false;
      if (auto tit = trays_.find(static_cast<uint32_t>(window_id)); tit != trays_.end()) {
        matched = toggle_vec(tit->second.spec.menuItems, nullptr, nullptr);
      } else {
        for (auto& [_, tray] : trays_) {
          if (toggle_vec(tray.spec.menuItems, nullptr, nullptr)) {
            matched = true;
            break;
          }
        }
      }
      if (!matched) return false;
    }
  }
  const uint64_t emit_window_id = (source == MenuEventSource::TrayMenu) ? 0u : window_id;
  return sink_guard_->emit_menu_action(source, emit_window_id, item_id);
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
  auto req = std::move(pending_context_menus_.front());
  pending_context_menus_.pop_front();
  return req;
}

void WinDesktopMenuHost::notify_context_menu_closed(uint64_t request_id) {
  (void)sink_guard_->emit_context_menu_closed(request_id);
}

std::optional<MenuItemSpec> WinDesktopMenuHost::find_item(uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(mu_);
  for (const auto& [_, win] : windows_) {
    for (const auto& item : win.items) {
      if (item.id == item_id) return item;
    }
  }
  for (const auto& [_, tray] : trays_) {
    for (const auto& item : tray.spec.menuItems) {
      if (item.id == item_id) return item;
    }
  }
  return std::nullopt;
}

std::optional<MenuItemSpec> WinDesktopMenuHost::find_window_item(uint64_t window_id,
                                                                 uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(mu_);
  const auto it = windows_.find(window_id);
  if (it == windows_.end()) return std::nullopt;
  for (const auto& item : it->second.items) {
    if (item.id == item_id) return item;
  }
  return std::nullopt;
}

std::optional<MenuItemSpec> WinDesktopMenuHost::find_tray_item(uint32_t tray_id,
                                                               uint32_t item_id) const {
  std::lock_guard<std::mutex> lock(mu_);
  const auto it = trays_.find(tray_id);
  if (it == trays_.end()) return std::nullopt;
  for (const auto& item : it->second.spec.menuItems) {
    if (item.id == item_id) return item;
  }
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
