// Win32 `TrackPopupMenuEx` popup menu realization, `MenuAccessory` layered/child popups, and
// programmatic `EndMenu()` dismissal for `nv.context_menu`.
#include "Internal.hpp"

#if defined(_WIN32)

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#include <commctrl.h>

#include <algorithm>
#include <cmath>
#include <mutex>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace nv::context_menu_windows {

namespace {

constexpr wchar_t kAccessoryPopupClass[] = L"NvContextMenuAccessoryPopup";
constexpr UINT_PTR kAccessoryAnimTimerId = 1u;

struct AccessoryPopupData {
  HWND host_hwnd = nullptr;
  nv::context_menu::AccessoryTransition transition = nv::context_menu::AccessoryTransition::None;
  ULONGLONG start_tick_ms = 0u;
  DWORD duration_ms = 180u;
  int start_x = 0, start_y = 0, target_x = 0, target_y = 0;
  bool animated = false;
};

LRESULT CALLBACK accessory_popup_wnd_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam) {
  if (msg == WM_NCCREATE) {
    if (const auto* cs = reinterpret_cast<const CREATESTRUCTW*>(lparam)) {
      ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(cs->lpCreateParams));
    }
    return ::DefWindowProcW(hwnd, msg, wparam, lparam);
  }
  auto* data = reinterpret_cast<AccessoryPopupData*>(::GetWindowLongPtrW(hwnd, GWLP_USERDATA));
  if (msg == WM_NCDESTROY) {
    ::KillTimer(hwnd, kAccessoryAnimTimerId); delete data;
    ::SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    return ::DefWindowProcW(hwnd, msg, wparam, lparam);
  }
  if (msg == WM_TIMER && wparam == kAccessoryAnimTimerId && data != nullptr && data->animated) {
    const ULONGLONG now = ::GetTickCount64();
    if (now < data->start_tick_ms) { ::SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA); return 0; }
    const double t = std::clamp(static_cast<double>(now - data->start_tick_ms) / static_cast<double>(std::max<DWORD>(1u, data->duration_ms)), 0.0, 1.0);
    const double inv = 1.0 - t, eased = 1.0 - inv * inv * inv;
    ::SetLayeredWindowAttributes(hwnd, 0, static_cast<BYTE>(std::clamp<int>(static_cast<int>(std::lround(eased * 255.0)), 0, 255)), LWA_ALPHA);
    if (data->start_x != data->target_x || data->start_y != data->target_y) {
      ::SetWindowPos(hwnd, nullptr, data->start_x + static_cast<int>(std::lround((data->target_x - data->start_x) * eased)),
                     data->start_y + static_cast<int>(std::lround((data->target_y - data->start_y) * eased)),
                     0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    if (t >= 1.0) ::KillTimer(hwnd, kAccessoryAnimTimerId);
    return 0;
  }
  if (msg == WM_MOUSEACTIVATE) return MA_NOACTIVATE;
  if (msg == WM_COMMAND || msg == WM_NOTIFY) {
    HWND host_hwnd = (data != nullptr && data->host_hwnd != nullptr && ::IsWindow(data->host_hwnd)) ? data->host_hwnd : ::GetWindow(hwnd, GW_OWNER);
    if (host_hwnd != nullptr && ::IsWindow(host_hwnd)) return ::SendMessageW(host_hwnd, msg, wparam, lparam);
  }
  return ::DefWindowProcW(hwnd, msg, wparam, lparam);
}

