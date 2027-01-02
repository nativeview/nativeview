// Shared C++20 `nv.context_menu` state decoder, strict flat-word validator for
// `nv.res.context_menu_spec` and `nv.res.context_menu_deferred` (wire v3), `ContextMenuCache`,
// and single-source policy accessors shared across Apple, GTK4, Qt 6, and Windows leaves.
#pragma once

#include <nv/context_menu/nv_context_menu_panel_policy.generated.h>
#include <nv/context_menu/nv_context_menu_policy.generated.h>
#include <nv/context_menu/nv_context_menu_tables.generated.h>
#include <nv/context_menu/nv_context_menu_wire_policy.generated.h>
#include <nv/context_menu/policy.hpp>

#include <nv/host/component_registry.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/utf8.h>
#include <nv/paint_helpers.hpp>
#include <nv/word_codec.hpp>

#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::context_menu {

inline constexpr host::Key64 kSpecResourceKind{NV_TABLE_CONTEXT_MENU_SPEC_RESOURCE_KIND};
inline constexpr host::Key64 kDeferredResourceKind{NV_TABLE_CONTEXT_MENU_DEFERRED_RESOLUTION_RESOURCE_KIND};
static_assert(kSpecResourceKind.value == host::Key64::of("nv.res.context_menu_spec").value);
static_assert(kDeferredResourceKind.value == host::Key64::of("nv.res.context_menu_deferred").value);

inline constexpr uint32_t kWireVersion = NV_CONTEXT_MENU_WIRE_VERSION;
inline constexpr size_t kMaxItems = NV_CONTEXT_MENU_MAX_ITEMS;
inline constexpr size_t kMaxDepth = NV_CONTEXT_MENU_MAX_DEPTH;
inline constexpr size_t kMaxStrBytes = NV_CONTEXT_MENU_MAX_STR_BYTES;
inline constexpr size_t kMaxDeferredEntries = NV_CONTEXT_MENU_MAX_DEFERRED_ENTRIES;
inline constexpr size_t kMaxAccessories = NV_CONTEXT_MENU_MAX_ACCESSORIES;
inline constexpr uint32_t kMaxTransitionDelayMs = NV_CONTEXT_MENU_MAX_TRANSITION_DELAY_MS;
inline constexpr size_t kAccessoryWords = NV_CONTEXT_MENU_ACCESSORY_WORDS;
inline constexpr size_t kSpecHeaderWords = NV_CONTEXT_MENU_SPEC_HEADER_WORDS;

inline constexpr uint32_t kSpecFlagHasPreview = NV_CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW;
inline constexpr uint32_t kSpecFlagHasAccessories = NV_CONTEXT_MENU_SPEC_FLAG_HAS_ACCESSORIES;
inline constexpr uint32_t kSpecFlagHasPreviewBgColor = NV_CONTEXT_MENU_SPEC_FLAG_HAS_PREVIEW_BG_COLOR;
inline constexpr uint32_t kSpecFlagsAll =
    kSpecFlagHasPreview | kSpecFlagHasAccessories | kSpecFlagHasPreviewBgColor;

inline constexpr uint32_t kElementAction = NV_CONTEXT_MENU_ELEMENT_ACTION;
inline constexpr uint32_t kElementSubmenu = NV_CONTEXT_MENU_ELEMENT_SUBMENU;
inline constexpr uint32_t kElementSeparator = NV_CONTEXT_MENU_ELEMENT_SEPARATOR;
inline constexpr uint32_t kElementDeferred = NV_CONTEXT_MENU_ELEMENT_DEFERRED;

inline constexpr uint32_t kActionAttrDestructive = 1u << 0u;
inline constexpr uint32_t kActionAttrDisabled = 1u << 1u;
inline constexpr uint32_t kActionAttrHidden = 1u << 2u;
inline constexpr uint32_t kActionAttrKeepsPresented = 1u << 3u;
inline constexpr uint32_t kActionAttrAll =
    kActionAttrDestructive | kActionAttrDisabled | kActionAttrHidden | kActionAttrKeepsPresented;

