#include "NveDesktopMenuApple.hpp"

#include "nve_desktop_menu_apple_core.h"

#include <nve/desktop_menu/desktop_menu_common.hpp>

#include <vector>

namespace nve::desktop_menu {
namespace {

using nve::hybrid::ContextMenuRequest;
using nve::hybrid::DesktopMenuCapabilities;
using nve::hybrid::MenuEventSource;
using nve::hybrid::MenuItemPatch;
using nve::hybrid::MenuItemSpec;
using nve::hybrid::TrayIconSpec;
using nve::hybrid::TrayTrigger;

std::vector<NveDmAppleItem> pack_items(const std::vector<MenuItemSpec>& items) {
  std::vector<NveDmAppleItem> out;
  out.reserve(items.size());
  for (const auto& s : items) {
    out.push_back(NveDmAppleItem{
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

void throw_if_err(int32_t rc, const char* msg) {
  if (rc != NVE_DM_APPLE_OK) {
    throw nve::host::DirectError(rc, msg);
  }
}

std::string inspect_item_string(NveDmAppleHost* core, uint32_t item_id, bool key_equiv) {
  std::string out;
  if (core == nullptr) return out;
  auto cb = [](void* ctx, const uint8_t* ptr, size_t len) {
    if (ptr != nullptr && len > 0u) {
      static_cast<std::string*>(ctx)->assign(reinterpret_cast<const char*>(ptr), len);
    }
  };
  if (key_equiv) {
    (void)nve_dm_apple_inspect_item(core, item_id, nullptr, nullptr, nullptr, nullptr, nullptr, cb,
                                    &out);
  } else {
    (void)nve_dm_apple_inspect_item(core, item_id, nullptr, nullptr, nullptr, cb, &out, nullptr,
                                    nullptr);
  }
  return out;
}

}  // namespace

struct AppleDesktopMenuHost::Impl {
  std::unique_ptr<SinkGuard> sink_guard;
  NveDmAppleHost* core = nullptr;

  Impl(NveDirectEventSink sink, bool apply_to_nsapp)
      : sink_guard(std::make_unique<SinkGuard>(sink)) {
    const NveDmAppleCallbacks cbs{
        .ctx = sink_guard.get(),
        .on_menu_action = &on_core_menu_action,
        .on_context_menu_closed = &on_core_context_menu_closed,
        .on_tray_activated = &on_core_tray_activated,
    };
    core = nve_dm_apple_host_create(apply_to_nsapp ? 1u : 0u, cbs);
  }

  ~Impl() {
    if (sink_guard) sink_guard->invalidate();
    if (core != nullptr) {
      nve_dm_apple_host_destroy(core);
      core = nullptr;
    }
  }
};

AppleDesktopMenuHost::AppleDesktopMenuHost(NveDirectEventSink event_sink, bool apply_to_nsapp)
    : impl_(std::make_unique<Impl>(event_sink, apply_to_nsapp)) {}

AppleDesktopMenuHost::~AppleDesktopMenuHost() = default;

void AppleDesktopMenuHost::shutdown() noexcept {
  if (!impl_) return;
  impl_->sink_guard->invalidate();
  if (impl_->core != nullptr) {
    nve_dm_apple_host_shutdown(impl_->core);
  }
}

void AppleDesktopMenuHost::set_event_sink(NveDirectEventSink sink) noexcept {
  if (impl_) impl_->sink_guard->set_sink(sink);
}

void AppleDesktopMenuHost::set_target_surface(NveSurfaceToken token) noexcept {
  if (impl_) impl_->sink_guard->set_target_surface(token);
}

DesktopMenuCapabilities AppleDesktopMenuHost::capabilities(NveSurfaceToken) {
  uint8_t app = 0u, win = 0u, ctx = 0u, tray = 0u;
  nve_dm_apple_capabilities(&app, &win, &ctx, &tray);
  return DesktopMenuCapabilities{
      .hasAppMenuBar = app != 0u,
      .hasWindowMenuBar = win != 0u,
      .hasNativeContextMenu = ctx != 0u,
      .hasSystemTray = tray != 0u,
  };
}

void AppleDesktopMenuHost::setAppMenu(NveSurfaceToken, const std::vector<MenuItemSpec>& items) {
  const auto packed = pack_items(items);
  throw_if_err(nve_dm_apple_set_app_menu(impl_->core, packed.data(), packed.size()),
               "setAppMenu failed");
}

void AppleDesktopMenuHost::setWindowMenu(NveSurfaceToken, uint64_t windowId,
                                         const std::vector<MenuItemSpec>& items) {
  const auto packed = pack_items(items);
  throw_if_err(nve_dm_apple_set_window_menu(impl_->core, windowId, packed.data(), packed.size()),
               "setWindowMenu unsupported on Apple");
}

void AppleDesktopMenuHost::updateItem(NveSurfaceToken, const MenuItemPatch& patch) {
  const NveDmApplePatch raw{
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
  throw_if_err(nve_dm_apple_update_item(impl_->core, &raw), "updateItem failed");
}

void AppleDesktopMenuHost::showContextMenu(NveSurfaceToken surface, const ContextMenuRequest& req) {
  const auto packed = pack_items(req.items);
  const NveDmAppleContextMenuReq raw{
      .request_id = req.requestId,
      .window_id = req.windowId,
      .surface_id = surface.surface_id,
      .reload_gen = surface.reload_gen,
      .x = req.x,
      .y = req.y,
      .items = packed.data(),
      .item_count = packed.size(),
  };
  throw_if_err(nve_dm_apple_show_context_menu(impl_->core, &raw), "showContextMenu failed");
}

void AppleDesktopMenuHost::setTrayIcon(NveSurfaceToken, const TrayIconSpec& spec) {
  const auto packed = pack_items(spec.menuItems);
  const NveDmAppleTraySpec raw{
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
  throw_if_err(nve_dm_apple_set_tray_icon(impl_->core, &raw), "setTrayIcon failed");
}

void AppleDesktopMenuHost::removeTrayIcon(NveSurfaceToken, uint32_t trayId) {
  throw_if_err(nve_dm_apple_remove_tray_icon(impl_->core, trayId), "removeTrayIcon failed");
}

void* AppleDesktopMenuHost::app_menu_handle() const noexcept {
  return impl_ ? nve_dm_apple_app_menu_handle(impl_->core) : nullptr;
}

void* AppleDesktopMenuHost::item_handle(uint32_t item_id) const noexcept {
  return impl_ ? nve_dm_apple_item_handle(impl_->core, item_id) : nullptr;
}

void* AppleDesktopMenuHost::tray_item_handle(uint32_t tray_id) const noexcept {
  return impl_ ? nve_dm_apple_tray_item_handle(impl_->core, tray_id) : nullptr;
}

std::string AppleDesktopMenuHost::item_title(uint32_t item_id) const {
  return impl_ ? inspect_item_string(impl_->core, item_id, /*key_equiv=*/false) : std::string{};
}

bool AppleDesktopMenuHost::item_enabled(uint32_t item_id) const {
  uint8_t enabled = 0u;
  return impl_ &&
         nve_dm_apple_inspect_item(impl_->core, item_id, &enabled, nullptr, nullptr, nullptr,
                                   nullptr, nullptr, nullptr) != 0u &&
         enabled != 0u;
}

bool AppleDesktopMenuHost::item_checked(uint32_t item_id) const {
  uint8_t checked = 0u;
  return impl_ &&
         nve_dm_apple_inspect_item(impl_->core, item_id, nullptr, &checked, nullptr, nullptr,
                                   nullptr, nullptr, nullptr) != 0u &&
         checked != 0u;
}

std::string AppleDesktopMenuHost::item_key_equivalent(uint32_t item_id) const {
  return impl_ ? inspect_item_string(impl_->core, item_id, /*key_equiv=*/true) : std::string{};
}

uint64_t AppleDesktopMenuHost::item_modifier_mask(uint32_t item_id) const {
  uint64_t mask = 0ull;
  if (impl_ && nve_dm_apple_inspect_item(impl_->core, item_id, nullptr, nullptr, &mask, nullptr,
                                         nullptr, nullptr, nullptr) != 0u) {
    return mask;
  }
  return 0ull;
}

bool AppleDesktopMenuHost::perform_item_action(uint32_t item_id) {
  return impl_ && nve_dm_apple_perform_item_action(impl_->core, item_id) != 0u;
}

bool AppleDesktopMenuHost::perform_tray_click(uint32_t tray_id, TrayTrigger trigger, float x,
                                              float y) {
  return impl_ &&
         nve_dm_apple_perform_tray_click(impl_->core, tray_id, static_cast<uint8_t>(trigger), x,
                                         y) != 0u;
}

}  // namespace nve::desktop_menu
