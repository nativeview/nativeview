#include "NveDesktopMenuWin.hpp"

#include "nve_desktop_menu_win_core.h"

#include <nve/desktop_menu/desktop_menu_common.hpp>

#include <string>
#include <vector>

namespace nve::desktop_menu {
namespace {

using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::MenuEventSource;
using nve::hybrid::MenuItemKind;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;
using nve::hybrid::PredefinedMenuRole;
using nve::hybrid::TrayIconSpec;
using nve::hybrid::TrayTrigger;

std::vector<NveDmWinItem> pack_win_items(const std::vector<MenuItemSpec>& items) {
  std::vector<NveDmWinItem> out;
  out.reserve(items.size());
  for (const auto& s : items) {
    out.push_back(NveDmWinItem{
        .id = s.id,
        .parent_id = s.parentId,
        .kind = static_cast<uint8_t>(s.kind),
        .role = static_cast<uint8_t>(s.role),
        .enabled = static_cast<uint8_t>(s.enabled ? 1u : 0u),
        .checked = static_cast<uint8_t>(s.checked ? 1u : 0u),
        .radio_group = s.radioGroup,
        .label = reinterpret_cast<const uint8_t*>(s.label.data()),
        .label_len = s.label.size(),
        .accelerator = reinterpret_cast<const uint8_t*>(s.accelerator.data()),
        .accelerator_len = s.accelerator.size(),
    });
  }
  return out;
}

MenuItemSpec unpack_win_item(const NveDmWinItem& raw) {
  MenuItemSpec s{};
  s.id = raw.id;
  s.parentId = raw.parent_id;
  s.kind = static_cast<MenuItemKind>(raw.kind);
  s.role = static_cast<PredefinedMenuRole>(raw.role);
  s.enabled = raw.enabled != 0u;
  s.checked = raw.checked != 0u;
  s.radioGroup = raw.radio_group;
  if (raw.label != nullptr && raw.label_len > 0u) {
    s.label.assign(reinterpret_cast<const char*>(raw.label), raw.label_len);
  }
  if (raw.accelerator != nullptr && raw.accelerator_len > 0u) {
    s.accelerator.assign(reinterpret_cast<const char*>(raw.accelerator), raw.accelerator_len);
  }
  return s;
}

void throw_if_win_err(int32_t rc, const char* msg) {
  if (rc != NVE_DM_WIN_OK) {
    throw nve::host::DirectError(rc, msg);
  }
}

void collect_pending_cb(void* ctx, const NveDmWinContextMenuReq* raw) {
  auto* dst = static_cast<std::optional<PendingContextMenu>*>(ctx);
  if (dst == nullptr || raw == nullptr) return;
  PendingContextMenu out{};
  out.surface = NveSurfaceToken{raw->surface_id, raw->reload_gen};
  out.req.requestId = raw->request_id;
  out.req.windowId = raw->window_id;
  out.req.x = raw->x;
  out.req.y = raw->y;
  out.req.items.reserve(raw->item_count);
  for (size_t i = 0u; i < raw->item_count; ++i) {
    out.req.items.push_back(unpack_win_item(raw->items[i]));
  }
  *dst = std::move(out);
}

void collect_item_cb(void* ctx, const NveDmWinItem* raw) {
  auto* dst = static_cast<std::optional<MenuItemSpec>*>(ctx);
  if (dst != nullptr && raw != nullptr) *dst = unpack_win_item(*raw);
}

void collect_accels_cb(void* ctx, const NveDmWinAccel* entries, size_t count) {
  auto* dst = static_cast<std::vector<WinAccelEntry>*>(ctx);
  if (dst == nullptr || entries == nullptr) return;
  dst->reserve(count);
  for (size_t i = 0u; i < count; ++i) {
    dst->push_back(WinAccelEntry{entries[i].virt_flags, entries[i].vk_code, entries[i].cmd_id});
  }
}

}  // namespace

struct WinDesktopMenuHost::Impl {
  std::unique_ptr<SinkGuard> sink_guard;
  NveDmWinHost* core = nullptr;

  explicit Impl(NveDirectEventSink sink) : sink_guard(std::make_unique<SinkGuard>(sink)) {
    const NveDmWinCallbacks cbs{
        .ctx = sink_guard.get(),
        .on_menu_action = &on_core_menu_action,
        .on_context_menu_closed = &on_core_context_menu_closed,
        .on_tray_activated = &on_core_tray_activated,
    };
    core = nve_dm_win_host_create(/*own_message_window=*/0u, cbs);
  }