bool ensure_accessory_popup_class() {
  static std::once_flag once; static bool registered = false;
  std::call_once(once, [] {
    WNDCLASSEXW wc{}; wc.cbSize = sizeof(wc); wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = &accessory_popup_wnd_proc; wc.hInstance = ::GetModuleHandleW(nullptr);
    wc.hCursor = ::LoadCursorW(nullptr, MAKEINTRESOURCEW(32512)); wc.lpszClassName = kAccessoryPopupClass;
    registered = (::RegisterClassExW(&wc) != 0u) || (::GetLastError() == ERROR_CLASS_ALREADY_EXISTS);
  });
  return registered;
}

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
    if (it.kind == nv::context_menu::kElementSeparator) { ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr); }
    else if (it.kind == nv::context_menu::kElementDeferred) {
      if (visited.contains(it.id)) continue;
      if (const auto* resolved = deferred.find(it.id)) {
        visited.insert(it.id);
        build_win32_menu(menu, *resolved, deferred, next_cmd, cmd_to_item, pending_deferred, depth + 1u, visited);
        visited.erase(it.id);
      } else { ::AppendMenuW(menu, MF_STRING | MF_GRAYED | MF_DISABLED, 0, L"Loading\u2026"); pending_deferred.push_back(it.id); }
    } else if (it.kind == nv::context_menu::kElementAction) {
      if (it.is_hidden()) continue;
      UINT flags = MF_STRING | (it.is_disabled() ? (MF_GRAYED | MF_DISABLED) : 0u) | (it.state == nv::context_menu::MenuItemState::On ? MF_CHECKED : 0u);
      std::string label = (it.state == nv::context_menu::MenuItemState::Mixed) ? ("\u2212 " + it.title) : it.title;
      const UINT cmd = next_cmd++; cmd_to_item[cmd] = it.id;
      ::AppendMenuW(menu, flags, cmd, utf8_to_wide(label).c_str());
    } else if (it.kind == nv::context_menu::kElementSubmenu) {
      if (it.is_display_inline()) {
        ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
        if (!it.title.empty()) ::AppendMenuW(menu, MF_STRING | MF_GRAYED | MF_DISABLED, 0, utf8_to_wide(it.title).c_str());
        build_win32_menu(menu, it.children, deferred, next_cmd, cmd_to_item, pending_deferred, depth + 1u, visited);
        ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
      } else {
        HMENU sub = ::CreatePopupMenu();
        build_win32_menu(sub, it.children, deferred, next_cmd, cmd_to_item, pending_deferred, depth + 1u, visited);
        ::AppendMenuW(menu, MF_POPUP, reinterpret_cast<UINT_PTR>(sub), utf8_to_wide(it.title).c_str());
      }
    }
  }
}

}  // namespace

void WinContextMenuComponent::dismiss_accessories() noexcept {
  for (auto rit = active_accessories_.rbegin(); rit != active_accessories_.rend(); ++rit) {
    MountedAccessory& m = *rit;
    HWND child = static_cast<HWND>(m.child_hwnd), orig_parent = static_cast<HWND>(m.orig_parent_hwnd), popup = static_cast<HWND>(m.popup_hwnd);
    if (child != nullptr && ::IsWindow(child)) {
      if (orig_parent != nullptr && ::IsWindow(orig_parent)) {
        ::SetParent(child, orig_parent);
        ::SetWindowPos(child, nullptr, m.orig_x, m.orig_y, m.orig_w, m.orig_h, SWP_NOZORDER | SWP_NOACTIVATE);
      }
      ::ShowWindow(child, m.orig_visible ? SW_SHOWNA : SW_HIDE);
    }
    if (popup != nullptr && ::IsWindow(popup)) ::DestroyWindow(popup);
  }
  active_accessories_.clear();
}

void WinContextMenuComponent::dismiss_active_menu() noexcept {
  dismiss_accessories();
  if (active_menu_node_id_ != 0u) { active_menu_node_id_ = 0u; (void)::EndMenu(); }
}

