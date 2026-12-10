// Shared Figma-illustration subset fixture builders for C++ tests (C++ driver, GTK4 Cairo,
// Qt 6 QPainter, Windows Direct2D).
#pragma once

#include <nv/host/xxh64.hpp>
#include <nv/svg/svg.hpp>

#include <cstdint>
#include <cstring>
#include <vector>

namespace nv::svg::fixture {

/// Encodes canonical flat `nv.res.svg_picture` bytes (little-endian u32 words + XXH64 hash).
struct PictureBuilder {
  float vb_x = 0.0f;
  float vb_y = 0.0f;
  float vb_w = 100.0f;
  float vb_h = 100.0f;
  uint32_t op_count = 0u;
  std::vector<uint32_t> op_words{};

  PictureBuilder(float x, float y, float w, float h) : vb_x(x), vb_y(y), vb_w(w), vb_h(h) {}

  static uint32_t f32_bits(float v) noexcept {
    uint32_t bits = 0u;
    std::memcpy(&bits, &v, sizeof(bits));
    return bits;
  }

  void move_to(float x, float y) {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::MoveTo));
    op_words.push_back(f32_bits(x));
    op_words.push_back(f32_bits(y));
  }
  void line_to(float x, float y) {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::LineTo));
    op_words.push_back(f32_bits(x));
    op_words.push_back(f32_bits(y));
  }
  void close() {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::Close));
  }
  void rect(float x, float y, float w, float h) {
    move_to(x, y);
    line_to(x + w, y);
    line_to(x + w, y + h);
    line_to(x, y + h);
    close();
  }
  void begin_linear_gradient(uint32_t slot, SpreadMethod spread, float x1, float y1, float x2, float y2,
                             Affine2D m = {}) {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::BeginLinearGradient));
    op_words.push_back(slot);
    op_words.push_back(static_cast<uint32_t>(spread));
    for (float v : {x1, y1, x2, y2, m.a, m.b, m.c, m.d, m.e, m.f}) op_words.push_back(f32_bits(v));
  }
  void begin_radial_gradient(uint32_t slot, SpreadMethod spread, float cx, float cy, float r, float fx, float fy,
                             float fr, Affine2D m = {}) {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::BeginRadialGradient));
    op_words.push_back(slot);
    op_words.push_back(static_cast<uint32_t>(spread));
    for (float v : {cx, cy, r, fx, fy, fr, m.a, m.b, m.c, m.d, m.e, m.f}) op_words.push_back(f32_bits(v));
  }
  void gradient_stop(float offset, SvgColor color) {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::GradientStop));
    op_words.push_back(f32_bits(offset));
    op_words.push_back(color.to_u32());
  }
  void stroke_dash_pair(float on, float off) {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::StrokeDashPair));
    op_words.push_back(f32_bits(on));
    op_words.push_back(f32_bits(off));
  }
  void stroke_dash_offset(float offset) {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::StrokeDashOffset));
    op_words.push_back(f32_bits(offset));
  }
  void paint_path(uint32_t flags, SvgColor fill, SvgColor stroke, float stroke_width) {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::PaintPath));
    op_words.push_back(flags);
    op_words.push_back(fill.to_u32());
    op_words.push_back(stroke.to_u32());
    op_words.push_back(f32_bits(stroke_width));
  }
  void push_clip(bool even_odd) {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::PushClip));
    op_words.push_back(even_odd ? 1u : 0u);
  }
  void pop_clip() {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::PopClip));
  }
  void push_layer(float opacity, float blur_sigma, float sdx, float sdy, float ssigma, SvgColor scolor) {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::PushLayer));
    op_words.push_back(f32_bits(opacity));
    op_words.push_back(f32_bits(blur_sigma));
    op_words.push_back(f32_bits(sdx));
    op_words.push_back(f32_bits(sdy));
    op_words.push_back(f32_bits(ssigma));
    op_words.push_back(scolor.to_u32());
  }
  void pop_layer() {
    ++op_count;
    op_words.push_back(static_cast<uint32_t>(picture::Opcode::PopLayer));
  }

  [[nodiscard]] std::vector<uint8_t> finish() const {
    std::vector<uint32_t> body;
    body.reserve(4u + op_words.size());
    body.push_back(f32_bits(vb_x));
    body.push_back(f32_bits(vb_y));
    body.push_back(f32_bits(vb_w));
    body.push_back(f32_bits(vb_h));
    body.insert(body.end(), op_words.begin(), op_words.end());

    std::vector<uint8_t> body_bytes;
    body_bytes.reserve(body.size() * 4u);
    for (uint32_t w : body) {
      for (unsigned i = 0u; i < 4u; ++i) body_bytes.push_back(static_cast<uint8_t>(w >> (8u * i)));
    }
    const uint64_t digest = host::xxh64(std::span<const uint8_t>(body_bytes), 0u);

    std::vector<uint8_t> out;
    out.reserve(12u + body_bytes.size());
    const uint32_t prefix[3] = {op_count, static_cast<uint32_t>(digest & 0xFFFFFFFFu),
                                static_cast<uint32_t>(digest >> 32u)};
    for (uint32_t w : prefix) {
      for (unsigned i = 0u; i < 4u; ++i) out.push_back(static_cast<uint8_t>(w >> (8u * i)));
    }
    out.insert(out.end(), body_bytes.begin(), body_bytes.end());
    return out;
  }
};