inline constexpr uint32_t kSubmenuOptDisplayInline = 1u << 0u;
inline constexpr uint32_t kSubmenuOptDestructive = 1u << 1u;
inline constexpr uint32_t kSubmenuOptSingleSelection = 1u << 2u;
inline constexpr uint32_t kSubmenuOptAll =
    kSubmenuOptDisplayInline | kSubmenuOptDestructive | kSubmenuOptSingleSelection;

enum class MenuItemState : uint8_t {
  Off = NV_CONTEXT_MENU_ITEM_STATE_OFF,
  On = NV_CONTEXT_MENU_ITEM_STATE_ON,
  Mixed = NV_CONTEXT_MENU_ITEM_STATE_MIXED,
};

enum class MenuElementSize : uint8_t {
  Default = NV_CONTEXT_MENU_ELEMENT_SIZE_DEFAULT,
  Small = NV_CONTEXT_MENU_ELEMENT_SIZE_SMALL,
  Medium = NV_CONTEXT_MENU_ELEMENT_SIZE_MEDIUM,
  Large = NV_CONTEXT_MENU_ELEMENT_SIZE_LARGE,
};

enum class MenuIconRenderingMode : uint8_t {
  Automatic = NV_CONTEXT_MENU_ICON_RENDERING_AUTOMATIC,
  Monochrome = NV_CONTEXT_MENU_ICON_RENDERING_MONOCHROME,
  Hierarchical = NV_CONTEXT_MENU_ICON_RENDERING_HIERARCHICAL,
  Multicolor = NV_CONTEXT_MENU_ICON_RENDERING_MULTICOLOR,
};

enum class PreviewCommitStyle : uint8_t {
  Dismiss = NV_CONTEXT_MENU_PREVIEW_COMMIT_DISMISS,
  Pop = NV_CONTEXT_MENU_PREVIEW_COMMIT_POP,
};

enum class PreviewSize : uint8_t {
  Inherit = NV_CONTEXT_MENU_PREVIEW_SIZE_INHERIT,
  Stretch = NV_CONTEXT_MENU_PREVIEW_SIZE_STRETCH,
};

enum class AccessoryLocation : uint8_t {
  Preview = NV_CONTEXT_MENU_ACCESSORY_LOCATION_PREVIEW,
  Menu = NV_CONTEXT_MENU_ACCESSORY_LOCATION_MENU,
};

enum class AccessoryEdge : uint8_t {
  Top = NV_CONTEXT_MENU_ACCESSORY_EDGE_TOP,
  Bottom = NV_CONTEXT_MENU_ACCESSORY_EDGE_BOTTOM,
  Leading = NV_CONTEXT_MENU_ACCESSORY_EDGE_LEADING,
  Trailing = NV_CONTEXT_MENU_ACCESSORY_EDGE_TRAILING,
  Auto = NV_CONTEXT_MENU_ACCESSORY_EDGE_AUTO,
};

enum class AccessoryAlignment : uint8_t {
  Start = NV_CONTEXT_MENU_ACCESSORY_ALIGNMENT_START,
  Center = NV_CONTEXT_MENU_ACCESSORY_ALIGNMENT_CENTER,
  End = NV_CONTEXT_MENU_ACCESSORY_ALIGNMENT_END,
  StretchTarget = NV_CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_TARGET,
  StretchScreen = NV_CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_SCREEN,
};

enum class AccessoryTransition : uint8_t {
  FadeScale = NV_CONTEXT_MENU_ACCESSORY_TRANSITION_FADE_SCALE,
  None = NV_CONTEXT_MENU_ACCESSORY_TRANSITION_NONE,
  Fade = NV_CONTEXT_MENU_ACCESSORY_TRANSITION_FADE,
  Slide = NV_CONTEXT_MENU_ACCESSORY_TRANSITION_SLIDE,
};

struct MenuAccessory {
  uint32_t node_id = 0u;
  AccessoryLocation location = AccessoryLocation::Preview;
  AccessoryEdge edge = AccessoryEdge::Top;
  AccessoryAlignment alignment = AccessoryAlignment::Center;
  float offset_x = 0.0f;
  float offset_y = 0.0f;
  bool interactive = true;
  AccessoryTransition transition = AccessoryTransition::FadeScale;
  uint16_t transition_delay_ms = 0u;

  friend bool operator==(const MenuAccessory&, const MenuAccessory&) = default;
};

