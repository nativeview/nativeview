// C++20 suite: `nv/host/transform.hpp` — `Transform2D::read` sealing and the paint matrix
// (`Transform2D::to_matrix_2d` in `packages/core/tables/src/transform.rs`: `T(origin) * T(t) *
// S(scale) * R(deg) * T(-origin)`, clockwise degrees in Y-down box coordinates).
#include <nv/host/transform.hpp>

#include <bit>
#include <cmath>
#include <cstdint>
#include <limits>
#include <optional>
#include <vector>

#include "../check.h"

namespace {

using nv::host::Affine2D;
using nv::host::Key64;
using nv::host::RowRef;
using nv::host::TableReader;
using nv::host::Transform2D;

bool near(float a, float b) { return std::isfinite(a) && std::fabs(a - b) <= 1e-4f; }

bool maps(const Affine2D& m, float x, float y, float ex, float ey) {
  return near(m.a * x + m.c * y + m.tx, ex) && near(m.b * x + m.d * y + m.ty, ey);
}

uint32_t bits(float f) { return std::bit_cast<uint32_t>(f); }

/// One dense `nv.transform` row through a real `TableReader`.
Transform2D read_row(float tx, float ty, float sx, float sy, float deg, float ox, float oy,
                     float rx = 0.0f, float ry = 0.0f, float tz = 0.0f, float persp = 0.0f,
                     float pox = 0.5f, float poy = 0.5f, uint32_t style_vis = 0u,
                     float kx = 0.0f, float ky = 0.0f) {
  const std::vector<uint32_t> rows{bits(tx), bits(ty), bits(sx), bits(sy), bits(deg), bits(ox), bits(oy),
                                   bits(rx), bits(ry), bits(tz), bits(persp), bits(pox), bits(poy), style_vis,
                                   bits(kx), bits(ky)};
  const std::optional<TableReader> t =
      TableReader::make(Key64{NV_TABLE_TRANSFORM_KEY}, 0u, NV_TABLE_TRANSFORM_WORDS, 1u, rows, {}, {});
  CHECK(t.has_value());
  return t ? Transform2D::read(RowRef(&*t, 0u, &NV_TABLE_TRANSFORM_DESC)) : Transform2D{};
}

void test_identity_and_absent_row() {
  const Transform2D absent = Transform2D::read(RowRef(nullptr, 0u, &NV_TABLE_TRANSFORM_DESC));
  CHECK(absent == Transform2D{});
  CHECK(absent.is_identity());
  CHECK(absent.matrix(100.0f, 50.0f).is_identity());
  // A custom origin alone does not move anything.
  CHECK(read_row(0, 0, 1, 1, 0, 0.0f, 1.0f).matrix(80.0f, 40.0f).is_identity());
}

void test_translate_scale_rotate() {
  // translate(10, -5): every point shifts.
  CHECK(maps(read_row(10, -5, 1, 1, 0, 0.5f, 0.5f).matrix(100, 50), 0, 0, 10, -5));
  // scale(2) around the center of 100x50: the center stays, (0, 0) moves to (-50, -25).
  const Affine2D s = read_row(0, 0, 2, 2, 0, 0.5f, 0.5f).matrix(100, 50);
  CHECK(maps(s, 50, 25, 50, 25) && maps(s, 0, 0, -50, -25) && maps(s, 100, 50, 150, 75));
  // rotate(90deg) clockwise (Y down) around the center: top-left (0, 0) -> (75, -25), the
  // top-right corner (100, 0) -> (75, 75).
  const Affine2D r = read_row(0, 0, 1, 1, 90, 0.5f, 0.5f).matrix(100, 50);
  CHECK(near(r.a, 0) && near(r.b, 1) && near(r.c, -1) && near(r.d, 0));
  CHECK(maps(r, 0, 0, 75, -25) && maps(r, 100, 0, 75, 75) && maps(r, 50, 25, 50, 25));
  // scaleY(0.5) around the bottom edge (Timeline bars): the bottom stays, the top drops to half.
  const Affine2D bar = read_row(0, 0, 1, 0.5f, 0, 0.5f, 1.0f).matrix(20, 100);
  CHECK(maps(bar, 0, 100, 0, 100) && maps(bar, 0, 0, 0, 50));
}

void test_scale_applies_after_rotation() {
  // Non-uniform scale with rotation: `S * R`, so the scale acts on screen axes after rotating.
  // scale(2, 1) rotate(90deg) at origin (0, 0): (1, 0) -> R -> (0, 1) -> S -> (0, 1);
  // (0, 1) -> R -> (-1, 0) -> S -> (-2, 0).
  const Affine2D m = read_row(0, 0, 2, 1, 90, 0, 0).matrix(10, 10);
  CHECK(maps(m, 1, 0, 0, 1) && maps(m, 0, 1, -2, 0));
}

void test_origin_and_translate_compose() {
  // translate(30, 40) rotate(180deg) about the top-left corner of 60x20: (60, 20) -> (-30, 20).
  const Affine2D m = read_row(30, 40, 1, 1, 180, 0, 0).matrix(60, 20);
  CHECK(maps(m, 0, 0, 30, 40) && maps(m, 60, 20, -30, 20));
  // The origin is a fraction of the current box: resizing moves the pivot with it.
  const Transform2D t = read_row(0, 0, 2, 2, 0, 1.0f, 1.0f);
  CHECK(maps(t.matrix(10, 10), 10, 10, 10, 10) && maps(t.matrix(40, 20), 40, 20, 40, 20));
}

void test_sealing() {
  const float nan = std::numeric_limits<float>::quiet_NaN();
  const float inf = std::numeric_limits<float>::infinity();
  const Transform2D t = read_row(nan, inf, nan, -inf, nan, 7.0f, nan);
  CHECK(t.translate_x == 0.0f && t.translate_y == 0.0f && t.scale_x == 1.0f && t.scale_y == 1.0f &&
        t.rotate_deg == 0.0f && t.origin_x == 1.0f && t.origin_y == 0.5f);
  CHECK(t.is_identity());
  // Degenerate boxes keep the pivot at 0 and stay finite.
  const Affine2D m = read_row(5, 0, 2, 2, 45, 0.5f, 0.5f).matrix(nan, -3.0f);
  CHECK(std::isfinite(m.tx) && std::isfinite(m.ty) && near(m.tx, 5) && near(m.ty, 0));
}

void test_about_pivot() {
  // `about(p)` re-expresses the matrix around an anchor (CALayer `anchorPoint`, QQuickItem
  // `transformOrigin`): anchor-relative point q maps to M(q + p) - p.
  const Affine2D m = read_row(12, -4, 1.5f, 0.5f, 30, 0.25f, 0.75f).matrix(80, 40);
  const Affine2D about = m.about(40, 20);
  for (const auto [x, y] : {std::pair{0.0f, 0.0f}, {80.0f, 0.0f}, {17.0f, 33.0f}}) {
    const float mx = m.a * x + m.c * y + m.tx, my = m.b * x + m.d * y + m.ty;
    CHECK(maps(about, x - 40.0f, y - 20.0f, mx - 40.0f, my - 20.0f));
  }
  CHECK((Affine2D::translation(3, 4) * Affine2D::translation(-3, -4)).is_identity());
}

void test_inverse_map() {
  const Affine2D m = read_row(12, -4, 1.5f, 0.5f, 30, 0.25f, 0.75f).matrix(80, 40);
  float x = 0.0f, y = 0.0f;
  CHECK(m.inverse_map(m.a * 17 + m.c * 33 + m.tx, m.b * 17 + m.d * 33 + m.ty, x, y) && near(x, 17) && near(y, 33));
  CHECK(!read_row(0, 0, 0, 1, 0, 0.5f, 0.5f).matrix(80, 40).inverse_map(10, 10, x, y));
}

void test_3d_projection_unprojection_and_backface() {
  using nv::host::Mat4;
  // Stage perspective (no ops) yields child perspective matrix and identity own matrix.
  const Transform2D stage = read_row(0, 0, 1, 1, 0, 0.5f, 0.5f, 0, 0, 0, 500.0f, 0.5f, 0.5f, 0u);
  CHECK(stage.has_perspective() && !stage.has_transform_ops() && stage.has_3d());
  CHECK(stage.matrix_3d(100, 100).is_identity());
  Mat4 p{};
  CHECK(stage.child_perspective_matrix(0, 0, 100, 100, p));

  // Self 3D rotateY(45) + perspective(500) foreshortens left vs right and unprojects cleanly.
  const Transform2D card = read_row(0, 0, 1, 1, 0, 0.5f, 0.5f, 0, 45.0f, 0, 500.0f, 0.5f, 0.5f,
                                    NV_TRANSFORM_STYLE_PRESERVE3D | (NV_BACKFACE_VISIBILITY_HIDDEN << 1u));
  CHECK(card.is_preserve_3d() && card.is_backface_hidden());
  const Mat4 m = card.matrix_3d(100, 100);
  float sx = 0, sy = 0, ux = 0, uy = 0;
  CHECK(m.map_point_2d(20, 30, sx, sy));
  CHECK(m.unproject_2d(sx, sy, ux, uy) && near(ux, 20) && near(uy, 30));
  CHECK(!m.is_backface(50, 50));

  // Flipped 180deg is back-facing; double flip (card 180 * back 180) faces forward again.
  const Transform2D flip180 = read_row(0, 0, 1, 1, 0, 0.5f, 0.5f, 0, 180.0f, 0, 0, 0.5f, 0.5f,
                                       (NV_BACKFACE_VISIBILITY_HIDDEN << 1u));
  const Mat4 m_flip = p * flip180.matrix_3d(100, 100);
  CHECK(m_flip.is_backface(50, 50));
  const Mat4 m_back = m_flip * flip180.matrix_3d(100, 100);
  CHECK(!m_back.is_backface(50, 50));
}

void test_skew_2d_3d_and_singularity_clamping() {
  using nv::host::Mat4;
  // Pure skewX(45) at origin (0, 0): (x, y) -> (x + y, y).
  const Transform2D sx = read_row(0, 0, 1, 1, 0, 0.0f, 0.0f, 0, 0, 0, 0, 0.5f, 0.5f, 0u, 45.0f, 0.0f);
  CHECK(!sx.is_identity() && sx.has_transform_ops() && !sx.has_3d());
  const Affine2D m = sx.matrix(100, 100);
  CHECK(maps(m, 10, 20, 30, 20));
  float ix = 0, iy = 0;
  CHECK(m.inverse_map(30, 20, ix, iy) && near(ix, 10) && near(iy, 20));

  // Singularity clamping at +/-90deg stays finite.
  CHECK(std::isfinite(nv::host::safe_skew_tan(90.0f)));
  CHECK(std::isfinite(nv::host::safe_skew_tan(-90.0f)));
  CHECK(near(nv::host::safe_skew_deg(90.0f), 89.9f));
  CHECK(near(nv::host::safe_skew_deg(-90.0f), -89.9f));

  // Combined 3D + skew roundtrip.
  const Transform2D combo = read_row(10, -5, 1.2f, 0.8f, 15, 0.5f, 0.5f, 0, 25, 0, 600, 0.5f, 0.5f, 0u, 20.0f, -12.0f);
  const Mat4 m3 = combo.matrix_3d(100, 80);
  float px = 0, py = 0, ux = 0, uy = 0;
  CHECK(m3.map_point_2d(30, 40, px, py));
  CHECK(m3.unproject_2d(px, py, ux, uy) && near(ux, 30) && near(uy, 40));
}

void test_mat4_axis_rotations() {
  using nv::host::Mat4;
  // 90-degree rotations match column-major right-handed basis vectors.
  const Mat4 rx = Mat4::rotate_x(90.0f);
  CHECK(near(rx.m[0], 1) && near(rx.m[5], 0) && near(rx.m[6], 1) && near(rx.m[9], -1) && near(rx.m[10], 0));
  const Mat4 ry = Mat4::rotate_y(90.0f);
  CHECK(near(ry.m[0], 0) && near(ry.m[2], -1) && near(ry.m[5], 1) && near(ry.m[8], 1) && near(ry.m[10], 0));
  const Mat4 rz = Mat4::rotate_z(90.0f);
  CHECK(near(rz.m[0], 0) && near(rz.m[1], 1) && near(rz.m[4], -1) && near(rz.m[5], 0) && near(rz.m[10], 1));
  // Composing opposite angles recovers identity.
  for (const Mat4 prod : {Mat4::rotate_x(37.0f) * Mat4::rotate_x(-37.0f),
                          Mat4::rotate_y(-23.0f) * Mat4::rotate_y(23.0f),
                          Mat4::rotate_z(115.0f) * Mat4::rotate_z(-115.0f)}) {
    const Mat4 id = Mat4::identity();
    for (size_t i = 0; i < 16; ++i) CHECK(near(prod.m[i], id.m[i]));
  }
}

}  // namespace

int main() {
  test_identity_and_absent_row();
  test_translate_scale_rotate();
  test_scale_applies_after_rotation();
  test_origin_and_translate_compose();
  test_sealing();
  test_about_pivot();
  test_inverse_map();
  test_3d_projection_unprojection_and_backface();
  test_skew_2d_3d_and_singularity_clamping();
  test_mat4_axis_rotations();
  if (g_failures != 0) {
    fprintf(stderr, "%d failure(s)\n", g_failures);
    return 1;
  }
  return 0;
}
