// Shared ingress DAG/RGBA validator and zero-dependency portable keyboard accelerator parser
// for all C++20 / Objective-C++ `nativeview-desktop-menu` native host leaves (macOS, Win32, GTK4, Qt 6).
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <limits>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

#include "DesktopMenuHybridSpec.generated.hpp"
#include "helpers_c.h"

#include <nv/host/ascii.hpp>

namespace nv::desktop_menu {

inline constexpr size_t kMaxMenuItems = 2048u;
inline constexpr uint8_t kMaxMenuDepth = 16u;
inline constexpr uint32_t kMaxTrayIconDim = NV_DM_MAX_TRAY_ICON_DIM;
inline constexpr size_t kMaxTrayIconFrames = NV_DM_MAX_TRAY_ICON_FRAMES;
inline constexpr uint16_t kMinTrayIconScaleX100 = NV_DM_MIN_TRAY_ICON_SCALE_X100;
inline constexpr uint16_t kMaxTrayIconScaleX100 = NV_DM_MAX_TRAY_ICON_SCALE_X100;

/// Borrowed C views of `items` for the OS cores (valid while `items` lives).
inline std::vector<NvDmCItemView> pack_item_views(const std::vector<nv::hybrid::MenuItemSpec>& items) {
  std::vector<NvDmCItemView> out;
  out.reserve(items.size());
  for (const auto& s : items) {
    out.push_back(NvDmCItemView{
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

/// Borrowed C views of `frames` for the OS cores (valid while `frames` lives).
inline std::vector<NvDmCTrayFrameView> pack_frame_views(const std::vector<nv::hybrid::TrayIconFrame>& frames) {
  std::vector<NvDmCTrayFrameView> out;
  out.reserve(frames.size());
  for (const auto& f : frames) {
    out.push_back(NvDmCTrayFrameView{
        .width = f.width,
        .height = f.height,
        .scale_x100 = f.scaleX100,
        .rgba = f.rgba.data(),
        .rgba_len = f.rgba.size(),
    });
  }
  return out;
}

/// Packs a `MenuItemPatch` into a borrowed platform C patch struct (`NvDmApplePatch` / `NvDmWinPatch`).
template <class PatchT>
[[nodiscard]] inline PatchT pack_item_patch(const nv::hybrid::MenuItemPatch& patch) noexcept {
  return PatchT{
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
}

/// Packs a `TrayIconSpec` + borrowed views into a platform C tray spec (`NvDmAppleTraySpec` / `NvDmWinTraySpec`).
template <class TraySpecT>
[[nodiscard]] inline TraySpecT pack_tray_spec(
    const nv::hybrid::TrayIconSpec& spec, const std::vector<NvDmCItemView>& packed_items,
    const std::vector<NvDmCTrayFrameView>& packed_frames) noexcept {
  return TraySpecT{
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
}

/// Packs a `TrayIconPatch` into a borrowed `NvDmCTrayPatchView`.
[[nodiscard]] inline NvDmCTrayPatchView pack_tray_patch(const nv::hybrid::TrayIconPatch& patch) noexcept {
  return NvDmCTrayPatchView{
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
}

inline nv::hybrid::TrayAnchorRect tray_anchor_from_c(const NvDmCTrayAnchorRect& raw) noexcept {
  nv::hybrid::TrayAnchorRect out{};
  out.x = raw.x;
  out.y = raw.y;
  out.width = raw.width;
  out.height = raw.height;
  out.scaleFactor = raw.scale_factor;
  out.displayId = raw.display_id;
  out.barEdge = nv::hybrid::is_valid_BarEdge(raw.bar_edge)
                    ? static_cast<nv::hybrid::BarEdge>(raw.bar_edge)
                    : nv::hybrid::BarEdge::Unknown;
  out.isExact = raw.is_exact != 0u;
  out.reserved0 = 0u;
  out.reserved1 = 0u;
  return out;
}

inline NvDmCTrayAnchorRect tray_anchor_to_c(const nv::hybrid::TrayAnchorRect& src) noexcept {
  NvDmCTrayAnchorRect raw{};
  raw.x = src.x;
  raw.y = src.y;
  raw.width = src.width;
  raw.height = src.height;
  raw.scale_factor = src.scaleFactor;
  raw.display_id = src.displayId;
  raw.bar_edge = static_cast<uint8_t>(src.barEdge);
  raw.is_exact = src.isExact ? 1u : 0u;
  raw.reserved0 = 0u;
  raw.reserved1 = 0u;
  return raw;
}

inline nv::hybrid::DesktopMenuCapabilities caps_from_c(const NvDmCCapabilities& raw) noexcept {
  return nv::hybrid::DesktopMenuCapabilities{
      .hasAppMenuBar = raw.has_app_menu_bar != 0u,
      .hasWindowMenuBar = raw.has_window_menu_bar != 0u,
      .hasNativeContextMenu = raw.has_native_context_menu != 0u,
      .hasSystemTray = raw.has_system_tray != 0u,
      .hasTrayTitle = raw.has_tray_title != 0u,
      .hasTrayAnchorRect = raw.has_tray_anchor_rect != 0u,
      .hasTraySplitClicks = raw.has_tray_split_clicks != 0u,
      .reserved = 0u,
  };
}

/// Thread-safe event-sink lifetime guard shared across async popups, signal callbacks, and teardown.
/// Calling `invalidate()` on teardown atomically prevents any queued/late callback from reading a
/// dangling `sink_ctx`.
struct SinkGuard final {
  std::mutex mu;
  bool alive = true;
  NvDirectEventSink sink{nullptr, nullptr};
  NvSurfaceToken target_surface{0u, 0u};

  explicit SinkGuard(NvDirectEventSink initial = NvDirectEventSink{nullptr, nullptr}) noexcept
      : sink(initial) {}

  void set_sink(NvDirectEventSink next) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    if (alive) sink = next;
  }

  void set_target_surface(NvSurfaceToken token) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    if (alive) target_surface = token;
  }

  void invalidate() noexcept {
    std::lock_guard<std::mutex> lock(mu);
    alive = false;
    sink = NvDirectEventSink{nullptr, nullptr};
  }

  [[nodiscard]] bool snapshot(NvDirectEventSink& out_sink, NvSurfaceToken& out_surface,
                              NvSurfaceToken surface_override = NvSurfaceToken{0u, 0u}) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    if (!alive || sink.emit_fn == nullptr) {
      out_sink = NvDirectEventSink{nullptr, nullptr};
      out_surface = NvSurfaceToken{0u, 0u};
      return false;
    }
    out_sink = sink;
    out_surface = surface_override.surface_id != 0u ? surface_override : target_surface;
    return true;
  }

  [[nodiscard]] bool is_alive() noexcept {
    std::lock_guard<std::mutex> lock(mu);
    return alive;
  }

  bool emit_menu_action(nv::hybrid::MenuEventSource source, uint32_t surface_id, uint32_t item_id,
                        NvSurfaceToken surface_override = NvSurfaceToken{0u, 0u}) noexcept {
    NvDirectEventSink s{};
    NvSurfaceToken surf{};
    if (!snapshot(s, surf, surface_override)) return false;
    return nv::hybrid::DesktopMenuHostRegistration::pushMenuAction(s, surf, source, surface_id, item_id) >= 0;
  }

  bool emit_context_menu_closed(uint64_t request_id,
                                NvSurfaceToken surface_override = NvSurfaceToken{0u, 0u}) noexcept {
    NvDirectEventSink s{};
    NvSurfaceToken surf{};
    if (!snapshot(s, surf, surface_override)) return false;
    return nv::hybrid::DesktopMenuHostRegistration::pushContextMenuClosed(s, surf, request_id) >= 0;
  }

  bool emit_tray_activated(uint32_t tray_id, nv::hybrid::TrayTrigger trigger,
                           const nv::hybrid::TrayAnchorRect& anchor,
                           NvSurfaceToken surface_override = NvSurfaceToken{0u, 0u}) noexcept {
    NvDirectEventSink s{};
    NvSurfaceToken surf{};
    if (!snapshot(s, surf, surface_override)) return false;
    return nv::hybrid::DesktopMenuHostRegistration::pushTrayActivated(s, surf, tray_id, trigger, anchor) >= 0;
  }

  bool emit_tray_availability_changed(bool available,
                                      NvSurfaceToken surface_override = NvSurfaceToken{0u, 0u}) noexcept {
    NvDirectEventSink s{};
    NvSurfaceToken surf{};
    if (!snapshot(s, surf, surface_override)) return false;
    return nv::hybrid::DesktopMenuHostRegistration::pushTrayAvailabilityChanged(s, surf, available) >= 0;
  }
};

/// Shared C-ABI callback trampolines forwarding core menu/tray events to a `SinkGuard*`.
inline void on_core_menu_action(void* ctx, uint32_t surface_id, uint32_t reload_gen, uint8_t source,
                                uint32_t target_surface_id, uint32_t item_id) noexcept {
  auto* guard = static_cast<SinkGuard*>(ctx);
  if (guard == nullptr) return;
  (void)guard->emit_menu_action(static_cast<nv::hybrid::MenuEventSource>(source), target_surface_id,
                                item_id, NvSurfaceToken{surface_id, reload_gen});
}

inline void on_core_context_menu_closed(void* ctx, uint32_t surface_id, uint32_t reload_gen,
                                        uint64_t request_id) noexcept {
  auto* guard = static_cast<SinkGuard*>(ctx);
  if (guard == nullptr) return;
  (void)guard->emit_context_menu_closed(request_id, NvSurfaceToken{surface_id, reload_gen});
}

inline void on_core_tray_activated(void* ctx, uint32_t surface_id, uint32_t reload_gen,
                                   uint32_t tray_id, uint8_t trigger,
                                   const NvDmCTrayAnchorRect* anchor) noexcept {
  auto* guard = static_cast<SinkGuard*>(ctx);
  if (guard == nullptr) return;
  const nv::hybrid::TrayAnchorRect rect =
      anchor != nullptr ? tray_anchor_from_c(*anchor) : nv::hybrid::TrayAnchorRect{};
  (void)guard->emit_tray_activated(tray_id, static_cast<nv::hybrid::TrayTrigger>(trigger), rect,
                                   NvSurfaceToken{surface_id, reload_gen});
}

inline void on_core_tray_availability_changed(void* ctx, uint8_t available) noexcept {
  auto* guard = static_cast<SinkGuard*>(ctx);
  if (guard == nullptr) return;
  (void)guard->emit_tray_availability_changed(available != 0u);
}

using nv::host::ascii_has_nul;

/// Escapes `&` as `&&` so Win32 and Qt display literal ampersands instead of underlined mnemonics.
inline std::string escape_mnemonic_ampersand(std::string_view text) {
  std::string out;
  out.reserve(text.size());
  for (char c : text) {
    if (c == '&') out.push_back('&');
    out.push_back(c);
  }
  return out;
}

/// Escapes `_` as `__` so GTK4 `GMenu` displays literal underscores instead of mnemonics.
inline std::string escape_mnemonic_underscore(std::string_view text) {
  std::string out;
  out.reserve(text.size());
  for (char c : text) {
    if (c == '_') out.push_back('_');
    out.push_back(c);
  }
  return out;
}

inline void validate_menu_items(const std::vector<nv::hybrid::MenuItemSpec>& items) {
  if (items.size() > kMaxMenuItems) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "menu exceeds 2048 items");
  }
  if (items.empty()) return;

  struct SeenEntry {
    uint8_t depth;
    bool is_submenu;
  };
  std::unordered_map<uint32_t, SeenEntry> seen;
  seen.reserve(items.size());

  for (const auto& item : items) {
    if (item.id == 0u) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "menu item id must be non-zero");
    }
    if (ascii_has_nul(item.label) || ascii_has_nul(item.accelerator)) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "menu item strings must not contain embedded NUL");
    }
    uint8_t depth = 1u;
    if (item.parentId != 0u) {
      const auto it = seen.find(item.parentId);
      if (it == seen.end() || !it->second.is_submenu) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "dangling, forward, cyclic, or non-submenu parent_id");
      }
      if (it->second.depth >= kMaxMenuDepth) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "menu nesting depth exceeds 16");
      }
      depth = static_cast<uint8_t>(it->second.depth + 1u);
    }
    const auto [_, inserted] = seen.emplace(item.id, SeenEntry{depth, item.kind == nv::hybrid::MenuItemKind::Submenu});
    if (!inserted) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "duplicate menu item id");
    }
  }
}

