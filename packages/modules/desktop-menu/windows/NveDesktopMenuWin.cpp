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
using nve::hybrid::TrayAnchorRect;
using nve::hybrid::TrayIconFrame;
using nve::hybrid::TrayIconPatch;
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

std::vector<NveDmWinTrayFrame> pack_win_frames(const std::vector<TrayIconFrame>& frames) {
  std::vector<NveDmWinTrayFrame> out;
  out.reserve(frames.size());
  for (const auto& f : frames) {
    out.push_back(NveDmWinTrayFrame{
        .width = f.width,
        .height = f.height,
        .scale_x100 = f.scaleX100,
        .rgba = f.rgba.data(),
        .rgba_len = f.rgba.size(),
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

void on_win_tray_activated(void* ctx, uint32_t surface_id, uint32_t reload_gen, uint32_t tray_id,
                           uint8_t trigger, const NveDmWinTrayAnchorRect* anchor) noexcept {
  on_core_tray_activated(ctx, surface_id, reload_gen, tray_id, trigger,
                         reinterpret_cast<const NveDmCTrayAnchorRect*>(anchor));
}

NveDmWinCallbacks make_win_callbacks(SinkGuard* guard) noexcept {
  return NveDmWinCallbacks{
      .ctx = guard,
      .on_menu_action = &on_core_menu_action,
      .on_context_menu_closed = &on_core_context_menu_closed,
      .on_tray_activated = &on_win_tray_activated,
      .on_tray_availability_changed = &on_core_tray_availability_changed,
  };
}

void collect_pending_cb(void* ctx, const NveDmWinContextMenuReq* raw) {
  auto* dst = static_cast<std::optional<PendingContextMenu>*>(ctx);
  if (dst == nullptr || raw == nullptr) return;
  PendingContextMenu out{};
  out.surface = NveSurfaceToken{raw->surface_id, raw->reload_gen};
  out.req.requestId = raw->request_id;
  out.req.surfaceId = raw->target_surface_id;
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

void collect_str_cb(void* ctx, const uint8_t* ptr, size_t len) {
  if (ctx != nullptr && ptr != nullptr && len > 0u) {
    static_cast<std::string*>(ctx)->assign(reinterpret_cast<const char*>(ptr), len);
  }
}

}  // namespace

struct WinDesktopMenuHost::Impl {
  std::unique_ptr<SinkGuard> sink_guard;
  NveDmWinHost* core = nullptr;

  explicit Impl(NveDirectEventSink sink) : sink_guard(std::make_unique<SinkGuard>(sink)) {
    core = nve_dm_win_host_create(/*own_message_window=*/0u, make_win_callbacks(sink_guard.get()));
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

uint32_t WinDesktopMenuHost::taskbar_created_message() noexcept {
  return nve_dm_win_taskbar_created_msg();
}

void WinDesktopMenuHost::shutdown() noexcept {
  if (!impl_) return;
  impl_->sink_guard->invalidate();
  if (impl_->core != nullptr) nve_dm_win_host_shutdown(impl_->core);
}

void WinDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  if (!impl_) return;
  impl_->sink_guard->set_sink(sink);
  if (sink.emit_fn != nullptr && impl_->core != nullptr) {
    nve_dm_win_host_set_callbacks(impl_->core, make_win_callbacks(impl_->sink_guard.get()));
  }
}

void WinDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  if (impl_) impl_->sink_guard->set_target_surface(token);
}

#ifdef _WIN32
void WinDesktopMenuHost::bind_window_hwnd(uint32_t surface_id, HWND hwnd) {
  if (impl_) nve_dm_win_bind_window_hwnd(impl_->core, surface_id, static_cast<void*>(hwnd));
}

void WinDesktopMenuHost::unbind_window_hwnd(uint32_t surface_id) {
  if (impl_) nve_dm_win_unbind_window_hwnd(impl_->core, surface_id);
}

bool WinDesktopMenuHost::handle_window_message(uint32_t surface_id, HWND hwnd, UINT msg, WPARAM wp,
                                               LPARAM lp) {
  return impl_ &&
         nve_dm_win_handle_window_message(impl_->core, surface_id, static_cast<void*>(hwnd), msg,
                                          static_cast<uintptr_t>(wp),
                                          static_cast<intptr_t>(lp)) != 0u;
}

HACCEL WinDesktopMenuHost::accelerator_table(uint32_t surface_id) const noexcept {
  return impl_ ? static_cast<HACCEL>(nve_dm_win_accelerator_table(impl_->core, surface_id))
               : nullptr;
}

HACCEL WinDesktopMenuHost::accelerator_table_for_hwnd(HWND hwnd) const noexcept {
  return impl_ ? static_cast<HACCEL>(
                     nve_dm_win_accelerator_table_for_hwnd(impl_->core, static_cast<void*>(hwnd)))
               : nullptr;
}
#endif

DesktopMenuCapabilities WinDesktopMenuHost::capabilities(NveSurfaceToken) {
  NveDmWinCapabilities raw{};
  nve_dm_win_capabilities(impl_->core, &raw);
  return caps_from_c(*reinterpret_cast<const NveDmCCapabilities*>(&raw));
}

void WinDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<MenuItemSpec>& items) {
  const auto packed = pack_win_items(items);
  throw_if_win_err(nve_dm_win_set_app_menu(impl_->core, packed.data(), packed.size()),
                   "Windows uses per-window menu bars (set_window_menu)");
}

void WinDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint32_t surfaceId,
                                       const std::vector<MenuItemSpec>& items) {
  const auto packed = pack_win_items(items);
  throw_if_win_err(
      nve_dm_win_set_window_menu(impl_->core, surfaceId, packed.data(), packed.size()),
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
      .target_surface_id = req.surfaceId,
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
  const auto packed_items = pack_win_items(spec.menuItems);
  const auto packed_frames = pack_win_frames(spec.iconFrames);
  const NveDmWinTraySpec raw{
      .tray_id = spec.trayId,
      .title = reinterpret_cast<const uint8_t*>(spec.title.data()),
      .title_len = spec.title.size(),
      .tooltip = reinterpret_cast<const uint8_t*>(spec.tooltip.data()),
      .tooltip_len = spec.tooltip.size(),
      .accessible_label = reinterpret_cast<const uint8_t*>(spec.accessibleLabel.data()),
      .accessible_label_len = spec.accessibleLabel.size(),
      .frames = packed_frames.data(),
      .frame_count = packed_frames.size(),
      .is_template = static_cast<uint8_t>(spec.isTemplate ? 1u : 0u),
      .visible = static_cast<uint8_t>(spec.visible ? 1u : 0u),
      .menu_on_left_click = static_cast<uint8_t>(spec.menuOnLeftClick ? 1u : 0u),
      .menu_items = packed_items.data(),
      .menu_item_count = packed_items.size(),
  };
  throw_if_win_err(nve_dm_win_set_tray_icon(impl_->core, &raw), "setTrayIcon failed");
}

void WinDesktopMenuHost::updateTrayIcon(NveSurfaceToken, const TrayIconPatch& patch) {
  const NveDmWinTrayPatch raw{
      .tray_id = patch.trayId,
      .has_title = static_cast<uint8_t>(patch.title.has_value() ? 1u : 0u),
      .has_tooltip = static_cast<uint8_t>(patch.tooltip.has_value() ? 1u : 0u),
      .has_visible = static_cast<uint8_t>(patch.visible.has_value() ? 1u : 0u),
      .visible = static_cast<uint8_t>((patch.visible.has_value() && *patch.visible) ? 1u : 0u),
      .title = patch.title.has_value() ? reinterpret_cast<const uint8_t*>(patch.title->data())
                                       : nullptr,
      .title_len = patch.title.has_value() ? patch.title->size() : 0u,
      .tooltip = patch.tooltip.has_value()
                     ? reinterpret_cast<const uint8_t*>(patch.tooltip->data())
                     : nullptr,
      .tooltip_len = patch.tooltip.has_value() ? patch.tooltip->size() : 0u,
  };
  throw_if_win_err(nve_dm_win_update_tray_icon(impl_->core, &raw), "updateTrayIcon failed");
}

void WinDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  throw_if_win_err(nve_dm_win_remove_tray_icon(impl_->core, trayId), "removeTrayIcon failed");
}

std::optional<TrayAnchorRect> WinDesktopMenuHost::getTrayAnchorRect(NveSurfaceToken,
                                                                    uint32_t trayId) {
  NveDmWinTrayAnchorRect raw{};
  const int32_t rc = nve_dm_win_get_tray_anchor_rect(impl_->core, trayId, &raw);
  if (rc == NVE_DM_WIN_OK_NONE) return std::nullopt;
  throw_if_win_err(rc, "getTrayAnchorRect failed");
  return tray_anchor_from_c(*reinterpret_cast<const NveDmCTrayAnchorRect*>(&raw));
}

std::optional<uint32_t> WinDesktopMenuHost::resolve_window_command_id(uint32_t surface_id,
                                                                      uint16_t cmd_id) const {
  uint32_t out = 0u;
  if (impl_ && nve_dm_win_resolve_window_command_id(impl_->core, surface_id, cmd_id, &out) != 0u) {
    return out;
  }
  return std::nullopt;
}

std::optional<uint16_t> WinDesktopMenuHost::command_id_for_item(uint32_t surface_id,
                                                                uint32_t item_id) const {
  uint16_t out = 0u;
  if (impl_ && nve_dm_win_command_id_for_item(impl_->core, surface_id, item_id, &out) != 0u) {
    return out;
  }
  return std::nullopt;
}

bool WinDesktopMenuHost::dispatch_command(uint32_t surface_id, uint32_t item_id,
                                          MenuEventSource source,
                                          NveSurfaceToken surface_override) {
  return impl_ &&
         nve_dm_win_dispatch_command(impl_->core, surface_id, item_id, static_cast<uint8_t>(source),
                                     surface_override.surface_id,
                                     surface_override.reload_gen) != 0u;
}

bool WinDesktopMenuHost::dispatch_tray_event(uint32_t tray_id, TrayTrigger trigger,
                                             const TrayAnchorRect& anchor) {
  if (!impl_) return false;
  const NveDmCTrayAnchorRect c_anchor = tray_anchor_to_c(anchor);
  return nve_dm_win_dispatch_tray_event(
             impl_->core, tray_id, static_cast<uint8_t>(trigger),
             reinterpret_cast<const NveDmWinTrayAnchorRect*>(&c_anchor)) != 0u;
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

std::optional<MenuItemSpec> WinDesktopMenuHost::find_window_item(uint32_t surface_id,
                                                                 uint32_t item_id) const {
  std::optional<MenuItemSpec> out;
  if (impl_) {
    (void)nve_dm_win_find_item(impl_->core, 1u, surface_id, item_id, &collect_item_cb, &out);
  }
  return out;
}

std::optional<MenuItemSpec> WinDesktopMenuHost::find_tray_item(uint32_t tray_id,
                                                               uint32_t item_id) const {
  std::optional<MenuItemSpec> out;
  if (impl_) (void)nve_dm_win_find_item(impl_->core, 2u, tray_id, item_id, &collect_item_cb, &out);
  return out;
}

std::vector<WinAccelEntry> WinDesktopMenuHost::accelerator_entries(uint32_t surface_id) const {
  std::vector<WinAccelEntry> out;
  if (impl_) nve_dm_win_accelerator_entries(impl_->core, surface_id, &collect_accels_cb, &out);
  return out;
}

size_t WinDesktopMenuHost::tray_count() const {
  return impl_ ? nve_dm_win_tray_count(impl_->core) : 0u;
}

bool WinDesktopMenuHost::tray_visible(uint32_t tray_id) const {
  uint8_t vis = 0u;
  return impl_ &&
         nve_dm_win_inspect_tray(impl_->core, tray_id, &vis, nullptr, nullptr, nullptr) != 0u &&
         vis != 0u;
}

std::string WinDesktopMenuHost::tray_tooltip(uint32_t tray_id) const {
  std::string out;
  if (impl_) {
    (void)nve_dm_win_inspect_tray(impl_->core, tray_id, nullptr, nullptr, &collect_str_cb, &out);
  }
  return out;
}

}  // namespace nve::desktop_menu
