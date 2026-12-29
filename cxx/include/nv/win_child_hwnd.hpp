// Shared header-only Win32 child-HWND lifecycle, DPI scaling, focus, message routing, and clipped
// placement helpers for desktop `WinNativeViewComponent` leaves (`text-input`, `button`, `toggle`, `progress`).
#pragma once

#include <nv/host/component_registry.hpp>
#include <nv/host/scene_reader.hpp>
#include <nv/windows/component.hpp>
#include <nv/paint_helpers.hpp>

#include <cstdint>
#include <span>
#include <type_traits>

#if defined(_WIN32)

#include <nv/host/session.hpp>

#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <commctrl.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <memory>
#include <optional>
#include <string>
#include <utility>

#endif

namespace nv::win_child {

/// Portable entry-map helpers shared by `WinNativeViewComponent` leaves.
template <class Map>
inline void mount_entries(Map& entries, std::span<host::MountItem<nv::win::WinNativeViewHandle>> items) {
  for (auto& it : items) {
    entries[it.id];
    *it.handle = nv::win::WinNativeViewHandle{nullptr};
  }
}

template <class Map, class Owner>
inline void erase_entry(Map& entries, uint32_t id, Owner& owner) {
  const auto it = entries.find(id);
  if (it == entries.end()) return;
#if defined(_WIN32)
  owner.destroy_hwnd(it->second);
#else
  (void)owner;
#endif
  entries.erase(it);
}

/// Shared `sync_batch` body for `WinNativeViewComponent` control leaves (with optional options cache).
template <class Owner, class Map, class ResolveFn, class OptionsCache = std::nullptr_t>
inline void sync_control_batch(nv::win::WinNativeSyncContext& ctx, const host::SceneReader& scene,
                               const host::SceneTables& tables, const host::TableReader& table,
                               std::span<const host::SyncItem<nv::win::WinNativeViewHandle>> items,
                               std::span<const uint32_t> detached_owners, nv::win::NvWinHost*& host_slot,
                               Map& entries, Owner& owner, ResolveFn resolve_fn,
                               OptionsCache options_cache = nullptr) {
  host_slot = ctx.host;
  for (const uint32_t id : detached_owners) {
    if constexpr (!std::is_same_v<OptionsCache, std::nullptr_t>) options_cache->erase(id);
    erase_entry(entries, id, owner);
  }
  for (const auto& it : items) {
    auto& e = entries[it.id];
    if constexpr (!std::is_same_v<OptionsCache, std::nullptr_t>) {
      (void)resolve_fn(scene, tables, table, it.index, options_cache->find(it.id), e.state);
    } else if constexpr (std::is_invocable_v<ResolveFn&, const host::SceneReader&, const host::SceneTables&,
                                             const host::TableReader&, uint32_t, decltype(e.state)&>) {
      (void)resolve_fn(scene, tables, table, it.index, e.state);
    } else {
      (void)resolve_fn(scene, tables, table, it.index, e.state, false);
    }
  }
}

template <class Map>
[[nodiscard]] inline auto state_for_node(const Map& entries, uint32_t node_id) noexcept
    -> const decltype(entries.begin()->second.state)* {
  const auto it = entries.find(node_id);
  return it != entries.end() ? &it->second.state : nullptr;
}

/// The state of the mounted entry for `node_id` when its HWND control owns primary pointer
/// handling (`host::leaf_owns_native_pointer`), else `nullptr`.
template <class Map>
[[nodiscard]] inline auto pointer_owner_state(const Map& entries, uint32_t node_id,
                                              const nv::win::WinNativeViewHandle& handle) noexcept
    -> decltype(state_for_node(entries, node_id)) {
  if (handle.hwnd == nullptr) return nullptr;
  const auto* s = state_for_node(entries, node_id);
  return s != nullptr && host::leaf_owns_native_pointer(s->defer_to_children(), *s) ? s : nullptr;
}

/// True when `node_id` owns primary pointer handling and its range is non-degenerate (`slider`, `stepper`).
template <class Map>
[[nodiscard]] inline bool owns_non_degenerate_pointer(const Map& entries, uint32_t node_id,
                                                      const nv::win::WinNativeViewHandle& handle) noexcept {
  const auto* s = pointer_owner_state(entries, node_id, handle);
  return s != nullptr && !s->has_degenerate_range();
}

#if defined(_WIN32)

/// Tracks last-applied Win32 child-HWND bounds and clip region to avoid redundant `SetWindowPos`
/// / `SetWindowRgn` calls across frames.
struct PlacementState {
  bool visible = false;
  bool clipped = false;
  RECT placed{};
  RECT region{};