inline void validate_menu_item_patch(const nv::hybrid::MenuItemPatch& patch) {
  if (patch.itemId == 0u) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "patch item_id must be non-zero");
  }
  if (patch.label.has_value() && ascii_has_nul(*patch.label)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "patch label must not contain embedded NUL");
  }
}

inline void validate_context_menu_request(const nv::hybrid::ContextMenuRequest& req) {
  if (req.requestId == 0u || !std::isfinite(req.x) || !std::isfinite(req.y)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid context menu request");
  }
  validate_menu_items(req.items);
}

inline void validate_tray_icon_spec(const nv::hybrid::TrayIconSpec& spec) {
  if (spec.trayId == 0u) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "tray_id must be non-zero");
  }
  if (ascii_has_nul(spec.title) || ascii_has_nul(spec.tooltip) || ascii_has_nul(spec.accessibleLabel)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "tray strings must not contain embedded NUL");
  }
  if (spec.iconFrames.size() > kMaxTrayIconFrames) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "tray icon_frames exceeds 4");
  }
  for (const auto& frame : spec.iconFrames) {
    if (frame.width == 0u || frame.height == 0u || frame.width > kMaxTrayIconDim ||
        frame.height > kMaxTrayIconDim) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "tray icon frame dimensions out of range (1..=256)");
    }
    if (frame.scaleX100 != 0u &&
        (frame.scaleX100 < kMinTrayIconScaleX100 || frame.scaleX100 > kMaxTrayIconScaleX100)) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "tray icon frame scale_x100 out of range (0 or 50..=1000)");
    }
    const uint64_t expected =
        static_cast<uint64_t>(frame.width) * static_cast<uint64_t>(frame.height) * 4ull;
    if (frame.rgba.size() != expected) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "tray icon frame rgba byte length mismatch");
    }
  }
  validate_menu_items(spec.menuItems);
}

