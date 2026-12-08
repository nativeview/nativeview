// Shared menu trees, multi-DPI tray icon frames, negative probes, and generated wire event
// formatting shared by the Qt 6 and GTK4 `nativeview-desktop-menu` standalone showcases.
#pragma once

#include <cstdint>
#include <span>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>

#include <nv/desktop_menu/DesktopMenuHybridSpec.generated.hpp>

namespace nv::desktop_menu::showcase {

inline constexpr uint32_t kSurfaceId = 1u;
inline constexpr uint32_t kTrayId = 7u;

inline constexpr uint32_t kFileMenuId = 10u;
inline constexpr uint32_t kNewItemId = 11u;
inline constexpr uint32_t kOpenItemId = 12u;
inline constexpr uint32_t kFileSepId = 13u;
inline constexpr uint32_t kQuitItemId = 14u;

inline constexpr uint32_t kViewMenuId = 20u;
inline constexpr uint32_t kWordWrapItemId = 21u;
inline constexpr uint32_t kViewSepId = 22u;
inline constexpr uint32_t kThemeLightId = 23u;
inline constexpr uint32_t kThemeDarkId = 24u;

inline constexpr uint32_t kCtxCopyId = 101u;
inline constexpr uint32_t kCtxPasteId = 102u;
inline constexpr uint32_t kCtxSepId = 103u;
inline constexpr uint32_t kCtxInspectId = 104u;

inline nv::hybrid::MenuItemSpec make_item(uint32_t id, uint32_t parent_id,
                                          nv::hybrid::MenuItemKind kind, std::string label,
                                          std::string accel = {}, bool enabled = true,
                                          bool checked = false, uint16_t radio_group = 0u,
                                          nv::hybrid::PredefinedMenuRole role =
                                              nv::hybrid::PredefinedMenuRole::None) {
  nv::hybrid::MenuItemSpec spec{};
  spec.id = id;
  spec.parentId = parent_id;
  spec.kind = kind;
  spec.role = role;
  spec.label = std::move(label);
  spec.accelerator = std::move(accel);
  spec.enabled = enabled;
  spec.checked = checked;
  spec.radioGroup = radio_group;
  return spec;
}

inline std::vector<nv::hybrid::MenuItemSpec> build_sample_app_menu() {
  using nv::hybrid::MenuItemKind;
  using nv::hybrid::PredefinedMenuRole;
  return {
      make_item(kFileMenuId, 0u, MenuItemKind::Submenu, "File"),
      make_item(kNewItemId, kFileMenuId, MenuItemKind::Action, "New Document", "CmdOrCtrl+N"),
      make_item(kOpenItemId, kFileMenuId, MenuItemKind::Action, "Open...", "CmdOrCtrl+O"),
      make_item(kFileSepId, kFileMenuId, MenuItemKind::Separator, ""),
      make_item(kQuitItemId, kFileMenuId, MenuItemKind::Action, "Quit Showcase", "CmdOrCtrl+Q",
                true, false, 0u, PredefinedMenuRole::Quit),
      make_item(kViewMenuId, 0u, MenuItemKind::Submenu, "View"),
      make_item(kWordWrapItemId, kViewMenuId, MenuItemKind::Checkbox, "Word Wrap", "Alt+Z", true,
                true),
      make_item(kViewSepId, kViewMenuId, MenuItemKind::Separator, ""),
      make_item(kThemeLightId, kViewMenuId, MenuItemKind::Radio, "Light Theme", "", true, true, 1u),
      make_item(kThemeDarkId, kViewMenuId, MenuItemKind::Radio, "Dark Theme", "", true, false, 1u),
  };
}

inline std::vector<nv::hybrid::MenuItemSpec> build_sample_context_menu() {
  using nv::hybrid::MenuItemKind;
  return {
      make_item(kCtxCopyId, 0u, MenuItemKind::Action, "Copy", "CmdOrCtrl+C"),
      make_item(kCtxPasteId, 0u, MenuItemKind::Action, "Paste", "CmdOrCtrl+V"),
      make_item(kCtxSepId, 0u, MenuItemKind::Separator, ""),
      make_item(kCtxInspectId, 0u, MenuItemKind::Action, "Inspect Surface"),
  };
}

inline std::vector<nv::hybrid::MenuItemSpec> build_embedded_nul_menu() {
  std::string bad_label("Bad");
  bad_label.push_back('\0');
  bad_label.append("Label");
  return {
      make_item(900u, 0u, nv::hybrid::MenuItemKind::Submenu, "Probe"),
      make_item(901u, 900u, nv::hybrid::MenuItemKind::Action, std::move(bad_label)),
  };
}

inline nv::hybrid::TrayIconFrame make_checker_frame(uint32_t dim, uint16_t scale_x100) {
  nv::hybrid::TrayIconFrame frame{};
  frame.width = dim;
  frame.height = dim;
  frame.scaleX100 = scale_x100;
  frame.rgba.resize(static_cast<size_t>(dim) * static_cast<size_t>(dim) * 4u);
  for (uint32_t y = 0; y < dim; ++y) {
    for (uint32_t x = 0; x < dim; ++x) {
      const bool light = (((x / 4u) + (y / 4u)) & 1u) == 0u;
      const size_t off = (static_cast<size_t>(y) * dim + x) * 4u;
      frame.rgba[off + 0u] = light ? 0x38u : 0x1Du;
      frame.rgba[off + 1u] = light ? 0xBDu : 0x4Eu;
      frame.rgba[off + 2u] = light ? 0xF8u : 0xD8u;
      frame.rgba[off + 3u] = 0xFFu;
    }
  }
  return frame;
}

inline nv::hybrid::TrayIconSpec build_sample_tray_spec() {
  nv::hybrid::TrayIconSpec spec{};
  spec.trayId = kTrayId;
  spec.title = "NV";
  spec.tooltip = "NativeView Desktop Menu Showcase";
  spec.accessibleLabel = "NativeView Tray";
  spec.iconFrames = {make_checker_frame(16u, 100u), make_checker_frame(32u, 200u)};
  spec.isTemplate = false;
  spec.visible = true;
  spec.menuOnLeftClick = false;
  spec.menuItems = {
      make_item(201u, 0u, nv::hybrid::MenuItemKind::Action, "Show Window"),
      make_item(202u, 0u, nv::hybrid::MenuItemKind::Separator, ""),
      make_item(203u, 0u, nv::hybrid::MenuItemKind::Action, "Quit"),
  };
  return spec;
}

struct DecodedEvent {
  uint32_t event_id = 0u;
  uint32_t item_id = 0u;
  uint64_t request_id = 0u;
  std::string summary;
};

inline DecodedEvent decode_wire_event(uint32_t event_id, const uint8_t* ptr, size_t len) {
  DecodedEvent out{};
  out.event_id = event_id;
  nv::host::WireReader reader(std::span<const uint8_t>(ptr, len));
  switch (event_id) {
    case NV_MOD_DESKTOP_MENU_EVENT_MENU_ACTION: {
      const auto ev = nv::hybrid::DesktopMenuMenuActionEvent::decode_wire(reader);
      if (!reader.require_end()) throw std::runtime_error("trailing bytes in menuAction");
      out.item_id = ev.itemId;
      out.summary = "menuAction(item=" + std::to_string(ev.itemId) +
                    ", source=" + std::to_string(static_cast<int>(ev.source)) + ")";
      break;
    }
    case NV_MOD_DESKTOP_MENU_EVENT_CONTEXT_MENU_CLOSED: {
      const auto ev = nv::hybrid::DesktopMenuContextMenuClosedEvent::decode_wire(reader);
      if (!reader.require_end()) throw std::runtime_error("trailing bytes in contextMenuClosed");
      out.request_id = ev.requestId;
      out.summary = "contextMenuClosed(req=" + std::to_string(ev.requestId) + ")";
      break;
    }
    case NV_MOD_DESKTOP_MENU_EVENT_TRAY_ACTIVATED: {
      const auto ev = nv::hybrid::DesktopMenuTrayActivatedEvent::decode_wire(reader);
      if (!reader.require_end()) throw std::runtime_error("trailing bytes in trayActivated");
      out.summary = "trayActivated(tray=" + std::to_string(ev.trayId) +
                    ", trigger=" + std::to_string(static_cast<int>(ev.trigger)) + ")";
      break;
    }
    case NV_MOD_DESKTOP_MENU_EVENT_TRAY_AVAILABILITY_CHANGED: {
      const auto ev = nv::hybrid::DesktopMenuTrayAvailabilityChangedEvent::decode_wire(reader);
      if (!reader.require_end()) throw std::runtime_error("trailing bytes in trayAvailabilityChanged");
      out.summary = std::string("trayAvailabilityChanged(available=") +
                    (ev.available ? "true" : "false") + ")";
      break;
    }
    default:
      out.summary = "unknownEvent(id=" + std::to_string(event_id) + ")";
      break;
  }
  return out;
}

}  // namespace nv::desktop_menu::showcase
