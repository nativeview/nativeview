// Internal portable + Win32 helpers for `NveDesktopMenuWin.cpp`.
#pragma once

#include <algorithm>
#include <cstdlib>
#include <cstring>
#include <exception>
#include <functional>
#include <string>
#include <string_view>
#include <tuple>
#include <unordered_map>
#include <vector>

#include <nve/desktop_menu/desktop_menu_common.hpp>
#include "NveDesktopMenuWin.hpp"

#ifdef _WIN32
#include <shellapi.h>
#endif

namespace nve::desktop_menu::win_detail {

using nve::hybrid::MenuItemKind;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;

inline constexpr uint8_t kVirtKey = 0x01u;
inline constexpr uint8_t kVirtShift = 0x04u;
inline constexpr uint8_t kVirtControl = 0x08u;
inline constexpr uint8_t kVirtAlt = 0x10u;

inline uint16_t vk_from_key_upper(const std::string& k) noexcept {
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
  if (k == "UP") return 0x26u;
  if (k == "DOWN") return 0x28u;
  if (k == "LEFT") return 0x25u;
  if (k == "RIGHT") return 0x27u;
  if (k.size() >= 2 && k[0] == 'F') {
    const int fn = std::atoi(k.c_str() + 1);
    if (fn >= 1 && fn <= 24) return static_cast<uint16_t>(0x70u + static_cast<unsigned>(fn - 1));
  }
  return 0u;
}

inline void build_command_id_maps(const std::vector<MenuItemSpec>& items,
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

inline std::vector<WinAccelEntry> build_accel_entries(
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

inline void apply_patch_to_item(MenuItemSpec& item, const MenuItemPatch& patch) {
  if (patch.label.has_value()) item.label = *patch.label;
  if (patch.enabled.has_value()) item.enabled = *patch.enabled;
  if (patch.checked.has_value()) item.checked = *patch.checked;
}

inline bool toggle_menu_item_vec(std::vector<MenuItemSpec>& items, uint32_t item_id,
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
}

#ifdef _WIN32
template <typename Fn>
inline void run_on_win_ui_thread(HWND hwnd, Fn&& fn) {
  if (hwnd != nullptr && ::IsWindow(hwnd)) {
    const DWORD ui_tid = ::GetWindowThreadProcessId(hwnd, nullptr);
    if (ui_tid != 0u && ui_tid != ::GetCurrentThreadId()) {
      std::exception_ptr ex;
      bool executed = false;
      std::function<void()> task = [&] {
        executed = true;
        try {
          fn();
        } catch (...) {
          ex = std::current_exception();
        }
      };
      (void)::SendMessageW(hwnd, kWmNveMenuInvoke, 0, reinterpret_cast<LPARAM>(&task));
      if (ex) std::rethrow_exception(ex);
      if (!executed) {
        throw nve::host::DirectError(
            NVE_MOD_CANCELLED, "Win32 UI window closed before menu operation could execute");
      }
      return;
    }
  }
  fn();
}

inline std::wstring utf8_to_wide(std::string_view sv) {
  if (sv.empty()) return {};
  const int needed = ::MultiByteToWideChar(CP_UTF8, 0, sv.data(), static_cast<int>(sv.size()), nullptr, 0);
  if (needed <= 0) return {};
  std::wstring out(static_cast<size_t>(needed), L'\0');
  (void)::MultiByteToWideChar(CP_UTF8, 0, sv.data(), static_cast<int>(sv.size()), out.data(), needed);
  return out;
}

inline std::wstring format_win32_label(const MenuItemSpec& item) {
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
  std::unordered_map<uint32_t, std::pair<HMENU, UINT>> submenus;
};

inline BuiltHMenu build_hmenu(const std::vector<MenuItemSpec>& items,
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
      out.submenus.emplace(item.id, std::make_pair(parent, pos));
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

/// Updates a submenu item's title/enabled state in-place via `SetMenuItemInfoW` (omitting
/// `MIIM_SUBMENU` so Win32 never destroys `hSubMenu`, unlike destructive `ModifyMenuW`).
inline void patch_hmenu_submenu(HMENU parent, UINT position, const MenuItemSpec& item,
                                const MenuItemPatch& patch) {
  MENUITEMINFOW mii{};
  mii.cbSize = sizeof(MENUITEMINFOW);
  std::wstring wlbl;
  if (patch.label.has_value()) {
    wlbl = utf8_to_wide(escape_mnemonic_ampersand(item.label));
    mii.fMask |= MIIM_STRING;
    mii.dwTypeData = wlbl.data();
  }
  if (patch.enabled.has_value()) {
    mii.fMask |= MIIM_STATE;
    mii.fState = item.enabled ? MFS_ENABLED : MFS_GRAYED;
  }
  if (mii.fMask != 0u) {
    (void)::SetMenuItemInfoW(parent, position, TRUE, &mii);
  }
}

/// Updates a leaf item's label/enabled/checked state atomically via `SetMenuItemInfoW`.
inline void patch_hmenu_leaf(HMENU root, UINT cmd, const MenuItemSpec& item,
                             const MenuItemPatch& patch) {
  MENUITEMINFOW mii{};
  mii.cbSize = sizeof(MENUITEMINFOW);
  std::wstring wlbl;
  if (patch.label.has_value()) {
    wlbl = format_win32_label(item);
    mii.fMask |= MIIM_STRING;
    mii.dwTypeData = wlbl.data();
  }
  if (patch.enabled.has_value() || patch.checked.has_value()) {
    mii.fMask |= MIIM_STATE;
    mii.fState = (item.enabled ? MFS_ENABLED : MFS_GRAYED) |
                 (item.checked ? MFS_CHECKED : MFS_UNCHECKED);
  }
  if (mii.fMask != 0u) {
    (void)::SetMenuItemInfoW(root, cmd, FALSE, &mii);
  }
}

inline HACCEL build_haccel(const std::vector<WinAccelEntry>& entries) {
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

inline HICON create_hicon_rgba(uint32_t w, uint32_t h, const std::vector<uint8_t>& rgba) {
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

/// Builds an ephemeral popup `HMENU`, runs modal `TrackPopupMenuEx`, posts `WM_NULL`, destroys
/// the temporary `HMENU`, and returns the selected 32-bit `item_id` (if any).
inline std::optional<uint32_t> track_ephemeral_popup(HWND hwnd,
                                                     const std::vector<MenuItemSpec>& items,
                                                     POINT screen_pt, bool* out_opened = nullptr) {
  if (out_opened) *out_opened = false;
  std::unordered_map<uint32_t, uint16_t> item_to_cmd;
  std::unordered_map<uint16_t, uint32_t> cmd_to_item;
  build_command_id_maps(items, item_to_cmd, cmd_to_item);
  BuiltHMenu built = build_hmenu(items, item_to_cmd, true);
  if (!built.root) return std::nullopt;
  if (out_opened) *out_opened = true;
  ::SetForegroundWindow(hwnd);
  const BOOL cmd = ::TrackPopupMenuEx(built.root, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                                      screen_pt.x, screen_pt.y, hwnd, nullptr);
  (void)::PostMessageW(hwnd, WM_NULL, 0, 0);
  ::DestroyMenu(built.root);
  if (cmd > 0) {
    if (const auto it = cmd_to_item.find(static_cast<uint16_t>(cmd)); it != cmd_to_item.end()) {
      return it->second;
    }
  }
  return std::nullopt;
}
#endif

}  // namespace nve::desktop_menu::win_detail
