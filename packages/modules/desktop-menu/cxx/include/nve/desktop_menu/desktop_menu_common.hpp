// Shared ingress DAG/RGBA validator and zero-dependency portable keyboard accelerator parser
// for all C++20 / Objective-C++ `nve-desktop-menu` native host leaves (macOS, Win32, GTK4, Qt 6).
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
#include "desktop_menu_helpers_c.h"

#include <nve/generated/nve_app_scene_policy.generated.h>
#include <nve/host/ascii.hpp>

namespace nve::desktop_menu {

inline constexpr size_t kMaxMenuItems = 2048u;
inline constexpr uint8_t kMaxMenuDepth = 16u;
inline constexpr uint32_t kMaxTrayIconDim = NVE_MAX_TRAY_ICON_DIM_PX;
inline constexpr size_t kMaxTrayIconFrames = NVE_MAX_TRAY_ICON_FRAMES;
inline constexpr uint16_t kMinTrayIconScaleX100 = NVE_DM_MIN_TRAY_ICON_SCALE_X100;
inline constexpr uint16_t kMaxTrayIconScaleX100 = NVE_DM_MAX_TRAY_ICON_SCALE_X100;

inline nve::hybrid::TrayAnchorRect tray_anchor_from_c(const NveDmCTrayAnchorRect& raw) noexcept {
  nve::hybrid::TrayAnchorRect out{};
  out.x = raw.x;
  out.y = raw.y;
  out.width = raw.width;
  out.height = raw.height;
  out.scaleFactor = raw.scale_factor;
  out.displayId = raw.display_id;
  out.barEdge = nve::hybrid::is_valid_BarEdge(raw.bar_edge)
                    ? static_cast<nve::hybrid::BarEdge>(raw.bar_edge)
                    : nve::hybrid::BarEdge::Unknown;
  out.isExact = raw.is_exact != 0u;
  out.reserved0 = 0u;
  out.reserved1 = 0u;
  return out;
}

inline NveDmCTrayAnchorRect tray_anchor_to_c(const nve::hybrid::TrayAnchorRect& src) noexcept {
  NveDmCTrayAnchorRect raw{};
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

inline nve::hybrid::DesktopMenuCapabilities caps_from_c(const NveDmCCapabilities& raw) noexcept {
  return nve::hybrid::DesktopMenuCapabilities{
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
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target_surface{0u, 0u};

  explicit SinkGuard(NveDirectEventSink initial = NveDirectEventSink{nullptr, nullptr}) noexcept
      : sink(initial) {}

  void set_sink(NveDirectEventSink next) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    if (alive) sink = next;
  }

  void set_target_surface(NveSurfaceToken token) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    if (alive) target_surface = token;
  }

  void invalidate() noexcept {
    std::lock_guard<std::mutex> lock(mu);
    alive = false;
    sink = NveDirectEventSink{nullptr, nullptr};
  }

  [[nodiscard]] bool snapshot(NveDirectEventSink& out_sink, NveSurfaceToken& out_surface,
                              NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u}) noexcept {
    std::lock_guard<std::mutex> lock(mu);
    if (!alive || sink.emit_fn == nullptr) {
      out_sink = NveDirectEventSink{nullptr, nullptr};
      out_surface = NveSurfaceToken{0u, 0u};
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

  bool emit_menu_action(nve::hybrid::MenuEventSource source, uint32_t surface_id, uint32_t item_id,
                        NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u}) noexcept {
    NveDirectEventSink s{};
    NveSurfaceToken surf{};
    if (!snapshot(s, surf, surface_override)) return false;
    return nve::hybrid::DesktopMenuHostRegistration::pushMenuAction(s, surf, source, surface_id, item_id) >= 0;
  }

  bool emit_context_menu_closed(uint64_t request_id,
                                NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u}) noexcept {
    NveDirectEventSink s{};
    NveSurfaceToken surf{};
    if (!snapshot(s, surf, surface_override)) return false;
    return nve::hybrid::DesktopMenuHostRegistration::pushContextMenuClosed(s, surf, request_id) >= 0;
  }

