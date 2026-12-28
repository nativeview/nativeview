// Strict bounds, finiteness, balanced-group, matte/parent/comp DAG, gradient, dash,
// marker, and slot validator for flat `NVLT` v2 word slabs (shared across C++20 hosts).
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <span>
#include <vector>

namespace nv::lottie_cxx::detail {

inline constexpr uint32_t kMaxExpandedLayers = 16384u;
inline constexpr uint32_t kMaxCompLayerVisits = NV_LOTTIE_MAX_LAYERS * 4u;
inline constexpr uint32_t kMaxLayerShapeVisits = NV_LOTTIE_MAX_SHAPES * 4u;
inline constexpr uint32_t kFastKfVisitMin = 4096u;

inline bool valid_slot_kind(uint32_t k) noexcept {
  return k == NV_LOTTIE_SLOT_SCALAR || k == NV_LOTTIE_SLOT_VEC2 ||
         k == NV_LOTTIE_SLOT_COLOR || k == NV_LOTTIE_SLOT_VEC4;
}

template <typename HeaderT>
inline bool valid_track_ref(std::span<const uint32_t> words, const HeaderT& h, uint32_t tid,
                            uint32_t min_dims) noexcept {
  if (tid == NV_LOTTIE_NONE_INDEX) return true;
  return tid < h.track_count && words[h.off_tracks + static_cast<size_t>(tid) * NV_LOTTIE_TRACK_WORDS] >= min_dims;
}

inline bool kf_meta_finite(std::span<const uint32_t> w, size_t kb) noexcept {
  return std::isfinite(bits_to_f32(w[kb])) && std::isfinite(bits_to_f32(w[kb + 2])) &&
         std::isfinite(bits_to_f32(w[kb + 3])) && std::isfinite(bits_to_f32(w[kb + 4])) &&
         std::isfinite(bits_to_f32(w[kb + 5]));
}

struct KfRangeValidator {
  uint32_t kf_count = 0u, float_count = 0u, total_visits = 0u, fast_budget = kFastKfVisitMin;
  std::vector<uint16_t> tree;

  KfRangeValidator(uint32_t kfs, uint32_t floats) noexcept
      : kf_count(kfs), float_count(floats), fast_budget(std::max(kfs, kFastKfVisitMin)) {}

