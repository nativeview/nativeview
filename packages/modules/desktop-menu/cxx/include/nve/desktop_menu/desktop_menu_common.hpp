// Shared ingress DAG/RGBA validator and zero-dependency portable keyboard accelerator parser
// for all C++20 / Objective-C++ `nve-desktop-menu` native host leaves (macOS, Win32, GTK4, Qt 6).
#pragma once

#include <algorithm>
#include <array>
#include <cctype>
#include <cmath>
#include <cstdint>
#include <limits>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <vector>

#include "DesktopMenuHybridSpec.generated.hpp"

namespace nve::desktop_menu {

inline constexpr size_t kMaxMenuItems = 2048u;
inline constexpr uint8_t kMaxMenuDepth = 16u;
inline constexpr uint32_t kMaxTrayIconDim = 256u;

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
  if (spec.iconRgba.empty()) {
    if (spec.iconWidth != 0u || spec.iconHeight != 0u) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "empty icon_rgba with non-zero dimensions");
    }
  } else {
    if (spec.iconWidth == 0u || spec.iconHeight == 0u || spec.iconWidth > kMaxTrayIconDim ||
        spec.iconHeight > kMaxTrayIconDim) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray icon dimensions out of range (1..=256)");
    }
    const uint64_t expected =
        static_cast<uint64_t>(spec.iconWidth) * static_cast<uint64_t>(spec.iconHeight) * 4ull;
    if (spec.iconRgba.size() != expected) {
      throw nve::host::DirectError(NVE_MOD_INVALID_ARG, "tray icon_rgba byte length mismatch");
    }
  }
  validate_menu_items(spec.menuItems);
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

inline bool iequals_ascii(std::string_view a, std::string_view b) noexcept {
  if (a.size() != b.size()) return false;
  for (size_t i = 0; i < a.size(); ++i) {
    if (std::tolower(static_cast<unsigned char>(a[i])) !=
        std::tolower(static_cast<unsigned char>(b[i]))) {
      return false;
    }
  }
  return true;
}

inline std::string_view trim_ascii(std::string_view sv) noexcept {
  while (!sv.empty() && std::isspace(static_cast<unsigned char>(sv.front()))) sv.remove_prefix(1);
  while (!sv.empty() && std::isspace(static_cast<unsigned char>(sv.back()))) sv.remove_suffix(1);
  return sv;
}

inline std::optional<ParsedAccelerator> parse_accelerator(std::string_view spec) {
  spec = trim_ascii(spec);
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
    const std::string_view tok = trim_ascii(raw);
    if (tok.empty()) return std::nullopt;

    if (is_last) {
      std::string upper;
      upper.reserve(tok.size());
      for (char ch : tok) upper.push_back(static_cast<char>(std::toupper(static_cast<unsigned char>(ch))));
      if (upper == "RETURN") upper = "ENTER";
      else if (upper == "ESC") upper = "ESCAPE";
      else if (upper == "DEL") upper = "DELETE";
      else if (upper == "PLUS") upper = "+";
      else if (upper == "MINUS") upper = "-";
      else if (upper == "COMMA") upper = ",";
      else if (upper == "PERIOD" || upper == "DOT") upper = ".";
      else if (upper == "SLASH") upper = "/";
      out.key_upper = std::move(upper);
    } else if (iequals_ascii(tok, "CmdOrCtrl") || iequals_ascii(tok, "CommandOrControl")) {
      if (out.cmd_or_ctrl) return std::nullopt;
      out.cmd_or_ctrl = true;
    } else if (iequals_ascii(tok, "Ctrl") || iequals_ascii(tok, "Control")) {
      if (out.ctrl) return std::nullopt;
      out.ctrl = true;
    } else if (iequals_ascii(tok, "Shift")) {
      if (out.shift) return std::nullopt;
      out.shift = true;
    } else if (iequals_ascii(tok, "Alt") || iequals_ascii(tok, "Option")) {
      if (out.alt) return std::nullopt;
      out.alt = true;
    } else if (iequals_ascii(tok, "Cmd") || iequals_ascii(tok, "Command") ||
               iequals_ascii(tok, "Meta") || iequals_ascii(tok, "Super")) {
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
  if (acc.ctrl || acc.cmd_or_ctrl) out.append("<Primary>");
  if (acc.alt) out.append("<Alt>");
  if (acc.shift) out.append("<Shift>");
  if (acc.meta) out.append("<Super>");
  if (acc.key_upper == "ENTER") out.append("Return");
  else if (acc.key_upper == "ESCAPE") out.append("Escape");
  else if (acc.key_upper == "SPACE") out.append("space");
  else if (acc.key_upper == "TAB") out.append("Tab");
  else if (acc.key_upper == "BACKSPACE") out.append("BackSpace");
  else if (acc.key_upper == "DELETE") out.append("Delete");
  else if (acc.key_upper == "+") out.append("plus");
  else if (acc.key_upper == "-") out.append("minus");
  else if (acc.key_upper == ",") out.append("comma");
  else if (acc.key_upper == ".") out.append("period");
  else if (acc.key_upper.size() == 1 && std::isalpha(static_cast<unsigned char>(acc.key_upper[0]))) {
    out.push_back(static_cast<char>(std::tolower(static_cast<unsigned char>(acc.key_upper[0]))));
  } else {
    out.append(acc.key_upper);
  }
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
