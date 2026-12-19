#include <nv/desktop_menu/apple/host.hpp>
#include <nv/host/service_registry.hpp>

#include "nv/desktop_menu/apple/core.h"

#include <nv/desktop_menu/common.hpp>

#include <TargetConditionals.h>
#include <atomic>
#include <cstring>
#include <mutex>
#include <utility>
#include <vector>

namespace nv::desktop_menu {
namespace {

using nv::hybrid::ContextMenuRequest;
using nv::hybrid::DesktopMenuCapabilities;
using nv::hybrid::MenuItemPatch;
using nv::hybrid::MenuItemSpec;
using nv::hybrid::TrayAnchorRect;
using nv::hybrid::TrayIconPatch;
using nv::hybrid::TrayIconSpec;
using nv::hybrid::TrayTrigger;

void throw_if_err(int32_t rc, const char* msg) {
  if (rc != NV_DM_APPLE_OK) {
    throw nv::host::DirectError(rc, msg);
  }
}

NvDmAppleCallbacks make_apple_callbacks(SinkGuard* guard, bool include_tray_avail = true) noexcept {
  return NvDmAppleCallbacks{
      .ctx = guard,
      .on_menu_action = &on_core_menu_action,
      .on_context_menu_closed = &on_core_context_menu_closed,
      .on_tray_activated = &on_core_tray_activated,
      .on_tray_availability_changed =
          include_tray_avail ? &on_core_tray_availability_changed : nullptr,
  };
}

constexpr uint8_t kAppleTrayAvailable =
#if TARGET_OS_OSX
    1u;
#else
    0u;
#endif

std::string inspect_item_string(NvDmAppleHost* core, uint32_t item_id, bool key_equiv) {
  std::string out;
  if (core == nullptr) return out;
  auto cb = [](void* ctx, const uint8_t* ptr, size_t len) {
    if (ptr != nullptr && len > 0u) {
      static_cast<std::string*>(ctx)->assign(reinterpret_cast<const char*>(ptr), len);
    }
  };
  if (key_equiv) {
    (void)nv_dm_apple_inspect_item(core, item_id, nullptr, nullptr, nullptr, nullptr, nullptr, cb,
                                    &out);
  } else {
    (void)nv_dm_apple_inspect_item(core, item_id, nullptr, nullptr, nullptr, cb, &out, nullptr,
                                    nullptr);
  }
  return out;
}

}  // namespace

struct AppleDesktopMenuHost::Impl {
  std::unique_ptr<SinkGuard> sink_guard;
  std::mutex mu;
  std::atomic<NvDmAppleHost*> core{nullptr};
  bool apply_to_nsapp = false;
  bool shut_down = false;
  std::vector<std::pair<uint32_t, void*>> pending_windows;

  Impl(NvDirectEventSink sink, bool apply_flag)
      : sink_guard(std::make_unique<SinkGuard>(sink)), apply_to_nsapp(apply_flag) {
    if (sink.emit_fn != nullptr) {
      on_core_tray_availability_changed(sink_guard.get(), kAppleTrayAvailable);
    }
  }

  NvDmAppleHost* raw_core() const noexcept { return core.load(std::memory_order_acquire); }

  NvDmAppleHost* ensure_core() noexcept {
    if (NvDmAppleHost* existing = core.load(std::memory_order_acquire); existing != nullptr) {
      return existing;
    }
    std::vector<std::pair<uint32_t, void*>> to_bind;
    NvDmAppleHost* created = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu);
      if (NvDmAppleHost* existing = core.load(std::memory_order_relaxed); existing != nullptr) {
        return existing;
      }
      if (shut_down) return nullptr;
      // Tray availability was already pushed lazily in ctor / `set_event_sink`; avoid duplicate emit.
      created = nv_dm_apple_host_create(apply_to_nsapp ? 1u : 0u,
                                        make_apple_callbacks(sink_guard.get(), false));
      core.store(created, std::memory_order_release);
      to_bind.swap(pending_windows);
    }
    if (created != nullptr) {
      for (const auto& [sid, win] : to_bind) nv_dm_apple_bind_window(created, sid, win);
    }
    return created;
  }

  ~Impl() {
    if (sink_guard) sink_guard->invalidate();
    NvDmAppleHost* existing = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu);
      shut_down = true;
      pending_windows.clear();
      existing = core.exchange(nullptr, std::memory_order_acq_rel);
    }
    if (existing != nullptr) nv_dm_apple_host_destroy(existing);
  }
};

AppleDesktopMenuHost::AppleDesktopMenuHost(NvDirectEventSink event_sink, bool apply_to_nsapp)
    : impl_(std::make_unique<Impl>(event_sink, apply_to_nsapp)) {}

AppleDesktopMenuHost::~AppleDesktopMenuHost() = default;

void AppleDesktopMenuHost::shutdown() noexcept {
  if (!impl_) return;
  impl_->sink_guard->invalidate();
  NvDmAppleHost* existing = nullptr;
  {
    std::lock_guard<std::mutex> lock(impl_->mu);
    impl_->shut_down = true;
    impl_->pending_windows.clear();
    existing = impl_->core.load(std::memory_order_acquire);
  }
  if (existing != nullptr) nv_dm_apple_host_shutdown(existing);
}

