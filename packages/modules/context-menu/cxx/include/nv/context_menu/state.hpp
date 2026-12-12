// Shared C++20 `nv.context_menu` state decoder, strict flat-word validator for
// `nv.res.context_menu_spec` and `nv.res.context_menu_deferred`, `ContextMenuCache`, and
// single-source policy accessors shared across Apple, GTK4, Qt 6, and Windows leaves.
#pragma once

#include <nv/context_menu/nv_context_menu_policy.generated.h>
#include <nv/context_menu/nv_context_menu_tables.generated.h>
#include <nv/context_menu/policy.hpp>

#include <nv/host/component_registry.hpp>
#include <nv/host/scene_nodes.hpp>
#include <nv/host/utf8.h>
#include <nv/paint_helpers.hpp>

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

inline constexpr uint32_t kWireVersion = 1u;
inline constexpr size_t kMaxItems = 512u;
inline constexpr size_t kMaxDepth = 8u;
inline constexpr size_t kMaxStrBytes = 1024u;
inline constexpr size_t kMaxDeferredEntries = 64u;
inline constexpr size_t kSpecHeaderWords = 8u;

inline constexpr uint32_t kSpecFlagHasPreview = 1u << 0u;
inline constexpr uint32_t kSpecFlagHasAuxPreview = 1u << 1u;
inline constexpr uint32_t kSpecFlagsAll = kSpecFlagHasPreview | kSpecFlagHasAuxPreview;

inline constexpr uint32_t kElementAction = 0u;
inline constexpr uint32_t kElementSubmenu = 1u;
inline constexpr uint32_t kElementSeparator = 2u;
inline constexpr uint32_t kElementDeferred = 3u;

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

enum class MenuItemState : uint8_t { Off = 0, On = 1, Mixed = 2 };
enum class PreviewCommitStyle : uint8_t { Dismiss = 0, Pop = 1 };

struct PreviewConfig {
  uint32_t custom_node_id = 0u;
  float width = 0.0f;
  float height = 0.0f;
  float border_radius = -1.0f;
  PreviewCommitStyle commit_style = PreviewCommitStyle::Dismiss;

  friend bool operator==(const PreviewConfig&, const PreviewConfig&) = default;
};

struct MenuItem {
  uint32_t kind = kElementAction;
  uint32_t id = 0u;           // action id, submenu id, or deferred_id
  uint32_t flags = 0u;        // action attributes or submenu options
  MenuItemState state = MenuItemState::Off;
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
  uint32_t auxiliary_preview_node_id = 0u;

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

[[nodiscard]] inline uint32_t read_le_u32(const uint8_t* p) noexcept {
  uint32_t v = 0u;
  std::memcpy(&v, p, sizeof(v));
  if constexpr (std::endian::native == std::endian::big) {
    v = ((v & 0x000000FFu) << 24u) | ((v & 0x0000FF00u) << 8u) | ((v & 0x00FF0000u) >> 8u) |
        ((v & 0xFF000000u) >> 24u);
  }
  return v;
}

[[nodiscard]] inline float bits_to_f32(uint32_t bits) noexcept {
  float f = 0.0f;
  std::memcpy(&f, &bits, sizeof(f));
  return f;
}

inline void push_le_u32(std::vector<uint8_t>& out, uint32_t v) {
  out.push_back(static_cast<uint8_t>(v & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 8u) & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 16u) & 0xFFu));
  out.push_back(static_cast<uint8_t>((v >> 24u) & 0xFFu));
}

inline bool push_str(std::vector<uint8_t>& out, std::string_view s) {
  if (s.size() > kMaxStrBytes) return false;
  if (!s.empty() && nv_utf8_valid(reinterpret_cast<const uint8_t*>(s.data()), static_cast<uint32_t>(s.size())) == 0) {
    return false;
  }
  push_le_u32(out, static_cast<uint32_t>(s.size()));
  out.insert(out.end(), reinterpret_cast<const uint8_t*>(s.data()),
             reinterpret_cast<const uint8_t*>(s.data()) + s.size());
  const size_t pad = (4u - (s.size() % 4u)) % 4u;
  out.insert(out.end(), pad, 0u);
  return true;
}

