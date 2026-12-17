// Shared per-node `nv.image` snapshot state for desktop component adapters
// (GTK4, Qt Widgets/Quick, Windows D2D).
#pragma once

#include "nv/image/source.hpp"
#include "nv/image/nv_image_tables.generated.h"
#include "nv/media_fit/placement.hpp"

#include <nv/host/component_registry.hpp>
#include <nv/host/scene_nodes.hpp>

#include <algorithm>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::image {

/// Bitmask describing which aspects of an `ImagePaintState::Entry` changed in a batch update.
enum class ChangeFlags : uint8_t {
  None = 0u,
  Source = 1u << 0u,
  Tint = 1u << 1u,
  Props = 1u << 2u,
};

[[nodiscard]] constexpr ChangeFlags operator|(ChangeFlags a, ChangeFlags b) noexcept {
  return static_cast<ChangeFlags>(static_cast<uint8_t>(a) | static_cast<uint8_t>(b));
}

[[nodiscard]] constexpr ChangeFlags operator&(ChangeFlags a, ChangeFlags b) noexcept {
  return static_cast<ChangeFlags>(static_cast<uint8_t>(a) & static_cast<uint8_t>(b));
}

constexpr ChangeFlags& operator|=(ChangeFlags& a, ChangeFlags b) noexcept {
  a = a | b;
  return a;
}

[[nodiscard]] constexpr bool has_change(ChangeFlags flags, ChangeFlags mask) noexcept {
  return (flags & mask) != ChangeFlags::None;
}

/// The `nv.image` row's framing (`fit`, `position_*`, `view_*`).
[[nodiscard]] inline media_fit::Framing read_framing(const host::TableReader& table, uint32_t row) noexcept {
  const auto f = [&](host::FieldSpec spec, float fallback) { return table.f32(row, spec).value_or(fallback); };
  return media_fit::Framing{
      table.bits(row, NV_TABLE_IMAGE_FIT).value_or(NV_IMAGE_FIT_COVER),
      media_fit::ObjectPosition{f(NV_TABLE_IMAGE_POSITION_X, 0.5f), f(NV_TABLE_IMAGE_POSITION_Y, 0.5f)},
      media_fit::ViewBox{f(NV_TABLE_IMAGE_VIEW_X, 0.0f), f(NV_TABLE_IMAGE_VIEW_Y, 0.0f),
                         f(NV_TABLE_IMAGE_VIEW_W, 1.0f), f(NV_TABLE_IMAGE_VIEW_H, 1.0f)}};
}

class ImagePaintState {
 public:
  struct Entry {
    uint32_t resource_id = 0u;
    media_fit::Framing framing{};
    uint8_t sampling = NV_IMAGE_SAMPLING_AUTO;
    std::optional<uint32_t> tint;
    bool has_source = false;
    bool is_url = false;
    std::string url;
    std::vector<uint8_t> encoded;
    /// Populated only for `EncodedBytes` (`~32` B, SSO); URLs borrow `url` via `cache_key_view()`.
    std::string cache_key;
    std::string alt;

    [[nodiscard]] bool empty() const noexcept { return !has_source || (url.empty() && encoded.empty()); }

    [[nodiscard]] ImageSource source_view() const noexcept {
      return is_url ? ImageSource::from_url(url) : ImageSource::from_encoded(encoded);
    }

    [[nodiscard]] std::string_view cache_key_view() const noexcept {
      return is_url ? std::string_view(url) : std::string_view(cache_key);
    }
  };

  using DropCallback = void (*)(void* ctx, uint32_t node_id) noexcept;
  using UpdateCallback = void (*)(void* ctx, uint32_t node_id, const Entry& entry,
                                  ChangeFlags changes);

