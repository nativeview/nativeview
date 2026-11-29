#include "NveDesktopMenuWin.hpp"

#include <algorithm>
#include <cstdlib>
#include <cstring>

#include <nve/desktop_menu/desktop_menu_common.hpp>

#ifdef _WIN32
#include <shellapi.h>
#endif

namespace nve::desktop_menu {
namespace {

using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::DesktopMenuHostRegistration;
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
      case ',': return 0xBCu;  // VK_OEM_COMMA
      case '.': return 0xBEu;  // VK_OEM_PERIOD
      case '/': return 0xBFu;  // VK_OEM_2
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

std::vector<WinAccelEntry> build_accel_entries(const std::vector<MenuItemSpec>& items) {
  std::vector<WinAccelEntry> out;
  for (const auto& item : items) {
    if (item.accelerator.empty() || item.id == 0u || item.id > 0xFFFFu) continue;
    const auto parsed = parse_accelerator(item.accelerator);
    if (!parsed.has_value()) continue;
    const uint16_t vk = vk_from_key_upper(parsed->key_upper);
    if (vk == 0u) continue;
    uint8_t flags = kVirtKey;
    if (parsed->ctrl || parsed->cmd_or_ctrl) flags |= kVirtControl;
    if (parsed->shift) flags |= kVirtShift;
    if (parsed->alt) flags |= kVirtAlt;
    out.push_back(WinAccelEntry{flags, vk, static_cast<uint16_t>(item.id)});
  }
  return out;
}

void apply_patch_to_item(MenuItemSpec& item, const MenuItemPatch& patch) {
  if (patch.label.has_value()) item.label = *patch.label;
  if (patch.enabled.has_value()) item.enabled = *patch.enabled;
  if (patch.checked.has_value()) item.checked = *patch.checked;
}

#ifdef _WIN32
std::wstring utf8_to_wide(std::string_view sv) {
  if (sv.empty()) return {};
  const int needed = ::MultiByteToWideChar(CP_UTF8, 0, sv.data(), static_cast<int>(sv.size()), nullptr, 0);
  if (needed <= 0) return {};
  std::wstring out(static_cast<size_t>(needed), L'\0');
  (void)::MultiByteToWideChar(CP_UTF8, 0, sv.data(), static_cast<int>(sv.size()), out.data(), needed);
  return out;
}

std::wstring format_win32_label(const MenuItemSpec& item) {
  std::string text = item.label.empty() && item.kind == MenuItemKind::Predefined
                         ? predefined_role_default_label(item.role)
                         : item.label;
  if (!item.accelerator.empty()) {
    if (const auto parsed = parse_accelerator(item.accelerator); parsed.has_value()) {
      text.push_back('\t');
      text.append(format_accelerator_non_macos(*parsed));
    }
  }
  return utf8_to_wide(text);
}

HMENU build_hmenu(const std::vector<MenuItemSpec>& items, bool popup) {
  HMENU root = popup ? ::CreatePopupMenu() : ::CreateMenu();
  if (!root) return nullptr;
  std::unordered_map<uint32_t, HMENU> parents;
  parents.emplace(0u, root);
  for (const auto& item : items) {
    const auto pit = parents.find(item.parentId);
    if (pit == parents.end()) {
      ::DestroyMenu(root);
      return nullptr;
    }
    HMENU parent = pit->second;
    if (item.kind == MenuItemKind::Separator) {
      ::AppendMenuW(parent, MF_SEPARATOR, 0, nullptr);
    } else if (item.kind == MenuItemKind::Submenu) {
      HMENU sub = ::CreatePopupMenu();
      if (!sub) {
        ::DestroyMenu(root);
        return nullptr;
      }
      const std::wstring label = utf8_to_wide(item.label);
      UINT flags = MF_POPUP | MF_STRING | (item.enabled ? MF_ENABLED : MF_GRAYED);
      ::AppendMenuW(parent, flags, reinterpret_cast<UINT_PTR>(sub), label.c_str());
      parents.emplace(item.id, sub);
    } else {
      const std::wstring label = format_win32_label(item);
      UINT flags = MF_STRING | (item.enabled ? MF_ENABLED : MF_GRAYED);
      if ((item.kind == MenuItemKind::Checkbox || item.kind == MenuItemKind::Radio) && item.checked) {
        flags |= MF_CHECKED;
      }
      ::AppendMenuW(parent, flags, static_cast<UINT_PTR>(item.id), label.c_str());
    }
  }
  return root;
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

WinDesktopMenuHost::WinDesktopMenuHost(NveDirectEventSink event_sink) : event_sink_(event_sink) {}

WinDesktopMenuHost::~WinDesktopMenuHost() {
#ifdef _WIN32
  std::lock_guard<std::mutex> lock(mu_);
  for (auto& [_, w] : windows_) {
    if (w.hwnd && w.hmenu) ::SetMenu(w.hwnd, nullptr);
    if (w.hmenu) ::DestroyMenu(w.hmenu);
    if (w.haccel) ::DestroyAcceleratorTable(w.haccel);
  }
  for (auto& [tray_id, t] : trays_) {
    NOTIFYICONDATAW nid{};
    nid.cbSize = sizeof(NOTIFYICONDATAW);
    nid.hWnd = t.hwnd;
    nid.uID = tray_id;
    (void)::Shell_NotifyIconW(NIM_DELETE, &nid);
    if (t.hicon) ::DestroyIcon(t.hicon);
    if (t.hmenu) ::DestroyMenu(t.hmenu);
  }
#endif
}

void WinDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  event_sink_ = sink;
}

void WinDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  target_surface_ = token;
}

#ifdef _WIN32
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
    if (it->second.hwnd && it->second.hmenu) ::SetMenu(it->second.hwnd, nullptr);
    it->second.hwnd = nullptr;
  }
}

