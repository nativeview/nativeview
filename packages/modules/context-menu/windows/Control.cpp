// Win32 `TrackPopupMenuEx` popup menu realization for `nv.context_menu`.
#include "Internal.hpp"

#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

#include <string>
#include <unordered_map>
#include <vector>

namespace nv::context_menu_windows {

namespace {

std::wstring utf8_to_wide(std::string_view utf8) {
  if (utf8.empty()) return {};
  const int needed = ::MultiByteToWideChar(CP_UTF8, 0, utf8.data(), static_cast<int>(utf8.size()), nullptr, 0);
  if (needed <= 0) return {};
  std::wstring out(static_cast<size_t>(needed), L'\0');
  ::MultiByteToWideChar(CP_UTF8, 0, utf8.data(), static_cast<int>(utf8.size()), out.data(), needed);
  return out;
}

void build_win32_menu(HMENU menu, const std::vector<nv::context_menu::MenuItem>& items,
                      const nv::context_menu::DeferredPayload& deferred, UINT& next_cmd,
                      std::unordered_map<UINT, uint32_t>& cmd_to_item,
                      std::vector<uint32_t>& pending_deferred) {
  for (const auto& it : items) {
    if (it.kind == nv::context_menu::kElementSeparator) {
      ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      if (const auto* resolved = deferred.find(it.id)) {
        build_win32_menu(menu, *resolved, deferred, next_cmd, cmd_to_item, pending_deferred);
      } else {
        ::AppendMenuW(menu, MF_STRING | MF_GRAYED | MF_DISABLED, 0, L"Loading\u2026");
        pending_deferred.push_back(it.id);
      }
    } else if (it.kind == nv::context_menu::kElementAction) {
      if (it.is_hidden()) continue;
      UINT flags = MF_STRING;
      if (it.is_disabled()) flags |= MF_GRAYED | MF_DISABLED;
      if (it.state == nv::context_menu::MenuItemState::On) flags |= MF_CHECKED;
      std::string label = it.title;
      if (it.state == nv::context_menu::MenuItemState::Mixed) label = "\u2212 " + label;
      const UINT cmd = next_cmd++;
      cmd_to_item[cmd] = it.id;
      const std::wstring wide = utf8_to_wide(label);
      ::AppendMenuW(menu, flags, cmd, wide.c_str());
    } else if (it.kind == nv::context_menu::kElementSubmenu) {
      if (it.is_display_inline()) {
        ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
        if (!it.title.empty()) {
          const std::wstring wide = utf8_to_wide(it.title);
          ::AppendMenuW(menu, MF_STRING | MF_GRAYED | MF_DISABLED, 0, wide.c_str());
        }
        build_win32_menu(menu, it.children, deferred, next_cmd, cmd_to_item, pending_deferred);
        ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
      } else {
        HMENU sub = ::CreatePopupMenu();
        build_win32_menu(sub, it.children, deferred, next_cmd, cmd_to_item, pending_deferred);
        const std::wstring wide = utf8_to_wide(it.title);
        ::AppendMenuW(menu, MF_POPUP, reinterpret_cast<UINT_PTR>(sub), wide.c_str());
      }
    }
  }
}

}  // namespace

void WinContextMenuComponent::present_popup(nv::win::WinNativeSyncContext& ctx, uint32_t node_id, int screen_x,
                                            int screen_y) {
  const auto it = entries_.find(node_id);
  if (it == entries_.end() || it->second.state.effective_disabled() || it->second.state.spec.items.empty()) return;
  HWND parent = static_cast<HWND>(ctx.parent_hwnd);
  if (parent == nullptr || !::IsWindow(parent)) return;

  HMENU menu = ::CreatePopupMenu();
  if (menu == nullptr) return;

  UINT next_cmd = 1001u;
  std::unordered_map<UINT, uint32_t> cmd_to_item;
  std::vector<uint32_t> pending_deferred;
  if (!it->second.state.spec.title.empty()) {
    const std::wstring hdr = utf8_to_wide(it->second.state.spec.title);
    ::AppendMenuW(menu, MF_STRING | MF_GRAYED | MF_DISABLED, 0, hdr.c_str());
    ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
  }
  build_win32_menu(menu, it->second.state.spec.items, it->second.state.deferred, next_cmd, cmd_to_item,
                   pending_deferred);

  dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_WILL_OPEN);
  for (const uint32_t def_id : pending_deferred) {
    dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST, def_id);
  }
  dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_DID_OPEN);

  ::SetForegroundWindow(parent);
  const BOOL chosen = ::TrackPopupMenuEx(
      menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON, screen_x, screen_y, parent, nullptr);
  ::DestroyMenu(menu);

  if (chosen != 0) {
    if (const auto cit = cmd_to_item.find(static_cast<UINT>(chosen)); cit != cmd_to_item.end()) {
      dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_ACTION, cit->second);
    }
  }
  dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_WILL_CLOSE);
  dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_DID_CLOSE);
}

bool WinContextMenuComponent::handle_parent_message(nv::win::WinNativeSyncContext& ctx, uint32_t msg,
                                                    uintptr_t, intptr_t lparam, intptr_t* out_result) {
  if (msg != WM_CONTEXTMENU || ctx.parent_hwnd == nullptr) return false;
  HWND parent = static_cast<HWND>(ctx.parent_hwnd);
  int sx = static_cast<int>(static_cast<short>(LOWORD(lparam)));
  int sy = static_cast<int>(static_cast<short>(HIWORD(lparam)));
  POINT client_pt{sx, sy};
  if (sx == -1 && sy == -1) {
    client_pt = {8, 8};
    ::ClientToScreen(parent, &client_pt);
    sx = client_pt.x;
    sy = client_pt.y;
  } else {
    ::ScreenToClient(parent, &client_pt);
  }
  const float scale = (ctx.scale > 0.0f) ? ctx.scale : 1.0f;
  const float lx = static_cast<float>(client_pt.x) / scale;
  const float ly = static_cast<float>(client_pt.y) / scale;

  for (const auto& [nid, e] : entries_) {
    if (e.state.effective_disabled() || e.state.spec.items.empty()) continue;
    if (lx >= e.x && lx <= e.x + e.w && ly >= e.y && ly <= e.y + e.h) {
      present_popup(ctx, nid, sx, sy);
      if (out_result != nullptr) *out_result = 0;
      return true;
    }
  }
  return false;
}

}  // namespace nv::context_menu_windows

#endif