void WinContextMenuComponent::present_accessories(nv::win::WinNativeSyncContext& ctx, uint32_t node_id, int screen_x,
                                                  int screen_y) {
  dismiss_accessories();
  const auto it = entries_.find(node_id);
  if (it == entries_.end() || it->second.state.spec.accessories.empty() || tree_ == nullptr) return;
  HWND parent = static_cast<HWND>(ctx.parent_hwnd);
  if (parent == nullptr || !::IsWindow(parent)) return;
  const float scale = (ctx.scale > 0.0f) ? ctx.scale : 1.0f;
  const Entry& e = it->second;
  std::vector<nv::context_menu::MenuAccessory> valid;
  std::vector<HWND> children;
  std::vector<nv::context_menu::AccessorySize> sizes;
  std::unordered_set<HWND> seen;
  for (const auto& acc : e.state.spec.accessories) {
    const auto* acc_node = tree_->find(acc.node_id);
    if (acc_node == nullptr) continue;
    HWND child = static_cast<HWND>(acc_node->native_view.hwnd);
    if (child == nullptr || !::IsWindow(child) || child == parent || ::IsChild(child, parent) || !seen.insert(child).second) continue;
    float w = acc_node->local.width * scale, h = acc_node->local.height * scale;
    if (RECT cr{}; !(w > 0.0f && h > 0.0f) && ::GetWindowRect(child, &cr)) { w = static_cast<float>(cr.right - cr.left); h = static_cast<float>(cr.bottom - cr.top); }
    valid.push_back(acc); children.push_back(child); sizes.push_back(nv::context_menu::AccessorySize{w, h});
  }
  if (valid.empty() || !ensure_accessory_popup_class()) return;
  POINT anchor_tl{static_cast<LONG>(std::lround(e.x * scale)), static_cast<LONG>(std::lround(e.y * scale))};
  ::ClientToScreen(parent, &anchor_tl);
  const nv::context_menu::AccessoryRect preview_rect{static_cast<float>(anchor_tl.x), static_cast<float>(anchor_tl.y), std::max(1.0f, e.w * scale), std::max(1.0f, e.h * scale)};
  const nv::context_menu::AccessoryRect menu_rect{static_cast<float>(screen_x), static_cast<float>(screen_y),
      nv::context_menu::policy_min_width_px() * scale, nv::context_menu::estimate_menu_height_px(e.state.spec.items, e.state.spec.title) * scale};
  nv::context_menu::AccessoryRect viewport{};
  MONITORINFO mi{}; mi.cbSize = sizeof(mi);
  if (HMONITOR mon = ::MonitorFromPoint(POINT{screen_x, screen_y}, MONITOR_DEFAULTTONEAREST); mon != nullptr && ::GetMonitorInfoW(mon, &mi)) {
    viewport = {static_cast<float>(mi.rcWork.left), static_cast<float>(mi.rcWork.top),
                static_cast<float>(mi.rcWork.right - mi.rcWork.left), static_cast<float>(mi.rcWork.bottom - mi.rcWork.top)};
  }
  const auto rects = nv::context_menu::compute_accessory_rects(valid, sizes, preview_rect, menu_rect, viewport, nv::context_menu::policy_viewport_margin_px(), e.state.rtl, scale);
  HINSTANCE hinst = ::GetModuleHandleW(nullptr);
  for (size_t i = 0u; i < valid.size(); ++i) {
    const auto &acc = valid[i]; HWND child = children[i], orig_parent = ::GetParent(child); const auto& r = rects[i];
    MountedAccessory m{acc.node_id, acc.interactive, nullptr, child, orig_parent, 0, 0, 0, 0, ::IsWindowVisible(child) != FALSE};
    if (RECT orig_rc{}; ::GetWindowRect(child, &orig_rc)) {
      if (orig_parent != nullptr) ::MapWindowPoints(nullptr, orig_parent, reinterpret_cast<LPPOINT>(&orig_rc), 2);
      m.orig_x = orig_rc.left; m.orig_y = orig_rc.top; m.orig_w = orig_rc.right - orig_rc.left; m.orig_h = orig_rc.bottom - orig_rc.top;
    }
    const bool animated = acc.transition != nv::context_menu::AccessoryTransition::None;
    DWORD ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | (acc.interactive ? 0u : WS_EX_TRANSPARENT) | (animated ? WS_EX_LAYERED : 0u);
    const int px = static_cast<int>(std::lround(r.x)), py = static_cast<int>(std::lround(r.y));
    const int pw = std::max(1, static_cast<int>(std::lround(r.width))), ph = std::max(1, static_cast<int>(std::lround(r.height)));
    int start_x = px, start_y = py;
    if (animated) {
      const auto& target_rect = (acc.location == nv::context_menu::AccessoryLocation::Preview && !preview_rect.empty()) ? preview_rect : menu_rect;
      const auto edge = nv::context_menu::resolve_accessory_edge(acc.edge, target_rect, viewport, nv::context_menu::policy_viewport_margin_px(), scale);
      const int slide_px = std::max(1, static_cast<int>(std::lround(10.0f * scale)));
      if (acc.transition == nv::context_menu::AccessoryTransition::Slide) {
        if (edge == nv::context_menu::AccessoryEdge::Bottom) start_y -= slide_px;
        else if (edge == nv::context_menu::AccessoryEdge::Leading) start_x += e.state.rtl ? -slide_px : slide_px;
        else if (edge == nv::context_menu::AccessoryEdge::Trailing) start_x += e.state.rtl ? slide_px : -slide_px;
        else start_y += slide_px;
      } else if (acc.transition == nv::context_menu::AccessoryTransition::FadeScale) start_y += std::max(1, static_cast<int>(std::lround(4.0f * scale)));
    }
    const uint32_t delay_ms = std::min<uint32_t>(acc.transition_delay_ms, nv::context_menu::kMaxTransitionDelayMs);
    auto* popup_data = new AccessoryPopupData{parent, acc.transition, ::GetTickCount64() + static_cast<ULONGLONG>(delay_ms),
                                              (acc.transition == nv::context_menu::AccessoryTransition::Fade) ? 180u : 200u, start_x, start_y, px, py, animated};
    HWND popup = ::CreateWindowExW(ex_style, kAccessoryPopupClass, L"", WS_POPUP | WS_CLIPSIBLINGS | WS_CLIPCHILDREN, start_x, start_y, pw, ph, parent, nullptr, hinst, popup_data);
    if (popup == nullptr) { delete popup_data; continue; }
    ::SetParent(child, popup); ::SetWindowPos(child, nullptr, 0, 0, pw, ph, SWP_NOZORDER | SWP_NOACTIVATE); ::ShowWindow(child, SW_SHOWNA);
    if (animated) { ::SetLayeredWindowAttributes(popup, 0, 0, LWA_ALPHA); ::ShowWindow(popup, SW_SHOWNOACTIVATE); ::SetTimer(popup, kAccessoryAnimTimerId, 16u, nullptr); }
    else ::ShowWindow(popup, SW_SHOWNOACTIVATE);
    m.popup_hwnd = popup; active_accessories_.push_back(m);
  }
}