struct PreviewConfig {
  uint32_t custom_node_id = 0u;
  uint32_t target_node_id = 0u;
  float width = 0.0f;
  float height = 0.0f;
  float border_radius = -1.0f;
  std::optional<uint32_t> background_color;
  PreviewCommitStyle commit_style = PreviewCommitStyle::Dismiss;
  PreviewSize size_mode = PreviewSize::Inherit;

  friend bool operator==(const PreviewConfig&, const PreviewConfig&) = default;
};

struct MenuItem {
  uint32_t kind = kElementAction;
  uint32_t id = 0u;           // action id, submenu id, or deferred_id
  uint32_t flags = 0u;        // action attributes or submenu options
  MenuItemState state = MenuItemState::Off;
  MenuElementSize preferred_element_size = MenuElementSize::Default;
  std::optional<uint32_t> icon_color;
  MenuIconRenderingMode icon_rendering = MenuIconRenderingMode::Automatic;
  std::string title;
  std::string subtitle;
  std::string icon;
  std::vector<MenuItem> children;

  [[nodiscard]] bool is_destructive() const noexcept {
    return kind == kElementAction ? ((flags & kActionAttrDestructive) != 0u)
                                  : ((flags & kSubmenuOptDestructive) != 0u);
  }
  [[nodiscard]] bool is_disabled() const noexcept {
    return kind == kElementAction && (flags & kActionAttrDisabled) != 0u;
  }
  [[nodiscard]] bool is_hidden() const noexcept {
    return kind == kElementAction && (flags & kActionAttrHidden) != 0u;
  }
  [[nodiscard]] bool keeps_menu_presented() const noexcept {
    return kind == kElementAction && (flags & kActionAttrKeepsPresented) != 0u;
  }
  [[nodiscard]] bool is_display_inline() const noexcept {
    return kind == kElementSubmenu && (flags & kSubmenuOptDisplayInline) != 0u;
  }
  [[nodiscard]] bool is_single_selection() const noexcept {
    return kind == kElementSubmenu && (flags & kSubmenuOptSingleSelection) != 0u;
  }

  friend bool operator==(const MenuItem&, const MenuItem&) = default;
};

struct MenuSpec {
  std::string title;
  std::vector<MenuItem> items;
  std::optional<PreviewConfig> preview;
  std::vector<MenuAccessory> accessories;
  MenuElementSize preferred_element_size = MenuElementSize::Default;

  friend bool operator==(const MenuSpec&, const MenuSpec&) = default;
};

struct DeferredEntry {
  uint32_t deferred_id = 0u;
  std::vector<MenuItem> items;

  friend bool operator==(const DeferredEntry&, const DeferredEntry&) = default;
};

struct DeferredPayload {
  uint32_t revision = 0u;
  std::vector<DeferredEntry> entries;

  [[nodiscard]] const std::vector<MenuItem>* find(uint32_t deferred_id) const noexcept {
    for (const auto& e : entries) {
      if (e.deferred_id == deferred_id) return &e.items;
    }
    return nullptr;
  }

  friend bool operator==(const DeferredPayload&, const DeferredPayload&) = default;
};

[[nodiscard]] constexpr host::Rgba policy_destructive_color(bool dark = false) noexcept {
  return policy_destructive_rgba(dark);
}