[[nodiscard]] inline bool read_str(std::span<const uint8_t> bytes, size_t& pos, size_t total_words,
                                   std::string& out) {
  if (pos >= total_words) return false;
  const uint32_t len = read_le_u32(bytes.data() + pos * 4u);
  ++pos;
  if (len > kMaxStrBytes) return false;
  const size_t pwords = (static_cast<size_t>(len) + 3u) / 4u;
  if (pwords > total_words - pos) return false;
  const uint8_t* ptr = bytes.data() + pos * 4u;
  for (size_t i = len; i < pwords * 4u; ++i) {
    if (ptr[i] != 0u) return false;
  }
  if (len > 0u && nv_utf8_valid(ptr, len) == 0) return false;
  out.assign(reinterpret_cast<const char*>(ptr), len);
  pos += pwords;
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
    const uint32_t kind = read_le_u32(bytes.data() + pos * 4u);
    ++pos;
    MenuItem item{};
    item.kind = kind;
    if (kind == kElementAction) {
      if (pos + 3u > total_words) return false;
      item.id = read_le_u32(bytes.data() + pos * 4u);
      item.flags = read_le_u32(bytes.data() + (pos + 1u) * 4u);
      const uint32_t state = read_le_u32(bytes.data() + (pos + 2u) * 4u);
      if ((item.flags & ~kActionAttrAll) != 0u || state > 2u) return false;
      item.state = static_cast<MenuItemState>(state);
      pos += 3u;
      if (!read_str(bytes, pos, total_words, item.title) || !read_str(bytes, pos, total_words, item.subtitle) ||
          !read_str(bytes, pos, total_words, item.icon)) {
        return false;
      }
    } else if (kind == kElementSubmenu) {
      if (pos + 3u > total_words || depth + 1u > kMaxDepth) return false;
      item.id = read_le_u32(bytes.data() + pos * 4u);
      item.flags = read_le_u32(bytes.data() + (pos + 1u) * 4u);
      const uint32_t child_count = read_le_u32(bytes.data() + (pos + 2u) * 4u);
      if ((item.flags & ~kSubmenuOptAll) != 0u) return false;
      pos += 3u;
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
      item.id = read_le_u32(bytes.data() + pos * 4u);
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
    push_le_u32(out, item.kind);
    if (item.kind == kElementAction) {
      if ((item.flags & ~kActionAttrAll) != 0u) return false;
      push_le_u32(out, item.id);
      push_le_u32(out, item.flags);
      push_le_u32(out, static_cast<uint32_t>(item.state));
      if (!push_str(out, item.title) || !push_str(out, item.subtitle) || !push_str(out, item.icon)) return false;
    } else if (item.kind == kElementSubmenu) {
      if ((item.flags & ~kSubmenuOptAll) != 0u || depth + 1u > kMaxDepth) return false;
      push_le_u32(out, item.id);
      push_le_u32(out, item.flags);
      push_le_u32(out, static_cast<uint32_t>(item.children.size()));
      if (!push_str(out, item.title) || !push_str(out, item.subtitle) || !push_str(out, item.icon)) return false;
      if (!encode_items(item.children, depth + 1u, total, allow_deferred, out)) return false;
    } else if (item.kind == kElementSeparator) {
      // No payload words.
    } else if (item.kind == kElementDeferred) {
      if (!allow_deferred) return false;
      push_le_u32(out, item.id);
    } else {
      return false;
    }
  }
  return true;
}

}  // namespace detail