  bool emit_tray_activated(uint32_t tray_id, nve::hybrid::TrayTrigger trigger,
                           const nve::hybrid::TrayAnchorRect& anchor,
                           NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u}) noexcept {
    NveDirectEventSink s{};
    NveSurfaceToken surf{};
    if (!snapshot(s, surf, surface_override)) return false;
    return nve::hybrid::DesktopMenuHostRegistration::pushTrayActivated(s, surf, tray_id, trigger, anchor) >= 0;
  }

  bool emit_tray_availability_changed(bool available,
                                      NveSurfaceToken surface_override = NveSurfaceToken{0u, 0u}) noexcept {
    NveDirectEventSink s{};
    NveSurfaceToken surf{};
    if (!snapshot(s, surf, surface_override)) return false;
    return nve::hybrid::DesktopMenuHostRegistration::pushTrayAvailabilityChanged(s, surf, available) >= 0;
  }
};

/// Shared C-ABI callback trampolines forwarding core menu/tray events to a `SinkGuard*`.
inline void on_core_menu_action(void* ctx, uint32_t surface_id, uint32_t reload_gen, uint8_t source,
                                uint32_t target_surface_id, uint32_t item_id) noexcept {
  auto* guard = static_cast<SinkGuard*>(ctx);
  if (guard == nullptr) return;
  (void)guard->emit_menu_action(static_cast<nve::hybrid::MenuEventSource>(source), target_surface_id,
                                item_id, NveSurfaceToken{surface_id, reload_gen});
}

inline void on_core_context_menu_closed(void* ctx, uint32_t surface_id, uint32_t reload_gen,
                                        uint64_t request_id) noexcept {
  auto* guard = static_cast<SinkGuard*>(ctx);
  if (guard == nullptr) return;
  (void)guard->emit_context_menu_closed(request_id, NveSurfaceToken{surface_id, reload_gen});
}

inline void on_core_tray_activated(void* ctx, uint32_t surface_id, uint32_t reload_gen,
                                   uint32_t tray_id, uint8_t trigger,
                                   const NveDmCTrayAnchorRect* anchor) noexcept {
  auto* guard = static_cast<SinkGuard*>(ctx);
  if (guard == nullptr) return;
  const nve::hybrid::TrayAnchorRect rect =
      anchor != nullptr ? tray_anchor_from_c(*anchor) : nve::hybrid::TrayAnchorRect{};
  (void)guard->emit_tray_activated(tray_id, static_cast<nve::hybrid::TrayTrigger>(trigger), rect,
                                   NveSurfaceToken{surface_id, reload_gen});
}

template <typename RawAnchor>
inline void on_core_tray_activated_raw(void* ctx, uint32_t surface_id, uint32_t reload_gen,
                                       uint32_t tray_id, uint8_t trigger,
                                       const RawAnchor* anchor) noexcept {
  static_assert(sizeof(RawAnchor) == sizeof(NveDmCTrayAnchorRect));
  NveDmCTrayAnchorRect c_anchor{};
  if (anchor != nullptr) {
    std::memcpy(&c_anchor, anchor, sizeof(c_anchor));
  }
  on_core_tray_activated(ctx, surface_id, reload_gen, tray_id, trigger,
                         anchor != nullptr ? &c_anchor : nullptr);
}

inline void on_core_tray_availability_changed(void* ctx, uint8_t available) noexcept {
  auto* guard = static_cast<SinkGuard*>(ctx);
  if (guard == nullptr) return;
  (void)guard->emit_tray_availability_changed(available != 0u);
}

inline bool contains_nul(std::string_view sv) noexcept {
  return sv.find('\0') != std::string_view::npos;
}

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

inline void validate_menu_items(const std::vector<nve::hybrid::MenuItemSpec>& items) {
  if (items.size() > kMaxMenuItems) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "menu exceeds 2048 items");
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
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "menu item id must be non-zero");
    }
    if (contains_nul(item.label) || contains_nul(item.accelerator)) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "menu item strings must not contain embedded NUL");
    }
    uint8_t depth = 1u;
    if (item.parentId != 0u) {
      const auto it = seen.find(item.parentId);
      if (it == seen.end() || !it->second.is_submenu) {
        throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "dangling, forward, cyclic, or non-submenu parent_id");
      }
      if (it->second.depth >= kMaxMenuDepth) {
        throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "menu nesting depth exceeds 16");
      }
      depth = static_cast<uint8_t>(it->second.depth + 1u);
    }
    const auto [_, inserted] = seen.emplace(item.id, SeenEntry{depth, item.kind == nve::hybrid::MenuItemKind::Submenu});
    if (!inserted) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "duplicate menu item id");
    }
  }
}