namespace detail {

[[nodiscard]] inline float bits_to_f32(uint32_t bits) noexcept {
  float f = 0.0f;
  std::memcpy(&f, &bits, sizeof(f));
  return f;
}

inline bool push_str(std::vector<uint8_t>& out, std::string_view s) {
  return host::words::append_str_block(out, s, kMaxStrBytes);
}

[[nodiscard]] inline bool read_str(std::span<const uint8_t> bytes, size_t& pos, size_t total_words,
                                   std::string& out) {
  const auto str = host::words::read_str_block(bytes, pos, total_words, kMaxStrBytes);
  if (!str) return false;
  out.assign(*str);
  return true;
}

[[nodiscard]] inline bool decode_items(std::span<const uint8_t> bytes, size_t& pos, size_t total_words,
                                       uint32_t count, size_t depth, size_t& total, bool allow_deferred,
                                       std::vector<MenuItem>& out) {
  if (depth > kMaxDepth) return false;
  out.clear();
  out.reserve(std::min<size_t>(count, kMaxItems));
  for (uint32_t i = 0u; i < count; ++i) {
    if (++total > kMaxItems || pos >= total_words) return false;
    const uint32_t kind = nv_load_u32_le(bytes.data() + pos * 4u);
    ++pos;
    MenuItem item{};
    item.kind = kind;
    if (kind == kElementAction) {
      if (pos + 4u > total_words) return false;
      item.id = nv_load_u32_le(bytes.data() + pos * 4u);
      item.flags = nv_load_u32_le(bytes.data() + (pos + 1u) * 4u);
      const uint32_t packed = nv_load_u32_le(bytes.data() + (pos + 2u) * 4u);
      const uint32_t raw_color = nv_load_u32_le(bytes.data() + (pos + 3u) * 4u);
      const uint32_t state = packed & 0xFFu;
      const uint32_t rendering = (packed >> 8u) & 0xFFu;
      const uint32_t has_color = (packed >> 16u) & 0xFFu;
      const uint32_t reserved = (packed >> 24u) & 0xFFu;
      if ((item.flags & ~kActionAttrAll) != 0u || state > NV_CONTEXT_MENU_ITEM_STATE_MIXED ||
          rendering > NV_CONTEXT_MENU_ICON_RENDERING_MULTICOLOR || has_color > 1u || reserved != 0u ||
          (has_color == 0u && raw_color != 0u)) {
        return false;
      }
      item.state = static_cast<MenuItemState>(state);
      item.icon_rendering = static_cast<MenuIconRenderingMode>(rendering);
      if (has_color != 0u) item.icon_color = raw_color;
      pos += 4u;
      if (!read_str(bytes, pos, total_words, item.title) || !read_str(bytes, pos, total_words, item.subtitle) ||
          !read_str(bytes, pos, total_words, item.icon)) {
        return false;
      }
    } else if (kind == kElementSubmenu) {
      if (pos + 5u > total_words || depth + 1u > kMaxDepth) return false;
      item.id = nv_load_u32_le(bytes.data() + pos * 4u);
      item.flags = nv_load_u32_le(bytes.data() + (pos + 1u) * 4u);
      const uint32_t child_count = nv_load_u32_le(bytes.data() + (pos + 2u) * 4u);
      const uint32_t packed = nv_load_u32_le(bytes.data() + (pos + 3u) * 4u);
      const uint32_t raw_color = nv_load_u32_le(bytes.data() + (pos + 4u) * 4u);
      const uint32_t elem_size = packed & 0xFFu;
      const uint32_t rendering = (packed >> 8u) & 0xFFu;
      const uint32_t has_color = (packed >> 16u) & 0xFFu;
      const uint32_t reserved = (packed >> 24u) & 0xFFu;
      if ((item.flags & ~kSubmenuOptAll) != 0u || elem_size > NV_CONTEXT_MENU_ELEMENT_SIZE_LARGE ||
          rendering > NV_CONTEXT_MENU_ICON_RENDERING_MULTICOLOR || has_color > 1u || reserved != 0u ||
          (has_color == 0u && raw_color != 0u)) {
        return false;
      }
      item.preferred_element_size = static_cast<MenuElementSize>(elem_size);
      item.icon_rendering = static_cast<MenuIconRenderingMode>(rendering);
      if (has_color != 0u) item.icon_color = raw_color;
      pos += 5u;
      if (!read_str(bytes, pos, total_words, item.title) || !read_str(bytes, pos, total_words, item.subtitle) ||
          !read_str(bytes, pos, total_words, item.icon)) {
        return false;
      }
      if (!decode_items(bytes, pos, total_words, child_count, depth + 1u, total, allow_deferred, item.children)) {
        return false;
      }
    } else if (kind == kElementSeparator) {
      // No payload words.
    } else if (kind == kElementDeferred) {
      if (!allow_deferred || pos >= total_words) return false;
      item.id = nv_load_u32_le(bytes.data() + pos * 4u);
      ++pos;
    } else {
      return false;
    }
    out.push_back(std::move(item));
  }
  return true;
}

inline bool encode_items(std::span<const MenuItem> items, size_t depth, size_t& total, bool allow_deferred,
                         std::vector<uint8_t>& out) {
  if (depth > kMaxDepth) return false;
  for (const auto& item : items) {
    if (++total > kMaxItems) return false;
    host::words::append(out, item.kind);
    if (item.kind == kElementAction) {
      if ((item.flags & ~kActionAttrAll) != 0u) return false;
      const uint32_t packed = static_cast<uint32_t>(item.state) |
                              (static_cast<uint32_t>(item.icon_rendering) << 8u) |
                              ((item.icon_color.has_value() ? 1u : 0u) << 16u);
      host::words::append(out, item.id);
      host::words::append(out, item.flags);
      host::words::append(out, packed);
      host::words::append(out, item.icon_color.value_or(0u));
      if (!push_str(out, item.title) || !push_str(out, item.subtitle) || !push_str(out, item.icon)) return false;
    } else if (item.kind == kElementSubmenu) {
      if ((item.flags & ~kSubmenuOptAll) != 0u || depth + 1u > kMaxDepth) return false;
      const uint32_t packed = static_cast<uint32_t>(item.preferred_element_size) |
                              (static_cast<uint32_t>(item.icon_rendering) << 8u) |
                              ((item.icon_color.has_value() ? 1u : 0u) << 16u);
      host::words::append(out, item.id);
      host::words::append(out, item.flags);
      host::words::append(out, static_cast<uint32_t>(item.children.size()));
      host::words::append(out, packed);
      host::words::append(out, item.icon_color.value_or(0u));
      if (!push_str(out, item.title) || !push_str(out, item.subtitle) || !push_str(out, item.icon)) return false;
      if (!encode_items(item.children, depth + 1u, total, allow_deferred, out)) return false;
    } else if (item.kind == kElementSeparator) {
      // No payload words.
    } else if (item.kind == kElementDeferred) {
      if (!allow_deferred) return false;
      host::words::append(out, item.id);
    } else {
      return false;
    }
  }
  return true;
}

}  // namespace detail

