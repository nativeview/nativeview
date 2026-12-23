// Standalone scene-free chart state (`ChartViewState`) shared by GTK4, Qt 6, and Windows D2D
// standalone chart renderers/widgets (`nv::charts`).
#pragma once

#include "layout.hpp"

#include <algorithm>
#include <cstdint>
#include <optional>
#include <span>
#include <vector>

namespace nv::charts {

/// Pointer-stable, non-copyable standalone chart state holding flat `ChartSpec` bytes,
/// decoded `ChartSpecModelView`, `ChartPalette`, optional `ChartSelection`, and a warm
/// `ChartLayoutCache` for zero steady-state allocations across frames.
class ChartViewState {
 public:
  ChartViewState() = default;
  ChartViewState(const ChartViewState&) = delete;
  ChartViewState& operator=(const ChartViewState&) = delete;
  ChartViewState(ChartViewState&&) = delete;
  ChartViewState& operator=(ChartViewState&&) = delete;

  /// Replaces the chart spec from flat binary `ChartSpec` bytes.
  /// Returns `true` when `spec_bytes` decoded cleanly, or `false` on empty/invalid bytes.
  bool set_spec_bytes(std::span<const uint8_t> spec_bytes) {
    if (decoded_spec_ && std::ranges::equal(spec_bytes, spec_bytes_)) {
      return true;
    }
    decoded_spec_.reset();
    layout_cache_.invalidate();
    spec_bytes_.assign(spec_bytes.begin(), spec_bytes.end());
    ++spec_generation_;
    if (spec_bytes_.empty()) {
      return false;
    }
    decoded_spec_ = decode_spec_view(spec_bytes_);
    return decoded_spec_.has_value();
  }

  /// Clears the decoded spec and layout cache.
  void clear() noexcept {
    decoded_spec_.reset();
    layout_cache_.invalidate();
    spec_bytes_.clear();
    selected_.reset();
    ++spec_generation_;
  }

  void set_palette(const ChartPalette& palette) noexcept { palette_ = palette; }

  /// Decodes and applies flat binary `ChartPalette` bytes, falling back to `kDefaultDarkPalette`.
  bool set_palette_bytes(std::span<const uint8_t> palette_bytes) {
    const auto decoded = decode_palette(palette_bytes);
    if (!decoded) {
      palette_ = kDefaultDarkPalette;
      return false;
    }
    palette_ = *decoded;
    return true;
  }

  void set_selected(std::optional<ChartSelection> selected) noexcept { selected_ = selected; }

  [[nodiscard]] bool has_spec() const noexcept { return decoded_spec_.has_value(); }
  [[nodiscard]] const ChartSpecModelView* spec() const noexcept {
    return decoded_spec_ ? &*decoded_spec_ : nullptr;
  }
  [[nodiscard]] const ChartPalette& palette() const noexcept { return palette_; }
  [[nodiscard]] std::optional<ChartSelection> selected() const noexcept { return selected_; }
  [[nodiscard]] uint64_t spec_generation() const noexcept { return spec_generation_; }
  [[nodiscard]] ChartLayoutCache& layout_cache() const noexcept { return layout_cache_; }

  /// Hit-tests `(x, y)` inside a `(width, height)` chart viewport using the warm layout cache.
  [[nodiscard]] std::optional<ChartSelection> hit_test(float width, float height, float x, float y) const {
    if (!decoded_spec_) return std::nullopt;
    return hit_test_chart(*decoded_spec_, width, height, x, y, &layout_cache_, spec_generation_);
  }

 private:
  std::vector<uint8_t> spec_bytes_;
  std::optional<ChartSpecModelView> decoded_spec_;
  ChartPalette palette_ = kDefaultDarkPalette;
  std::optional<ChartSelection> selected_;
  uint64_t spec_generation_ = 0u;
  mutable ChartLayoutCache layout_cache_;
};

}  // namespace nv::charts