inline void validate_menu_item_patch(const nve::hybrid::MenuItemPatch& patch) {
  if (patch.itemId == 0u) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "patch item_id must be non-zero");
  }
  if (patch.label.has_value() && contains_nul(*patch.label)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "patch label must not contain embedded NUL");
  }
}

inline void validate_context_menu_request(const nve::hybrid::ContextMenuRequest& req) {
  if (req.requestId == 0u || !std::isfinite(req.x) || !std::isfinite(req.y)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "invalid context menu request");
  }
  validate_menu_items(req.items);
}

inline void validate_tray_icon_spec(const nve::hybrid::TrayIconSpec& spec) {
  if (spec.trayId == 0u) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray_id must be non-zero");
  }
  if (contains_nul(spec.title) || contains_nul(spec.tooltip) || contains_nul(spec.accessibleLabel)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray strings must not contain embedded NUL");
  }
  if (spec.iconFrames.size() > kMaxTrayIconFrames) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray icon_frames exceeds 4");
  }
  for (const auto& frame : spec.iconFrames) {
    if (frame.width == 0u || frame.height == 0u || frame.width > kMaxTrayIconDim ||
        frame.height > kMaxTrayIconDim) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray icon frame dimensions out of range (1..=256)");
    }
    if (frame.scaleX100 != 0u &&
        (frame.scaleX100 < kMinTrayIconScaleX100 || frame.scaleX100 > kMaxTrayIconScaleX100)) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray icon frame scale_x100 out of range (0 or 50..=1000)");
    }
    const uint64_t expected =
        static_cast<uint64_t>(frame.width) * static_cast<uint64_t>(frame.height) * 4ull;
    if (frame.rgba.size() != expected) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray icon frame rgba byte length mismatch");
    }
  }
  validate_menu_items(spec.menuItems);
}

inline void validate_tray_icon_patch(const nve::hybrid::TrayIconPatch& patch) {
  if (patch.trayId == 0u) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray_id must be non-zero");
  }
  if (patch.title.has_value() && contains_nul(*patch.title)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray patch title must not contain embedded NUL");
  }
  if (patch.tooltip.has_value() && contains_nul(*patch.tooltip)) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray patch tooltip must not contain embedded NUL");
  }
}

inline void validate_tray_id(uint32_t tray_id) {
  if (tray_id == 0u) {
    throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray_id must be non-zero");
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
  using nve::host::ascii_digit;
  using nve::host::ascii_iequals;
  spec = nve::host::ascii_trim_ws(spec);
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
    const std::string_view tok = nve::host::ascii_trim_ws(raw);
    if (tok.empty()) return std::nullopt;

    if (is_last) {
      std::string key;
      if (tok.size() == 1u) {
        const char ch = tok[0];
        if (nve::host::ascii_alnum(ch)) {
          key.push_back(nve::host::ascii_upper(ch));
        } else if (ch == ',' || ch == '.' || ch == '/' || ch == ';' || ch == '\'' || ch == '[' ||
                   ch == ']' || ch == '\\' || ch == '-' || ch == '=' || ch == '`' || ch == '+') {
          key.push_back(ch);
        } else {
          return std::nullopt;
        }
      } else if (tok.size() == 4u && ascii_iequals(tok.substr(0, 3), "Key") && nve::host::ascii_alpha(tok[3])) {
        key.push_back(nve::host::ascii_upper(tok[3]));
      } else if (tok.size() == 6u && ascii_iequals(tok.substr(0, 5), "Digit") && ascii_digit(tok[5])) {
        key.push_back(tok[5]);
      } else if ((tok.size() == 2u || tok.size() == 3u) && (tok[0] == 'F' || tok[0] == 'f') && ascii_digit(tok[1]) &&
                 (tok.size() == 2u || ascii_digit(tok[2]))) {
        const int n = (tok.size() == 2u) ? (tok[1] - '0') : ((tok[1] - '0') * 10 + (tok[2] - '0'));
        if (n < 1 || n > 24) return std::nullopt;
        key = "F" + std::to_string(n);
      } else {
        const std::string upper = nve::host::ascii_to_upper(tok);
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
  else if (acc.key_upper.size() == 1 && nve::host::ascii_alpha(acc.key_upper[0])) {
    out.push_back(nve::host::ascii_lower(acc.key_upper[0]));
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

inline std::string predefined_role_default_label(nve::hybrid::PredefinedMenuRole role) {
  using R = nve::hybrid::PredefinedMenuRole;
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

}  // namespace nve::desktop_menu
