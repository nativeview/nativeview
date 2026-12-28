// Stateless single-source `nv_box_shape_*` C ABI (`packages/core/runtime/src/c_api/box_shape.rs`,
// exported by `libnv_runtime`) over `nativeview_tables`'s unified `BoxShape` geometry kernel, plus
// zero-allocation stack-buffered C++ helpers for Windows D2D, Linux GTK/Qt, and C++ hosts.
#pragma once

#include <cstdint>
#ifdef __cplusplus
#include <cstddef>
#include <span>
#include <vector>
#endif

#include "../generated/nv_runtime_abi.generated.h"

#define NV_PATH_VERB_MOVE_TO ((uint8_t)0)
#define NV_PATH_VERB_LINE_TO ((uint8_t)1)
#define NV_PATH_VERB_CUBIC_TO ((uint8_t)2)
#define NV_PATH_VERB_CLOSE ((uint8_t)3)
#define NV_BOX_SHAPE_TAG_PATH_NONZERO ((uint32_t)8)

#ifdef __cplusplus
extern "C" {
#endif

NV_RUNTIME_API uint8_t nv_box_shape_resolve(const uint8_t* shape_bytes, uint32_t shape_len, float x, float y,
                                            float width, float height, float inset_px, uint8_t* out_verbs,
                                            uint32_t verb_cap, float* out_coords, uint32_t coord_cap,
                                            uint32_t* out_verb_count, uint32_t* out_coord_count);
NV_RUNTIME_API uint8_t nv_box_shape_contains_point(const uint8_t* shape_bytes, uint32_t shape_len, float px, float py,
                                                   float width, float height);
NV_RUNTIME_API uint8_t nv_box_shape_offsets_exactly(const uint8_t* shape_bytes, uint32_t shape_len);
NV_RUNTIME_API uint8_t nv_box_shape_rect_radii(const uint8_t* shape_bytes, uint32_t shape_len, float width,
                                               float height, float* out_radii);

#ifdef __cplusplus
}  // extern "C"