namespace {

constexpr UINT_PTR kParentSubclassId = 0x4E56434Du;  // "NVCM"
thread_local WinContextMenuComponent* g_active_scrub_owner = nullptr;

LRESULT CALLBACK parent_subclass_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp, UINT_PTR uid, DWORD_PTR ref) {
  auto* self = reinterpret_cast<WinContextMenuComponent*>(ref);
  if (msg == WM_NCDESTROY) {
    ::RemoveWindowSubclass(hwnd, &parent_subclass_proc, uid);
    if (self != nullptr) self->clear_subclassed_hwnd(hwnd);
    return ::DefSubclassProc(hwnd, msg, wp, lp);
  }
  if (self != nullptr && (msg == WM_RBUTTONDOWN || msg == WM_CONTEXTMENU)) {
    nv::win::WinNativeSyncContext ctx{hwnd, self->host_ptr(), self->active_scale()};
    intptr_t res = 0;
    if (self->handle_parent_message(ctx, msg, static_cast<uintptr_t>(wp), static_cast<intptr_t>(lp), &res)) {
      return static_cast<LRESULT>(res);
    }
  }
  return ::DefSubclassProc(hwnd, msg, wp, lp);
}

LRESULT CALLBACK menu_scrub_filter_proc(int code, WPARAM wp, LPARAM lp) {
  auto* owner = g_active_scrub_owner;
  if (code == MSGF_MENU && owner != nullptr && lp != 0) {
    const auto* msg = reinterpret_cast<const MSG*>(lp);
    if (owner->handle_menu_filter_message(msg->message, msg->wParam, msg->pt.x, msg->pt.y)) return 1;
  }
  return ::CallNextHookEx(nullptr, code, wp, lp);
}

