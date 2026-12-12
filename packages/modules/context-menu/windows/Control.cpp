// Win32 `TrackPopupMenuEx` popup menu realization for `nv.context_menu`.
#include "Internal.hpp"

#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

#include <cmath>
#include <string>
#include <unordered_map>
#include <unordered_set>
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
                      std::unordered_map<UINT, uint32_t>& cmd_to_item, std::vector<uint32_t>& pending_deferred,
                      size_t depth, std::unordered_set<uint32_t>& visited) {
  if (depth > nv::context_menu::kMaxDepth) return;
  for (const auto& it : items) {
    if (it.kind == nv::context_menu::kElementSeparator) {
      ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
    } else if (it.kind == nv::context_menu::kElementDeferred) {
      if (visited.contains(it.id)) continue;
      if (const auto* resolved = deferred.find(it.id)) {
        visited.insert(it.id);
        build_win32_menu(menu, *resolved, deferred, next_cmd, cmd_to_item, pending_deferred, depth + 1u, visited);
        visited.erase(it.id);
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
        build_win32_menu(menu, it.children, deferred, next_cmd, cmd_to_item, pending_deferred, depth + 1u, visited);
        ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
      } else {
        HMENU sub = ::CreatePopupMenu();
        build_win32_menu(sub, it.children, deferred, next_cmd, cmd_to_item, pending_deferred, depth + 1u, visited);
        const std::wstring wide = utf8_to_wide(it.title);
        ::AppendMenuW(menu, MF_POPUP, reinterpret_cast<UINT_PTR>(sub), wide.c_str());
      }
    }
  }
}

}  // namespace

void WinContextMenuComponent::present_popup_logical(nv::win::WinNativeSyncContext& ctx, uint32_t node_id,
                                                    float logical_x, float logical_y) {
  HWND parent = static_cast<HWND>(ctx.parent_hwnd);
  if (parent == nullptr || !::IsWindow(parent)) return;
  const float scale = (ctx.scale > 0.0f) ? ctx.scale : 1.0f;
  POINT pt{static_cast<LONG>(std::lround(logical_x * scale)), static_cast<LONG>(std::lround(logical_y * scale))};
  ::ClientToScreen(parent, &pt);
  present_popup(ctx, node_id, pt.x, pt.y);
}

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
  std::unordered_set<uint32_t> visited;
  if (!it->second.state.spec.title.empty()) {
    const std::wstring hdr = utf8_to_wide(it->second.state.spec.title);
    ::AppendMenuW(menu, MF_STRING | MF_GRAYED | MF_DISABLED, 0, hdr.c_str());
    ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
  }
  build_win32_menu(menu, it->second.state.spec.items, it->second.state.deferred, next_cmd, cmd_to_item,
                   pending_deferred, 0u, visited);

  const auto alive = alive_;
  dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_WILL_OPEN);
  if (!alive->load(std::memory_order_acquire)) {
    ::DestroyMenu(menu);
    return;
  }
  for (const uint32_t def_id : pending_deferred) {
    dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST, def_id);
    if (!alive->load(std::memory_order_acquire)) {
      ::DestroyMenu(menu);
      return;
    }
  }
  dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_DID_OPEN);
  if (!alive->load(std::memory_order_acquire)) {
    ::DestroyMenu(menu);
    return;
  }

  ::SetForegroundWindow(parent);
  const BOOL chosen = ::TrackPopupMenuEx(
      menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON, screen_x, screen_y, parent, nullptr);
  ::DestroyMenu(menu);
  if (!alive->load(std::memory_order_acquire)) return;

  if (chosen != 0) {
    if (const auto cit = cmd_to_item.find(static_cast<UINT>(chosen)); cit != cmd_to_item.end()) {
      dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_ACTION, cit->second);
      if (!alive->load(std::memory_order_acquire)) return;
    }
  }
  dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_WILL_CLOSE);
  if (!alive->load(std::memory_order_acquire)) return;
  dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_DID_CLOSE);
}

bool WinContextMenuComponent::handle_parent_message(nv::win::WinNativeSyncContext& ctx, uint32_t msg, uintptr_t,
                                                    intptr_t lparam, intptr_t* out_result) {
  if (msg != WM_CONTEXTMENU || ctx.parent_hwnd == nullptr) return false;
  host_ = ctx.host;
  HWND parent = static_cast<HWND>(ctx.parent_hwnd);
  const int sx = static_cast<int>(static_cast<short>(LOWORD(lparam)));
  const int sy = static_cast<int>(static_cast<short>(HIWORD(lparam)));

  // Keyboard invocation (`Shift+F10` / `Apps` key sends `(-1, -1)`): resolve focused node or nearest ancestor.
  if (sx == -1 && sy == -1) {
    uint32_t target_id = 0u;
    if (host_ != nullptr) {
      const uint32_t focused = host_->focused_node();
      if (focused != 0u) {
        if (tree_ != nullptr) {
          for (const auto* n = tree_->find(focused); n != nullptr; n = tree_->parent_in_layer(n)) {
            const auto it = entries_.find(n->id);
            if (it != entries_.end() && !it->second.state.effective_disabled() &&
                !it->second.state.spec.items.empty()) {
              target_id = n->id;
              break;
            }
          }
        } else {
          const auto it = entries_.find(focused);
          if (it != entries_.end() && !it->second.state.effective_disabled() &&
              !it->second.state.spec.items.empty()) {
            target_id = focused;
          }
        }
      }
    }
    if (target_id == 0u) return false;
    const auto it = entries_.find(target_id);
    if (it == entries_.end()) return false;
    present_popup_logical(ctx, target_id, it->second.x + 8.0f, it->second.y + 8.0f);
    if (out_result != nullptr) *out_result = 0;
    return true;
  }

  POINT client_pt{sx, sy};
  ::ScreenToClient(parent, &client_pt);
  const float scale = (ctx.scale > 0.0f) ? ctx.scale : 1.0f;
  const float lx = static_cast<float>(client_pt.x) / scale;
  const float ly = static_cast<float>(client_pt.y) / scale;

  // Deterministic z-order hit-testing: prefer visual tree hit-test + ancestor walk, falling back to reverse paint_order_.
  uint32_t hit_id = 0u;
  if (tree_ != nullptr) {
    for (const auto* n = tree_->hit_test(lx, ly); n != nullptr; n = tree_->parent_in_layer(n)) {
      const auto it = entries_.find(n->id);
      if (it != entries_.end() && !it->second.state.effective_disabled() && !it->second.state.spec.items.empty()) {
        hit_id = n->id;
        break;
      }
    }
  }
  if (hit_id == 0u) {
    for (auto rit = paint_order_.rbegin(); rit != paint_order_.rend(); ++rit) {
      const auto it = entries_.find(*rit);
      if (it == entries_.end()) continue;
      const Entry& e = it->second;
      if (e.state.effective_disabled() || e.state.spec.items.empty()) continue;
      if (lx >= e.x && lx <= e.x + e.w && ly >= e.y && ly <= e.y + e.h) {
        hit_id = *rit;
        break;
      }
    }
  }
  if (hit_id == 0u) return false;
  present_popup(ctx, hit_id, sx, sy);
  if (out_result != nullptr) *out_result = 0;
  return true;
}

}  // namespace nv::context_menu_windows

#endif