inline void validate_tray_icon_patch(const nv::hybrid::TrayIconPatch& patch) {
  if (patch.trayId == 0u) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "tray_id must be non-zero");
  }
  if (patch.title.has_value() && ascii_has_nul(*patch.title)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "tray patch title must not contain embedded NUL");
  }
  if (patch.tooltip.has_value() && ascii_has_nul(*patch.tooltip)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "tray patch tooltip must not contain embedded NUL");
  }
}

inline void validate_tray_id(uint32_t tray_id) {
  if (tray_id == 0u) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "tray_id must be non-zero");
  }
}

struct ParsedAccelerator {
  bool ctrl = false;
  bool shift = false;
  bool alt = false;
  bool meta = false;
  bool cmd_or_ctrl = false;
  std::string key_upper;  // Normalized ASCII uppercase key token (e.g. "P", "F4", "ENTER", "+").
};

inline std::optional<ParsedAccelerator> parse_accelerator(std::string_view spec) {
  using nv::host::ascii_digit;
  using nv::host::ascii_iequals;
  spec = nv::host::ascii_trim_ws(spec);
  if (spec.empty()) return std::nullopt;

  ParsedAccelerator out{};
  bool explicit_plus = false;
  std::string_view prefix = spec;
  if (spec == "+") {
    explicit_plus = true;
    prefix = {};
  } else if (spec.size() >= 2 && spec.substr(spec.size() - 2) == "++") {
    explicit_plus = true;
    prefix = spec.substr(0, spec.size() - 2);
  }
  if (explicit_plus) out.key_upper = "+";

  size_t pos = 0;
  while (pos < prefix.size()) {
    const size_t next = prefix.find('+', pos);
    const bool is_last = (next == std::string_view::npos) && !explicit_plus;
    const std::string_view raw =
        (next == std::string_view::npos) ? prefix.substr(pos) : prefix.substr(pos, next - pos);
    const std::string_view tok = nv::host::ascii_trim_ws(raw);
    if (tok.empty()) return std::nullopt;

    if (is_last) {
      std::string key;
      if (tok.size() == 1u) {
        const char ch = tok[0];
        if (nv::host::ascii_alnum(ch)) {
          key.push_back(nv::host::ascii_upper(ch));
        } else if (ch == ',' || ch == '.' || ch == '/' || ch == ';' || ch == '\'' || ch == '[' ||
                   ch == ']' || ch == '\\' || ch == '-' || ch == '=' || ch == '`' || ch == '+') {
          key.push_back(ch);
        } else {
          return std::nullopt;
        }
      } else if (tok.size() == 4u && ascii_iequals(tok.substr(0, 3), "Key") && nv::host::ascii_alpha(tok[3])) {
        key.push_back(nv::host::ascii_upper(tok[3]));
      } else if (tok.size() == 6u && ascii_iequals(tok.substr(0, 5), "Digit") && ascii_digit(tok[5])) {
        key.push_back(tok[5]);
      } else if ((tok.size() == 2u || tok.size() == 3u) && (tok[0] == 'F' || tok[0] == 'f') && ascii_digit(tok[1]) &&
                 (tok.size() == 2u || ascii_digit(tok[2]))) {
        const int n = (tok.size() == 2u) ? (tok[1] - '0') : ((tok[1] - '0') * 10 + (tok[2] - '0'));
        if (n < 1 || n > 24) return std::nullopt;
        key = "F" + std::to_string(n);
      } else {
        const std::string upper = nv::host::ascii_to_upper(tok);
        if (upper == "ENTER" || upper == "RETURN") key = "ENTER";
        else if (upper == "ESCAPE" || upper == "ESC") key = "ESCAPE";
        else if (upper == "TAB") key = "TAB";
        else if (upper == "SPACE" || upper == "SPACEBAR") key = "SPACE";
        else if (upper == "BACKSPACE") key = "BACKSPACE";
        else if (upper == "DELETE" || upper == "DEL") key = "DELETE";
        else if (upper == "INSERT" || upper == "INS") key = "INSERT";
        else if (upper == "HOME") key = "HOME";
        else if (upper == "END") key = "END";
        else if (upper == "PAGEUP" || upper == "PGUP") key = "PAGEUP";
        else if (upper == "PAGEDOWN" || upper == "PGDN") key = "PAGEDOWN";
        else if (upper == "UP" || upper == "ARROWUP") key = "UP";
        else if (upper == "DOWN" || upper == "ARROWDOWN") key = "DOWN";
        else if (upper == "LEFT" || upper == "ARROWLEFT") key = "LEFT";
        else if (upper == "RIGHT" || upper == "ARROWRIGHT") key = "RIGHT";
        else if (upper == "PLUS") key = "+";
        else if (upper == "MINUS") key = "-";
        else if (upper == "EQUAL" || upper == "EQUALS") key = "=";
        else if (upper == "COMMA") key = ",";
        else if (upper == "PERIOD" || upper == "DOT") key = ".";
        else if (upper == "SLASH") key = "/";
        else if (upper == "BACKSLASH") key = "\\";
        else if (upper == "SEMICOLON") key = ";";
        else if (upper == "QUOTE" || upper == "APOSTROPHE") key = "'";
        else if (upper == "BRACKETLEFT") key = "[";
        else if (upper == "BRACKETRIGHT") key = "]";
        else if (upper == "BACKQUOTE" || upper == "GRAVE") key = "`";
        else return std::nullopt;
      }
      out.key_upper = std::move(key);
    } else if (ascii_iequals(tok, "CmdOrCtrl") || ascii_iequals(tok, "CommandOrControl")) {
      if (out.cmd_or_ctrl) return std::nullopt;
      out.cmd_or_ctrl = true;
    } else if (ascii_iequals(tok, "Ctrl") || ascii_iequals(tok, "Control")) {
      if (out.ctrl) return std::nullopt;
      out.ctrl = true;
    } else if (ascii_iequals(tok, "Shift")) {
      if (out.shift) return std::nullopt;
      out.shift = true;
    } else if (ascii_iequals(tok, "Alt") || ascii_iequals(tok, "Option")) {
      if (out.alt) return std::nullopt;
      out.alt = true;
    } else if (ascii_iequals(tok, "Cmd") || ascii_iequals(tok, "Command") ||
               ascii_iequals(tok, "Meta") || ascii_iequals(tok, "Super")) {
      if (out.meta) return std::nullopt;
      out.meta = true;
    } else {
      return std::nullopt;
    }

    if (next == std::string_view::npos) break;
    pos = next + 1;
  }

  if (out.key_upper.empty()) return std::nullopt;
  return out;
}