struct ScrubHookGuard {
  WinContextMenuComponent* owner_ = nullptr;
  WinContextMenuComponent* prev_owner = nullptr;
  HHOOK hook = nullptr;
  ScrubHookGuard(WinContextMenuComponent* owner, bool enable) {
    if (!enable || owner == nullptr) return;
    hook = ::SetWindowsHookExW(WH_MSGFILTER, &menu_scrub_filter_proc, nullptr, ::GetCurrentThreadId());
    if (hook != nullptr) { owner_ = owner; prev_owner = g_active_scrub_owner; g_active_scrub_owner = owner; }
  }
  ~ScrubHookGuard() {
    if (hook != nullptr) {
      ::UnhookWindowsHookEx(hook);
      if (g_active_scrub_owner == owner_) g_active_scrub_owner = prev_owner;
    }
  }
};

uint32_t pick_accessory_child(const nv::win::NvWinVisualTree& tree, uint32_t id, float lx, float ly) noexcept {
  const auto* n = tree.find(id);
  if (n == nullptr || n->display_none || n->pointer_events_none) return 0u;
  if (lx < 0.0f || ly < 0.0f || lx > n->local.width || ly > n->local.height) return 0u;
  for (auto it = n->children.rbegin(); it != n->children.rend(); ++it) {
    const auto* c = tree.find(*it);
    if (c == nullptr) continue;
    const float cx = lx + n->scroll_x - c->local.x, cy = ly + n->scroll_y - c->local.y;
    if (const uint32_t hit = pick_accessory_child(tree, c->id, cx, cy); hit != 0u) return hit;
  }
  return (n->interaction.events != 0u || n->native_view.hwnd != nullptr) ? n->id : 0u;
}

}  // namespace

void WinContextMenuComponent::install_parent_subclass(void* parent_hwnd) noexcept {
  if (subclassed_hwnd_ == parent_hwnd) return;
  remove_parent_subclass();
  HWND hwnd = static_cast<HWND>(parent_hwnd);
  if (hwnd != nullptr && ::IsWindow(hwnd) &&
      ::SetWindowSubclass(hwnd, &parent_subclass_proc, kParentSubclassId, reinterpret_cast<DWORD_PTR>(this))) {
    subclassed_hwnd_ = parent_hwnd;
  }
}

void WinContextMenuComponent::remove_parent_subclass() noexcept {
  HWND hwnd = static_cast<HWND>(subclassed_hwnd_);
  subclassed_hwnd_ = nullptr;
  if (hwnd != nullptr && ::IsWindow(hwnd)) (void)::RemoveWindowSubclass(hwnd, &parent_subclass_proc, kParentSubclassId);
}

void WinContextMenuComponent::clear_active_scrub_owner() noexcept {
  if (g_active_scrub_owner == this) g_active_scrub_owner = nullptr;
}

uint32_t WinContextMenuComponent::hit_test_menu_target(float lx, float ly) const noexcept {
  if (tree_ != nullptr) {
    for (const auto* n = tree_->hit_test(lx, ly); n != nullptr; n = tree_->parent_in_layer(n)) {
      const auto it = entries_.find(n->id);
      if (it != entries_.end() && !it->second.state.effective_disabled() && !it->second.state.spec.items.empty()) return n->id;
    }
  }
  for (auto rit = paint_order_.rbegin(); rit != paint_order_.rend(); ++rit) {
    const auto it = entries_.find(*rit);
    if (it == entries_.end()) continue;
    const Entry& e = it->second;
    if (!e.state.effective_disabled() && !e.state.spec.items.empty() && lx >= e.x && lx <= e.x + e.w && ly >= e.y && ly <= e.y + e.h) return *rit;
  }
  return 0u;
}

uint32_t WinContextMenuComponent::accessory_node_at_screen(int screen_x, int screen_y) const noexcept {
  const POINT pt{screen_x, screen_y};
  const float scale = active_scale_ > 0.0f ? active_scale_ : 1.0f;
  for (auto rit = active_accessories_.rbegin(); rit != active_accessories_.rend(); ++rit) {
    if (!rit->interactive || rit->popup_hwnd == nullptr) continue;
    HWND pop = static_cast<HWND>(rit->popup_hwnd);
    RECT rc{};
    if (!::IsWindow(pop) || !::GetWindowRect(pop, &rc) || !::PtInRect(&rc, pt)) continue;
    if (tree_ != nullptr && rit->node_id != 0u) {
      POINT local = pt;
      ::ScreenToClient(pop, &local);
      if (const uint32_t child = pick_accessory_child(*tree_, rit->node_id, static_cast<float>(local.x) / scale, static_cast<float>(local.y) / scale); child != 0u) return child;
    }
    if (rit->node_id != 0u) return rit->node_id;
  }
  return 0u;
}