void AppleDesktopMenuHost::set_event_sink(NvDirectEventSink sink) noexcept {
  if (!impl_) return;
  impl_->sink_guard->set_sink(sink);
  if (sink.emit_fn != nullptr) {
    if (NvDmAppleHost* existing = impl_->raw_core(); existing != nullptr) {
      nv_dm_apple_host_set_callbacks(existing, make_apple_callbacks(impl_->sink_guard.get()));
    } else {
      bool active = false;
      {
        std::lock_guard<std::mutex> lock(impl_->mu);
        active = !impl_->shut_down;
      }
      if (active) on_core_tray_availability_changed(impl_->sink_guard.get(), kAppleTrayAvailable);
    }
  }
}

void AppleDesktopMenuHost::set_target_surface(NvSurfaceToken token) noexcept {
  if (impl_) impl_->sink_guard->set_target_surface(token);
}

void AppleDesktopMenuHost::bind_window(uint32_t surface_id, void* ns_window) noexcept {
  if (!impl_ || surface_id == 0u) return;
  if (NvDmAppleHost* existing = impl_->raw_core(); existing != nullptr) {
    nv_dm_apple_bind_window(existing, surface_id, ns_window);
    return;
  }
  std::lock_guard<std::mutex> lock(impl_->mu);
  if (NvDmAppleHost* existing = impl_->core.load(std::memory_order_relaxed); existing != nullptr) {
    nv_dm_apple_bind_window(existing, surface_id, ns_window);
    return;
  }
  if (impl_->shut_down) return;
  std::erase_if(impl_->pending_windows,
                [surface_id](const auto& p) { return p.first == surface_id; });
  if (ns_window != nullptr) impl_->pending_windows.emplace_back(surface_id, ns_window);
}

void AppleDesktopMenuHost::unbind_window(uint32_t surface_id) noexcept {
  bind_window(surface_id, nullptr);
}

DesktopMenuCapabilities AppleDesktopMenuHost::capabilities(NvSurfaceToken) {
  NvDmCCapabilities raw{};
  nv_dm_apple_capabilities(&raw);
  return caps_from_c(raw);
}

void AppleDesktopMenuHost::setAppMenu(NvSurfaceToken, const std::vector<MenuItemSpec>& items) {
  const auto packed = pack_item_views(items);
  throw_if_err(nv_dm_apple_set_app_menu(impl_->ensure_core(), packed.data(), packed.size()),
               "setAppMenu failed");
}

void AppleDesktopMenuHost::setWindowMenu(NvSurfaceToken, uint32_t surfaceId,
                                         const std::vector<MenuItemSpec>& items) {
  const auto packed = pack_item_views(items);
  throw_if_err(
      nv_dm_apple_set_window_menu(impl_->ensure_core(), surfaceId, packed.data(), packed.size()),
      "setWindowMenu unsupported on Apple");
}