inline std::string format_accelerator_non_macos(const ParsedAccelerator& acc) {
  std::string out;
  auto push_mod = [&](const char* name) {
    if (!out.empty()) out.push_back('+');
    out.append(name);
  };
  if (acc.ctrl || acc.cmd_or_ctrl) push_mod("Ctrl");
  if (acc.alt) push_mod("Alt");
  if (acc.shift) push_mod("Shift");
  if (acc.meta) push_mod("Super");
  if (!out.empty()) out.push_back('+');
  out.append(acc.key_upper);
  return out;
}

inline std::string format_accelerator_gtk(const ParsedAccelerator& acc) {
  std::string out;
  if (acc.cmd_or_ctrl) out.append("<Primary>");
  if (acc.ctrl) out.append("<Control>");
  if (acc.alt) out.append("<Alt>");
  if (acc.shift) out.append("<Shift>");
  if (acc.meta) out.append("<Super>");
  if (acc.key_upper == "ENTER") out.append("Return");
  else if (acc.key_upper == "ESCAPE") out.append("Escape");
  else if (acc.key_upper == "SPACE") out.append("space");
  else if (acc.key_upper == "TAB") out.append("Tab");
  else if (acc.key_upper == "BACKSPACE") out.append("BackSpace");
  else if (acc.key_upper == "DELETE") out.append("Delete");
  else if (acc.key_upper == "INSERT") out.append("Insert");
  else if (acc.key_upper == "UP") out.append("Up");
  else if (acc.key_upper == "DOWN") out.append("Down");
  else if (acc.key_upper == "LEFT") out.append("Left");
  else if (acc.key_upper == "RIGHT") out.append("Right");
  else if (acc.key_upper == "HOME") out.append("Home");
  else if (acc.key_upper == "END") out.append("End");
  else if (acc.key_upper == "PAGEUP") out.append("Page_Up");
  else if (acc.key_upper == "PAGEDOWN") out.append("Page_Down");
  else if (acc.key_upper == "+") out.append("plus");
  else if (acc.key_upper == "-") out.append("minus");
  else if (acc.key_upper == "=") out.append("equal");
  else if (acc.key_upper == "/") out.append("slash");
  else if (acc.key_upper == "\\") out.append("backslash");
  else if (acc.key_upper == ",") out.append("comma");
  else if (acc.key_upper == ".") out.append("period");
  else if (acc.key_upper == ";") out.append("semicolon");
  else if (acc.key_upper == "'") out.append("apostrophe");
  else if (acc.key_upper == "[") out.append("bracketleft");
  else if (acc.key_upper == "]") out.append("bracketright");
  else if (acc.key_upper == "`") out.append("grave");
  else if (acc.key_upper.size() == 1 && nv::host::ascii_alpha(acc.key_upper[0])) {
    out.push_back(nv::host::ascii_lower(acc.key_upper[0]));
  } else {
    out.append(acc.key_upper);
  }
  return out;
}