uint32_t WinContextMenuComponent::dispatch_scrub(NvInteractionEvent kind, int screen_x, int screen_y, uint32_t node) {
  if (host_ == nullptr || !alive_->load(std::memory_order_acquire)) return 0u;
  const auto alive = alive_;
  POINT pt{screen_x, screen_y};
  HWND parent = static_cast<HWND>(active_parent_hwnd_);
  if (parent != nullptr && ::IsWindow(parent)) ::ScreenToClient(parent, &pt);
  const float scale = active_scale_ > 0.0f ? active_scale_ : 1.0f;
  const uint32_t outcome = host_->session().dispatch_pointer_scrub(
      kind, static_cast<float>(pt.x) / scale, static_cast<float>(pt.y) / scale, 1u, NV_POINTER_TYPE_MOUSE, node);
  if (alive->load(std::memory_order_acquire)) (void)host_->pump();
  return outcome;
}

bool WinContextMenuComponent::handle_menu_filter_message(uint32_t msg, uintptr_t wp, int sx, int sy) {
  if (!scrub_active_ || !alive_->load(std::memory_order_acquire)) return false;
  const auto alive = alive_;
  if (msg == WM_MOUSEMOVE) {
    (void)dispatch_scrub(NV_INTERACTION_EVENT_POINTER_MOVE, sx, sy, accessory_node_at_screen(sx, sy));
    return false;
  }
  if (msg == WM_RBUTTONUP || msg == WM_LBUTTONUP) {
    const uint32_t node = accessory_node_at_screen(sx, sy);
    scrub_active_ = false;
    const uint32_t out = dispatch_scrub(NV_INTERACTION_EVENT_POINTER_UP, sx, sy, node);
    if (alive->load(std::memory_order_acquire) && (out & NV_POINTER_OUTCOME_PRESSED) != 0u) { (void)::EndMenu(); return true; }
    return false;
  }
  if (msg == WM_CANCELMODE || (msg == WM_KEYDOWN && wp == VK_ESCAPE)) {
    scrub_active_ = false;
    (void)dispatch_scrub(NV_INTERACTION_EVENT_POINTER_CANCEL, sx, sy, 0u);
  }
  return false;
}

void WinContextMenuComponent::present_popup_logical(nv::win::WinNativeSyncContext& ctx, uint32_t node_id,
                                                    float logical_x, float logical_y) {
  HWND parent = static_cast<HWND>(ctx.parent_hwnd);
  if (parent == nullptr || !::IsWindow(parent)) return;
  const float scale = (ctx.scale > 0.0f) ? ctx.scale : 1.0f;
  POINT pt{static_cast<LONG>(std::lround(logical_x * scale)), static_cast<LONG>(std::lround(logical_y * scale))};
  ::ClientToScreen(parent, &pt);
  present_popup(ctx, node_id, pt.x, pt.y, false);
}