/// 100x100 horizontal linear gradient (red at x=0 -> blue at x=100) + elliptical radial gradient stroke.
inline std::vector<uint8_t> linear_and_radial_gradient_bytes() {
  PictureBuilder b{0.0f, 0.0f, 100.0f, 100.0f};
  // Top half: linear gradient fill red -> blue.
  b.rect(0.0f, 0.0f, 100.0f, 45.0f);
  b.begin_linear_gradient(kGradientSlotFill, SpreadMethod::Pad, 0.0f, 0.0f, 100.0f, 0.0f);
  b.gradient_stop(0.0f, SvgColor::rgb(255u, 0u, 0u));
  b.gradient_stop(1.0f, SvgColor::rgb(0u, 0u, 255u));
  b.paint_path(kPaintFill | kPaintFillGradient, {}, {}, 0.0f);

  // Bottom half: elliptical radial gradient fill (green center -> yellow outer, scaled 2x wide).
  b.rect(0.0f, 55.0f, 100.0f, 45.0f);
  b.begin_radial_gradient(kGradientSlotFill, SpreadMethod::Pad, 0.0f, 0.0f, 20.0f, 0.0f, 0.0f, 0.0f,
                          Affine2D{2.0f, 0.0f, 0.0f, 0.75f, 50.0f, 77.5f});
  b.gradient_stop(0.0f, SvgColor::rgb(0u, 255u, 0u));
  b.gradient_stop(1.0f, SvgColor::rgb(255u, 255u, 0u));
  b.paint_path(kPaintFill | kPaintFillGradient, {}, {}, 0.0f);
  return b.finish();
}

/// 100x100 dashed strokes (offset 0, offset 20, and un-dashed solid line proving dash resets).
inline std::vector<uint8_t> dashed_stroke_bytes() {
  PictureBuilder b{0.0f, 0.0f, 100.0f, 100.0f};
  // y=20: dashed [20, 20], offset 0 -> [0..20] on, [20..40] off, [40..60] on.
  b.move_to(0.0f, 20.0f);
  b.line_to(100.0f, 20.0f);
  b.stroke_dash_pair(20.0f, 20.0f);
  b.paint_path(kPaintStroke | kPaintStrokeCapButt, {}, SvgColor::rgb(255u, 0u, 0u), 10.0f);

  // y=50: dashed [20, 20], offset 20 -> [0..20] off, [20..40] on.
  b.move_to(0.0f, 50.0f);
  b.line_to(100.0f, 50.0f);
  b.stroke_dash_pair(20.0f, 20.0f);
  b.stroke_dash_offset(20.0f);
  b.paint_path(kPaintStroke | kPaintStrokeCapButt, {}, SvgColor::rgb(0u, 255u, 0u), 10.0f);

  // y=80: solid stroke (no dash) -> continuous blue everywhere.
  b.move_to(0.0f, 80.0f);
  b.line_to(100.0f, 80.0f);
  b.paint_path(kPaintStroke | kPaintStrokeCapButt, {}, SvgColor::rgb(0u, 0u, 255u), 10.0f);
  return b.finish();
}

/// 100x100 even-odd clip ring + post-PopClip shape proving clip restoration.
inline std::vector<uint8_t> evenodd_clip_bytes() {
  PictureBuilder b{0.0f, 0.0f, 100.0f, 100.0f};
  b.rect(10.0f, 10.0f, 80.0f, 80.0f);
  b.rect(30.0f, 30.0f, 40.0f, 40.0f);
  b.push_clip(true);
  b.rect(0.0f, 0.0f, 100.0f, 100.0f);
  b.paint_path(kPaintFill, SvgColor::rgb(255u, 0u, 0u), {}, 0.0f);
  b.pop_clip();
  // Outside clip: blue corner square at [0..8, 0..8].
  b.rect(0.0f, 0.0f, 8.0f, 8.0f);
  b.paint_path(kPaintFill, SvgColor::rgb(0u, 0u, 255u), {}, 0.0f);
  return b.finish();
}

/// 100x100 isolated opacity layer (`0.5`) containing two overlapping opaque red squares.
inline std::vector<uint8_t> isolated_opacity_layer_bytes() {
  PictureBuilder b{0.0f, 0.0f, 100.0f, 100.0f};
  b.push_layer(0.5f, 0.0f, 0.0f, 0.0f, 0.0f, {});
  b.rect(10.0f, 10.0f, 60.0f, 60.0f);
  b.paint_path(kPaintFill, SvgColor::rgb(255u, 0u, 0u), {}, 0.0f);
  b.rect(30.0f, 30.0f, 60.0f, 60.0f);
  b.paint_path(kPaintFill, SvgColor::rgb(255u, 0u, 0u), {}, 0.0f);
  b.pop_layer();
  return b.finish();
}

/// 200x100 scene: left half has Gaussian blur (`sigma=4`) on a blue square; right half has
/// drop shadow (`dx=12, dy=12, sigma=2`, green) on a red square.
inline std::vector<uint8_t> blur_and_shadow_bytes() {
  PictureBuilder b{0.0f, 0.0f, 200.0f, 100.0f};
  // Left: blur sigma=4 on [30..70, 30..70] blue square.
  b.push_layer(1.0f, 4.0f, 0.0f, 0.0f, 0.0f, {});
  b.rect(30.0f, 30.0f, 40.0f, 40.0f);
  b.paint_path(kPaintFill, SvgColor::rgb(0u, 0u, 255u), {}, 0.0f);
  b.pop_layer();

  // Right: drop shadow (+12, +12, sigma=2, opaque green) on [120..160, 20..60] red square.
  b.push_layer(1.0f, 0.0f, 12.0f, 12.0f, 2.0f, SvgColor::rgb(0u, 255u, 0u));
  b.rect(120.0f, 20.0f, 40.0f, 40.0f);
  b.paint_path(kPaintFill, SvgColor::rgb(255u, 0u, 0u), {}, 0.0f);
  b.pop_layer();
  return b.finish();
}

}  // namespace nv::svg::fixture