void AppleDesktopMenuHost::updateItem(NvSurfaceToken, const MenuItemPatch& patch) {
  const NvDmApplePatch raw{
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
  throw_if_err(nv_dm_apple_update_item(impl_->ensure_core(), &raw), "updateItem failed");
}

void AppleDesktopMenuHost::showContextMenu(NvSurfaceToken surface, const ContextMenuRequest& req) {
  const auto packed = pack_item_views(req.items);
  const NvDmAppleContextMenuReq raw{
      .request_id = req.requestId,
      .target_surface_id = req.surfaceId,
      .surface_id = surface.surface_id,
      .reload_gen = surface.reload_gen,
      .x = req.x,
      .y = req.y,
      .items = packed.data(),
      .item_count = packed.size(),
  };
  throw_if_err(nv_dm_apple_show_context_menu(impl_->ensure_core(), &raw), "showContextMenu failed");
}

void AppleDesktopMenuHost::setTrayIcon(NvSurfaceToken, const TrayIconSpec& spec) {
  const auto packed_items = pack_item_views(spec.menuItems);
  const auto packed_frames = pack_frame_views(spec.iconFrames);
  const NvDmAppleTraySpec raw{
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
  throw_if_err(nv_dm_apple_set_tray_icon(impl_->ensure_core(), &raw), "setTrayIcon failed");
}

void AppleDesktopMenuHost::updateTrayIcon(NvSurfaceToken, const TrayIconPatch& patch) {
  const NvDmCTrayPatchView raw{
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
  throw_if_err(nv_dm_apple_update_tray_icon(impl_->ensure_core(), &raw), "updateTrayIcon failed");
}

void AppleDesktopMenuHost::removeTrayIcon(NvSurfaceToken, uint32_t trayId) {
  throw_if_err(nv_dm_apple_remove_tray_icon(impl_->ensure_core(), trayId), "removeTrayIcon failed");
}

std::optional<TrayAnchorRect> AppleDesktopMenuHost::getTrayAnchorRect(NvSurfaceToken,
                                                                      uint32_t trayId) {
  NvDmCTrayAnchorRect raw{};
  const int32_t rc = nv_dm_apple_get_tray_anchor_rect(impl_->ensure_core(), trayId, &raw);
  if (rc == NV_DM_APPLE_OK_NONE) return std::nullopt;
  throw_if_err(rc, "getTrayAnchorRect failed");
  return tray_anchor_from_c(raw);
}

void* AppleDesktopMenuHost::app_menu_handle() const noexcept {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  return core != nullptr ? nv_dm_apple_app_menu_handle(core) : nullptr;
}

void* AppleDesktopMenuHost::item_handle(uint32_t item_id) const noexcept {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  return core != nullptr ? nv_dm_apple_item_handle(core, item_id) : nullptr;
}

void* AppleDesktopMenuHost::tray_item_handle(uint32_t tray_id) const noexcept {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  return core != nullptr ? nv_dm_apple_tray_item_handle(core, tray_id) : nullptr;
}

std::string AppleDesktopMenuHost::item_title(uint32_t item_id) const {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  return core != nullptr ? inspect_item_string(core, item_id, /*key_equiv=*/false) : std::string{};
}

bool AppleDesktopMenuHost::item_enabled(uint32_t item_id) const {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  uint8_t enabled = 0u;
  return core != nullptr &&
         nv_dm_apple_inspect_item(core, item_id, &enabled, nullptr, nullptr, nullptr, nullptr,
                                   nullptr, nullptr) != 0u &&
         enabled != 0u;
}

bool AppleDesktopMenuHost::item_checked(uint32_t item_id) const {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  uint8_t checked = 0u;
  return core != nullptr &&
         nv_dm_apple_inspect_item(core, item_id, nullptr, &checked, nullptr, nullptr, nullptr,
                                   nullptr, nullptr) != 0u &&
         checked != 0u;
}

std::string AppleDesktopMenuHost::item_key_equivalent(uint32_t item_id) const {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  return core != nullptr ? inspect_item_string(core, item_id, /*key_equiv=*/true) : std::string{};
}

uint64_t AppleDesktopMenuHost::item_modifier_mask(uint32_t item_id) const {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  uint64_t mask = 0ull;
  if (core != nullptr &&
      nv_dm_apple_inspect_item(core, item_id, nullptr, nullptr, &mask, nullptr, nullptr, nullptr,
                                nullptr) != 0u) {
    return mask;
  }
  return 0ull;
}

bool AppleDesktopMenuHost::perform_item_action(uint32_t item_id) {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  return core != nullptr && nv_dm_apple_perform_item_action(core, item_id) != 0u;
}

bool AppleDesktopMenuHost::perform_tray_click(uint32_t tray_id, TrayTrigger trigger) {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  return core != nullptr &&
         nv_dm_apple_perform_tray_click(core, tray_id, static_cast<uint8_t>(trigger)) != 0u;
}

bool AppleDesktopMenuHost::dispatch_tray_event_for_test(uint32_t tray_id, void* ns_event,
                                                        bool* out_would_pop_menu) {
  NvDmAppleHost* core = impl_ ? impl_->raw_core() : nullptr;
  uint8_t would_pop = 0u;
  const bool handled =
      core != nullptr &&
      nv_dm_apple_dispatch_tray_event_for_test(core, tray_id, ns_event, &would_pop) != 0u;
  if (out_would_pop_menu != nullptr) *out_would_pop_menu = would_pop != 0u;
  return handled;
}

void AppleDesktopMenuHost::flip_screen_rect(double origin_x, double origin_y, double width,
                                            double height, double primary_height, float* out_x,
                                            float* out_y, float* out_w, float* out_h) noexcept {
  nv_dm_apple_flip_screen_rect(origin_x, origin_y, width, height, primary_height, out_x, out_y,
                                out_w, out_h);
}

namespace {
struct DesktopMenuAppleDefaultState {
  std::mutex mu;
  std::shared_ptr<nv::host::LocalEventHub> hub;
  std::shared_ptr<AppleDesktopMenuHost> host;
};
DesktopMenuAppleDefaultState& default_dm_state() {
  static auto* s = new DesktopMenuAppleDefaultState();
  return *s;
}
struct DesktopMenuAppleAutoRegister {
  DesktopMenuAppleAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::DesktopMenuProvider>(
        nv::hybrid::DesktopMenuClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::DesktopMenuProvider> {
          auto& st = default_dm_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (!st.host) st.host = std::make_shared<AppleDesktopMenuHost>(st.hub->direct_event_sink());
          return st.host;
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::DesktopMenuClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto& st = default_dm_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (st.host) st.host->set_event_sink(st.hub->direct_event_sink());
          return st.hub;
        });
  }
};
const DesktopMenuAppleAutoRegister g_desktop_menu_apple_autoregister{};
}  // namespace

}  // namespace nv::desktop_menu

extern "C" void nv_desktop_menu_apple_autoregister_anchor() noexcept {}
