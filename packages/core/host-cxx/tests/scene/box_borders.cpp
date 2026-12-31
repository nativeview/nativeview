#include <bit>
#include <cmath>
#include <cstdint>
#include <limits>
#include <vector>

#include "nv/host/box_borders.hpp"
#include "../check.h"

namespace {

using namespace nv::host;

std::vector<uint8_t> to_bytes(const std::vector<uint32_t>& words) {
  std::vector<uint8_t> out(words.size() * 4u);
  for (size_t i = 0u; i < words.size(); ++i) {
    const uint32_t w = words[i];
    out[i * 4u + 0u] = static_cast<uint8_t>(w & 0xFFu);
    out[i * 4u + 1u] = static_cast<uint8_t>((w >> 8) & 0xFFu);
    out[i * 4u + 2u] = static_cast<uint8_t>((w >> 16) & 0xFFu);
    out[i * 4u + 3u] = static_cast<uint8_t>((w >> 24) & 0xFFu);
  }
  return out;
}

uint32_t fbits(float f) { return std::bit_cast<uint32_t>(f); }

void test_per_side_and_rtl_logical() {
  // Top: 2px blue Solid; Bottom: 4px green Dashed; Left(logical inline-start): 6px red Dotted; Right: suppressed (None)
  uint32_t flags = (0x0Bu << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) |  // sides 0,1,3
                   (0x0Du << NV_BOX_BORDERS_SIDE_COLOR_SHIFT) |  // sides 0,2,3
                   (0x0Eu << NV_BOX_BORDERS_SIDE_STYLE_SHIFT) |  // sides 1,2,3
                   NV_BOX_BORDERS_FLAG_LOGICAL_INLINE |
                   (NV_BORDER_STYLE_NONE << (NV_BOX_BORDERS_STYLE_BITS_SHIFT + 1u * 3u)) |
                   (NV_BORDER_STYLE_DASHED << (NV_BOX_BORDERS_STYLE_BITS_SHIFT + 2u * 3u)) |
                   (NV_BORDER_STYLE_DOTTED << (NV_BOX_BORDERS_STYLE_BITS_SHIFT + 3u * 3u));
  std::vector<uint32_t> words = {
      flags,
      fbits(2.0f), fbits(3.0f), 0u, fbits(6.0f),
      0xFF0000FFu, 0u, 0xFF00FF00u, 0xFFFF0000u,
  };
  const auto bytes = to_bytes(words);
  const auto dec = decode_box_borders(bytes);
  CHECK(dec.has_value());
  CHECK(dec->logical_inline);
  CHECK(dec->has_sides());
  CHECK(!dec->has_ring());

  // LTR resolution (base 1px white solid)
  const auto ltr = resolve_box_borders(1.0f, 0xFFFFFFFFu, NV_BORDER_STYLE_SOLID, &*dec, false);
  CHECK(!ltr.is_uniform_border());
  CHECK(ltr.sides[0].width == 2.0f && ltr.sides[0].color == 0xFF0000FFu && ltr.sides[0].style == NV_BORDER_STYLE_SOLID);
  CHECK(ltr.sides[1].width == 0.0f && ltr.sides[1].style == NV_BORDER_STYLE_NONE);  // suppressed
  CHECK(ltr.sides[2].width == 1.0f && ltr.sides[2].color == 0xFF00FF00u && ltr.sides[2].style == NV_BORDER_STYLE_DASHED);
  CHECK(ltr.sides[3].width == 6.0f && ltr.sides[3].color == 0xFFFF0000u && ltr.sides[3].style == NV_BORDER_STYLE_DOTTED);

  // RTL swaps physical Left(3) <-> Right(1)
  const auto rtl = resolve_box_borders(1.0f, 0xFFFFFFFFu, NV_BORDER_STYLE_SOLID, &*dec, true);
  CHECK(rtl.sides[1].width == 6.0f && rtl.sides[1].color == 0xFFFF0000u && rtl.sides[1].style == NV_BORDER_STYLE_DOTTED);
  CHECK(rtl.sides[3].width == 0.0f && rtl.sides[3].style == NV_BORDER_STYLE_NONE);
}

void test_decoupled_ring_and_semantic_skip() {
  const uint32_t flags = NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_RING_COLOR |
                         NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH | NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR |
                         NV_BOX_BORDERS_FLAG_RING_INSET_SET | NV_BOX_BORDERS_FLAG_RING_INSET |
                         NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS;
  std::vector<uint32_t> words = {
      flags,
      fbits(3.0f), 0xFF3B82F6u, fbits(2.0f), 0xFFFFFFFFu,
      0x007F007Fu, 0x007F007Fu, 0x00010000u,  // semantic slots bound on ring (role 0) + ring_offset (role 1)
  };
  const auto bytes = to_bytes(words);
  const auto dec = decode_box_borders(bytes);
  CHECK(dec.has_value());
  CHECK(dec->has_ring());
  CHECK(dec->ring_inset);

  const auto res = resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*dec, false);
  CHECK(res.has_visible_ring());
  CHECK(res.ring.width == 3.0f);
  CHECK(res.ring.color == 0xFF3B82F6u);
  CHECK(res.ring.offset_width == 2.0f);
  CHECK(res.ring.offset_color == 0xFFFFFFFFu);
  CHECK(res.ring.inset);
  CHECK(res.ring.outset_extent() == 0.0f);  // inset has 0 outset