/// Formats a parsed accelerator for Qt `QKeySequence::fromString` (`PortableText`).
/// On macOS, Qt maps `"Ctrl"` to Command (⌘) and `"Meta"` to Control (⌃).
inline std::string format_accelerator_qt(const ParsedAccelerator& acc) {
  std::string out;
  auto push_mod = [&](const char* name) {
    if (!out.empty()) out.push_back('+');
    out.append(name);
  };
#if defined(__APPLE__)
  if (acc.cmd_or_ctrl || acc.meta) push_mod("Ctrl");
  if (acc.ctrl) push_mod("Meta");
#else
  if (acc.ctrl || acc.cmd_or_ctrl) push_mod("Ctrl");
  if (acc.meta) push_mod("Meta");
#endif
  if (acc.alt) push_mod("Alt");
  if (acc.shift) push_mod("Shift");
  if (!out.empty()) out.push_back('+');
  if (acc.key_upper == "ENTER") out.append("Return");
  else if (acc.key_upper == "ESCAPE") out.append("Esc");
  else if (acc.key_upper == "BACKSPACE") out.append("Backspace");
  else if (acc.key_upper == "DELETE") out.append("Del");
  else if (acc.key_upper == "INSERT") out.append("Ins");
  else if (acc.key_upper == "SPACE") out.append("Space");
  else if (acc.key_upper == "TAB") out.append("Tab");
  else if (acc.key_upper == "UP") out.append("Up");
  else if (acc.key_upper == "DOWN") out.append("Down");
  else if (acc.key_upper == "LEFT") out.append("Left");
  else if (acc.key_upper == "RIGHT") out.append("Right");
  else if (acc.key_upper == "HOME") out.append("Home");
  else if (acc.key_upper == "END") out.append("End");
  else if (acc.key_upper == "PAGEUP") out.append("PgUp");
  else if (acc.key_upper == "PAGEDOWN") out.append("PgDown");
  else out.append(acc.key_upper);
  return out;
}

inline std::string predefined_role_default_label(nv::hybrid::PredefinedMenuRole role) {
  using R = nv::hybrid::PredefinedMenuRole;
  switch (role) {
    case R::About: return "About";
    case R::Hide: return "Hide";
    case R::HideOthers: return "Hide Others";
    case R::ShowAll: return "Show All";
    case R::Quit: return "Quit";
    case R::Undo: return "Undo";
    case R::Redo: return "Redo";
    case R::Cut: return "Cut";
    case R::Copy: return "Copy";
    case R::Paste: return "Paste";
    case R::SelectAll: return "Select All";
    case R::Minimize: return "Minimize";
    case R::Zoom: return "Zoom";
    case R::FullScreen: return "Toggle Full Screen";
    case R::CloseWindow: return "Close Window";
    case R::None: return "";
  }
  return "";
}

}  // namespace nv::desktop_menu