/// Strictly decodes `nv.res.context_menu_spec` little-endian bytes (wire v3) into `out`.
[[nodiscard]] inline bool decode_spec(std::span<const uint8_t> bytes, MenuSpec& out) {
  out = MenuSpec{};
  if (bytes.size() < (kSpecHeaderWords + 2u) * 4u || (bytes.size() % 4u) != 0u) return false;
  const size_t total_words = bytes.size() / 4u;
  if (nv_load_u32_le(bytes.data()) != kWireVersion) return false;
  const uint32_t flags = nv_load_u32_le(bytes.data() + 4u);
  if ((flags & ~kSpecFlagsAll) != 0u) return false;
  const bool has_preview = (flags & kSpecFlagHasPreview) != 0u;
  const bool has_acc = (flags & kSpecFlagHasAccessories) != 0u;
  const bool has_pv_bg = (flags & kSpecFlagHasPreviewBgColor) != 0u;
  if (has_pv_bg && !has_preview) return false;
  const uint32_t acc_count = nv_load_u32_le(bytes.data() + 8u);
  if (acc_count > kMaxAccessories || (!has_acc && acc_count != 0u) || (has_acc && acc_count == 0u)) {
    return false;
  }
  const uint32_t elem_size = nv_load_u32_le(bytes.data() + 12u);
  if (elem_size > NV_CONTEXT_MENU_ELEMENT_SIZE_LARGE) return false;

  const uint32_t pv_node = nv_load_u32_le(bytes.data() + 16u);
  const uint32_t pv_target = nv_load_u32_le(bytes.data() + 20u);
  const float pv_w = detail::bits_to_f32(nv_load_u32_le(bytes.data() + 24u));
  const float pv_h = detail::bits_to_f32(nv_load_u32_le(bytes.data() + 28u));
  const float pv_r = detail::bits_to_f32(nv_load_u32_le(bytes.data() + 32u));
  const uint32_t pv_bg = nv_load_u32_le(bytes.data() + 36u);
  const uint32_t pv_meta = nv_load_u32_le(bytes.data() + 40u);
  const uint32_t commit = pv_meta & 0xFFu;
  const uint32_t pv_size = (pv_meta >> 8u) & 0xFFu;
  if (!std::isfinite(pv_w) || pv_w < 0.0f || !std::isfinite(pv_h) || pv_h < 0.0f || !std::isfinite(pv_r) ||
      commit > NV_CONTEXT_MENU_PREVIEW_COMMIT_POP || pv_size > NV_CONTEXT_MENU_PREVIEW_SIZE_STRETCH ||
      (pv_meta >> 16u) != 0u) {
    return false;
  }

  size_t pos = kSpecHeaderWords;
  const size_t acc_words = static_cast<size_t>(acc_count) * kAccessoryWords;
  if (pos + acc_words + 2u > total_words) return false;

  MenuSpec parsed{};
  parsed.preferred_element_size = static_cast<MenuElementSize>(elem_size);
  if (has_preview) {
    parsed.preview = PreviewConfig{
        pv_node,
        pv_target,
        pv_w,
        pv_h,
        pv_r,
        has_pv_bg ? std::optional<uint32_t>{pv_bg} : std::nullopt,
        static_cast<PreviewCommitStyle>(commit),
        static_cast<PreviewSize>(pv_size),
    };
  }
  parsed.accessories.reserve(acc_count);
  for (uint32_t i = 0u; i < acc_count; ++i) {
    const uint32_t node_id = nv_load_u32_le(bytes.data() + pos * 4u);
    const uint32_t packed = nv_load_u32_le(bytes.data() + (pos + 1u) * 4u);
    const float ox = detail::bits_to_f32(nv_load_u32_le(bytes.data() + (pos + 2u) * 4u));
    const float oy = detail::bits_to_f32(nv_load_u32_le(bytes.data() + (pos + 3u) * 4u));
    const uint32_t packed_tr = nv_load_u32_le(bytes.data() + (pos + 4u) * 4u);
    pos += kAccessoryWords;

    const uint32_t loc = packed & 0xFFu;
    const uint32_t edge = (packed >> 8u) & 0xFFu;
    const uint32_t align = (packed >> 16u) & 0xFFu;
    const uint32_t interactive = (packed >> 24u) & 0xFFu;
    const uint32_t tr = packed_tr & 0xFFu;
    const uint32_t tr_reserved = (packed_tr >> 8u) & 0xFFu;
    const uint32_t delay_ms = (packed_tr >> 16u) & 0xFFFFu;
    if (node_id == 0u || loc > NV_CONTEXT_MENU_ACCESSORY_LOCATION_MENU ||
        edge > NV_CONTEXT_MENU_ACCESSORY_EDGE_AUTO ||
        align > NV_CONTEXT_MENU_ACCESSORY_ALIGNMENT_STRETCH_SCREEN || interactive > 1u ||
        !std::isfinite(ox) || !std::isfinite(oy) || tr > NV_CONTEXT_MENU_ACCESSORY_TRANSITION_SLIDE ||
        tr_reserved != 0u || delay_ms > kMaxTransitionDelayMs) {
      return false;
    }
    parsed.accessories.push_back(MenuAccessory{
        node_id,
        static_cast<AccessoryLocation>(loc),
        static_cast<AccessoryEdge>(edge),
        static_cast<AccessoryAlignment>(align),
        ox,
        oy,
        interactive != 0u,
        static_cast<AccessoryTransition>(tr),
        static_cast<uint16_t>(delay_ms),
    });
  }

  if (!detail::read_str(bytes, pos, total_words, parsed.title) || pos >= total_words) return false;
  const uint32_t count = nv_load_u32_le(bytes.data() + pos * 4u);
  ++pos;
  size_t total = 0u;
  if (!detail::decode_items(bytes, pos, total_words, count, 0u, total, true, parsed.items) || pos != total_words) {
    return false;
  }
  out = std::move(parsed);
  return true;
}