  const auto band = ring_offset_band_shape(10.0f, 10.0f, 100.0f, 50.0f, 8.0f, res.ring);
  const auto stroke = ring_stroke_shape(10.0f, 10.0f, 100.0f, 50.0f, 8.0f, res.ring);
  CHECK(!band.empty() && band.stroke_width == 2.0f);
  CHECK(!stroke.empty() && stroke.stroke_width == 3.0f);
}

void test_strict_validation_rejects_malformed() {
  // Empty / unaligned
  CHECK(!decode_box_borders({}).has_value());
  const uint8_t unaligned[5] = {1, 0, 0, 0, 0};
  CHECK(!decode_box_borders(unaligned).has_value());
  // Flags with neither sides nor ring
  CHECK(!decode_box_borders(to_bytes({0u})).has_value());
  // RING_INSET without RING_INSET_SET
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_RING_INSET, fbits(2.0f), 0u, 0u, 0u})).has_value());
  // LOGICAL_INLINE without sides
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_LOGICAL_INLINE, fbits(2.0f), 0u, 0u, 0u})).has_value());
  // Invalid style discriminant (> 4)
  CHECK(!decode_box_borders(to_bytes({(1u << NV_BOX_BORDERS_SIDE_STYLE_SHIFT) | (5u << NV_BOX_BORDERS_STYLE_BITS_SHIFT), 0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u})).has_value());
  // Non-zero style bits when side_style_mask bit is 0
  CHECK(!decode_box_borders(to_bytes({(1u << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) | (1u << NV_BOX_BORDERS_STYLE_BITS_SHIFT), fbits(2.0f), 0u, 0u, 0u, 0u, 0u, 0u, 0u})).has_value());
  // NaN / negative / -0.0 widths
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH, fbits(std::numeric_limits<float>::quiet_NaN()), 0u, 0u, 0u})).has_value());
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH, fbits(-1.0f), 0u, 0u, 0u})).has_value());
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH, 0x80000000u, 0u, 0u, 0u})).has_value());
  // Trailing word rejected
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH, fbits(2.0f), 0u, 0u, 0u, 0u})).has_value());
  // Unset channel carrying non-zero word rejected
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH, fbits(2.0f), 0xFFu, 0u, 0u})).has_value());
  // Semantic section with all-NONE slots rejected
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2.0f), 0u, 0u, 0u, 0x007F007Fu, 0x007F007Fu, 0x007F007Fu})).has_value());
  // Semantic slot bound to absent color channel rejected (including role 0)
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2.0f), 0u, 0u, 0u, 0x007F007Fu, 0x007F007Fu, 0x007F0000u})).has_value());
  // Out-of-range semantic role (>= NV_SEMANTIC_COLOR_COUNT) rejected
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_RING_COLOR | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2.0f), 0xFF3B82F6u, 0u, 0u, 0x007F007Fu, 0x007F007Fu, 0x007F0000u | NV_SEMANTIC_COLOR_COUNT})).has_value());
  // Non-zero upper byte without ALPHA_FLAG rejected; with ALPHA_FLAG accepted
  CHECK(!decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_RING_COLOR | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2.0f), 0xFF3B82F6u, 0u, 0u, 0x007F007Fu, 0x007F007Fu, 0x007F8002u})).has_value());
  CHECK(decode_box_borders(to_bytes({NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_RING_COLOR | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS, fbits(2.0f), 0xFF3B82F6u, 0u, 0u, 0x007F007Fu, 0x007F007Fu, 0x007F8082u})).has_value());
  // Dotted dash pattern uses 0.01 dot + 2*w gap, and double border min width is 1.5px
  const auto dot = border_dash_pattern(NV_BORDER_STYLE_DOTTED, 4.0f);
  CHECK(std::fabs(dot[0] - 0.01f) < 1e-5f && std::fabs(dot[1] - 8.0f) < 1e-5f);
  CHECK(std::fabs(kBorderDoubleMinWidth - 1.5f) < 1e-5f);
}