/// Strictly decodes `nv.res.context_menu_spec` little-endian bytes into `out`.
[[nodiscard]] inline bool decode_spec(std::span<const uint8_t> bytes, MenuSpec& out) {
  out = MenuSpec{};
  if (bytes.size() < (kSpecHeaderWords + 2u) * 4u || (bytes.size() % 4u) != 0u) return false;
  const size_t total_words = bytes.size() / 4u;
  if (detail::read_le_u32(bytes.data()) != kWireVersion) return false;
  const uint32_t flags = detail::read_le_u32(bytes.data() + 4u);
  if ((flags & ~kSpecFlagsAll) != 0u) return false;
  const uint32_t aux_id = detail::read_le_u32(bytes.data() + 8u);
  if ((flags & kSpecFlagHasAuxPreview) == 0u && aux_id != 0u) return false;

  const uint32_t pv_node = detail::read_le_u32(bytes.data() + 12u);
  const float pv_w = detail::bits_to_f32(detail::read_le_u32(bytes.data() + 16u));
  const float pv_h = detail::bits_to_f32(detail::read_le_u32(bytes.data() + 20u));
  const float pv_r = detail::bits_to_f32(detail::read_le_u32(bytes.data() + 24u));
  const uint32_t commit = detail::read_le_u32(bytes.data() + 28u);
  if (!std::isfinite(pv_w) || pv_w < 0.0f || !std::isfinite(pv_h) || pv_h < 0.0f || !std::isfinite(pv_r) ||
      commit > 1u) {
    return false;
  }

  MenuSpec parsed{};
  if ((flags & kSpecFlagHasPreview) != 0u) {
    parsed.preview = PreviewConfig{pv_node, pv_w, pv_h, pv_r, static_cast<PreviewCommitStyle>(commit)};
  }
  if ((flags & kSpecFlagHasAuxPreview) != 0u) {
    parsed.auxiliary_preview_node_id = aux_id;
  }

  size_t pos = kSpecHeaderWords;
  if (!detail::read_str(bytes, pos, total_words, parsed.title) || pos >= total_words) return false;
  const uint32_t count = detail::read_le_u32(bytes.data() + pos * 4u);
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
  if (detail::read_le_u32(bytes.data()) != kWireVersion) return false;
  DeferredPayload parsed{};
  parsed.revision = detail::read_le_u32(bytes.data() + 4u);
  const uint32_t entry_count = detail::read_le_u32(bytes.data() + 8u);
  if (entry_count > kMaxDeferredEntries) return false;
  parsed.entries.reserve(entry_count);
  size_t pos = 3u;
  size_t total = 0u;
  for (uint32_t i = 0u; i < entry_count; ++i) {
    if (pos + 2u > total_words) return false;
    DeferredEntry entry{};
    entry.deferred_id = detail::read_le_u32(bytes.data() + pos * 4u);
    const uint32_t item_count = detail::read_le_u32(bytes.data() + (pos + 1u) * 4u);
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
  }
  if (spec.auxiliary_preview_node_id != 0u) flags |= kSpecFlagHasAuxPreview;
  uint32_t w_bits = 0u, h_bits = 0u, r_bits = 0u;
  std::memcpy(&w_bits, &pv.width, sizeof(w_bits));
  std::memcpy(&h_bits, &pv.height, sizeof(h_bits));
  std::memcpy(&r_bits, &pv.border_radius, sizeof(r_bits));

  detail::push_le_u32(out, kWireVersion);
  detail::push_le_u32(out, flags);
  detail::push_le_u32(out, spec.auxiliary_preview_node_id);
  detail::push_le_u32(out, pv.custom_node_id);
  detail::push_le_u32(out, w_bits);
  detail::push_le_u32(out, h_bits);
  detail::push_le_u32(out, r_bits);
  detail::push_le_u32(out, static_cast<uint32_t>(pv.commit_style));
  if (!detail::push_str(out, spec.title)) return {};
  detail::push_le_u32(out, static_cast<uint32_t>(spec.items.size()));
  size_t total = 0u;
  if (!detail::encode_items(spec.items, 0u, total, true, out)) return {};
  return out;
}