/// Strictly decodes `nv.res.context_menu_deferred` little-endian bytes into `out`.
[[nodiscard]] inline bool decode_deferred(std::span<const uint8_t> bytes, DeferredPayload& out) {
  out = DeferredPayload{};
  if (bytes.size() < 12u || (bytes.size() % 4u) != 0u) return false;
  const size_t total_words = bytes.size() / 4u;
  if (nv_load_u32_le(bytes.data()) != kWireVersion) return false;
  DeferredPayload parsed{};
  parsed.revision = nv_load_u32_le(bytes.data() + 4u);
  const uint32_t entry_count = nv_load_u32_le(bytes.data() + 8u);
  if (entry_count > kMaxDeferredEntries) return false;
  parsed.entries.reserve(entry_count);
  size_t pos = 3u;
  size_t total = 0u;
  for (uint32_t i = 0u; i < entry_count; ++i) {
    if (pos + 2u > total_words) return false;
    DeferredEntry entry{};
    entry.deferred_id = nv_load_u32_le(bytes.data() + pos * 4u);
    const uint32_t item_count = nv_load_u32_le(bytes.data() + (pos + 1u) * 4u);
    pos += 2u;
    if (!detail::decode_items(bytes, pos, total_words, item_count, 0u, total, false, entry.items)) return false;
    parsed.entries.push_back(std::move(entry));
  }
  if (pos != total_words) return false;
  out = std::move(parsed);
  return true;
}