void test_dash_pattern_decode_resolve_and_perimeter() {
  const uint32_t meta = NV_STROKE_CAP_ROUND | (NV_DASH_ALIGN_EVEN << NV_BOX_BORDERS_DASH_ALIGN_SHIFT);
  // Dash-only payload (flags == 0, 1 + 3 words).
  const auto dash_only = decode_box_borders(to_bytes({0u, fbits(12.0f), fbits(6.0f), meta}));
  CHECK(dash_only.has_value());
  CHECK(!dash_only->has_sides() && !dash_only->has_ring() && dash_only->has_dash);
  CHECK(dash_only->dash.on == 12.0f && dash_only->dash.off == 6.0f);
  CHECK(dash_only->dash.cap == NV_STROKE_CAP_ROUND && dash_only->dash.align == NV_DASH_ALIGN_EVEN);

  const auto res = resolve_box_borders(2.0f, 0xFF112233u, NV_BORDER_STYLE_DASHED, &*dash_only, false);
  CHECK(res.has_dash && res.dash == dash_only->dash);
  CHECK(std::fabs(res.uniform_width() - 2.0f) < 1e-6f);

  // uniform_width respects BorderStyle::None -> 0.0f and returns min across non-uniform sides.
  const auto res_none = resolve_box_borders(3.0f, 0xFFFFFFFFu, NV_BORDER_STYLE_NONE, nullptr, false);
  CHECK(res_none.uniform_width() == 0.0f);

  // Dash combined with sides + ring + semantic slots (max 19 words).
  const uint32_t full_flags =
      (0x01u << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) | (0x01u << NV_BOX_BORDERS_SIDE_COLOR_SHIFT) |
      NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS;
  const auto full = decode_box_borders(to_bytes({
      full_flags,
      fbits(2.0f), 0u, 0u, 0u, 0xFF112233u, 0u, 0u, 0u,
      fbits(3.0f), 0u, 0u, 0u,
      0x007F0001u, 0x007F007Fu, 0x007F007Fu,
      fbits(10.0f), fbits(5.0f), NV_STROKE_CAP_SQUARE,
  }));
  CHECK(full.has_value() && full->has_dash && full->dash.cap == NV_STROKE_CAP_SQUARE);

  // Strict dash rejection cases: -0.0, NaN, negative, 0+0, upper meta bits, cap > max.
  CHECK(!decode_box_borders(to_bytes({0u, 0x80000000u, fbits(4.0f), 0u})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, fbits(4.0f), 0x80000000u, 0u})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, fbits(std::numeric_limits<float>::quiet_NaN()), fbits(4.0f), 0u})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, fbits(-1.0f), fbits(4.0f), 0u})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, fbits(0.0f), fbits(0.0f), 0u})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, fbits(4.0f), fbits(4.0f), 0x8u})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, fbits(4.0f), fbits(4.0f), 3u})).has_value());

  // resolve_dash_pattern: cap compensation preserves path_on + path_off == v_on + v_off.
  CHECK(!resolve_dash_pattern(NV_BORDER_STYLE_SOLID, 2.0f, 400.0f, false, {}).has_value());
  CHECK(!resolve_dash_pattern(NV_BORDER_STYLE_DASHED, 0.0f, 400.0f, false, {}).has_value());
  const auto def_d = resolve_dash_pattern(NV_BORDER_STYLE_DASHED, 2.0f, 400.0f, false, {});
  CHECK(def_d.has_value() && std::fabs(def_d->on - 6.0f) < 1e-5f && std::fabs(def_d->off - 4.0f) < 1e-5f &&
        def_d->cap == NV_STROKE_CAP_BUTT);
  const auto round_d = resolve_dash_pattern(
      NV_BORDER_STYLE_DASHED, 3.0f, 500.0f, true,
      DashPattern{10.0f, 6.0f, NV_STROKE_CAP_ROUND, NV_DASH_ALIGN_RAW});
  CHECK(round_d.has_value() && std::fabs(round_d->on - 7.0f) < 1e-5f && std::fabs(round_d->off - 9.0f) < 1e-5f);
  CHECK(std::fabs((round_d->on + round_d->off) - 16.0f) < 1e-5f);
  const auto short_r = resolve_dash_pattern(
      NV_BORDER_STYLE_DASHED, 4.0f, 200.0f, true,
      DashPattern{1.5f, 6.5f, NV_STROKE_CAP_ROUND, NV_DASH_ALIGN_RAW});
  CHECK(short_r.has_value() && short_r->on == 0.0f && std::fabs(short_r->off - 8.0f) < 1e-5f);
  const float perim = 317.5f;
  const auto even_r = resolve_dash_pattern(
      NV_BORDER_STYLE_DASHED, 2.0f, perim, true,
      DashPattern{12.0f, 6.0f, NV_STROKE_CAP_ROUND, NV_DASH_ALIGN_EVEN});
  CHECK(even_r.has_value());
  const float period = even_r->on + even_r->off;
  CHECK(std::fabs(std::round(perim / period) * period - perim) < 1e-3f);
  CHECK(!resolve_dash_pattern(NV_BORDER_STYLE_DASHED, 2.0f, 200.0f, true, DashPattern{8.0f, 0.0f, 0u, 0u}).has_value());

  // rrect_circular_perimeter: sharp, circle, capsule (continuous curve perimeter verified in runtime/box_shape.cpp).
  CHECK(std::fabs(rrect_circular_perimeter(100.0f, 50.0f, 0.0f) - 300.0f) < 1e-4f);
  const float circle_p = 2.0f * 3.14159265358979323846f * 50.0f;
  CHECK(std::fabs(rrect_circular_perimeter(100.0f, 100.0f, 50.0f) - circle_p) < 1e-3f);
  CHECK(rrect_circular_perimeter(0.0f, 50.0f, 10.0f) == 0.0f);
}