HACCEL WinDesktopMenuHost::accelerator_table(uint64_t window_id) const noexcept {
  std::lock_guard<std::mutex> lock(mu_);
  const auto it = windows_.find(window_id);
  return it != windows_.end() ? it->second.haccel : nullptr;
}

bool WinDesktopMenuHost::handle_window_message(uint64_t window_id, HWND hwnd, UINT msg, WPARAM wp,
                                               LPARAM lp) {
  if (msg == WM_COMMAND) {
    const uint32_t cmd_id = static_cast<uint32_t>(LOWORD(wp));
    return cmd_id != 0u && dispatch_command(window_id, cmd_id, MenuEventSource::WindowMenuBar);
  }
  if (msg == kWmNveShowContextMenu) {
    const auto req = pop_pending_context_menu();
    if (!req.has_value()) return true;
    HMENU popup = build_hmenu(req->items, true);
    if (popup) {
      POINT pt{static_cast<LONG>(req->x), static_cast<LONG>(req->y)};
      ::ClientToScreen(hwnd, &pt);
      ::SetForegroundWindow(hwnd);
      const BOOL cmd = ::TrackPopupMenuEx(popup, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, hwnd, nullptr);
      ::DestroyMenu(popup);
      if (cmd > 0) {
        (void)dispatch_command(req->windowId, static_cast<uint32_t>(cmd), MenuEventSource::ContextMenu);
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
    if (mouse_msg == WM_RBUTTONUP) {
      HMENU tray_menu = nullptr;
      {
        std::lock_guard<std::mutex> lock(mu_);
        if (auto it = trays_.find(tray_id); it != trays_.end()) tray_menu = it->second.hmenu;
      }
      if (tray_menu) {
        ::SetForegroundWindow(hwnd);
        const BOOL cmd = ::TrackPopupMenuEx(tray_menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, hwnd, nullptr);
        if (cmd > 0) {
          (void)dispatch_command(window_id, static_cast<uint32_t>(cmd), MenuEventSource::TrayMenu);
        }
        return true;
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
  auto accels = build_accel_entries(items);
  std::lock_guard<std::mutex> lock(mu_);
  auto& win = windows_[windowId];
  win.items = items;
  win.accels = std::move(accels);
#ifdef _WIN32
  HMENU next_menu = build_hmenu(win.items, false);
  HACCEL next_accel = build_haccel(win.accels);
  HMENU prev_menu = win.hmenu;
  HACCEL prev_accel = win.haccel;
  win.hmenu = next_menu;
  win.haccel = next_accel;
  if (win.hwnd) {
    ::SetMenu(win.hwnd, win.hmenu);
    ::DrawMenuBar(win.hwnd);
  }
  if (prev_menu) ::DestroyMenu(prev_menu);
  if (prev_accel) ::DestroyAcceleratorTable(prev_accel);
#endif
}

void WinDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  validate_menu_item_patch(patch);
  std::lock_guard<std::mutex> lock(mu_);
  for (auto& [_, win] : windows_) {
    for (auto& item : win.items) {
      if (item.id == patch.itemId) {
        apply_patch_to_item(item, patch);
#ifdef _WIN32
        if (win.hmenu) {
          if (patch.label.has_value()) {
            const std::wstring wlbl = format_win32_label(item);
            UINT flags = MF_BYCOMMAND | MF_STRING | (item.enabled ? MF_ENABLED : MF_GRAYED) |
                         (item.checked ? MF_CHECKED : MF_UNCHECKED);
            ::ModifyMenuW(win.hmenu, item.id, flags, item.id, wlbl.c_str());
          }
          if (patch.enabled.has_value()) {
            ::EnableMenuItem(win.hmenu, item.id, MF_BYCOMMAND | (*patch.enabled ? MF_ENABLED : MF_GRAYED));
          }
          if (patch.checked.has_value()) {
            ::CheckMenuItem(win.hmenu, item.id, MF_BYCOMMAND | (*patch.checked ? MF_CHECKED : MF_UNCHECKED));
          }
          if (win.hwnd) ::DrawMenuBar(win.hwnd);
        }
#endif
        return;
      }
    }
  }
  for (auto& [_, tray] : trays_) {
    for (auto& item : tray.spec.menuItems) {
      if (item.id == patch.itemId) {
        apply_patch_to_item(item, patch);
#ifdef _WIN32
        if (tray.hmenu) {
          if (patch.enabled.has_value()) {
            ::EnableMenuItem(tray.hmenu, item.id, MF_BYCOMMAND | (*patch.enabled ? MF_ENABLED : MF_GRAYED));
          }
          if (patch.checked.has_value()) {
            ::CheckMenuItem(tray.hmenu, item.id, MF_BYCOMMAND | (*patch.checked ? MF_CHECKED : MF_UNCHECKED));
          }
        }
#endif
        return;
      }
    }
  }
  throw nve::host::DirectError(NVE_MOD_NOT_FOUND, "menu item id not found");
}

void WinDesktopMenuHost::showContextMenu(NveSurfaceToken, const ContextMenuRequest& req) {
  validate_context_menu_request(req);
#ifdef _WIN32
  HWND target_hwnd = nullptr;
#endif
  {
    std::lock_guard<std::mutex> lock(mu_);
    pending_context_menus_.push_back(req);
#ifdef _WIN32
    if (auto it = windows_.find(req.windowId); it != windows_.end()) target_hwnd = it->second.hwnd;
    if (!target_hwnd) target_hwnd = ::GetActiveWindow();
#endif
  }
#ifdef _WIN32
  if (target_hwnd) {
    (void)::PostMessageW(target_hwnd, kWmNveShowContextMenu, static_cast<WPARAM>(req.requestId), 0);
  }
#endif
}

void WinDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  validate_tray_icon_spec(spec);
  std::lock_guard<std::mutex> lock(mu_);
  const bool existed = trays_.find(spec.trayId) != trays_.end();
  auto& tray = trays_[spec.trayId];
  tray.spec = spec;
#ifdef _WIN32
  HWND hwnd = tray.hwnd ? tray.hwnd : ::GetActiveWindow();
  tray.hwnd = hwnd;
  HICON next_icon = create_hicon_rgba(spec.iconWidth, spec.iconHeight, spec.iconRgba);
  HMENU next_menu = spec.menuItems.empty() ? nullptr : build_hmenu(spec.menuItems, true);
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
  if (hwnd) {
    (void)::Shell_NotifyIconW(existed ? NIM_MODIFY : NIM_ADD, &nid);
  }
  if (tray.hicon) ::DestroyIcon(tray.hicon);
  if (tray.hmenu) ::DestroyMenu(tray.hmenu);
  tray.hicon = next_icon;
  tray.hmenu = next_menu;
#else
  (void)existed;
#endif
}

void WinDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  validate_tray_id(trayId);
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
  if (it->second.hmenu) ::DestroyMenu(it->second.hmenu);
#endif
  trays_.erase(it);
}

bool WinDesktopMenuHost::dispatch_command(uint64_t window_id, uint32_t item_id, MenuEventSource source) {
  NveDirectEventSink sink{};
  NveSurfaceToken surface{};
  {
    std::lock_guard<std::mutex> lock(mu_);
    sink = event_sink_;
    surface = target_surface_;
    auto update_vec = [item_id](std::vector<MenuItemSpec>& items,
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
          if (hmenu) {
            (void)::CheckMenuItem(hmenu, static_cast<UINT>(item.id),
                                  MF_BYCOMMAND | (item.checked ? MF_CHECKED : MF_UNCHECKED));
          }
#endif
        } else if (item.kind == MenuItemKind::Radio) {
          const uint32_t parent_id = item.parentId;
          const uint16_t group = item.radioGroup;
          for (auto& sib : items) {
            if (sib.kind == MenuItemKind::Radio && sib.parentId == parent_id &&
                (group == 0u ? sib.id == item_id : sib.radioGroup == group)) {
              sib.checked = (sib.id == item_id);
#ifdef _WIN32
              if (hmenu) {
                (void)::CheckMenuItem(hmenu, static_cast<UINT>(sib.id),
                                      MF_BYCOMMAND | (sib.checked ? MF_CHECKED : MF_UNCHECKED));
              }
#endif
            }
          }
        }
        return true;
      }
      return false;
    };
    if (auto it = windows_.find(window_id); it != windows_.end()) {
#ifdef _WIN32
      (void)update_vec(it->second.items, it->second.hmenu);
#else
      (void)update_vec(it->second.items, nullptr);
#endif
    } else {
      for (auto& [_, win] : windows_) {
#ifdef _WIN32
        if (update_vec(win.items, win.hmenu)) break;
#else
        if (update_vec(win.items, nullptr)) break;
#endif
      }
    }
    for (auto& [_, tray] : trays_) {
#ifdef _WIN32
      if (update_vec(tray.spec.menuItems, tray.hmenu)) break;
#else
      if (update_vec(tray.spec.menuItems, nullptr)) break;
#endif
    }
  }
  return DesktopMenuHostRegistration::pushMenuAction(sink, surface, source, window_id, item_id) >= 0;
}

bool WinDesktopMenuHost::dispatch_tray_event(uint32_t tray_id, TrayTrigger trigger, float x, float y) {
  NveDirectEventSink sink{};
  NveSurfaceToken surface{};
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (trays_.find(tray_id) == trays_.end()) return false;
    sink = event_sink_;
    surface = target_surface_;
  }
  return DesktopMenuHostRegistration::pushTrayActivated(sink, surface, tray_id, trigger, x, y) >= 0;
}

std::optional<ContextMenuRequest> WinDesktopMenuHost::pop_pending_context_menu() {
  std::lock_guard<std::mutex> lock(mu_);
  if (pending_context_menus_.empty()) return std::nullopt;
  auto req = std::move(pending_context_menus_.front());
  pending_context_menus_.pop_front();
  return req;
}

void WinDesktopMenuHost::notify_context_menu_closed(uint64_t request_id) {
  NveDirectEventSink sink{};
  NveSurfaceToken surface{};
  {
    std::lock_guard<std::mutex> lock(mu_);
    sink = event_sink_;
    surface = target_surface_;
  }
  (void)DesktopMenuHostRegistration::pushContextMenuClosed(sink, surface, request_id);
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
