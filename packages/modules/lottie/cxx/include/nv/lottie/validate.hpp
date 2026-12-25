// Strict bounds, finiteness, balanced-group, matte/parent/comp DAG, gradient, dash,
// marker, and slot validator for flat `NVLT` v2 word slabs (shared across C++20 hosts).
#pragma once

#include <array>
#include <cmath>
#include <cstdint>
#include <span>

namespace nv::lottie_cxx::detail {

inline bool valid_slot_kind(uint32_t kind) noexcept {
  return kind == NV_LOTTIE_SLOT_SCALAR || kind == NV_LOTTIE_SLOT_VEC2 ||
         kind == NV_LOTTIE_SLOT_COLOR || kind == NV_LOTTIE_SLOT_VEC4;
}

template <typename HeaderT>
inline bool valid_track_ref(std::span<const uint32_t> words, const HeaderT& h, uint32_t tid,
                            uint32_t min_dims) noexcept {
  if (tid == NV_LOTTIE_NONE_INDEX) return true;
  if (tid >= h.track_count) return false;
  return words[h.off_tracks + static_cast<size_t>(tid) * NV_LOTTIE_TRACK_WORDS] >= min_dims;
}

template <typename HeaderT>
inline bool validate_kf_range(std::span<const uint32_t> words, const HeaderT& h,
                              uint32_t first, uint32_t kf_count, uint64_t needed_floats) noexcept {
  if (static_cast<uint64_t>(first) + static_cast<uint64_t>(kf_count) >
      static_cast<uint64_t>(h.keyframe_count)) {
    return false;
  }
  for (uint32_t ki = 0u; ki < kf_count; ++ki) {
    const size_t kb = h.off_keyframes +
                      (static_cast<size_t>(first) + static_cast<size_t>(ki)) * NV_LOTTIE_KEYFRAME_WORDS;
    const uint64_t vo = static_cast<uint64_t>(words[kb + 1]);
    if (!std::isfinite(bits_to_f32(words[kb])) || !std::isfinite(bits_to_f32(words[kb + 2])) ||
        !std::isfinite(bits_to_f32(words[kb + 3])) || !std::isfinite(bits_to_f32(words[kb + 4])) ||
        !std::isfinite(bits_to_f32(words[kb + 5])) ||
        vo + needed_floats > static_cast<uint64_t>(h.float_count)) {
      return false;
    }
  }
  return true;
}

template <typename HeaderT>
inline bool validate_shape_scope(std::span<const uint32_t> words, const HeaderT& h,
                                 uint32_t start_si, uint32_t end_si, uint32_t depth) noexcept {
  if (depth > NV_LOTTIE_MAX_GROUP_DEPTH) return false;
  auto ck = [&](uint32_t tid, uint32_t min_d) noexcept {
    return valid_track_ref(words, h, tid, min_d);
  };
  for (uint32_t si = start_si; si < end_si;) {
    const size_t sb = h.off_shapes + static_cast<size_t>(si) * NV_LOTTIE_SHAPE_WORDS;
    const uint32_t kind = words[sb];
    if (kind == NV_LOTTIE_SHAPE_GROUP_START) {
      if (depth >= NV_LOTTIE_MAX_GROUP_DEPTH || !ck(words[sb + 1], 2u) ||
          !ck(words[sb + 2], 2u) || !ck(words[sb + 3], 2u) || !ck(words[sb + 4], 1u) ||
          !ck(words[sb + 5], 1u)) {
        return false;
      }
      const uint32_t child_cnt = words[sb + 8];
      if (child_cnt >= end_si - si - 1u) return false;
      const uint32_t end_idx = si + 1u + child_cnt;
      if (words[h.off_shapes + static_cast<size_t>(end_idx) * NV_LOTTIE_SHAPE_WORDS] !=
          NV_LOTTIE_SHAPE_GROUP_END) {
        return false;
      }
      if (!validate_shape_scope(words, h, si + 1u, end_idx, depth + 1u)) return false;
      si = end_idx + 1u;
    } else if (kind == NV_LOTTIE_SHAPE_GROUP_END) {
      return false;
    } else if (kind == NV_LOTTIE_SHAPE_PATH) {
      const uint64_t fkf = static_cast<uint64_t>(words[sb + 8]);
      const uint64_t ckf = static_cast<uint64_t>(words[sb + 9]);
      if (fkf + ckf > static_cast<uint64_t>(h.path_kf_count)) return false;
      ++si;
    } else if (kind == NV_LOTTIE_SHAPE_RECT) {
      if (!ck(words[sb + 1], 2u) || !ck(words[sb + 2], 2u) || !ck(words[sb + 3], 1u)) return false;
      ++si;
    } else if (kind == NV_LOTTIE_SHAPE_ELLIPSE) {
      if (!ck(words[sb + 1], 2u) || !ck(words[sb + 2], 2u)) return false;
      ++si;
    } else if (kind == NV_LOTTIE_SHAPE_POLYSTAR) {
      if (!ck(words[sb + 1], 2u) || !ck(words[sb + 2], 1u) || !ck(words[sb + 3], 1u) ||
          !ck(words[sb + 4], 1u) || !ck(words[sb + 5], 1u) || !ck(words[sb + 6], 1u) ||
          !ck(words[sb + 7], 1u)) {
        return false;
      }
      ++si;
    } else if (kind == NV_LOTTIE_SHAPE_FILL) {
      if (!ck(words[sb + 1], 3u) || !ck(words[sb + 2], 1u)) return false;
      ++si;
    } else if (kind == NV_LOTTIE_SHAPE_STROKE) {
      const uint32_t f_dash = words[sb + 8];
      const uint32_t n_dash = words[sb + 9];
      if (!ck(words[sb + 1], 3u) || !ck(words[sb + 2], 1u) || !ck(words[sb + 3], 1u) ||
          !ck(words[sb + 4], 1u) || n_dash > NV_LOTTIE_MAX_DASH_ITEMS ||
          (n_dash > 0u && static_cast<uint64_t>(f_dash) + static_cast<uint64_t>(n_dash) >
                              static_cast<uint64_t>(h.dash_count))) {
        return false;
      }
      ++si;
    } else if (kind == NV_LOTTIE_SHAPE_TRIM) {
      if (!ck(words[sb + 1], 1u) || !ck(words[sb + 2], 1u) || !ck(words[sb + 3], 1u)) return false;
      ++si;
    } else if (kind == NV_LOTTIE_SHAPE_GRADIENT_FILL) {
      const uint32_t g_idx = words[sb + 8];
      const uint32_t g_type = words[sb + 9];
      const uint32_t rule = words[sb + 10];
      if (!ck(words[sb + 1], 2u) || !ck(words[sb + 2], 2u) || !ck(words[sb + 3], 1u) ||
          !ck(words[sb + 4], 1u) || !ck(words[sb + 5], 1u) || g_idx >= h.gradient_count ||
          (g_type != NV_LOTTIE_GRADIENT_LINEAR && g_type != NV_LOTTIE_GRADIENT_RADIAL) ||
          (rule != 1u && rule != 2u)) {
        return false;
      }
      ++si;
    } else if (kind == NV_LOTTIE_SHAPE_GRADIENT_STROKE) {
      const uint32_t g_idx = words[sb + 8];
      const uint32_t f_dash = words[sb + 9];
      const uint32_t n_dash = (words[sb + 11] >> 8u) & 0xFFu;
      if (!ck(words[sb + 1], 2u) || !ck(words[sb + 2], 2u) || !ck(words[sb + 3], 1u) ||
          !ck(words[sb + 4], 1u) || !ck(words[sb + 5], 1u) || !ck(words[sb + 6], 1u) ||
          !ck(words[sb + 7], 1u) || g_idx >= h.gradient_count ||
          n_dash > NV_LOTTIE_MAX_DASH_ITEMS ||
          (n_dash > 0u && static_cast<uint64_t>(f_dash) + static_cast<uint64_t>(n_dash) >
                              static_cast<uint64_t>(h.dash_count))) {
        return false;
      }
      ++si;
    } else {
      return false;
    }
  }
  return true;
}

template <typename HeaderT>
inline bool validate_comp_dag(std::span<const uint32_t> words, const HeaderT& h,
                              uint32_t comp, uint32_t depth,
                              std::array<uint32_t, NV_LOTTIE_MAX_PRECOMP_DEPTH + 1>& stack) noexcept {
  if (depth > NV_LOTTIE_MAX_PRECOMP_DEPTH) return false;
  for (uint32_t d = 0u; d < depth; ++d) {
    if (stack[d] == comp) return false;
  }
  stack[depth] = comp;
  const size_t cb = h.off_comps + static_cast<size_t>(comp) * NV_LOTTIE_COMP_WORDS;
  const uint32_t first_l = words[cb];
  const uint32_t cnt_l = words[cb + 1];
  for (uint32_t i = 0u; i < cnt_l; ++i) {
    const size_t lb = h.off_layers + static_cast<size_t>(first_l + i) * NV_LOTTIE_LAYER_WORDS;
    if (words[lb] == NV_LOTTIE_LAYER_PRECOMP) {
      if (!validate_comp_dag(words, h, words[lb + 10], depth + 1u, stack)) return false;
    }
  }
  return true;
}

template <typename HeaderT>
inline bool validate_sections(std::span<const uint32_t> words, const HeaderT& h) noexcept {
  for (size_t i = h.off_floats; i < words.size(); ++i) {
    if (!std::isfinite(bits_to_f32(words[i]))) return false;
  }
  for (uint32_t ti = 0u; ti < h.track_count; ++ti) {
    const size_t tb = h.off_tracks + static_cast<size_t>(ti) * NV_LOTTIE_TRACK_WORDS;
    const uint32_t dims = words[tb], first = words[tb + 1], kfc = words[tb + 2], s_idx = words[tb + 3];
    if (dims == 0u || dims > 4u) return false;
    if (s_idx != NV_LOTTIE_NONE_INDEX && s_idx >= h.slot_count) return false;
    if (kfc == 0u) {
      if (static_cast<uint64_t>(first) + static_cast<uint64_t>(dims) >
          static_cast<uint64_t>(h.float_count)) {
        return false;
      }
    } else if (!validate_kf_range(words, h, first, kfc, dims)) {
      return false;
    }
  }
  for (uint32_t pki = 0u; pki < h.path_kf_count; ++pki) {
    const size_t pb = h.off_path_kfs + static_cast<size_t>(pki) * NV_LOTTIE_PATH_KF_WORDS;
    const uint64_t vc = static_cast<uint64_t>(words[pb + 1]);
    const uint64_t fo = static_cast<uint64_t>(words[pb + 2]);
    if (!std::isfinite(bits_to_f32(words[pb])) || !std::isfinite(bits_to_f32(words[pb + 3])) ||
        !std::isfinite(bits_to_f32(words[pb + 4])) || !std::isfinite(bits_to_f32(words[pb + 5])) ||
        !std::isfinite(bits_to_f32(words[pb + 6])) ||
        vc > (static_cast<uint64_t>(h.float_count) / 6ULL) ||
        fo + vc * 6ULL > static_cast<uint64_t>(h.float_count)) {
      return false;
    }
  }
  uint64_t prev_m = 0u;
  for (uint32_t mi = 0u; mi < h.marker_count; ++mi) {
    const size_t mb = h.off_markers + static_cast<size_t>(mi) * NV_LOTTIE_MARKER_WORDS;
    const uint64_t k = read_u64_pair(words, mb);
    if (mi > 0u && k <= prev_m) return false;
    prev_m = k;
    const float t = bits_to_f32(words[mb + 2]), d = bits_to_f32(words[mb + 3]);
    if (!std::isfinite(t) || !std::isfinite(d) || d < 0.0f) return false;
  }
  uint64_t prev_s = 0u;
  for (uint32_t si = 0u; si < h.slot_count; ++si) {
    const size_t sb = h.off_slots + static_cast<size_t>(si) * NV_LOTTIE_SLOT_WORDS;
    const uint64_t k = read_u64_pair(words, sb);
    if (si > 0u && k <= prev_s) return false;
    prev_s = k;
    if (!valid_slot_kind(words[sb + 2])) return false;
    const uint32_t dt = words[sb + 3];
    if (dt != NV_LOTTIE_NONE_INDEX && dt >= h.track_count) return false;
  }
  for (uint32_t gi = 0u; gi < h.gradient_count; ++gi) {
    const size_t gb = h.off_gradients + static_cast<size_t>(gi) * NV_LOTTIE_GRADIENT_WORDS;
    const uint32_t sc = words[gb], fo = words[gb + 1], kfc = words[gb + 2];
    if (sc == 0u || sc > NV_LOTTIE_MAX_GRADIENT_STOPS) return false;
    const uint64_t needed = static_cast<uint64_t>(sc) * 5ULL;
    if (kfc == 0u) {
      if (static_cast<uint64_t>(fo) + needed > static_cast<uint64_t>(h.float_count)) return false;
    } else if (!validate_kf_range(words, h, fo, kfc, needed)) {
      return false;
    }
  }
  for (uint32_t di = 0u; di < h.dash_count; ++di) {
    const size_t db = h.off_dashes + static_cast<size_t>(di) * NV_LOTTIE_DASH_WORDS;
    const uint32_t dkind = words[db], tid = words[db + 1];
    if ((dkind != NV_LOTTIE_DASH_LENGTH && dkind != NV_LOTTIE_DASH_GAP) ||
        tid >= h.track_count ||
        words[h.off_tracks + static_cast<size_t>(tid) * NV_LOTTIE_TRACK_WORDS] < 1u) {
      return false;
    }
  }
  for (uint32_t ci = 0u; ci < h.comp_count; ++ci) {
    const size_t cb = h.off_comps + static_cast<size_t>(ci) * NV_LOTTIE_COMP_WORDS;
    const uint32_t first_l = words[cb], cnt_l = words[cb + 1];
    if (static_cast<uint64_t>(first_l) + static_cast<uint64_t>(cnt_l) >
        static_cast<uint64_t>(h.layer_count)) {
      return false;
    }
    const uint32_t end_l = first_l + cnt_l;
    for (uint32_t li = first_l; li < end_l; ++li) {
      uint32_t cur = li, hops = 0u;
      for (;;) {
        const uint32_t p = words[h.off_layers + static_cast<size_t>(cur) * NV_LOTTIE_LAYER_WORDS + 1u];
        if (p == NV_LOTTIE_NONE_INDEX) break;
        if (p < first_l || p >= end_l || p == cur || p == li) return false;
        cur = p;
        if (++hops > NV_LOTTIE_MAX_PARENT_DEPTH) return false;
      }
      uint32_t mcur = li, mhops = 0u;
      for (;;) {
        const size_t lb = h.off_layers + static_cast<size_t>(mcur) * NV_LOTTIE_LAYER_WORDS;
        const uint32_t m_mode = words[lb + 16];
        const uint32_t m_idx = words[lb + 17];
        if (m_mode == NV_LOTTIE_MATTE_NONE) {
          if (m_idx != NV_LOTTIE_NONE_INDEX) return false;
          break;
        }
        const bool valid_m = (m_mode == NV_LOTTIE_MATTE_ALPHA ||
                              m_mode == NV_LOTTIE_MATTE_ALPHA_INVERTED ||
                              m_mode == NV_LOTTIE_MATTE_LUMA ||
                              m_mode == NV_LOTTIE_MATTE_LUMA_INVERTED);
        if (!valid_m || m_idx == NV_LOTTIE_NONE_INDEX) return false;
        if (m_idx < first_l || m_idx >= end_l || m_idx == mcur || m_idx == li) return false;
        mcur = m_idx;
        if (++mhops > NV_LOTTIE_MAX_MATTE_DEPTH) return false;
      }
    }
  }
  for (uint32_t li = 0u; li < h.layer_count; ++li) {
    const size_t lb = h.off_layers + static_cast<size_t>(li) * NV_LOTTIE_LAYER_WORDS;
    const uint32_t kind = words[lb];
    const float ip = bits_to_f32(words[lb + 2]), op = bits_to_f32(words[lb + 3]);
    const float st = bits_to_f32(words[lb + 4]), sr = bits_to_f32(words[lb + 14]);
    if (!std::isfinite(ip) || !std::isfinite(op) || !std::isfinite(st) || !std::isfinite(sr) ||
        sr == 0.0f) {
      return false;
    }
    if (!valid_track_ref(words, h, words[lb + 5], 2u) ||
        !valid_track_ref(words, h, words[lb + 6], 2u) ||
        !valid_track_ref(words, h, words[lb + 7], 2u) ||
        !valid_track_ref(words, h, words[lb + 8], 1u) ||
        !valid_track_ref(words, h, words[lb + 9], 1u)) {
      return false;
    }
    if (kind == NV_LOTTIE_LAYER_NULL) {
      // Transform-only null layer.
    } else if (kind == NV_LOTTIE_LAYER_SOLID) {
      const float sw = bits_to_f32(words[lb + 12]), sh = bits_to_f32(words[lb + 13]);
      if (!std::isfinite(sw) || !std::isfinite(sh) || sw < 0.0f || sh < 0.0f) return false;
    } else if (kind == NV_LOTTIE_LAYER_SHAPE) {
      const uint32_t f_s = words[lb + 10], c_s = words[lb + 11];
      if (static_cast<uint64_t>(f_s) + static_cast<uint64_t>(c_s) >
          static_cast<uint64_t>(h.shape_count)) {
        return false;
      }
      if (!validate_shape_scope(words, h, f_s, f_s + c_s, 0u)) return false;
    } else if (kind == NV_LOTTIE_LAYER_PRECOMP) {
      const uint32_t cidx = words[lb + 10];
      if (cidx == 0u || cidx >= h.comp_count) return false;
    } else {
      return false;
    }
  }
  std::array<uint32_t, NV_LOTTIE_MAX_PRECOMP_DEPTH + 1> comp_stack{};
  return validate_comp_dag(words, h, 0u, 0u, comp_stack);
}

}  // namespace nv::lottie_cxx::detail