/// Encodes `spec` into canonical `nv.res.context_menu_spec` bytes (empty on validation failure).
[[nodiscard]] inline std::vector<uint8_t> encode_spec_bytes(const MenuSpec& spec) {
  std::vector<uint8_t> out;
  uint32_t flags = 0u;
  PreviewConfig pv{};
  if (spec.preview.has_value()) {
    pv = *spec.preview;
    if (!std::isfinite(pv.width) || pv.width < 0.0f || !std::isfinite(pv.height) || pv.height < 0.0f ||
        !std::isfinite(pv.border_radius)) {
      return {};
    }
    flags |= kSpecFlagHasPreview;
    if (pv.background_color.has_value()) flags |= kSpecFlagHasPreviewBgColor;
  }
  if (spec.accessories.size() > kMaxAccessories) return {};
  for (const auto& acc : spec.accessories) {
    if (acc.node_id == 0u || !std::isfinite(acc.offset_x) || !std::isfinite(acc.offset_y) ||
        static_cast<uint32_t>(acc.transition_delay_ms) > kMaxTransitionDelayMs) {
      return {};
    }
  }
  if (!spec.accessories.empty()) flags |= kSpecFlagHasAccessories;
  uint32_t w_bits = 0u, h_bits = 0u, r_bits = 0u;
  std::memcpy(&w_bits, &pv.width, sizeof(w_bits));
  std::memcpy(&h_bits, &pv.height, sizeof(h_bits));
  std::memcpy(&r_bits, &pv.border_radius, sizeof(r_bits));
  const uint32_t pv_meta =
      static_cast<uint32_t>(pv.commit_style) | (static_cast<uint32_t>(pv.size_mode) << 8u);

  host::words::append(out, kWireVersion);
  host::words::append(out, flags);
  host::words::append(out, static_cast<uint32_t>(spec.accessories.size()));
  host::words::append(out, static_cast<uint32_t>(spec.preferred_element_size));
  host::words::append(out, pv.custom_node_id);
  host::words::append(out, pv.target_node_id);
  host::words::append(out, w_bits);
  host::words::append(out, h_bits);
  host::words::append(out, r_bits);
  host::words::append(out, pv.background_color.value_or(0u));
  host::words::append(out, pv_meta);
  for (const auto& acc : spec.accessories) {
    const uint32_t packed = static_cast<uint32_t>(acc.location) |
                            (static_cast<uint32_t>(acc.edge) << 8u) |
                            (static_cast<uint32_t>(acc.alignment) << 16u) |
                            ((acc.interactive ? 1u : 0u) << 24u);
    const uint32_t packed_tr =
        static_cast<uint32_t>(acc.transition) | (static_cast<uint32_t>(acc.transition_delay_ms) << 16u);
    uint32_t ox_bits = 0u, oy_bits = 0u;
    std::memcpy(&ox_bits, &acc.offset_x, sizeof(ox_bits));
    std::memcpy(&oy_bits, &acc.offset_y, sizeof(oy_bits));
    host::words::append(out, acc.node_id);
    host::words::append(out, packed);
    host::words::append(out, ox_bits);
    host::words::append(out, oy_bits);
    host::words::append(out, packed_tr);
  }
  if (!detail::push_str(out, spec.title)) return {};
  host::words::append(out, static_cast<uint32_t>(spec.items.size()));
  size_t total = 0u;
  if (!detail::encode_items(spec.items, 0u, total, true, out)) return {};
  return out;
}

}  // namespace nv::context_menu

#include <nv/context_menu/cache.hpp>
