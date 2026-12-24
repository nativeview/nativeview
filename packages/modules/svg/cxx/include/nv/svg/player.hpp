// Standalone C++20 SVG picture player (`nv::svg_cxx::SvgPicturePlayer`) holding validated
// canonical flat `nv.res.svg_picture` bytes, viewBox/hash metadata, and paint options (`tint`,
// `mirror_horizontal`, `opacity`) for GTK4, Qt 6, Windows Direct2D, and headless C++ hosts.
#pragma once

#include <nv/svg/svg.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <vector>

namespace nv::svg_cxx {

/// Standalone paint properties for `SvgPicturePlayer`.
struct SvgPictureProps {
  /// Optional RGBA tint (`r | g << 8 | b << 16 | a << 24`) replacing `currentColor` paints.
  std::optional<uint32_t> tint{};
  /// Mirror horizontally (e.g. for directional icons under RTL layout).
  bool mirror_horizontal = false;
  /// Overall opacity multiplier in `[0.0, 1.0]`.
  float opacity = 1.0f;
};

/// Standalone C++20 holder and replay driver for validated flat `nv.res.svg_picture` buffers.
class SvgPicturePlayer {
 public:
  bool set_picture(std::span<const uint8_t> bytes) {
    bytes_.clear();
    header_ = nv::svg::picture::Header{};
    valid_ = false;
    has_current_color_ = false;
    const auto vr = nv::svg::picture::validate(bytes);
    if (!vr.ok()) return false;
    const auto hdr = nv::svg::validated_header(bytes);
    if (!hdr) return false;
    bytes_.assign(bytes.begin(), bytes.end());
    header_ = *hdr;
    has_current_color_ = (vr.seen_flags & nv::svg::kPaintCurrentColorMask) != 0u;
    valid_ = true;
    return true;
  }

  void clear_picture() noexcept {
    bytes_.clear();
    header_ = nv::svg::picture::Header{};
    valid_ = false;
    has_current_color_ = false;
  }

  void set_props(const SvgPictureProps& props) noexcept {
    props_ = props;
    props_.opacity = std::isfinite(props.opacity) ? std::clamp(props.opacity, 0.0f, 1.0f) : 1.0f;
  }

  void set_tint(std::optional<uint32_t> tint) noexcept { props_.tint = tint; }
  void set_mirror_horizontal(bool mirror) noexcept { props_.mirror_horizontal = mirror; }
  void set_opacity(float opacity) noexcept {
    props_.opacity = std::isfinite(opacity) ? std::clamp(opacity, 0.0f, 1.0f) : 1.0f;
  }

  [[nodiscard]] bool valid() const noexcept { return valid_; }
  [[nodiscard]] bool has_current_color() const noexcept { return has_current_color_; }
  [[nodiscard]] std::span<const uint8_t> bytes() const noexcept { return bytes_; }
  [[nodiscard]] const nv::svg::picture::Header& header() const noexcept { return header_; }
  [[nodiscard]] const SvgPictureProps& props() const noexcept { return props_; }

  [[nodiscard]] uint64_t content_hash() const noexcept {
    return static_cast<uint64_t>(header_.content_hash_lo) |
           (static_cast<uint64_t>(header_.content_hash_hi) << 32u);
  }

  [[nodiscard]] std::optional<uint32_t> effective_tint() const noexcept {
    return has_current_color_ ? props_.tint : std::nullopt;
  }

  template <class Backend>
  bool draw(Backend& backend, float dst_w, float dst_h) const {
    if (!valid_ || props_.opacity <= 0.0f) return false;
    return nv::svg::draw_picture(bytes_, dst_w, dst_h, effective_tint(), backend,
                                 props_.mirror_horizontal);
  }

 private:
  std::vector<uint8_t> bytes_;
  nv::svg::picture::Header header_{};
  SvgPictureProps props_{};
  bool valid_ = false;
  bool has_current_color_ = false;
};

}  // namespace nv::svg_cxx