/// Fully resolved state for one `nv.context_menu` node.
struct ContextMenuResolvedState {
  MenuSpec spec;
  DeferredPayload deferred;
  bool disabled = false;
  bool core_disabled = false;
  bool rtl = false;
  std::string label;

  [[nodiscard]] constexpr bool effective_disabled() const noexcept { return disabled || core_disabled; }
  friend bool operator==(const ContextMenuResolvedState&, const ContextMenuResolvedState&) = default;
};

/// Per-node resource decoder and `ResourceBinder` subscription cache shared across desktop leaves.
class ContextMenuCache {
 public:
  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) {
    const auto drop_owner = [&](uint32_t nid) {
      binder.clear(nid);
      entries_.erase(nid);
    };
    host::prune_detached_owners(scene, table, entries_, detached_owners, full, drop_owner);

    const auto sync_owner = [&](uint32_t nid, bool force) {
      const uint32_t idx = host::node_index(nid);
      const auto row = (scene.is_live(idx) && scene.node_id(idx) == nid) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        return;
      }
      const uint32_t spec_res = table.resource(*row, NV_TABLE_CONTEXT_MENU_SPEC).value_or(0u);
      const uint32_t def_res = table.resource(*row, NV_TABLE_CONTEXT_MENU_DEFERRED_RESOLUTION).value_or(0u);
      const uint32_t res_ids[2] = {spec_res, def_res};
      binder.set(nid, std::span<const uint32_t>(res_ids, 2u));

      auto [it, inserted] = entries_.try_emplace(nid);
      Cached& c = it->second;
      if (inserted || c.spec_res != spec_res || force) {
        c.spec_res = spec_res;
        const auto bytes = resources.get(spec_res, kSpecResourceKind);
        if (inserted || !std::ranges::equal(bytes, c.spec_bytes)) {
          c.spec_bytes.assign(bytes.begin(), bytes.end());
          (void)decode_spec(c.spec_bytes, c.spec);
        }
      }
      if (inserted || c.def_res != def_res || force) {
        c.def_res = def_res;
        const auto bytes = resources.get(def_res, kDeferredResourceKind);
        if (inserted || !std::ranges::equal(bytes, c.def_bytes)) {
          c.def_bytes.assign(bytes.begin(), bytes.end());
          (void)decode_deferred(c.def_bytes, c.deferred);
        }
      }
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  struct Cached {
    uint32_t spec_res = 0u;
    uint32_t def_res = 0u;
    std::vector<uint8_t> spec_bytes;
    std::vector<uint8_t> def_bytes;
    MenuSpec spec;
    DeferredPayload deferred;
  };

  [[nodiscard]] const Cached* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  void erase(uint32_t node_id) { entries_.erase(node_id); }
  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, Cached> entries_;
};

/// Resolves one `nv.context_menu` node row + cached resources into `out`.
[[nodiscard]] inline bool resolve_state(const host::SceneReader& scene, const host::SceneTables& tables,
                                        const host::TableReader& table, uint32_t node_index,
                                        const ContextMenuCache::Cached* cached, ContextMenuResolvedState& out) {
  const auto row_idx = table.row_of_node(node_index);
  if (!row_idx) return false;
  const host::RowRef r(&table, *row_idx, &NV_TABLE_CONTEXT_MENU_DESC);
  out = ContextMenuResolvedState{};
  if (cached != nullptr) {
    out.spec = cached->spec;
    out.deferred = cached->deferred;
  }
  out.disabled = r.boolean(NV_TABLE_CONTEXT_MENU_DISABLED);
  out.label.assign(r.str(NV_TABLE_CONTEXT_MENU_LABEL, scene));
  out.rtl = scene.is_rtl(node_index);
  out.core_disabled = host::is_subtree_disabled(scene, tables.interaction, node_index);
  return true;
}

}  // namespace nv::context_menu
