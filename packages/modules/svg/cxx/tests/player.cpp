#include <nv/svg/player.hpp>
#include <nv/svg/testing/native_fixture.hpp>

#include <cmath>
#include <cstdio>
#include <cstdlib>

namespace {

struct CountingBackend {
  int transforms = 0;
  int move_tos = 0;
  int line_tos = 0;
  int quad_tos = 0;
  int cubic_tos = 0;
  int closes = 0;
  int paints = 0;
  bool last_mirror = false;

  void transform(const nv::svg::Transform& t) noexcept {
    ++transforms;
    last_mirror = t.mirror;
  }
  void move_to(float, float) noexcept { ++move_tos; }
  void line_to(float, float) noexcept { ++line_tos; }
  void quad_to(float, float, float, float) noexcept { ++quad_tos; }
  void cubic_to(float, float, float, float, float, float) noexcept { ++cubic_tos; }
  void close() noexcept { ++closes; }
  void reset() noexcept {}
  void paint(const nv::svg::ShapePaint&) noexcept { ++paints; }
  void push_clip(bool) noexcept {}
  void pop_clip() noexcept {}
  void push_layer(const nv::svg::LayerSpec&) noexcept {}
  void pop_layer() noexcept {}
};

void require(bool cond, const char* msg) {
  if (!cond) {
    std::fprintf(stderr, "FAIL: %s\n", msg);
    std::exit(1);
  }
}

}  // namespace

int main() {
  const auto bytes = nv::svg::fixture::picture_bytes();
  require(!bytes.empty(), "fixture bytes loaded");

  nv::svg_cxx::SvgPicturePlayer player;
  require(!player.valid(), "default player invalid");
  require(!player.set_picture({}), "empty rejected");
  const uint8_t bad[4] = {1u, 2u, 3u, 4u};
  require(!player.set_picture(bad), "malformed rejected");

  require(player.set_picture(bytes), "valid fixture accepted");
  require(player.valid(), "player valid after set_picture");
  require(player.has_current_color(), "fixture uses currentColor");
  require(player.content_hash() != 0u, "content hash non-zero");
  require(player.header().view_box_width > 0.0f && player.header().view_box_height > 0.0f, "positive viewBox");

  player.set_tint(0xFF22C55Eu);
  player.set_mirror_horizontal(true);
  player.set_opacity(0.8f);
  require(player.effective_tint().has_value() && *player.effective_tint() == 0xFF22C55Eu, "tint active");
  require(std::fabs(player.props().opacity - 0.8f) < 1e-6f, "opacity stored");

  CountingBackend backend;
  require(player.draw(backend, 64.0f, 64.0f), "draw succeeded");
  require(backend.transforms == 1, "one viewBox transform");
  require(backend.paints > 0, "painted shapes");
  require(backend.last_mirror, "mirror propagated");

  player.set_opacity(0.0f);
  require(!player.draw(backend, 64.0f, 64.0f), "zero opacity skips draw");

  player.clear_picture();
  require(!player.valid(), "cleared player invalid");
  return 0;
}