  template <typename HeaderT>
  bool validate_slice(std::span<const uint32_t> words, const HeaderT& h, uint32_t first,
                      uint32_t kfc, uint32_t req_floats) noexcept {
    if (kfc == 0u || req_floats == 0u || req_floats > 0xFFFFu || static_cast<uint64_t>(first) + kfc > kf_count)
      return false;
    if (tree.empty() && static_cast<uint64_t>(total_visits) + kfc <= fast_budget) {
      total_visits += kfc;
      for (uint32_t ki = 0u; ki < kfc; ++ki) {
        const size_t kb = h.off_keyframes + (static_cast<size_t>(first) + ki) * NV_LOTTIE_KEYFRAME_WORDS;
        if (!kf_meta_finite(words, kb) || static_cast<uint64_t>(words[kb + 1]) + req_floats > float_count)
          return false;
      }
      return true;
    }
    if (tree.empty()) {
      const size_t n = kf_count;
      tree.assign(n * 2u, 0u);
      for (size_t k = 0u; k < n; ++k) {
        const size_t kb = h.off_keyframes + k * NV_LOTTIE_KEYFRAME_WORDS;
        const uint32_t vo = words[kb + 1];
        if (kf_meta_finite(words, kb) && vo <= float_count)
          tree[n + k] = static_cast<uint16_t>(std::min<uint32_t>(float_count - vo, 0xFFFFu));
      }
      for (size_t i = n; i-- > 1u;) tree[i] = std::min(tree[i << 1u], tree[(i << 1u) | 1u]);
    }
    size_t l = static_cast<size_t>(first) + kf_count, r = l + kfc;
    uint16_t ans = 0xFFFFu;
    while (l < r) {
      if ((l & 1u) != 0u) ans = std::min(ans, tree[l++]);
      if ((r & 1u) != 0u) ans = std::min(ans, tree[--r]);
      l >>= 1u; r >>= 1u;
    }
    return ans >= req_floats;
  }
};

template <typename HeaderT>
inline bool validate_shape_scope(std::span<const uint32_t> words, const HeaderT& h,
                                 uint32_t start_si, uint32_t end_si, uint32_t depth) noexcept {
  if (depth > NV_LOTTIE_MAX_GROUP_DEPTH) return false;
  auto ck = [&](uint32_t tid, uint32_t d) noexcept { return valid_track_ref(words, h, tid, d); };
  for (uint32_t si = start_si; si < end_si;) {
    const size_t sb = h.off_shapes + static_cast<size_t>(si) * NV_LOTTIE_SHAPE_WORDS;
    switch (words[sb]) {
      case NV_LOTTIE_SHAPE_GROUP_START: {
        const uint32_t cnt = words[sb + 8];
        if (depth >= NV_LOTTIE_MAX_GROUP_DEPTH || !ck(words[sb + 1], 2u) || !ck(words[sb + 2], 2u) ||
            !ck(words[sb + 3], 2u) || !ck(words[sb + 4], 1u) || !ck(words[sb + 5], 1u) ||
            cnt >= end_si - si - 1u) return false;
        const uint32_t end_idx = si + 1u + cnt;
        if (words[h.off_shapes + static_cast<size_t>(end_idx) * NV_LOTTIE_SHAPE_WORDS] != NV_LOTTIE_SHAPE_GROUP_END ||
            !validate_shape_scope(words, h, si + 1u, end_idx, depth + 1u)) return false;
        si = end_idx + 1u;
        continue;
      }
      case NV_LOTTIE_SHAPE_PATH:
        if (static_cast<uint64_t>(words[sb + 8]) + words[sb + 9] > h.path_kf_count) return false;
        break;
      case NV_LOTTIE_SHAPE_RECT:
        if (!ck(words[sb + 1], 2u) || !ck(words[sb + 2], 2u) || !ck(words[sb + 3], 1u)) return false;
        break;
      case NV_LOTTIE_SHAPE_ELLIPSE:
        if (!ck(words[sb + 1], 2u) || !ck(words[sb + 2], 2u)) return false;
        break;
      case NV_LOTTIE_SHAPE_POLYSTAR:
        if (!ck(words[sb + 1], 2u) || !ck(words[sb + 2], 1u) || !ck(words[sb + 3], 1u) ||
            !ck(words[sb + 4], 1u) || !ck(words[sb + 5], 1u) || !ck(words[sb + 6], 1u) || !ck(words[sb + 7], 1u))
          return false;
        break;
      case NV_LOTTIE_SHAPE_FILL:
        if (!ck(words[sb + 1], 3u) || !ck(words[sb + 2], 1u)) return false;
        break;
      case NV_LOTTIE_SHAPE_STROKE: {
        const uint32_t f_d = words[sb + 8], n_d = words[sb + 9];
        if (!ck(words[sb + 1], 3u) || !ck(words[sb + 2], 1u) || !ck(words[sb + 3], 1u) || !ck(words[sb + 4], 1u) ||
            n_d > NV_LOTTIE_MAX_DASH_ITEMS || (n_d > 0u && static_cast<uint64_t>(f_d) + n_d > h.dash_count))
          return false;
        break;
      }
      case NV_LOTTIE_SHAPE_TRIM:
        if (!ck(words[sb + 1], 1u) || !ck(words[sb + 2], 1u) || !ck(words[sb + 3], 1u)) return false;
        break;
      case NV_LOTTIE_SHAPE_GRADIENT_FILL: {
        const uint32_t g_type = words[sb + 9], rule = words[sb + 10];
        if (!ck(words[sb + 1], 2u) || !ck(words[sb + 2], 2u) || !ck(words[sb + 3], 1u) || !ck(words[sb + 4], 1u) ||
            !ck(words[sb + 5], 1u) || words[sb + 8] >= h.gradient_count ||
            (g_type != NV_LOTTIE_GRADIENT_LINEAR && g_type != NV_LOTTIE_GRADIENT_RADIAL) || (rule != 1u && rule != 2u))
          return false;
        break;
      }
      case NV_LOTTIE_SHAPE_GRADIENT_STROKE: {
        const uint32_t f_d = words[sb + 9], n_d = (words[sb + 11] >> 8u) & 0xFFu;
        if (!ck(words[sb + 1], 2u) || !ck(words[sb + 2], 2u) || !ck(words[sb + 3], 1u) || !ck(words[sb + 4], 1u) ||
            !ck(words[sb + 5], 1u) || !ck(words[sb + 6], 1u) || !ck(words[sb + 7], 1u) ||
            words[sb + 8] >= h.gradient_count || n_d > NV_LOTTIE_MAX_DASH_ITEMS ||
            (n_d > 0u && static_cast<uint64_t>(f_d) + n_d > h.dash_count)) return false;
        break;
      }
      default:
        return false;
    }
    ++si;
  }
  return true;
}

struct CompMemo {
  uint8_t state = 0u, max_height = 0u;
  uint32_t expanded = 0u;
};

template <typename HeaderT>
inline bool dfs_comp_dag(std::span<const uint32_t> words, const HeaderT& h, uint32_t comp, uint32_t depth,
                         std::span<CompMemo> memo, uint32_t& out_h, uint32_t& out_exp) noexcept {
  if (depth > NV_LOTTIE_MAX_PRECOMP_DEPTH || memo[comp].state == 1u) return false;
  if (memo[comp].state == 2u) {
    out_h = memo[comp].max_height; out_exp = memo[comp].expanded;
    return depth + out_h <= NV_LOTTIE_MAX_PRECOMP_DEPTH;
  }
  memo[comp].state = 1u;
  const size_t cb = h.off_comps + static_cast<size_t>(comp) * NV_LOTTIE_COMP_WORDS;
  const uint32_t first_l = words[cb], cnt_l = words[cb + 1];
  uint32_t max_h = 0u, exp = 0u;
  for (uint32_t i = 0u; i < cnt_l; ++i) {
    for (uint32_t cur = first_l + i, mhops = 0u;;) {
      if (++exp > kMaxExpandedLayers) return false;
      const size_t lb = h.off_layers + static_cast<size_t>(cur) * NV_LOTTIE_LAYER_WORDS;
      if (words[lb] == NV_LOTTIE_LAYER_PRECOMP) {
        uint32_t ch = 0u, ce = 0u;
        if (!dfs_comp_dag(words, h, words[lb + 10], depth + 1u, memo, ch, ce) || ce > kMaxExpandedLayers - exp)
          return false;
        max_h = std::max(max_h, ch + 1u);
        exp += ce;
      }
      const uint32_t m_mode = words[lb + 16], m_idx = words[lb + 17];
      if (m_mode == NV_LOTTIE_MATTE_NONE || m_idx == NV_LOTTIE_NONE_INDEX || mhops >= NV_LOTTIE_MAX_MATTE_DEPTH)
        break;
      cur = m_idx;
      ++mhops;
    }
  }
  memo[comp] = CompMemo{2u, static_cast<uint8_t>(max_h), exp};
  out_h = max_h; out_exp = exp;
  return true;
}

template <typename HeaderT>
inline bool validate_comp_dag(std::span<const uint32_t> words, const HeaderT& h) noexcept {
  uint32_t mh = 0u, exp = 0u;
  if (h.comp_count <= 64u) {
    std::array<CompMemo, 64> memo{};
    return dfs_comp_dag(words, h, 0u, 0u, std::span<CompMemo>(memo.data(), h.comp_count), mh, exp);
  }
  std::vector<CompMemo> memo(h.comp_count);
  return dfs_comp_dag(words, h, 0u, 0u, std::span<CompMemo>(memo), mh, exp);
}

template <typename HeaderT>
inline bool validate_sections(std::span<const uint32_t> words, const HeaderT& h) noexcept {
  for (size_t i = h.off_floats; i < words.size(); ++i)
    if (!std::isfinite(bits_to_f32(words[i]))) return false;
  KfRangeValidator kf_val(h.keyframe_count, h.float_count);
  for (uint32_t ti = 0u; ti < h.track_count; ++ti) {
    const size_t tb = h.off_tracks + static_cast<size_t>(ti) * NV_LOTTIE_TRACK_WORDS;
    const uint32_t dims = words[tb], first = words[tb + 1], kfc = words[tb + 2], s_idx = words[tb + 3];
    if (dims == 0u || dims > 4u || (s_idx != NV_LOTTIE_NONE_INDEX && s_idx >= h.slot_count)) return false;
    if (kfc == 0u) {
      if (static_cast<uint64_t>(first) + dims > h.float_count) return false;
    } else if (!kf_val.validate_slice(words, h, first, kfc, dims)) return false;
  }
  for (uint32_t pki = 0u; pki < h.path_kf_count; ++pki) {
    const size_t pb = h.off_path_kfs + static_cast<size_t>(pki) * NV_LOTTIE_PATH_KF_WORDS;
    const uint64_t vc = words[pb + 1], fo = words[pb + 2];
    if (!std::isfinite(bits_to_f32(words[pb])) || !std::isfinite(bits_to_f32(words[pb + 3])) ||
        !std::isfinite(bits_to_f32(words[pb + 4])) || !std::isfinite(bits_to_f32(words[pb + 5])) ||
        !std::isfinite(bits_to_f32(words[pb + 6])) || vc > (static_cast<uint64_t>(h.float_count) / 6ULL) ||
        fo + vc * 6ULL > h.float_count) return false;
  }
  uint64_t prev_m = 0u, prev_s = 0u;
  for (uint32_t mi = 0u; mi < h.marker_count; ++mi) {
    const size_t mb = h.off_markers + static_cast<size_t>(mi) * NV_LOTTIE_MARKER_WORDS;
    const uint64_t k = read_u64_pair(words, mb);
    const float t = bits_to_f32(words[mb + 2]), d = bits_to_f32(words[mb + 3]);
    if ((mi > 0u && k <= prev_m) || !std::isfinite(t) || !std::isfinite(d) || d < 0.0f) return false;
    prev_m = k;
  }
  for (uint32_t si = 0u; si < h.slot_count; ++si) {
    const size_t sb = h.off_slots + static_cast<size_t>(si) * NV_LOTTIE_SLOT_WORDS;
    const uint64_t k = read_u64_pair(words, sb);
    const uint32_t dt = words[sb + 3];
    if ((si > 0u && k <= prev_s) || !valid_slot_kind(words[sb + 2]) ||
        (dt != NV_LOTTIE_NONE_INDEX && dt >= h.track_count)) return false;
    prev_s = k;
  }
  for (uint32_t gi = 0u; gi < h.gradient_count; ++gi) {
    const size_t gb = h.off_gradients + static_cast<size_t>(gi) * NV_LOTTIE_GRADIENT_WORDS;
    const uint32_t sc = words[gb], fo = words[gb + 1], kfc = words[gb + 2];
    if (sc == 0u || sc > NV_LOTTIE_MAX_GRADIENT_STOPS) return false;
    if (kfc == 0u) {
      if (static_cast<uint64_t>(fo) + sc * 5u > h.float_count) return false;
    } else if (!kf_val.validate_slice(words, h, fo, kfc, sc * 5u)) return false;
  }
  for (uint32_t di = 0u; di < h.dash_count; ++di) {
    const size_t db = h.off_dashes + static_cast<size_t>(di) * NV_LOTTIE_DASH_WORDS;
    const uint32_t dkind = words[db], tid = words[db + 1];
    if ((dkind != NV_LOTTIE_DASH_LENGTH && dkind != NV_LOTTIE_DASH_GAP) || tid >= h.track_count ||
        words[h.off_tracks + static_cast<size_t>(tid) * NV_LOTTIE_TRACK_WORDS] < 1u) return false;
  }
  uint32_t total_comp_layers = 0u, total_shape_visits = 0u;
  for (uint32_t ci = 0u; ci < h.comp_count; ++ci) {
    const size_t cb = h.off_comps + static_cast<size_t>(ci) * NV_LOTTIE_COMP_WORDS;
    const uint32_t first_l = words[cb], cnt_l = words[cb + 1];
    if (static_cast<uint64_t>(first_l) + cnt_l > h.layer_count || cnt_l > kMaxCompLayerVisits - total_comp_layers)
      return false;
    total_comp_layers += cnt_l;
    const uint32_t end_l = first_l + cnt_l;
    for (uint32_t li = first_l; li < end_l; ++li) {
      for (uint32_t cur = li, hops = 0u;;) {
        const uint32_t p = words[h.off_layers + static_cast<size_t>(cur) * NV_LOTTIE_LAYER_WORDS + 1u];
        if (p == NV_LOTTIE_NONE_INDEX) break;
        if (p < first_l || p >= end_l || p == cur || p == li || ++hops > NV_LOTTIE_MAX_PARENT_DEPTH) return false;
        cur = p;
      }
      for (uint32_t mcur = li, mhops = 0u;;) {
        const size_t lb = h.off_layers + static_cast<size_t>(mcur) * NV_LOTTIE_LAYER_WORDS;
        const uint32_t m_mode = words[lb + 16], m_idx = words[lb + 17];
        if (m_mode == NV_LOTTIE_MATTE_NONE) { if (m_idx != NV_LOTTIE_NONE_INDEX) return false; break; }
        const bool ok_m = m_mode == NV_LOTTIE_MATTE_ALPHA || m_mode == NV_LOTTIE_MATTE_ALPHA_INVERTED ||
                          m_mode == NV_LOTTIE_MATTE_LUMA || m_mode == NV_LOTTIE_MATTE_LUMA_INVERTED;
        if (!ok_m || m_idx == NV_LOTTIE_NONE_INDEX || m_idx < first_l || m_idx >= end_l ||
            m_idx == mcur || m_idx == li || ++mhops > NV_LOTTIE_MAX_MATTE_DEPTH) return false;
        mcur = m_idx;
      }
    }
  }
  for (uint32_t li = 0u; li < h.layer_count; ++li) {
    const size_t lb = h.off_layers + static_cast<size_t>(li) * NV_LOTTIE_LAYER_WORDS;
    const uint32_t kind = words[lb];
    const float ip = bits_to_f32(words[lb + 2]), op = bits_to_f32(words[lb + 3]);
    const float st = bits_to_f32(words[lb + 4]), sr = bits_to_f32(words[lb + 14]);
    if (!std::isfinite(ip) || !std::isfinite(op) || !std::isfinite(st) || !std::isfinite(sr) || sr == 0.0f ||
        !valid_track_ref(words, h, words[lb + 5], 2u) || !valid_track_ref(words, h, words[lb + 6], 2u) ||
        !valid_track_ref(words, h, words[lb + 7], 2u) || !valid_track_ref(words, h, words[lb + 8], 1u) ||
        !valid_track_ref(words, h, words[lb + 9], 1u)) return false;
    if (kind == NV_LOTTIE_LAYER_NULL) {
    } else if (kind == NV_LOTTIE_LAYER_SOLID) {
      const float sw = bits_to_f32(words[lb + 12]), sh = bits_to_f32(words[lb + 13]);
      if (!std::isfinite(sw) || !std::isfinite(sh) || sw < 0.0f || sh < 0.0f) return false;
    } else if (kind == NV_LOTTIE_LAYER_SHAPE) {
      const uint32_t f_s = words[lb + 10], c_s = words[lb + 11];
      if (static_cast<uint64_t>(f_s) + c_s > h.shape_count || c_s > kMaxLayerShapeVisits - total_shape_visits)
        return false;
      total_shape_visits += c_s;
      if (!validate_shape_scope(words, h, f_s, f_s + c_s, 0u)) return false;
    } else if (kind == NV_LOTTIE_LAYER_PRECOMP) {
      if (words[lb + 10] == 0u || words[lb + 10] >= h.comp_count) return false;
    } else return false;
  }
  return validate_comp_dag(words, h);
}

}  // namespace nv::lottie_cxx::detail