  ~Impl() {
    if (sink_guard) sink_guard->invalidate();
    if (core != nullptr) {
      nve_dm_win_host_destroy(core);
      core = nullptr;
    }
  }
};

WinDesktopMenuHost::WinDesktopMenuHost(NveDirectEventSink event_sink)
    : impl_(std::make_unique<Impl>(event_sink)) {}

WinDesktopMenuHost::~WinDesktopMenuHost() = default;

void WinDesktopMenuHost::shutdown() noexcept {
  if (!impl_) return;
  impl_->sink_guard->invalidate();
  if (impl_->core != nullptr) nve_dm_win_host_shutdown(impl_->core);
}

void WinDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  if (impl_) impl_->sink_guard->set_sink(sink);
}

void WinDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  if (impl_) impl_->sink_guard->set_target_surface(token);
}

#ifdef _WIN32
void WinDesktopMenuHost::bind_window_hwnd(uint64_t window_id, HWND hwnd) {
  if (impl_) nve_dm_win_bind_window_hwnd(impl_->core, window_id, static_cast<void*>(hwnd));
}

void WinDesktopMenuHost::unbind_window_hwnd(uint64_t window_id) {
  if (impl_) nve_dm_win_unbind_window_hwnd(impl_->core, window_id);
}

bool WinDesktopMenuHost::handle_window_message(uint64_t window_id, HWND hwnd, UINT msg, WPARAM wp,
                                               LPARAM lp) {
  return impl_ &&
         nve_dm_win_handle_window_message(impl_->core, window_id, static_cast<void*>(hwnd), msg,
                                          static_cast<uintptr_t>(wp),
                                          static_cast<intptr_t>(lp)) != 0u;
}

HACCEL WinDesktopMenuHost::accelerator_table(uint64_t window_id) const noexcept {
  return impl_ ? static_cast<HACCEL>(nve_dm_win_accelerator_table(impl_->core, window_id))
               : nullptr;
}

HACCEL WinDesktopMenuHost::accelerator_table_for_hwnd(HWND hwnd) const noexcept {
  return impl_ ? static_cast<HACCEL>(
                     nve_dm_win_accelerator_table_for_hwnd(impl_->core, static_cast<void*>(hwnd)))
               : nullptr;
}
#endif

DesktopMenuCapabilities WinDesktopMenuHost::capabilities(NveSurfaceToken) {
  uint8_t app = 0u, win = 0u, ctx = 0u, tray = 0u;
  nve_dm_win_capabilities(impl_->core, &app, &win, &ctx, &tray);
  return DesktopMenuCapabilities{
      .hasAppMenuBar = app != 0u,
      .hasWindowMenuBar = win != 0u,
      .hasNativeContextMenu = ctx != 0u,
      .hasSystemTray = tray != 0u,
  };
}

void WinDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<MenuItemSpec>& items) {
  const auto packed = pack_win_items(items);
  throw_if_win_err(nve_dm_win_set_app_menu(impl_->core, packed.data(), packed.size()),
                   "Windows uses per-window menu bars (set_window_menu)");
}

void WinDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint64_t windowId,
                                       const std::vector<MenuItemSpec>& items) {
  const auto packed = pack_win_items(items);
  throw_if_win_err(
      nve_dm_win_set_window_menu(impl_->core, windowId, packed.data(), packed.size()),
      "setWindowMenu failed");
}

void WinDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  const NveDmWinPatch raw{
      .item_id = patch.itemId,
      .has_label = static_cast<uint8_t>(patch.label.has_value() ? 1u : 0u),
      .has_enabled = static_cast<uint8_t>(patch.enabled.has_value() ? 1u : 0u),
      .has_checked = static_cast<uint8_t>(patch.checked.has_value() ? 1u : 0u),
      .enabled = static_cast<uint8_t>((patch.enabled.has_value() && *patch.enabled) ? 1u : 0u),
      .checked = static_cast<uint8_t>((patch.checked.has_value() && *patch.checked) ? 1u : 0u),
      .label = patch.label.has_value() ? reinterpret_cast<const uint8_t*>(patch.label->data())
                                       : nullptr,
      .label_len = patch.label.has_value() ? patch.label->size() : 0u,
  };
  throw_if_win_err(nve_dm_win_update_item(impl_->core, &raw), "updateItem failed");
}

void WinDesktopMenuHost::showContextMenu(NveSurfaceToken surface, const ContextMenuRequest& req) {
  const auto packed = pack_win_items(req.items);
  const NveDmWinContextMenuReq raw{
      .request_id = req.requestId,
      .window_id = req.windowId,
      .surface_id = surface.surface_id,
      .reload_gen = surface.reload_gen,
      .x = req.x,
      .y = req.y,
      .items = packed.data(),
      .item_count = packed.size(),
  };
  throw_if_win_err(nve_dm_win_show_context_menu(impl_->core, &raw), "showContextMenu failed");
}

void WinDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  const auto packed = pack_win_items(spec.menuItems);
  const NveDmWinTraySpec raw{
      .tray_id = spec.trayId,
      .tooltip = reinterpret_cast<const uint8_t*>(spec.tooltip.data()),
      .tooltip_len = spec.tooltip.size(),
      .icon_width = spec.iconWidth,
      .icon_height = spec.iconHeight,
      .icon_rgba = spec.iconRgba.data(),
      .icon_rgba_len = spec.iconRgba.size(),
      .is_template = static_cast<uint8_t>(spec.isTemplate ? 1u : 0u),
      .menu_items = packed.data(),
      .menu_item_count = packed.size(),
  };
  throw_if_win_err(nve_dm_win_set_tray_icon(impl_->core, &raw), "setTrayIcon failed");
}

void WinDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  throw_if_win_err(nve_dm_win_remove_tray_icon(impl_->core, trayId), "removeTrayIcon failed");
}

std::optional<uint32_t> WinDesktopMenuHost::resolve_window_command_id(uint64_t window_id,
                                                                      uint16_t cmd_id) const {
  uint32_t out = 0u;
  if (impl_ && nve_dm_win_resolve_window_command_id(impl_->core, window_id, cmd_id, &out) != 0u) {
    return out;
  }
  return std::nullopt;
}

std::optional<uint16_t> WinDesktopMenuHost::command_id_for_item(uint64_t window_id,
                                                                uint32_t item_id) const {
  uint16_t out = 0u;
  if (impl_ && nve_dm_win_command_id_for_item(impl_->core, window_id, item_id, &out) != 0u) {
    return out;
  }
  return std::nullopt;
}

bool WinDesktopMenuHost::dispatch_command(uint64_t window_id, uint32_t item_id,
                                          MenuEventSource source,
                                          NveSurfaceToken surface_override) {
  return impl_ &&
         nve_dm_win_dispatch_command(impl_->core, window_id, item_id, static_cast<uint8_t>(source),
                                     surface_override.surface_id,
                                     surface_override.reload_gen) != 0u;
}

bool WinDesktopMenuHost::dispatch_tray_event(uint32_t tray_id, TrayTrigger trigger, float x,
                                             float y) {
  return impl_ &&
         nve_dm_win_dispatch_tray_event(impl_->core, tray_id, static_cast<uint8_t>(trigger), x,
                                        y) != 0u;
}

std::optional<ContextMenuRequest> WinDesktopMenuHost::pop_pending_context_menu() {
  std::optional<PendingContextMenu> out;
  if (impl_ && nve_dm_win_pop_pending_context_menu(impl_->core, &collect_pending_cb, &out) != 0u &&
      out.has_value()) {
    return std::move(out->req);
  }
  return std::nullopt;
}

std::optional<PendingContextMenu> WinDesktopMenuHost::take_pending_context_menu(
    uint64_t request_id) {
  std::optional<PendingContextMenu> out;
  if (impl_ &&
      nve_dm_win_take_pending_context_menu(impl_->core, request_id, &collect_pending_cb, &out) !=
          0u) {
    return out;
  }
  return std::nullopt;
}

void WinDesktopMenuHost::notify_context_menu_closed(uint64_t request_id,
                                                    NveSurfaceToken surface_override) {
  if (impl_) {
    nve_dm_win_notify_context_menu_closed(impl_->core, request_id, surface_override.surface_id,
                                          surface_override.reload_gen);
  }
}

std::optional<MenuItemSpec> WinDesktopMenuHost::find_item(uint32_t item_id) const {
  std::optional<MenuItemSpec> out;
  if (impl_) (void)nve_dm_win_find_item(impl_->core, 0u, 0u, item_id, &collect_item_cb, &out);
  return out;
}

std::optional<MenuItemSpec> WinDesktopMenuHost::find_window_item(uint64_t window_id,
                                                                 uint32_t item_id) const {
  std::optional<MenuItemSpec> out;
  if (impl_) {
    (void)nve_dm_win_find_item(impl_->core, 1u, window_id, item_id, &collect_item_cb, &out);
  }
  return out;
}

std::optional<MenuItemSpec> WinDesktopMenuHost::find_tray_item(uint32_t tray_id,
                                                               uint32_t item_id) const {
  std::optional<MenuItemSpec> out;
  if (impl_) (void)nve_dm_win_find_item(impl_->core, 2u, tray_id, item_id, &collect_item_cb, &out);
  return out;
}

std::vector<WinAccelEntry> WinDesktopMenuHost::accelerator_entries(uint64_t window_id) const {
  std::vector<WinAccelEntry> out;
  if (impl_) nve_dm_win_accelerator_entries(impl_->core, window_id, &collect_accels_cb, &out);
  return out;
}

size_t WinDesktopMenuHost::tray_count() const {
  return impl_ ? nve_dm_win_tray_count(impl_->core) : 0u;
}

}  // namespace nve::desktop_menu
