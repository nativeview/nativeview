// Standalone Windows Direct2D SVG view (`nv::svg_windows::SvgView`) backed by
// `nv::svg_cxx::SvgPicturePlayer` and `render_svg_to_d2d`.
#pragma once

#include <nv/svg/player.hpp>
#include <nv/svg/windows/paint_component.hpp>

#include <cstdint>
#include <optional>
#include <span>

namespace nv::svg_windows {

class SvgView final {
 public:
  [[nodiscard]] svg_cxx::SvgPicturePlayer& player() noexcept { return player_; }
  [[nodiscard]] const svg_cxx::SvgPicturePlayer& player() const noexcept { return player_; }

  bool set_picture(std::span<const uint8_t> bytes) { return player_.set_picture(bytes); }
  void set_props(const svg_cxx::SvgPictureProps& props) noexcept { player_.set_props(props); }
  void set_tint(std::optional<uint32_t> tint) noexcept { player_.set_tint(tint); }
  void set_mirror_horizontal(bool mirror) noexcept { player_.set_mirror_horizontal(mirror); }
  void set_opacity(float opacity) noexcept { player_.set_opacity(opacity); }

#if defined(_WIN32)
  bool paint(ID2D1RenderTarget* rt, ID2D1SolidColorBrush* brush, ID2D1Factory* factory,
             const D2D1_RECT_F& bounds) noexcept {
    if (!player_.valid() || player_.props().opacity <= 0.0f) return false;
    return render_svg_to_d2d(rt, brush, factory, cache_, 1u, bounds, player_.bytes(),
                             player_.effective_tint(), player_.props().mirror_horizontal);
  }

  void clear_cache() noexcept { cache_.clear(); }
#endif

 private:
  svg_cxx::SvgPicturePlayer player_{};
#if defined(_WIN32)
  D2DSvgCache cache_{};
#endif
};

}  // namespace nv::svg_windows