uint32_t pack_stripe_meta(uint32_t side, uint32_t sem, uint32_t width_hundredths) {
  return (side << NV_BOX_BORDERS_STRIPE_SIDE_SHIFT) |
         (sem << NV_BOX_BORDERS_STRIPE_SEM_SHIFT) |
         (width_hundredths << NV_BOX_BORDERS_STRIPE_WIDTH_SHIFT);
}

void test_edge_stripe_and_flat_clip_predicate() {
  // Stripe-only payload (flags == 0, 1 + 2 = 3 words): Start, sem=NONE, 3.00px exact.
  const uint32_t stripe_meta = pack_stripe_meta(NV_EDGE_STRIPE_SIDE_START, NV_BOX_BORDERS_STRIPE_SEM_NONE, 300u);
  const auto stripe_only = decode_box_borders(to_bytes({0u, 0xFFEB6325u, stripe_meta}));
  CHECK(stripe_only.has_value());
  CHECK(!stripe_only->has_sides() && !stripe_only->has_ring() && !stripe_only->has_dash && stripe_only->has_stripe);
  CHECK(stripe_only->stripe.side == NV_EDGE_STRIPE_SIDE_START);
  CHECK(stripe_only->stripe.semantic_role == NV_BOX_BORDERS_STRIPE_SEM_NONE);
  CHECK(stripe_only->stripe.width == 3.0f);
  CHECK(stripe_only->stripe.color == 0xFFEB6325u);

  const auto res_ltr = resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*stripe_only, false);
  CHECK(res_ltr.has_visible_stripe() && res_ltr.stripe.side == 3u && res_ltr.stripe.width == 3.0f &&
        res_ltr.stripe.color == 0xFFEB6325u);
  const auto res_rtl = resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*stripe_only, true);
  CHECK(res_rtl.has_visible_stripe() && res_rtl.stripe.side == 1u);

  // End side resolves to Right (1) in LTR and Left (3) in RTL.
  const auto end_stripe = decode_box_borders(to_bytes({
      0u, 0xFF10B981u, pack_stripe_meta(NV_EDGE_STRIPE_SIDE_END, NV_BOX_BORDERS_STRIPE_SEM_NONE, 65535u),
  }));
  CHECK(end_stripe.has_value() && std::fabs(end_stripe->stripe.width - 655.35f) < 1e-4f);
  CHECK(resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*end_stripe, false).stripe.side == 1u);
  CHECK(resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*end_stripe, true).stripe.side == 3u);

  // Alpha-0 clear sentinel decodes on wire but resolves to absent stripe.
  const auto clear_s = decode_box_borders(to_bytes({
      0u, 0x00000000u, pack_stripe_meta(NV_EDGE_STRIPE_SIDE_TOP, NV_BOX_BORDERS_STRIPE_SEM_NONE, 1u),
  }));
  CHECK(clear_s.has_value() && std::fabs(clear_s->stripe.width - 0.01f) < 1e-5f);
  const auto clear_res = resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*clear_s, false);
  CHECK(!clear_res.has_stripe && !clear_res.has_visible_stripe());

  // Full 21-word max payload: header(1) + sides(8) + ring(4) + semantic(3) + dash(3) + stripe(2) == 21.
  const uint32_t full_flags =
      (0x01u << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) | (0x01u << NV_BOX_BORDERS_SIDE_COLOR_SHIFT) |
      NV_BOX_BORDERS_FLAG_RING_WIDTH | NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS;
  const std::vector<uint32_t> max_words = {
      full_flags,
      fbits(2.0f), 0u, 0u, 0u, 0xFF112233u, 0u, 0u, 0u,
      fbits(3.0f), 0u, 0u, 0u,
      0x007F0001u, 0x007F007Fu, 0x007F007Fu,
      fbits(10.0f), fbits(5.0f), NV_STROKE_CAP_SQUARE,
      0xFFAA5500u, pack_stripe_meta(NV_EDGE_STRIPE_SIDE_LEFT, 0u, 400u),
  };
  CHECK(max_words.size() == NV_BOX_BORDERS_MAX_WORDS);
  const auto full = decode_box_borders(to_bytes(max_words));
  CHECK(full.has_value() && full->has_dash && full->has_stripe);
  CHECK(full->stripe.side == NV_EDGE_STRIPE_SIDE_LEFT && full->stripe.semantic_role == 0u &&
        full->stripe.width == 4.0f && full->stripe.color == 0xFFAA5500u);

  // Strict stripe rejection: bad trailing counts (1, 4, 6), side > 5, reserved bits, bad sem, width == 0.
  CHECK(!decode_box_borders(to_bytes({0u, 0u})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, fbits(4.0f), fbits(4.0f), 0u, 0u})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, fbits(4.0f), fbits(4.0f), 0u, 0xFF000000u, stripe_meta, 0u})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, 0xFF000000u, pack_stripe_meta(6u, NV_BOX_BORDERS_STRIPE_SEM_NONE, 400u)})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, 0xFF000000u, stripe_meta | (1u << 27)})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, 0xFF000000u, pack_stripe_meta(0u, NV_SEMANTIC_COLOR_COUNT, 400u)})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, 0xFF000000u, pack_stripe_meta(0u, 254u, 400u)})).has_value());
  CHECK(!decode_box_borders(to_bytes({0u, 0xFF000000u, pack_stripe_meta(0u, NV_BOX_BORDERS_STRIPE_SEM_NONE, 0u)})).has_value());

  // Universal flat-clip predicate:
  // 1) Isolated 1-sided solid border -> flat-clipped by default, curved under follow_curve=true.
  const uint32_t top_only_flags =
      (0x01u << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) | (0x01u << NV_BOX_BORDERS_SIDE_COLOR_SHIFT);
  const auto top_only = decode_box_borders(to_bytes({
      top_only_flags, fbits(4.0f), 0u, 0u, 0u, 0xFF2563EBu, 0u, 0u, 0u,
  }));
  CHECK(top_only.has_value());
  const auto flat_top = resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*top_only, false);
  CHECK(!flat_top.follow_curve && flat_top.is_flat_clipped_side(0u) && flat_top.has_any_flat_clipped_side());
  CHECK(!flat_top.is_flat_clipped_side(1u) && !flat_top.is_flat_clipped_side(2u) && !flat_top.is_flat_clipped_side(3u));
  const auto curved_top = resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*top_only, false, true);
  CHECK(curved_top.follow_curve && !curved_top.is_flat_clipped_side(0u) && !curved_top.has_any_flat_clipped_side());

  // 2) Opposite-sided (Top + Bottom) solid -> both flat-clipped.
  const uint32_t tb_flags =
      (0x05u << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) | (0x05u << NV_BOX_BORDERS_SIDE_COLOR_SHIFT);
  const auto tb = decode_box_borders(to_bytes({
      tb_flags, fbits(3.0f), 0u, fbits(3.0f), 0u, 0xFF112233u, 0u, 0xFF112233u, 0u,
  }));
  const auto tb_res = resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*tb, false);
  CHECK(tb_res.is_flat_clipped_side(0u) && tb_res.is_flat_clipped_side(2u) && !tb_res.is_flat_clipped_side(1u));

  // 3) Adjacent L-corner (Top + Right) -> neither flat-clipped.
  const uint32_t tr_flags =
      (0x03u << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) | (0x03u << NV_BOX_BORDERS_SIDE_COLOR_SHIFT);
  const auto tr = decode_box_borders(to_bytes({
      tr_flags, fbits(3.0f), fbits(3.0f), 0u, 0u, 0xFF112233u, 0xFF112233u, 0u, 0u,
  }));
  const auto tr_res = resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*tr, false);
  CHECK(!tr_res.has_any_flat_clipped_side());

  // 4) Transparent-track spinner (`border-2 border-transparent border-t-primary`) stays curved!
  const uint32_t spin_flags = (0x01u << NV_BOX_BORDERS_SIDE_COLOR_SHIFT);
  const auto spin = decode_box_borders(to_bytes({
      spin_flags, 0u, 0u, 0u, 0u, 0xFFEB6325u, 0u, 0u, 0u,
  }));
  const auto spin_res = resolve_box_borders(2.0f, 0x00000000u, NV_BORDER_STYLE_SOLID, &*spin, false);
  CHECK(spin_res.side_present(0u) && spin_res.side_present(1u) && spin_res.side_present(2u) && spin_res.side_present(3u));
  CHECK(!spin_res.is_flat_clipped_side(0u) && !spin_res.has_any_flat_clipped_side());

  // 5) Dashed 1-sided border -> NOT flat-clipped.
  const uint32_t dashed_flags =
      (0x01u << NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) | (0x01u << NV_BOX_BORDERS_SIDE_COLOR_SHIFT) |
      (0x01u << NV_BOX_BORDERS_SIDE_STYLE_SHIFT) | (NV_BORDER_STYLE_DASHED << NV_BOX_BORDERS_STYLE_BITS_SHIFT);
  const auto dashed = decode_box_borders(to_bytes({
      dashed_flags, fbits(4.0f), 0u, 0u, 0u, 0xFF2563EBu, 0u, 0u, 0u,
  }));
  const auto dashed_res = resolve_box_borders(0.0f, 0u, NV_BORDER_STYLE_SOLID, &*dashed, false);
  CHECK(!dashed_res.is_flat_clipped_side(0u) && !dashed_res.has_any_flat_clipped_side());
}

}  // namespace

int main() {
  test_per_side_and_rtl_logical();
  test_decoupled_ring_and_semantic_skip();
  test_strict_validation_rejects_malformed();
  test_dash_pattern_decode_resolve_and_perimeter();
  test_edge_stripe_and_flat_clip_predicate();
  return g_failures ? 1 : 0;
}