namespace nv::host {

/// Resolves validated flat `nv.res.box_shape` bytes anchored at `(x, y, w, h)` with concentric
/// `inset_px` (`> 0` shrinks inward, `< 0` expands outward) and invokes `sink(verb, coords)` for
/// every emitted path command (`NV_PATH_VERB_*`).
///
/// Uses a zero-allocation stack buffer (128 verbs / 512 floats) for common shapes and falls back
/// to heap vectors only when a complex custom path overflows the stack buffer. Returns `false` on
/// invalid bytes or non-positive/non-finite dimensions.
template <typename SinkFn>
[[nodiscard]] inline bool resolve_box_shape(const uint8_t* bytes, uint32_t len, float x, float y, float w, float h,
                                            float inset_px, SinkFn&& sink) {
  constexpr uint32_t kStackVerbs = 128;
  constexpr uint32_t kStackCoords = 512;
  uint8_t verbs_buf[kStackVerbs];
  float coords_buf[kStackCoords];
  uint32_t verb_count = 0;
  uint32_t coord_count = 0;

  const uint8_t status = nv_box_shape_resolve(bytes, len, x, y, w, h, inset_px, verbs_buf, kStackVerbs, coords_buf,
                                              kStackCoords, &verb_count, &coord_count);
  if (status == 0) return false;

  auto dispatch = [&](const uint8_t* verbs, uint32_t v_len, const float* coords, uint32_t c_len) {
    uint32_t ci = 0;
    for (uint32_t vi = 0; vi < v_len; ++vi) {
      const uint8_t verb = verbs[vi];
      uint32_t need = 0;
      if (verb == NV_PATH_VERB_MOVE_TO || verb == NV_PATH_VERB_LINE_TO) {
        need = 2;
      } else if (verb == NV_PATH_VERB_CUBIC_TO) {
        need = 6;
      }
      if (ci + need > c_len) break;
      sink(verb, coords + ci);
      ci += need;
    }
  };

  if (status == 1) {
    dispatch(verbs_buf, verb_count, coords_buf, coord_count);
    return true;
  }

  std::vector<uint8_t> verbs(verb_count);
  std::vector<float> coords(coord_count);
  uint32_t final_verbs = 0;
  uint32_t final_coords = 0;
  const uint8_t retry =
      nv_box_shape_resolve(bytes, len, x, y, w, h, inset_px, verbs.data(), static_cast<uint32_t>(verbs.size()),
                           coords.data(), static_cast<uint32_t>(coords.size()), &final_verbs, &final_coords);
  if (retry != 1) return false;
  dispatch(verbs.data(), final_verbs, coords.data(), final_coords);
  return true;
}

/// Decodes the leading little-endian tag word of a 4-byte-aligned `nv.res.box_shape` payload,
/// returning `0` when the buffer is null, truncated, or unaligned.
[[nodiscard]] inline uint32_t box_shape_tag(const uint8_t* bytes, size_t len) noexcept {
  if (bytes == nullptr || len < 4u || (len & 3u) != 0u) return 0u;
  return static_cast<uint32_t>(bytes[0]) | (static_cast<uint32_t>(bytes[1]) << 8u) |
         (static_cast<uint32_t>(bytes[2]) << 16u) | (static_cast<uint32_t>(bytes[3]) << 24u);
}

/// Returns `true` when `bytes[..len]` is a non-empty, 4-byte-aligned, non-`None` (`tag != 0`)
/// `nv.res.box_shape` payload.
[[nodiscard]] inline bool box_shape_active(const uint8_t* bytes, size_t len) noexcept {
  return box_shape_tag(bytes, len) != 0u;
}

[[nodiscard]] inline bool box_shape_active(std::span<const uint8_t> bytes) noexcept {
  return box_shape_active(bytes.data(), bytes.size());
}

/// Returns `true` when `bytes[..len]` is a `BoxShape::Path` authored with the `NonZero` winding
/// fill rule (`TAG_PATH_NONZERO = 8`, the CSS `clip-path: path(...)` default); all other active
/// shapes use `EvenOdd`.
[[nodiscard]] inline bool box_shape_is_nonzero(const uint8_t* bytes, size_t len) noexcept {
  return box_shape_tag(bytes, len) == NV_BOX_SHAPE_TAG_PATH_NONZERO;
}

[[nodiscard]] inline bool box_shape_is_nonzero(std::span<const uint8_t> bytes) noexcept {
  return box_shape_is_nonzero(bytes.data(), bytes.size());
}

/// `true` when the shape honours `inset_px` exactly (all shapes except `BoxShape::Path`), so an
/// even-odd ring of two offsets is a valid outline/inner border.
[[nodiscard]] inline bool box_shape_offsets_exactly(std::span<const uint8_t> bytes) noexcept {
  return bytes.size() <= static_cast<size_t>(UINT32_MAX) &&
         nv_box_shape_offsets_exactly(bytes.data(), static_cast<uint32_t>(bytes.size())) != 0;
}

/// Extracts per-corner radii `[TL, TR, BR, BL]` from a rect-like (`Rect`, `Inset`, `Capsule`)
/// `nv.res.box_shape` payload for box `(w, h)`. Sets `out_continuous` when any corner uses a
/// continuous/superellipse curve (`status == 2`); returns `false` for non-rect or invalid shapes.
[[nodiscard]] inline bool box_shape_rect_radii(std::span<const uint8_t> bytes, float w, float h,
                                               float (&out_radii)[4], bool& out_continuous) noexcept {
  out_radii[0] = out_radii[1] = out_radii[2] = out_radii[3] = 0.0f;
  out_continuous = false;
  if (bytes.size() > static_cast<size_t>(UINT32_MAX)) return false;
  const uint8_t st = nv_box_shape_rect_radii(bytes.data(), static_cast<uint32_t>(bytes.size()), w, h, out_radii);
  if (st == 0u) return false;
  out_continuous = (st == 2u);
  return true;
}

/// Evaluates whether local point `(px, py)` inside `(0..w, 0..h)` lies within `bytes[..len]`.
[[nodiscard]] inline bool box_shape_contains_point(const uint8_t* bytes, uint32_t len, float px, float py, float w,
                                                   float h) noexcept {
  return nv_box_shape_contains_point(bytes, len, px, py, w, h) != 0;
}

[[nodiscard]] inline bool box_shape_contains_point(std::span<const uint8_t> bytes, float px, float py, float w,
                                                   float h) noexcept {
  return bytes.size() <= static_cast<size_t>(UINT32_MAX) &&
         box_shape_contains_point(bytes.data(), static_cast<uint32_t>(bytes.size()), px, py, w, h);
}

template <typename SinkFn>
[[nodiscard]] inline bool resolve_box_shape(std::span<const uint8_t> bytes, float x, float y, float w, float h,
                                            float inset_px, SinkFn&& sink) {
  return bytes.size() <= static_cast<size_t>(UINT32_MAX) &&
         resolve_box_shape(bytes.data(), static_cast<uint32_t>(bytes.size()), x, y, w, h, inset_px,
                           static_cast<SinkFn&&>(sink));
}

}  // namespace nv::host
#endif