  void reset() noexcept {
    visible = false;
    clipped = false;
    placed = RECT{};
    region = RECT{};
  }
};

/// Key identifying a cached Win32 GDI `HFONT` for a native child control.
struct FontKey {
  std::string family;
  LONG height = 0;
  uint16_t weight = 0u;
  bool valid = false;
  friend bool operator==(const FontKey&, const FontKey&) noexcept = default;
};

/// Scoped re-entrancy / programmatic-sync guard for Win32 control message handlers.
struct BusyGuard {
  bool& flag;
  bool prev;
  explicit BusyGuard(bool& f) noexcept : flag(f), prev(std::exchange(f, true)) {}
  ~BusyGuard() { flag = prev; }
};

[[nodiscard]] inline COLORREF to_colorref(host::Rgba c) noexcept { return RGB(c.r(), c.g(), c.b()); }

[[nodiscard]] inline LONG dip_to_px(float dip, float scale) noexcept {
  const float v = std::round(dip * scale);
  return std::isfinite(v) ? static_cast<LONG>(std::clamp(v, -1.0e6f, 1.0e6f)) : 0;
}

[[nodiscard]] inline bool focus_hwnd(void* raw_hwnd) noexcept {
  auto* hwnd = static_cast<HWND>(raw_hwnd);
  if (hwnd != nullptr && ::IsWindow(hwnd)) {
    ::SetFocus(hwnd);
    return true;
  }
  return false;
}

template <class Map>
[[nodiscard]] inline HWND hwnd_for_node(const Map& entries, uint32_t node_id) noexcept {
  const auto it = entries.find(node_id);
  return it != entries.end() ? it->second.hwnd : nullptr;
}

template <class Map, class HwndMap, class Owner>
inline void clear_entries(bool& busy, Map& entries, HwndMap& by_hwnd, Owner& owner) noexcept {
  const BusyGuard guard(busy);
  for (auto& [id, e] : entries) owner.destroy_hwnd(e);
  by_hwnd.clear();
  entries.clear();
}

template <class Map, class HwndMap, class Owner>
inline void detach_children(bool& busy, Map& entries, HwndMap& by_hwnd, HWND& parent, void (*&on_tab)(void*, bool),
                            void*& window_user, Owner& owner) noexcept {
  const BusyGuard guard(busy);
  for (auto& [id, e] : entries) owner.destroy_hwnd(e);
  by_hwnd.clear();
  parent = nullptr;
  on_tab = nullptr;
  window_user = nullptr;
}

template <class Host, class Map>
inline bool handle_click_a11y(Host* host, const Map& entries, uint32_t node_id,
                              const nv::win::WinNativeA11yAction& action) {
  if (host == nullptr) return false;
  const auto it = entries.find(node_id);
  if (it == entries.end()) return false;
  if (action.kind == nv::win::WinA11yActionKind::Click) {
    if (!it->second.state.effective_disabled()) {
      (void)host->simulate_press(node_id);
    }
    return true;
  }
  return false;
}

template <class Host, class HwndMap, class Map>
inline bool handle_bn_clicked(Host* host, bool busy, const HwndMap& by_hwnd, const Map& entries, WPARAM wparam,
                              LPARAM lparam) {
  const auto control = reinterpret_cast<HWND>(lparam);
  const auto hit = control != nullptr ? by_hwnd.find(control) : by_hwnd.end();
  const uint32_t id = hit != by_hwnd.end() ? hit->second : 0u;
  if (id == 0u || host == nullptr) return false;
  if (busy) return true;
  if (HIWORD(wparam) != BN_CLICKED) return false;
  const auto it = entries.find(id);
  if (it == entries.end() || it->second.state.effective_disabled()) return true;
  (void)host->simulate_press(id);
  return true;
}

/// Positions, shows/hides, and clips a Win32 child `HWND` to its painted frame rect and visible
/// clip rect (`shown`), updating `state` in place.
inline void place_hwnd(HWND hwnd, PlacementState& state, float rx, float ry, float rright, float rbottom, float sx,
                       float sy, float sright, float sbottom, bool shown_empty, bool same_as_rect, bool visible,
                       float scale) noexcept {
  const RECT placed{dip_to_px(rx, scale), dip_to_px(ry, scale), dip_to_px(rright, scale), dip_to_px(rbottom, scale)};
  if (visible != state.visible || !::EqualRect(&placed, &state.placed)) {
    const int pw = (std::max)(0, static_cast<int>(placed.right - placed.left));
    const int ph = (std::max)(0, static_cast<int>(placed.bottom - placed.top));
    ::SetWindowPos(hwnd, nullptr, placed.left, placed.top, pw, ph,
                   SWP_NOZORDER | SWP_NOACTIVATE | (visible ? SWP_SHOWWINDOW : SWP_HIDEWINDOW));
    state.placed = placed;
    state.visible = visible;
  }
  const bool clipped = visible && !same_as_rect;
  const RECT region = shown_empty
                          ? RECT{0, 0, 0, 0}
                          : RECT{dip_to_px(sx, scale) - placed.left, dip_to_px(sy, scale) - placed.top,
                                 dip_to_px(sright, scale) - placed.left, dip_to_px(sbottom, scale) - placed.top};
  if (clipped) {
    if (!state.clipped || !::EqualRect(&region, &state.region)) {
      HRGN rgn = ::CreateRectRgnIndirect(&region);
      if (rgn != nullptr) {
        if (::SetWindowRgn(hwnd, rgn, TRUE) != 0) {
          state.region = region;
          state.clipped = true;
        } else {
          ::DeleteObject(rgn);
        }
      }
    }
  } else if (state.clipped) {
    ::SetWindowRgn(hwnd, nullptr, TRUE);
    state.clipped = false;
  }
}

/// Applies optional text color and solid background brush for `WM_CTLCOLORSTATIC` / `WM_CTLCOLORBTN`.
inline HBRUSH apply_ctl_color(HDC hdc, const std::optional<host::Rgba>& text_color,
                              const std::optional<host::Rgba>& visual_bg, HBRUSH& bg_brush,
                              uint32_t& bg_brush_rgba) noexcept {
  if (!text_color.has_value() && !visual_bg.has_value()) return nullptr;
  if (text_color.has_value()) {
    ::SetTextColor(hdc, to_colorref(*text_color));
  }
  if (visual_bg.has_value()) {
    const COLORREF bg = to_colorref(*visual_bg);
    ::SetBkMode(hdc, OPAQUE);
    ::SetBkColor(hdc, bg);
    if (bg_brush == nullptr || bg_brush_rgba != visual_bg->packed) {
      if (bg_brush != nullptr) ::DeleteObject(bg_brush);
      bg_brush = ::CreateSolidBrush(bg);
      bg_brush_rgba = visual_bg->packed;
    }
    return bg_brush != nullptr ? bg_brush : static_cast<HBRUSH>(::GetStockObject(HOLLOW_BRUSH));
  }
  ::SetBkMode(hdc, TRANSPARENT);
  return static_cast<HBRUSH>(::GetStockObject(HOLLOW_BRUSH));
}

/// Creates/updates a cached `HFONT` for a Win32 child control when family/height/weight changes.
template <class ResolveFamilyFn>
inline void apply_child_font(HWND hwnd, float base_font_dip, uint16_t weight, const std::string& family_u8,
                             float scale, HFONT& font_slot, FontKey& font_key, ResolveFamilyFn&& resolve_family) {
  const float safe_size = (std::isfinite(base_font_dip) && base_font_dip > 0.0f) ? base_font_dip : 14.0f;
  const LONG height = -std::clamp<LONG>(dip_to_px(safe_size, scale), 1, 4096);
  const bool same = font_key.valid && font_key.height == height && font_key.weight == weight &&
                    font_key.family == family_u8;
  if (same) return;
  const std::wstring family = resolve_family(family_u8);
  HFONT next = ::CreateFontW(height, 0, 0, 0, std::clamp<int>(weight, 1, 1000), FALSE, FALSE, FALSE, DEFAULT_CHARSET,
                             OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_DONTCARE,
                             family.c_str());
  if (next != nullptr) {
    ::SendMessageW(hwnd, WM_SETFONT, reinterpret_cast<WPARAM>(next), TRUE);
    if (font_slot != nullptr) ::DeleteObject(font_slot);
    font_slot = next;
    font_key = FontKey{family_u8, height, weight, true};
  }
}

/// Registers the `commctrl` window classes in `classes` (`ICC_*` flags) once per process.
inline void ensure_common_controls(DWORD classes) noexcept {
  static std::atomic<DWORD> registered{0u};
  if ((registered.load(std::memory_order_acquire) & classes) == classes) return;
  INITCOMMONCONTROLSEX icc{};
  icc.dwSize = sizeof(icc);
  icc.dwICC = classes;
  if (::InitCommonControlsEx(&icc) != FALSE) registered.fetch_or(classes, std::memory_order_acq_rel);
}

/// Routes a parent `WM_NOTIFY` to `on_notify(lparam)`; a handled notification returns `true` with
/// result 0.
template <class NotifyFn>
inline bool route_notify(uint32_t msg, intptr_t lparam, intptr_t* out_result, NotifyFn&& on_notify) {
  if (msg != WM_NOTIFY || !on_notify(static_cast<LPARAM>(lparam))) return false;
  if (out_result != nullptr) *out_result = 0;
  return true;
}

/// Updates `host_slot` from `ctx.host` and routes `WM_NOTIFY` to `(owner->*notify_fn)(lparam)`.
template <class Host, class SyncCtx, class Owner>
inline bool handle_parent_notify(Host*& host_slot, SyncCtx& ctx, uint32_t msg, intptr_t lparam,
                                 intptr_t* out_result, Owner* owner, bool (Owner::*notify_fn)(LPARAM)) {
  host_slot = ctx.host;
  return route_notify(msg, lparam, out_result, [&](LPARAM l) { return (owner->*notify_fn)(l); });
}

/// Shared parent `WM_COMMAND` + `WM_CTLCOLORSTATIC` (and optional `WM_CTLCOLOREDIT`) router.
template <class Host, class SyncCtx, class HwndMap, class Map, class OnCommandFn>
inline bool handle_command_and_ctl_color(Host*& host_slot, SyncCtx& ctx, uint32_t msg, uintptr_t wparam,
                                         intptr_t lparam, intptr_t* out_result, const HwndMap& by_hwnd,
                                         Map& entries, bool include_edit_ctl_color, OnCommandFn&& on_command) {
  host_slot = ctx.host;
  if (msg == WM_COMMAND) {
    if (on_command(static_cast<WPARAM>(wparam), static_cast<LPARAM>(lparam))) {
      if (out_result != nullptr) *out_result = 0;
      return true;
    }
    return false;
  }
  if (msg == WM_CTLCOLORSTATIC || (include_edit_ctl_color && msg == WM_CTLCOLOREDIT)) {
    const auto control = reinterpret_cast<HWND>(lparam);
    const auto hit = control != nullptr ? by_hwnd.find(control) : by_hwnd.end();
    if (hit == by_hwnd.end()) return false;
    const auto eit = entries.find(hit->second);
    if (eit == entries.end()) return false;
    auto& e = eit->second;
    if (HBRUSH br = apply_ctl_color(reinterpret_cast<HDC>(wparam), e.state.style.text_color,
                                    e.state.style.visual_background, e.bg_brush, e.bg_brush_rgba)) {
      if (out_result != nullptr) *out_result = reinterpret_cast<intptr_t>(br);
      return true;
    }
  }
  return false;
}

/// Finishes a child HWND sync: `EnableWindow`, `props_synced`, DPI font update, clipped placement,
/// and optional repaint invalidation.
template <class Entry, class Visual, class Frame, class Host>
inline void finish_child_hwnd_update(Entry& e, const Visual& v, const Frame& frame, float scale, Host* host,
                                     float default_font_dip, uint16_t default_weight, bool invalidate = false) {
  const bool enabled = !e.state.effective_disabled();
  if (!e.props_synced || e.enabled_sent != enabled) {
    ::EnableWindow(e.hwnd, enabled ? TRUE : FALSE);
    e.enabled_sent = enabled;
  }
  e.props_synced = true;

  const float font_dip = e.state.style.font_size.value_or(default_font_dip);
  const uint16_t weight = e.state.style.font_weight.value_or(default_weight);
  const std::string& family_u8 =
      !e.state.style.font_family.empty() ? e.state.style.font_family : v.text_style.font_family;
  apply_child_font(e.hwnd, font_dip, weight, family_u8, scale, e.font, e.font_key,
                   [&](const std::string& fam) { return host->text_measurer().resolve_family(fam); });

  const auto& r = frame.rect;
  const auto shown = frame.clipped ? r.intersect(frame.clip) : r;
  place_hwnd(e.hwnd, e.placement, r.x, r.y, r.right(), r.bottom(), shown.x, shown.y, shown.right(), shown.bottom(),
             shown.empty(), shown == r, frame.visible && frame.opacity > 0.0f, scale);
  if (invalidate) ::InvalidateRect(e.hwnd, nullptr, FALSE);
}

/// Destroys a child HWND and releases its cached GDI brush/placement state.
template <class HwndMap>
inline void destroy_child_hwnd(HWND& hwnd_slot, HwndMap& by_hwnd, HBRUSH& bg_brush, uint32_t& bg_brush_rgba,
                               PlacementState& placement) noexcept {
  const HWND hwnd = std::exchange(hwnd_slot, nullptr);
  if (hwnd != nullptr) {
    by_hwnd.erase(hwnd);
    if (::IsWindow(hwnd)) ::DestroyWindow(hwnd);
  }
  if (bg_brush != nullptr) {
    ::DeleteObject(bg_brush);
    bg_brush = nullptr;
  }
  bg_brush_rgba = 0u;
  placement.reset();
}

/// Destroys a child-HWND entry: its window, cached brush / placement, and font; the next sync
/// re-sends every prop. Entry-specific sent-state caches are reset by the caller.
template <class Entry, class HwndMap>
inline void destroy_child_entry(Entry& e, HwndMap& by_hwnd) noexcept {
  destroy_child_hwnd(e.hwnd, by_hwnd, e.bg_brush, e.bg_brush_rgba, e.placement);
  if (e.font != nullptr) {
    ::DeleteObject(e.font);
    e.font = nullptr;
  }
  e.font_key = FontKey{};
  e.props_synced = false;
}

/// Removes entries from `entries` that are no longer present in `tree`.
template <class Tree, class Map, class Owner>
inline void prune_missing_entries(const Tree& tree, Map& entries, Owner& owner) {
  for (auto it = entries.begin(); it != entries.end();) {
    if (tree.find(it->first) == nullptr) {
      owner.destroy_hwnd(it->second);
      it = entries.erase(it);
    } else {
      ++it;
    }
  }
}

/// Generic native child HWND reconciliation loop: prunes removed nodes, tears down controls that
/// defer to visual children, and invokes `sync_one(id, entry, visual, frame, safe_scale)` per live node.
template <class Handle, class SyncCtx, class Tree, class Host, class Map, class Owner, class SyncOneFn>
inline void sync_child_controls(SyncCtx& ctx, Tree& tree, Host*& host_slot, HWND& parent_slot, Map& entries,
                                Owner& owner, SyncOneFn&& sync_one) {
  host_slot = ctx.host;
  parent_slot = static_cast<HWND>(ctx.parent_hwnd);
  if (host_slot == nullptr || parent_slot == nullptr) return;

  const float safe_scale =
      (std::isfinite(ctx.scale) && ctx.scale > 0.0f) ? std::clamp(ctx.scale, 0.25f, 16.0f) : 1.0f;
  prune_missing_entries(tree, entries, owner);

  for (auto& [id, e] : entries) {
    const auto* v = tree.find(id);
    if (v == nullptr) continue;
    if (e.state.defer_to_children()) {
      if (e.hwnd != nullptr) {
        owner.destroy_hwnd(e);
        tree.set_native_view_handle(id, Handle{nullptr});
      }
      continue;
    }
    const auto frame = tree.frame_of(id);
    if (!frame) continue;
    sync_one(id, e, *v, *frame, safe_scale);
  }
}

/// Shared RTL-aware native child HWND reconciliation loop for Win32 control components.
template <class Handle, class SyncCtx, class Tree, class Owner>
inline void sync_rtl_child_controls(SyncCtx& ctx, Tree& tree, Owner& owner) {
  owner.on_tab_ = ctx.on_tab;
  owner.window_user_ = ctx.window_user;
  const BusyGuard busy(owner.busy_);
  sync_child_controls<Handle>(ctx, tree, owner.host_, owner.parent_, owner.entries_, owner,
                              [&](uint32_t id, auto& e, const auto& v, const auto& frame, float safe_scale) {
                                if (e.hwnd != nullptr && e.rtl_sent != e.state.rtl) {
                                  owner.destroy_hwnd(e);
                                }
                                if (e.hwnd == nullptr) owner.create_hwnd(id, e, e.state.rtl);
                                if (e.hwnd != nullptr) {
                                  tree.set_native_view_handle(id, Handle{e.hwnd});
                                  owner.update_hwnd(e, v, frame, safe_scale);
                                }
                              });
}

/// Handles `WM_NCDESTROY` bookkeeping for a subclassed child HWND.
template <class HwndMap, class Map>
inline void on_ncdestroy_cleanup(HWND hwnd, UINT_PTR node_id, const std::shared_ptr<std::atomic<bool>>& comp_alive,
                                 HwndMap& by_hwnd, Map& entries) noexcept {
  if (comp_alive->load(std::memory_order_acquire)) {
    by_hwnd.erase(hwnd);
    const auto id = static_cast<uint32_t>(node_id);
    if (const auto cur = entries.find(id); cur != entries.end() && cur->second.hwnd == hwnd) {
      cur->second.hwnd = nullptr;
    }
  }
}

/// True when `node_id` or an enabled ancestor subscribes to `kind` (`NV_INTERACTION_EVENT_KEY_DOWN` etc.).
template <class Host>
[[nodiscard]] inline bool node_listens_key(const Host& host, uint32_t node_id, NvInteractionEvent kind) noexcept {
  const auto& tree = host.visual_tree();
  for (const auto* v = tree.find(node_id); v != nullptr; v = tree.parent_in_layer(v)) {
    if (v->interaction.disabled) return false;
    if (v->wants(kind)) return true;
  }
  return false;
}

/// Keyboard activation mode for `handle_child_control_proc`.
enum class ControlKeyActivate : uint8_t {
  None,
  Enter,
  EnterAndSpace,
};

/// Shared Win32 subclass `WNDPROC` dispatcher for focus, Tab traversal, keyboard forwarding,
/// optional Enter / Space activation (with auto-repeat guard), and `WM_NCDESTROY` cleanup.
/// `comp_alive` is taken by value so synchronous teardown during dispatch never leaves a dangling ref.
template <class Host, class HwndMap, class Map, class MapKeyFn>
inline LRESULT handle_child_control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam, UINT_PTR node_id,
                                         SUBCLASSPROC proc, std::shared_ptr<std::atomic<bool>> comp_alive,
                                         Host* host, void (*on_tab)(void*, bool), void* window_user, HwndMap& by_hwnd,
                                         Map& entries, ControlKeyActivate activate, MapKeyFn&& map_key) {
  const auto id = static_cast<uint32_t>(node_id);
  const auto host_alive = host != nullptr ? host->alive_token() : nullptr;
  const auto node_alive = [&, comp_alive, host_alive] {
    return comp_alive->load(std::memory_order_acquire) &&
           (host_alive == nullptr || host_alive->load(std::memory_order_acquire)) && host != nullptr &&
           entries.find(id) != entries.end() && ::IsWindow(hwnd);
  };

  switch (msg) {
    case WM_SETFOCUS:
      if (host != nullptr) {
        (void)host->dispatch_focus(id, true);
        if (!node_alive()) return 0;
      }
      break;
    case WM_KILLFOCUS:
      if (host != nullptr) {
        (void)host->dispatch_focus(id, false);
        if (!node_alive()) return 0;
      }
      break;
    case WM_KEYDOWN:
    case WM_SYSKEYDOWN: {
      if (host != nullptr) {
        const auto mk = map_key(wparam, lparam, true);
        const bool no_cmd =
            (mk.flags & (NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_META)) == 0u;
        if (wparam == VK_TAB && no_cmd && on_tab != nullptr) {
          (void)host->dispatch_key(id, NV_INTERACTION_EVENT_KEY_DOWN, mk.key, mk.code, mk.flags, mk.key_code);
          if (node_alive() && on_tab != nullptr) {
            on_tab(window_user, (mk.flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u);
          }
          return 0;
        }
        uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
        (void)host->dispatch_key_ex(id, NV_INTERACTION_EVENT_KEY_DOWN, mk.key, mk.code, mk.flags, mk.key_code, &disp);
        if (!node_alive()) return 0;
        if (host::key_default_prevented(disp)) return 0;
        const bool match_enter = activate != ControlKeyActivate::None && wparam == VK_RETURN;
        const bool match_space = activate == ControlKeyActivate::EnterAndSpace && wparam == VK_SPACE;
        if ((match_enter || match_space) && no_cmd) {
          const bool is_repeat = (static_cast<uint64_t>(lparam) & (1ULL << 30u)) != 0u;
          if (!is_repeat) {
            if (const auto cur = entries.find(id); cur != entries.end() && !cur->second.state.effective_disabled()) {
              (void)host->simulate_press(id);
              if (!node_alive()) return 0;
            }
          }
          return 0;
        }
      }
      break;
    }
    case WM_KEYUP:
    case WM_SYSKEYUP:
      if (host != nullptr) {
        const auto mk = map_key(wparam, lparam, false);
        (void)host->dispatch_key(id, NV_INTERACTION_EVENT_KEY_UP, mk.key, mk.code, mk.flags, mk.key_code);
        if (!node_alive()) return 0;
        if (activate == ControlKeyActivate::EnterAndSpace && wparam == VK_SPACE) return 0;
      }
      break;
    case WM_NCDESTROY:
      ::RemoveWindowSubclass(hwnd, proc, node_id);
      on_ncdestroy_cleanup(hwnd, node_id, comp_alive, by_hwnd, entries);
      break;
    default: break;
  }
  return ::DefSubclassProc(hwnd, msg, wparam, lparam);
}

template <class Host, class HwndMap, class Map, class MapKeyFn>
inline LRESULT handle_child_control_proc(HWND hwnd, UINT msg, WPARAM wparam, LPARAM lparam, UINT_PTR node_id,
                                         SUBCLASSPROC proc, std::shared_ptr<std::atomic<bool>> comp_alive,
                                         Host* host, void (*on_tab)(void*, bool), void* window_user, HwndMap& by_hwnd,
                                         Map& entries, bool press_on_enter_space, MapKeyFn&& map_key) {
  return handle_child_control_proc(
      hwnd, msg, wparam, lparam, node_id, proc, std::move(comp_alive), host, on_tab, window_user, by_hwnd, entries,
      press_on_enter_space ? ControlKeyActivate::EnterAndSpace : ControlKeyActivate::None,
      std::forward<MapKeyFn>(map_key));
}

#endif  // defined(_WIN32)

}  // namespace nv::win_child