void WinContextMenuComponent::present_popup(nv::win::WinNativeSyncContext& ctx, uint32_t node_id, int screen_x,
                                            int screen_y, bool scrub_from_hold) {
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
  active_parent_hwnd_ = parent;
  if (ctx.scale > 0.0f) active_scale_ = ctx.scale;
  dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_WILL_OPEN);
  if (!alive->load(std::memory_order_acquire)) { ::DestroyMenu(menu); return; }
  for (const uint32_t def_id : pending_deferred) {
    dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_DEFERRED_REQUEST, def_id);
    if (!alive->load(std::memory_order_acquire)) { ::DestroyMenu(menu); return; }
  }
  dispatch_event(node_id, NV_CONTEXT_MENU_EVENT_DID_OPEN);
  if (!alive->load(std::memory_order_acquire)) { ::DestroyMenu(menu); return; }

  active_menu_node_id_ = node_id;
  present_accessories(ctx, node_id, screen_x, screen_y);

  const bool enable_scrub = scrub_from_hold && !active_accessories_.empty();
  scrub_active_ = enable_scrub;
  if (enable_scrub) {
    (void)dispatch_scrub(NV_INTERACTION_EVENT_POINTER_DOWN, screen_x, screen_y, 0u);
    if (!alive->load(std::memory_order_acquire)) { ::DestroyMenu(menu); return; }
  }
  const ScrubHookGuard hook_guard(this, enable_scrub);

  ::SetForegroundWindow(parent);
  const BOOL chosen = ::TrackPopupMenuEx(
      menu, TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON, screen_x, screen_y, parent, nullptr);
  ::DestroyMenu(menu);
  if (!alive->load(std::memory_order_acquire)) return;
  if (scrub_active_) { scrub_active_ = false; (void)dispatch_scrub(NV_INTERACTION_EVENT_POINTER_CANCEL, screen_x, screen_y, 0u); }
  dismiss_accessories();
  if (active_menu_node_id_ == node_id) active_menu_node_id_ = 0u;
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
  if (ctx.parent_hwnd == nullptr) return false;
  host_ = ctx.host;
  HWND parent = static_cast<HWND>(ctx.parent_hwnd);
  const float scale = (ctx.scale > 0.0f) ? ctx.scale : 1.0f;
  active_scale_ = scale;
  auto finish = [&]() { if (out_result != nullptr) *out_result = 0; return true; };

  if (msg == WM_RBUTTONDOWN) {
    const int cx = static_cast<int>(static_cast<short>(LOWORD(lparam))), cy = static_cast<int>(static_cast<short>(HIWORD(lparam)));
    const uint32_t hit_id = hit_test_menu_target(static_cast<float>(cx) / scale, static_cast<float>(cy) / scale);
    if (hit_id == 0u) return false;
    POINT spt{cx, cy};
    ::ClientToScreen(parent, &spt);
    suppress_next_contextmenu_ = true;
    suppress_contextmenu_until_ms_ = ::GetTickCount64() + 250u;
    const auto alive = alive_;
    present_popup(ctx, hit_id, spt.x, spt.y, true);
    if (alive->load(std::memory_order_acquire)) suppress_contextmenu_until_ms_ = ::GetTickCount64() + 250u;
    return finish();
  }
  if (msg != WM_CONTEXTMENU) return false;
  const int sx = static_cast<int>(static_cast<short>(LOWORD(lparam))), sy = static_cast<int>(static_cast<short>(HIWORD(lparam)));
  if (sx == -1 && sy == -1) {
    uint32_t target_id = 0u;
    if (host_ != nullptr) {
      const uint32_t focused = host_->focused_node();
      auto usable = [&](uint32_t id) {
        const auto it = entries_.find(id);
        return it != entries_.end() && !it->second.state.effective_disabled() && !it->second.state.spec.items.empty();
      };
      if (focused != 0u && tree_ != nullptr) {
        for (const auto* n = tree_->find(focused); n != nullptr; n = tree_->parent_in_layer(n)) {
          if (usable(n->id)) { target_id = n->id; break; }
        }
      } else if (focused != 0u && usable(focused)) target_id = focused;
    }
    const auto it = entries_.find(target_id);
    if (target_id == 0u || it == entries_.end()) return false;
    present_popup_logical(ctx, target_id, it->second.x + 8.0f, it->second.y + 8.0f);
    return finish();
  }
  if (suppress_next_contextmenu_) {
    const bool suppress = ::GetTickCount64() <= suppress_contextmenu_until_ms_;
    suppress_next_contextmenu_ = false;
    if (suppress) return finish();
  }
  POINT client_pt{sx, sy};
  ::ScreenToClient(parent, &client_pt);
  const uint32_t hit_id = hit_test_menu_target(static_cast<float>(client_pt.x) / scale, static_cast<float>(client_pt.y) / scale);
  if (hit_id == 0u) return false;
  present_popup(ctx, hit_id, sx, sy, false);
  return finish();
}

}  // namespace nv::context_menu_windows

#endif