  void prepare_batch(const host::SceneReader& scene, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full,
                     DropCallback on_drop = nullptr, void* drop_ctx = nullptr,
                     UpdateCallback on_update = nullptr, void* update_ctx = nullptr) {
    const auto drop_owner = [&](uint32_t nid) {
      if (on_drop != nullptr) on_drop(drop_ctx, nid);
      binder.clear(nid);
      if (entries_.erase(nid) > 0u) invalidator.invalidate(nid);
    };
    const auto is_live_node = [&](uint32_t nid, uint32_t idx) noexcept {
      return scene.is_live(idx) && !scene.is_inline(idx) && !host::is_display_contents(scene, idx) &&
             scene.node_id(idx) == nid;
    };
    const auto is_live_owner = [&](uint32_t nid) noexcept {
      const uint32_t idx = host::node_index(nid);
      return is_live_node(nid, idx) && table.row_of_node(idx).has_value();
    };
    for (const uint32_t nid : detached_owners) drop_owner(nid);
    if (full && !entries_.empty()) {
      std::vector<uint32_t> stale;
      for (const auto& [nid, _] : entries_) {
        if (!is_live_owner(nid)) stale.push_back(nid);
      }
      for (const uint32_t nid : stale) drop_owner(nid);
    }
    const auto sync_owner = [&](uint32_t nid, bool force_reread) {
      const uint32_t idx = host::node_index(nid);
      const auto row = is_live_node(nid, idx) ? table.row_of_node(idx) : std::nullopt;
      if (!row) {
        drop_owner(nid);
        return;
      }
      const uint32_t src_id = table.resource(*row, NV_TABLE_IMAGE_SRC).value_or(0u);
      const media_fit::Framing framing = read_framing(table, *row);
      const uint8_t sampling =
          static_cast<uint8_t>(table.bits(*row, NV_TABLE_IMAGE_SAMPLING).value_or(0u));
      const auto raw_tint = table.color(*row, NV_TABLE_IMAGE_TINT);
      const std::optional<uint32_t> tint =
          raw_tint ? std::optional<uint32_t>(raw_tint->packed) : std::nullopt;
      std::string_view alt;
      if (const auto span = table.str(*row, NV_TABLE_IMAGE_ALT)) {
        if (const auto txt = scene.text(span->offset, span->len)) alt = *txt;
      }

      binder.set_one(nid, src_id);
      auto [it, inserted] = entries_.try_emplace(nid);
      Entry& e = it->second;

      ChangeFlags changes = ChangeFlags::None;
      if (inserted || e.framing != framing || e.sampling != sampling || e.alt != alt) changes |= ChangeFlags::Props;
      if (e.tint != tint) changes |= ChangeFlags::Tint;
      const bool id_changed = inserted || e.resource_id != src_id;
      e.resource_id = src_id;
      e.framing = framing;
      e.sampling = sampling;
      e.tint = tint;
      if (e.alt != alt) e.alt.assign(alt);

      bool source_changed = false;
      if (id_changed || force_reread) {
        const std::span<const uint8_t> wire = resources.get(src_id, kImageSrcKind);
        const std::optional<ImageSource> decoded = decode_image_src(wire);
        if (!decoded || (decoded->url.empty() && decoded->encoded.empty())) {
          if (e.has_source) {
            e.has_source = false;
            e.is_url = false;
            std::string{}.swap(e.url);
            std::vector<uint8_t>{}.swap(e.encoded);
            std::string{}.swap(e.cache_key);
            source_changed = true;
          }
        } else if (decoded->is_url()) {
          if (!e.has_source || !e.is_url || e.url != decoded->url) {
            e.has_source = true;
            e.is_url = true;
            std::string(decoded->url).swap(e.url);
            std::vector<uint8_t>{}.swap(e.encoded);
            std::string{}.swap(e.cache_key);
            source_changed = true;
          }
        } else {
          std::string next_key = image_cache_key(*decoded);
          if (!e.has_source || e.is_url || e.cache_key != next_key ||
              !std::ranges::equal(decoded->encoded, e.encoded)) {
            e.has_source = true;
            e.is_url = false;
            std::string{}.swap(e.url);
            std::vector<uint8_t>(decoded->encoded.begin(), decoded->encoded.end()).swap(e.encoded);
            e.cache_key = std::move(next_key);
            source_changed = true;
          }
        }
      }
      if (inserted || source_changed) changes |= ChangeFlags::Source;

      if (changes != ChangeFlags::None) {
        if (on_update != nullptr) on_update(update_ctx, nid, e, changes);
        invalidator.invalidate(nid);
      }
    };
    host::for_each_unique_owner(dirty_owners, resource_dirty_owners, full, sync_owner);
  }

  [[nodiscard]] const Entry* find(uint32_t node_id) const noexcept {
    const auto it = entries_.find(node_id);
    return it == entries_.end() ? nullptr : &it->second;
  }

  void clear() noexcept { entries_.clear(); }

 private:
  std::unordered_map<uint32_t, Entry> entries_;
};

}  // namespace nv::image
